// Copyright (c) 2026 KRM Tech Software

use crate::config::{AppConfig, IpsetMode};
use crate::error::{Result, SuZapretError};
use crate::modules::{
    autotune::{self, AutotuneOptions, AutotuneProgress},
    doctor, downloader,
    lists::{self, ActiveFakeSlot},
};
use crate::paths::AppPaths;
use crate::runner::{ZapretRunner, is_process_alive};
use crate::strategy::{Engine, StrategyCatalog};
use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::Arc;
use std::time::Duration;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::sync::Notify;

#[cfg(unix)]
pub const DEFAULT_IPC_ENDPOINT: &str = "/tmp/suzapret.sock";
#[cfg(windows)]
pub const DEFAULT_IPC_ENDPOINT: &str = "127.0.0.1:47821";

pub fn ipc_endpoint() -> String {
    std::env::var("SUZAPRET_IPC_ADDR")
        .ok()
        .filter(|v| !v.is_empty())
        .unwrap_or_else(|| DEFAULT_IPC_ENDPOINT.to_string())
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DaemonInfo {
    pub pid: u32,
    pub privileged: bool,
    pub endpoint: String,
    pub version: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "method", content = "params", rename_all = "snake_case")]
pub enum IpcRequest {
    Ping,
    Shutdown,
    GetStatus,
    GetConfig,
    SaveConfig {
        config: AppConfig,
    },
    ListStrategies,
    InspectStrategy {
        strategy: String,
    },
    RenameStrategy {
        strategy: String,
        name: String,
        short_name: Option<String>,
        description: Option<String>,
    },
    StartZapret {
        strategy: Option<String>,
    },
    StopZapret,
    RunAutotune {
        options: AutotuneOptions,
    },
    RunDoctor,
    ListLists,
    SaveList {
        name: String,
        content: String,
    },
    SetIpsetMode {
        mode: IpsetMode,
    },
    ListFakes,
    SetActiveFake {
        slot: ActiveFakeSlot,
        file: String,
    },
    DownloadBinaries {
        engine: Engine,
        version: Option<String>,
    },
    SyncAssets,
    InstallService,
    RemoveService,
    ListInterfaces,
    TailLogs {
        lines: usize,
    },
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "event", content = "payload", rename_all = "snake_case")]
pub enum IpcEvent {
    AutotuneProgress(AutotuneProgress),
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum IpcFrame {
    Event { event: IpcEvent },
    Ok { data: serde_json::Value },
    Err { message: String },
}

// ============================================================================
// IPC Server (runs inside `suzapret daemon`)
// ============================================================================

/// Start the core IPC daemon listening on Unix socket (Linux) or loopback TCP (Windows).
pub async fn run_daemon_server(paths: AppPaths, autostart: bool) -> Result<()> {
    paths.ensure_dirs()?;
    let endpoint = ipc_endpoint();

    if autostart {
        if let (Ok(cfg), Ok(cat)) = (AppConfig::load(&paths), StrategyCatalog::load(&paths)) {
            let runner = ZapretRunner::new(paths.clone());
            let _ = runner.start(&cat, &cfg, None);
        }
    }

    let shutdown = Arc::new(Notify::new());

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        use tokio::net::UnixListener;

        let sock_path = std::path::Path::new(&endpoint);
        if sock_path.exists() {
            let _ = std::fs::remove_file(sock_path);
        }
        let listener = UnixListener::bind(sock_path)?;
        // Allow unprivileged desktop user (GUI / tray / CLI) to connect when daemon runs as root
        let _ = std::fs::set_permissions(sock_path, std::fs::Permissions::from_mode(0o666));

        loop {
            tokio::select! {
                _ = shutdown.notified() => break,
                _ = tokio::signal::ctrl_c() => break,
                accept_res = listener.accept() => {
                    if let Ok((stream, _)) = accept_res {
                        let paths_c = paths.clone();
                        let shutdown_c = shutdown.clone();
                        let ep_c = endpoint.clone();
                        tokio::spawn(async move {
                            let (r, w) = stream.into_split();
                            let _ = handle_connection(r, w, paths_c, ep_c, shutdown_c).await;
                        });
                    }
                }
            }
        }
        let _ = std::fs::remove_file(sock_path);
    }

    #[cfg(windows)]
    {
        use tokio::net::TcpListener;

        let listener = TcpListener::bind(&endpoint).await?;
        loop {
            tokio::select! {
                _ = shutdown.notified() => break,
                _ = tokio::signal::ctrl_c() => break,
                accept_res = listener.accept() => {
                    if let Ok((stream, _)) = accept_res {
                        let paths_c = paths.clone();
                        let shutdown_c = shutdown.clone();
                        let ep_c = endpoint.clone();
                        tokio::spawn(async move {
                            let (r, w) = stream.into_split();
                            let _ = handle_connection(r, w, paths_c, ep_c, shutdown_c).await;
                        });
                    }
                }
            }
        }
    }

    Ok(())
}

async fn handle_connection<R, W>(
    reader: R,
    mut writer: W,
    paths: AppPaths,
    endpoint: String,
    shutdown: Arc<Notify>,
) -> Result<()>
where
    R: tokio::io::AsyncRead + Unpin,
    W: tokio::io::AsyncWrite + Unpin + Send + 'static,
{
    let mut lines = BufReader::new(reader).lines();
    let Some(line) = lines.next_line().await? else {
        return Ok(());
    };

    let req: IpcRequest = match serde_json::from_str(&line) {
        Ok(r) => r,
        Err(e) => {
            send_frame(&mut writer, &IpcFrame::Err { message: format!("Некорректный IPC запрос: {e}") }).await?;
            return Ok(());
        }
    };

    if let IpcRequest::RunAutotune { options } = req {
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel::<IpcEvent>();
        let paths_c = paths.clone();

        let task = tokio::spawn(async move {
            let mut cfg = AppConfig::load(&paths_c)?;
            let cat = StrategyCatalog::load(&paths_c)?;
            autotune::run_autotune(&paths_c, &cat, &mut cfg, options, move |prog| {
                let _ = tx.send(IpcEvent::AutotuneProgress(prog));
            })
            .await
        });

        while let Some(ev) = rx.recv().await {
            let _ = send_frame(&mut writer, &IpcFrame::Event { event: ev }).await;
        }

        let frame = match task.await {
            Ok(Ok(report)) => match serde_json::to_value(report) {
                Ok(data) => IpcFrame::Ok { data },
                Err(e) => IpcFrame::Err { message: e.to_string() },
            },
            Ok(Err(e)) => IpcFrame::Err { message: e.to_string() },
            Err(e) => IpcFrame::Err { message: format!("Ошибка задачи autotune: {e}") },
        };
        let _ = send_frame(&mut writer, &frame).await;
        return Ok(());
    }

    let is_shutdown = matches!(req, IpcRequest::Shutdown);
    let response = dispatch_request(req, &paths, &endpoint).await;
    let frame = match response {
        Ok(data) => IpcFrame::Ok { data },
        Err(e) => IpcFrame::Err { message: e.to_string() },
    };
    let _ = send_frame(&mut writer, &frame).await;

    if is_shutdown {
        shutdown.notify_waiters();
    }
    Ok(())
}

async fn send_frame<W: tokio::io::AsyncWrite + Unpin>(writer: &mut W, frame: &IpcFrame) -> Result<()> {
    let mut json = serde_json::to_string(frame)?;
    json.push('\n');
    writer.write_all(json.as_bytes()).await?;
    writer.flush().await?;
    Ok(())
}

async fn dispatch_request(
    req: IpcRequest,
    paths: &AppPaths,
    endpoint: &str,
) -> Result<serde_json::Value> {
    match req {
        IpcRequest::Ping => Ok(serde_json::to_value(DaemonInfo {
            pid: std::process::id(),
            privileged: ZapretRunner::is_privileged(),
            endpoint: endpoint.to_string(),
            version: env!("CARGO_PKG_VERSION").to_string(),
        })?),
        IpcRequest::Shutdown => {
            // Stop active zapret & clear firewall rules cleanly before shutting down daemon
            if let Ok(cfg) = AppConfig::load(paths) {
                let runner = ZapretRunner::new(paths.clone());
                if runner.status().running {
                    let _ = runner.stop(&cfg);
                }
            }
            Ok(serde_json::json!({ "shutting_down": true }))
        }
        IpcRequest::GetStatus => {
            let runner = ZapretRunner::new(paths.clone());
            let mut st = runner.status();
            st.daemon_connected = true;
            st.daemon_privileged = ZapretRunner::is_privileged();
            Ok(serde_json::to_value(st)?)
        }
        IpcRequest::GetConfig => {
            let mut cfg = AppConfig::load(paths)?;
            cfg.ipset_mode = lists::detect_ipset_mode(paths);
            Ok(serde_json::to_value(cfg)?)
        }
        IpcRequest::SaveConfig { config } => {
            config.save(paths)?;
            Ok(serde_json::to_value(config)?)
        }
        IpcRequest::ListStrategies => {
            let cat = StrategyCatalog::load(paths)?;
            Ok(serde_json::to_value(cat.strategies)?)
        }
        IpcRequest::InspectStrategy { strategy } => {
            let cfg = AppConfig::load(paths)?;
            let cat = StrategyCatalog::load(paths)?;
            let runner = ZapretRunner::new(paths.clone());
            let (_parsed, plan) = runner.plan(&cat, &cfg, Some(&strategy))?;
            Ok(serde_json::to_value(plan)?)
        }
        IpcRequest::RenameStrategy {
            strategy,
            name,
            short_name,
            description,
        } => {
            let mut cat = StrategyCatalog::load(paths)?;
            let updated = cat
                .rename_strategy(&strategy, name, short_name, description)?
                .clone();
            cat.save(paths)?;
            Ok(serde_json::to_value(updated)?)
        }
        IpcRequest::StartZapret { strategy } => {
            let mut cfg = AppConfig::load(paths)?;
            let cat = StrategyCatalog::load(paths)?;
            if let Some(ref s) = strategy {
                let entry = cat.find(s)?;
                cfg.active_strategy = entry.id.clone();
                cfg.save(paths)?;
            }
            let runner = ZapretRunner::new(paths.clone());
            let state = runner.start(&cat, &cfg, strategy.as_deref())?;
            Ok(serde_json::to_value(state)?)
        }
        IpcRequest::StopZapret => {
            let cfg = AppConfig::load(paths)?;
            let runner = ZapretRunner::new(paths.clone());
            runner.stop(&cfg)?;
            Ok(serde_json::json!(null))
        }
        IpcRequest::RunAutotune { .. } => unreachable!("handled in streaming branch"),
        IpcRequest::RunDoctor => {
            let cfg = AppConfig::load(paths)?;
            let report = doctor::run_diagnostics(paths, &cfg);
            Ok(serde_json::to_value(report)?)
        }
        IpcRequest::ListLists => Ok(serde_json::to_value(lists::list_all_lists(paths)?)?),
        IpcRequest::SaveList { name, content } => {
            lists::save_user_list(paths, &name, &content)?;
            Ok(serde_json::json!(null))
        }
        IpcRequest::SetIpsetMode { mode } => {
            let mut cfg = AppConfig::load(paths)?;
            let applied = lists::set_ipset_mode(paths, mode)?;
            cfg.ipset_mode = applied;
            cfg.save(paths)?;
            Ok(serde_json::to_value(applied)?)
        }
        IpcRequest::ListFakes => Ok(serde_json::to_value(lists::list_fake_blobs(paths)?)?),
        IpcRequest::SetActiveFake { slot, file } => {
            lists::set_active_fake(paths, slot, &file)?;
            Ok(serde_json::json!(null))
        }
        IpcRequest::DownloadBinaries { engine, version } => {
            let info = downloader::download_engine_binaries(paths, engine, version.as_deref()).await?;
            Ok(serde_json::to_value(info)?)
        }
        IpcRequest::SyncAssets => {
            let rep = downloader::sync_flowseal_assets(paths).await?;
            Ok(serde_json::to_value(rep)?)
        }
        IpcRequest::InstallService => {
            let cfg = AppConfig::load(paths)?;
            let cat = StrategyCatalog::load(paths)?;
            let runner = ZapretRunner::new(paths.clone());
            let msg = runner.install_service(&cat, &cfg)?;
            Ok(serde_json::to_value(msg)?)
        }
        IpcRequest::RemoveService => {
            let runner = ZapretRunner::new(paths.clone());
            let msg = runner.remove_service()?;
            Ok(serde_json::to_value(msg)?)
        }
        IpcRequest::ListInterfaces => Ok(serde_json::to_value(ZapretRunner::list_interfaces())?),
        IpcRequest::TailLogs { lines } => {
            let runner = ZapretRunner::new(paths.clone());
            Ok(serde_json::to_value(runner.tail_logs(lines)?)?)
        }
    }
}

// ============================================================================
// IPC Client (used by `suzapret-gui`, `suzapret tray`, and `suzapret` CLI)
// ============================================================================

#[derive(Debug, Clone)]
pub struct IpcClient {
    endpoint: String,
}

impl Default for IpcClient {
    fn default() -> Self {
        Self::new(ipc_endpoint())
    }
}

impl IpcClient {
    pub fn new(endpoint: String) -> Self {
        Self { endpoint }
    }

    pub async fn ping(&self) -> Result<DaemonInfo> {
        self.call_typed(&IpcRequest::Ping).await
    }

    pub async fn call_typed<T: serde::de::DeserializeOwned>(&self, req: &IpcRequest) -> Result<T> {
        let val = self.call_stream(req, |_| {}).await?;
        Ok(serde_json::from_value(val)?)
    }

    pub async fn call_stream<F>(&self, req: &IpcRequest, mut on_event: F) -> Result<serde_json::Value>
    where
        F: FnMut(IpcEvent),
    {
        let mut payload = serde_json::to_string(req)?;
        payload.push('\n');

        #[cfg(unix)]
        let stream = tokio::net::UnixStream::connect(&self.endpoint)
            .await
            .map_err(|e| SuZapretError::Process(format!("Ядро suzapret daemon не отвечает: {e}")))?;

        #[cfg(windows)]
        let stream = tokio::net::TcpStream::connect(&self.endpoint)
            .await
            .map_err(|e| SuZapretError::Process(format!("Ядро suzapret daemon не отвечает: {e}")))?;

        let (reader, mut writer) = stream.into_split();
        writer.write_all(payload.as_bytes()).await?;
        writer.flush().await?;

        let mut lines = BufReader::new(reader).lines();
        while let Some(line) = lines.next_line().await? {
            if line.trim().is_empty() {
                continue;
            }
            let frame: IpcFrame = serde_json::from_str(&line)?;
            match frame {
                IpcFrame::Event { event } => on_event(event),
                IpcFrame::Ok { data } => return Ok(data),
                IpcFrame::Err { message } => return Err(SuZapretError::Process(message)),
            }
        }

        Err(SuZapretError::Process(
            "Соединение с ядром suzapret daemon закрыто до получения ответа".into(),
        ))
    }
}

// ============================================================================
// Process discovery & lifecycle helpers (2-executable architecture)
// ============================================================================

/// Locate the Executable #1 (`suzapret` / `suzapret.exe`).
pub fn find_core_binary() -> Result<PathBuf> {
    let bin_name = if cfg!(windows) { "suzapret.exe" } else { "suzapret" };
    locate_sibling_binary(bin_name)
}

/// Locate the Executable #2 (`suzapret-gui` / `suzapret-gui.exe`).
pub fn find_gui_binary() -> Result<PathBuf> {
    let bin_name = if cfg!(windows) {
        "suzapret-gui.exe"
    } else {
        "suzapret-gui"
    };
    locate_sibling_binary(bin_name)
}

fn locate_sibling_binary(bin_name: &str) -> Result<PathBuf> {
    // 1. Check same directory as current executable and nearby cargo target dirs
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            let sibling = dir.join(bin_name);
            if sibling.is_file() {
                return Ok(sibling);
            }
        }
        for ancestor in exe.ancestors().skip(1).take(5) {
            for candidate in [
                ancestor.join(bin_name),
                ancestor.join("target").join("release").join(bin_name),
                ancestor.join("target").join("debug").join(bin_name),
            ] {
                if candidate.is_file() {
                    return Ok(candidate);
                }
            }
        }
    }

    // 2. Check workspace-relative target dirs from cwd
    if let Ok(cwd) = std::env::current_dir() {
        for ancestor in cwd.ancestors().take(4) {
            for candidate in [
                ancestor.join("target").join("release").join(bin_name),
                ancestor.join("target").join("debug").join(bin_name),
            ] {
                if candidate.is_file() {
                    return Ok(candidate);
                }
            }
        }
    }

    // 3. Check PATH
    if let Some(path_var) = std::env::var_os("PATH") {
        for dir in std::env::split_paths(&path_var) {
            let candidate = dir.join(bin_name);
            if candidate.is_file() {
                return Ok(candidate);
            }
        }
    }

    Err(SuZapretError::BinaryNotFound {
        path: PathBuf::from(bin_name),
    })
}

/// Ensure the core IPC daemon (`suzapret daemon`) is running.
/// If `elevate == true`, restarts/starts the daemon ONCE with root/Admin privileges.
pub async fn ensure_daemon_running(paths: &AppPaths, elevate: bool) -> Result<DaemonInfo> {
    let client = IpcClient::default();

    if let Ok(info) = client.ping().await {
        if !elevate || info.privileged {
            return Ok(info);
        }
        // Gracefully shut down existing unprivileged daemon before launching elevated one
        let _ = client.call_typed::<serde_json::Value>(&IpcRequest::Shutdown).await;
        tokio::time::sleep(Duration::from_millis(250)).await;
    }

    let core_exe = find_core_binary()?;
    let daemon_args = vec![
        "daemon".to_string(),
        "--config-dir".to_string(),
        paths.config_dir.to_string_lossy().to_string(),
        "--data-dir".to_string(),
        paths.data_dir().to_string_lossy().to_string(),
        "--assets-dir".to_string(),
        paths.assets_dir.to_string_lossy().to_string(),
    ];

    spawn_detached_daemon(&core_exe, &daemon_args, elevate)?;

    // Wait up to 8 seconds for daemon socket to become ready (user might be typing pkexec password)
    let max_attempts = if elevate { 120 } else { 30 };
    for _ in 0..max_attempts {
        tokio::time::sleep(Duration::from_millis(150)).await;
        if let Ok(info) = client.ping().await {
            if !elevate || info.privileged {
                return Ok(info);
            }
        }
    }

    Err(SuZapretError::Process(
        "Не удалось дождаться запуска ядра suzapret daemon".into(),
    ))
}

fn spawn_detached_daemon(core_exe: &PathBuf, args: &[String], elevate: bool) -> Result<()> {
    #[cfg(not(target_os = "windows"))]
    {
        if elevate && !crate::runner::linux::is_root() {
            if crate::runner::linux::command_exists("pkexec") {
                Command::new("pkexec")
                    .arg(core_exe)
                    .args(args)
                    .stdin(Stdio::null())
                    .stdout(Stdio::null())
                    .stderr(Stdio::null())
                    .spawn()?;
                return Ok(());
            } else if crate::runner::linux::command_exists("sudo") {
                Command::new("sudo")
                    .arg(core_exe)
                    .args(args)
                    .stdin(Stdio::null())
                    .stdout(Stdio::null())
                    .stderr(Stdio::null())
                    .spawn()?;
                return Ok(());
            }
        }

        Command::new(core_exe)
            .args(args)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()?;
        Ok(())
    }

    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x08000000;

        if elevate && !crate::runner::windows::is_elevated() {
            let joined = args
                .iter()
                .map(|a| format!("\"{}\"", a.replace('"', "\\\"")))
                .collect::<Vec<_>>()
                .join(" ")
                .replace('\'', "''");
            let exe_escaped = core_exe.display().to_string().replace('\'', "''");
            let ps = format!(
                "Start-Process -FilePath '{}' -ArgumentList '{}' -Verb RunAs -WindowStyle Hidden",
                exe_escaped, joined
            );
            Command::new("powershell")
                .args(["-NoProfile", "-Command", &ps])
                .creation_flags(CREATE_NO_WINDOW)
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .spawn()?;
            return Ok(());
        }

        Command::new(core_exe)
            .args(args)
            .creation_flags(CREATE_NO_WINDOW)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()?;
        Ok(())
    }
}

/// Ensure the lightweight native Rust system tray (`suzapret tray`) is running.
pub fn ensure_tray_running(paths: &AppPaths) -> Result<()> {
    let pid_file = paths.config_dir.join("tray.pid");
    if let Ok(raw) = std::fs::read_to_string(&pid_file) {
        if let Ok(pid) = raw.trim().parse::<u32>() {
            if is_process_alive(pid) {
                return Ok(());
            }
        }
    }

    let core_exe = find_core_binary()?;
    let mut cmd = Command::new(core_exe);
    cmd.arg("tray")
        .env("SUZAPRET_CONFIG_DIR", &paths.config_dir)
        .env("SUZAPRET_DATA_DIR", paths.data_dir())
        .env("SUZAPRET_ASSETS_DIR", &paths.assets_dir)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());

    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x08000000);
    }

    cmd.spawn()?;
    Ok(())
}

/// Launch Executable #2 (`suzapret-gui`) as a separate unprivileged desktop process.
pub fn launch_gui(paths: &AppPaths) -> Result<()> {
    let gui_exe = find_gui_binary()?;
    Command::new(gui_exe)
        .env("SUZAPRET_CONFIG_DIR", &paths.config_dir)
        .env("SUZAPRET_DATA_DIR", paths.data_dir())
        .env("SUZAPRET_ASSETS_DIR", &paths.assets_dir)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::runner::RunnerStatus;

    #[tokio::test]
    async fn ipc_daemon_ping_and_status_roundtrip() {
        let tmp = std::env::temp_dir().join(format!("suzapret-ipc-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);
        let manifest_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
        let assets_dir = manifest_dir.join("../../assets");
        let paths = AppPaths::from_root(&tmp, &assets_dir);

        #[cfg(unix)]
        let endpoint = tmp.join("test.sock").to_string_lossy().to_string();
        #[cfg(windows)]
        let endpoint = "127.0.0.1:47921".to_string();

        // Point endpoint via env for this test
        unsafe {
            std::env::set_var("SUZAPRET_IPC_ADDR", &endpoint);
        }

        let server_paths = paths.clone();
        let server_task = tokio::spawn(async move {
            let _ = run_daemon_server(server_paths, false).await;
        });

        let client = IpcClient::new(endpoint.clone());
        let mut ping_ok = None;
        for _ in 0..30 {
            if let Ok(info) = client.ping().await {
                ping_ok = Some(info);
                break;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        let info = ping_ok.expect("daemon should respond to Ping");
        assert_eq!(info.pid, std::process::id());

        let status: RunnerStatus = client.call_typed(&IpcRequest::GetStatus).await.unwrap();
        assert!(status.daemon_connected);

        let _: serde_json::Value = client.call_typed(&IpcRequest::Shutdown).await.unwrap();
        let _ = server_task.await;
        let _ = std::fs::remove_dir_all(&tmp);
    }
}

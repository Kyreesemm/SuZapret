// Copyright (c) 2026 KRM Tech Software

use suzapret_core::ipc::{
    DaemonInfo, IpcClient, IpcEvent, IpcRequest, ensure_daemon_running, ensure_tray_running,
};
use suzapret_core::modules::{
    autotune::{AutotuneOptions, AutotuneReport},
    doctor::DoctorReport,
    downloader::{AssetsSyncReport, InstalledBinaryInfo},
    lists::{ActiveFakeSlot, FakeBlobInfo, ListFileInfo},
};
use suzapret_core::{
    AppConfig, AppPaths, DryRunPlan, Engine, IpsetMode, RunnerStatus, RuntimeState, StrategyEntry,
};
use tauri::{AppHandle, Emitter, Manager, WindowEvent};

type CmdResult<T> = std::result::Result<T, String>;

async fn ipc_client(elevate_if_needed: bool) -> CmdResult<IpcClient> {
    let paths = AppPaths::discover().map_err(|e| e.to_string())?;
    ensure_daemon_running(&paths, elevate_if_needed)
        .await
        .map_err(|e| e.to_string())?;
    Ok(IpcClient::default())
}

#[tauri::command]
async fn elevate_daemon() -> CmdResult<DaemonInfo> {
    let paths = AppPaths::discover().map_err(|e| e.to_string())?;
    ensure_daemon_running(&paths, true)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
fn minimize_to_tray(app: AppHandle) -> CmdResult<()> {
    let paths = AppPaths::discover().map_err(|e| e.to_string())?;
    ensure_tray_running(&paths).map_err(|e| e.to_string())?;
    // Exit GUI executable completely so WebView frees 100% of RAM while `suzapret tray` stays resident
    app.exit(0);
    Ok(())
}

#[tauri::command]
async fn get_status() -> CmdResult<RunnerStatus> {
    let client = ipc_client(false).await?;
    client
        .call_typed(&IpcRequest::GetStatus)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
async fn get_config() -> CmdResult<AppConfig> {
    let client = ipc_client(false).await?;
    client
        .call_typed(&IpcRequest::GetConfig)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
async fn save_config(config: AppConfig) -> CmdResult<AppConfig> {
    let client = ipc_client(false).await?;
    client
        .call_typed(&IpcRequest::SaveConfig { config })
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
async fn list_strategies() -> CmdResult<Vec<StrategyEntry>> {
    let client = ipc_client(false).await?;
    client
        .call_typed(&IpcRequest::ListStrategies)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
async fn inspect_strategy(strategy: String) -> CmdResult<DryRunPlan> {
    let client = ipc_client(false).await?;
    client
        .call_typed(&IpcRequest::InspectStrategy { strategy })
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
async fn rename_strategy(
    strategy: String,
    name: String,
    short_name: Option<String>,
    description: Option<String>,
) -> CmdResult<StrategyEntry> {
    let client = ipc_client(false).await?;
    client
        .call_typed(&IpcRequest::RenameStrategy {
            strategy,
            name,
            short_name,
            description,
        })
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
async fn start_zapret(strategy: Option<String>) -> CmdResult<RuntimeState> {
    // Elevate daemon ONCE if not already privileged — avoids repeated password prompts
    let client = ipc_client(true).await?;
    client
        .call_typed(&IpcRequest::StartZapret { strategy })
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
async fn stop_zapret() -> CmdResult<()> {
    let client = ipc_client(true).await?;
    let _: serde_json::Value = client
        .call_typed(&IpcRequest::StopZapret)
        .await
        .map_err(|e| e.to_string())?;
    Ok(())
}

#[tauri::command]
async fn run_autotune(app: AppHandle, options: AutotuneOptions) -> CmdResult<AutotuneReport> {
    // Elevate daemon ONCE before autotune so testing 24+ strategies triggers 0 prompts
    let client = ipc_client(true).await?;
    let val = client
        .call_stream(&IpcRequest::RunAutotune { options }, |ev| {
            let IpcEvent::AutotuneProgress(progress) = ev;
            let _ = app.emit("autotune://progress", &progress);
        })
        .await
        .map_err(|e| e.to_string())?;
    serde_json::from_value(val).map_err(|e| e.to_string())
}

#[tauri::command]
async fn run_doctor() -> CmdResult<DoctorReport> {
    let client = ipc_client(false).await?;
    client
        .call_typed(&IpcRequest::RunDoctor)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
async fn list_lists() -> CmdResult<Vec<ListFileInfo>> {
    let client = ipc_client(false).await?;
    client
        .call_typed(&IpcRequest::ListLists)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
async fn save_list(name: String, content: String) -> CmdResult<()> {
    let client = ipc_client(false).await?;
    let _: serde_json::Value = client
        .call_typed(&IpcRequest::SaveList { name, content })
        .await
        .map_err(|e| e.to_string())?;
    Ok(())
}

#[tauri::command]
async fn set_ipset_mode(mode: IpsetMode) -> CmdResult<IpsetMode> {
    let client = ipc_client(false).await?;
    client
        .call_typed(&IpcRequest::SetIpsetMode { mode })
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
async fn list_fakes() -> CmdResult<Vec<FakeBlobInfo>> {
    let client = ipc_client(false).await?;
    client
        .call_typed(&IpcRequest::ListFakes)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
async fn set_active_fake(slot: ActiveFakeSlot, file: String) -> CmdResult<()> {
    let client = ipc_client(false).await?;
    let _: serde_json::Value = client
        .call_typed(&IpcRequest::SetActiveFake { slot, file })
        .await
        .map_err(|e| e.to_string())?;
    Ok(())
}

#[tauri::command]
async fn download_binaries(
    engine: Engine,
    version: Option<String>,
) -> CmdResult<InstalledBinaryInfo> {
    let client = ipc_client(false).await?;
    client
        .call_typed(&IpcRequest::DownloadBinaries { engine, version })
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
async fn sync_assets() -> CmdResult<AssetsSyncReport> {
    let client = ipc_client(false).await?;
    client
        .call_typed(&IpcRequest::SyncAssets)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
async fn install_service() -> CmdResult<String> {
    let client = ipc_client(true).await?;
    client
        .call_typed(&IpcRequest::InstallService)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
async fn remove_service() -> CmdResult<String> {
    let client = ipc_client(true).await?;
    client
        .call_typed(&IpcRequest::RemoveService)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
async fn list_interfaces() -> CmdResult<Vec<String>> {
    let client = ipc_client(false).await?;
    client
        .call_typed(&IpcRequest::ListInterfaces)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
async fn tail_logs(lines: usize) -> CmdResult<Vec<String>> {
    let client = ipc_client(false).await?;
    client
        .call_typed(&IpcRequest::TailLogs { lines })
        .await
        .map_err(|e| e.to_string())
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .setup(|app| {
            // Ensure lightweight Rust tray (Executable #1) is running when GUI opens
            if let Ok(paths) = AppPaths::discover() {
                let _ = ensure_tray_running(&paths);
            }

            // When user closes the GUI window, keep the lightweight tray alive and EXIT `suzapret-gui`
            // completely so WebView consumes 0 MB RAM in background.
            if let Some(window) = app.get_webview_window("main") {
                let handle = app.handle().clone();
                window.on_window_event(move |event| {
                    if let WindowEvent::CloseRequested { .. } = event {
                        if let Ok(paths) = AppPaths::discover() {
                            let _ = ensure_tray_running(&paths);
                        }
                        handle.exit(0);
                    }
                });
            }
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            elevate_daemon,
            minimize_to_tray,
            get_status,
            get_config,
            save_config,
            list_strategies,
            inspect_strategy,
            rename_strategy,
            start_zapret,
            stop_zapret,
            run_autotune,
            run_doctor,
            list_lists,
            save_list,
            set_ipset_mode,
            list_fakes,
            set_active_fake,
            download_binaries,
            sync_assets,
            install_service,
            remove_service,
            list_interfaces,
            tail_logs,
        ])
        .run(tauri::generate_context!())
        .expect("error while running SuZapret GUI");
}

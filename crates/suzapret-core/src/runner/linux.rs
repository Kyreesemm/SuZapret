// Copyright (c) 2026 KRM Tech Software

use crate::config::{AppConfig, FirewallBackendKind, LinuxConfig};
use crate::error::{Result, SuZapretError};
use crate::paths::AppPaths;
use crate::strategy::{Engine, ParsedStrategy};
use std::fs::OpenOptions;
use std::path::Path;
use std::process::{Command, Stdio};

const NFT_TABLE_FAMILY: &str = "inet";
const NFT_TABLE_NAME: &str = "suzapret";
const NFT_CHAIN_OUT: &str = "post";
const NFT_CHAIN_IN: &str = "pre";
const IPT_CHAIN_OUT: &str = "SUZAPRET_OUT";
const IPT_CHAIN_IN: &str = "SUZAPRET_IN";
const SYSTEMD_SERVICE_NAME: &str = "suzapret.service";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ActiveFirewallBackend {
    Nftables,
    Iptables,
}

impl ActiveFirewallBackend {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Nftables => "nftables",
            Self::Iptables => "iptables",
        }
    }
}

/// Build the full argv for `nfqws2` / `nfqws` on Linux.
pub fn build_nfqws_args(parsed: &ParsedStrategy, linux_cfg: &LinuxConfig) -> Vec<String> {
    let mut args = Vec::with_capacity(parsed.linux_args.len() + 3);
    args.push(format!("--qnum={}", linux_cfg.queue_num));
    match parsed.engine {
        Engine::Zapret2 => {
            args.push(format!("--fwmark={}", linux_cfg.fwmark));
        }
        Engine::Zapret1 => {
            args.push(format!("--dpi-desync-fwmark={}", linux_cfg.fwmark));
        }
    }
    args.extend(parsed.linux_args.iter().cloned());
    args
}

/// Detect available Linux firewall backend (`nftables` preferred over `iptables`).
pub fn detect_firewall_backend(pref: FirewallBackendKind) -> Result<ActiveFirewallBackend> {
    match pref {
        FirewallBackendKind::Nftables => {
            if command_exists("nft") {
                Ok(ActiveFirewallBackend::Nftables)
            } else {
                Err(SuZapretError::Firewall {
                    backend: "nftables".to_string(),
                    message: "утилита `nft` не найдена в системе".to_string(),
                })
            }
        }
        FirewallBackendKind::Iptables => {
            if command_exists("iptables") {
                Ok(ActiveFirewallBackend::Iptables)
            } else {
                Err(SuZapretError::Firewall {
                    backend: "iptables".to_string(),
                    message: "утилита `iptables` не найдена в системе".to_string(),
                })
            }
        }
        FirewallBackendKind::Auto => {
            if command_exists("nft") {
                Ok(ActiveFirewallBackend::Nftables)
            } else if command_exists("iptables") {
                Ok(ActiveFirewallBackend::Iptables)
            } else {
                Err(SuZapretError::Firewall {
                    backend: "auto".to_string(),
                    message: "не найден ни nftables (nft), ни iptables".to_string(),
                })
            }
        }
    }
}

/// Returns `"any"` followed by all network interfaces in `/sys/class/net`.
pub fn list_network_interfaces() -> Vec<String> {
    let mut ifaces = vec!["any".to_string()];
    if let Ok(entries) = std::fs::read_dir("/sys/class/net") {
        let mut names: Vec<String> = entries
            .flatten()
            .filter_map(|e| e.file_name().into_string().ok())
            .filter(|name| name != "lo")
            .collect();
        names.sort();
        ifaces.extend(names);
    }
    ifaces
}

pub fn is_root() -> bool {
    if let Ok(status) = std::fs::read_to_string("/proc/self/status") {
        for line in status.lines() {
            if let Some(rest) = line.strip_prefix("Uid:") {
                if let Some(euid) = rest.split_whitespace().nth(1) {
                    return euid == "0";
                }
            }
        }
    }
    false
}

/// Single-shot privileged shell script execution.
/// When running inside root `suzapret daemon`, executes directly with 0 prompts.
/// When running unprivileged, executes ONE combined shell script (at most 1 prompt).
fn run_privileged_script(script: &str) -> Result<std::process::Output> {
    if is_root() {
        return Ok(Command::new("sh").arg("-c").arg(script).output()?);
    }

    if command_exists("sudo") {
        let test = Command::new("sudo").arg("-n").arg("true").status();
        if matches!(test, Ok(s) if s.success()) {
            return Ok(Command::new("sudo")
                .args(["-n", "sh", "-c", script])
                .output()?);
        }
    }

    if std::env::var_os("DISPLAY").is_some() || std::env::var_os("WAYLAND_DISPLAY").is_some() {
        if command_exists("pkexec") {
            return Ok(Command::new("pkexec").args(["sh", "-c", script]).output()?);
        }
    }

    if command_exists("sudo") {
        return Ok(Command::new("sudo").args(["sh", "-c", script]).output()?);
    }

    Err(SuZapretError::PermissionDenied(
        "требуются права root (запустите ядро с правами root или установите systemd-сервис)".into(),
    ))
}

fn sh_quote(s: &str) -> String {
    format!("'{}'", s.replace('\'', "'\\''"))
}

fn build_nftables_conf(tcp_ports: &[String], udp_ports: &[String], cfg: &LinuxConfig) -> String {
    let oif = if cfg.interface != "any" && !cfg.interface.is_empty() {
        format!("oifname \"{}\" ", cfg.interface)
    } else {
        String::new()
    };
    let iif = if cfg.interface != "any" && !cfg.interface.is_empty() {
        format!("iifname \"{}\" ", cfg.interface)
    } else {
        String::new()
    };

    let mut script = String::new();
    script.push_str(&format!("table {NFT_TABLE_FAMILY} {NFT_TABLE_NAME} {{\n"));
    script.push_str(&format!(
        "  chain {NFT_CHAIN_OUT} {{\n    type filter hook postrouting priority mangle; policy accept;\n"
    ));

    if !tcp_ports.is_empty() {
        let ports = tcp_ports.join(", ");
        script.push_str(&format!(
            "    {oif}meta mark and {} == 0 tcp dport {{ {ports} }} ct original packets 1-6 queue num {} bypass comment \"SuZapret TCP out\"\n",
            cfg.fwmark, cfg.queue_num
        ));
    }
    if !udp_ports.is_empty() {
        let ports = udp_ports.join(", ");
        script.push_str(&format!(
            "    {oif}meta mark and {} == 0 udp dport {{ {ports} }} ct original packets 1-6 queue num {} bypass comment \"SuZapret UDP out\"\n",
            cfg.fwmark, cfg.queue_num
        ));
    }
    script.push_str("  }\n");

    script.push_str(&format!(
        "  chain {NFT_CHAIN_IN} {{\n    type filter hook prerouting priority filter; policy accept;\n"
    ));
    if !tcp_ports.is_empty() {
        let ports = tcp_ports.join(", ");
        script.push_str(&format!(
            "    {iif}tcp sport {{ {ports} }} ct reply packets 1-3 queue num {} bypass comment \"SuZapret TCP in\"\n",
            cfg.queue_num
        ));
    }
    script.push_str("  }\n}\n");
    script
}

fn build_iptables_clear_shell() -> String {
    let mut s = String::new();
    for bin in ["iptables", "ip6tables"] {
        s.push_str(&format!(
            "if command -v {bin} >/dev/null 2>&1; then \
             {bin} -t mangle -D POSTROUTING -j {IPT_CHAIN_OUT} 2>/dev/null || true; \
             {bin} -t mangle -F {IPT_CHAIN_OUT} 2>/dev/null || true; \
             {bin} -t mangle -X {IPT_CHAIN_OUT} 2>/dev/null || true; \
             {bin} -t mangle -D PREROUTING -j {IPT_CHAIN_IN} 2>/dev/null || true; \
             {bin} -t mangle -F {IPT_CHAIN_IN} 2>/dev/null || true; \
             {bin} -t mangle -X {IPT_CHAIN_IN} 2>/dev/null || true; \
             fi\n"
        ));
    }
    s
}

fn build_iptables_setup_shell(
    tcp_ports: &[String],
    udp_ports: &[String],
    cfg: &LinuxConfig,
) -> String {
    let tcp_spec = tcp_ports
        .iter()
        .map(|p| p.replace('-', ":"))
        .collect::<Vec<_>>()
        .join(",");
    let udp_spec = udp_ports
        .iter()
        .map(|p| p.replace('-', ":"))
        .collect::<Vec<_>>()
        .join(",");

    let oif = if cfg.interface != "any" && !cfg.interface.is_empty() {
        format!("-o {} ", sh_quote(&cfg.interface))
    } else {
        String::new()
    };
    let iif = if cfg.interface != "any" && !cfg.interface.is_empty() {
        format!("-i {} ", sh_quote(&cfg.interface))
    } else {
        String::new()
    };

    let mut s = build_iptables_clear_shell();
    for bin in ["iptables", "ip6tables"] {
        s.push_str(&format!("if command -v {bin} >/dev/null 2>&1; then\n"));
        s.push_str(&format!("  {bin} -t mangle -N {IPT_CHAIN_OUT}\n"));
        s.push_str(&format!("  {bin} -t mangle -A POSTROUTING -j {IPT_CHAIN_OUT}\n"));
        if !tcp_spec.is_empty() {
            s.push_str(&format!(
                "  {bin} -t mangle -A {IPT_CHAIN_OUT} {oif}-p tcp -m multiport --dports {tcp_spec} \
                 -m connbytes --connbytes-dir=original --connbytes-mode=packets --connbytes 1:6 \
                 -m mark ! --mark {} -j NFQUEUE --queue-num {} --queue-bypass\n",
                cfg.fwmark, cfg.queue_num
            ));
        }
        if !udp_spec.is_empty() {
            s.push_str(&format!(
                "  {bin} -t mangle -A {IPT_CHAIN_OUT} {oif}-p udp -m multiport --dports {udp_spec} \
                 -m connbytes --connbytes-dir=original --connbytes-mode=packets --connbytes 1:6 \
                 -m mark ! --mark {} -j NFQUEUE --queue-num {} --queue-bypass\n",
                cfg.fwmark, cfg.queue_num
            ));
        }
        if !tcp_spec.is_empty() {
            s.push_str(&format!("  {bin} -t mangle -N {IPT_CHAIN_IN}\n"));
            s.push_str(&format!("  {bin} -t mangle -A PREROUTING -j {IPT_CHAIN_IN}\n"));
            s.push_str(&format!(
                "  {bin} -t mangle -A {IPT_CHAIN_IN} {iif}-p tcp -m multiport --sports {tcp_spec} \
                 -m connbytes --connbytes-dir=reply --connbytes-mode=packets --connbytes 1:3 \
                 -j NFQUEUE --queue-num {} --queue-bypass\n",
                cfg.queue_num
            ));
        }
        s.push_str("fi\n");
    }
    s
}

/// Atomically clear previous rules/process, configure firewall, and spawn `nfqws2`/`nfqws`.
/// Runs with 0 prompts when inside root daemon, or at most 1 prompt when unprivileged.
pub fn start_linux(
    paths: &AppPaths,
    binary_path: &Path,
    parsed: &ParsedStrategy,
    nfqws_args: &[String],
    linux_cfg: &LinuxConfig,
) -> Result<(u32, ActiveFirewallBackend)> {
    let backend = detect_firewall_backend(linux_cfg.firewall_backend)?;

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        if let Ok(meta) = std::fs::metadata(binary_path) {
            let mut perms = meta.permissions();
            if perms.mode() & 0o111 == 0 {
                perms.set_mode(perms.mode() | 0o755);
                let _ = std::fs::set_permissions(binary_path, perms);
            }
        }
    }

    // Fast path: already root (e.g. inside `suzapret daemon` running as root) — zero shells, zero prompts
    if is_root() {
        let _ = Command::new("pkill").args(["-f", "nfqws"]).status();
        apply_firewall_root(backend, &parsed.tcp_ports, &parsed.udp_ports, linux_cfg)?;

        let log_file = OpenOptions::new()
            .create(true)
            .append(true)
            .open(paths.log_file())?;
        let log_err = log_file.try_clone()?;

        let child = Command::new(binary_path)
            .args(nfqws_args)
            .current_dir(paths.fake_bins_dir())
            .env("EXEDIR", &paths.assets_dir)
            .stdin(Stdio::null())
            .stdout(Stdio::from(log_file))
            .stderr(Stdio::from(log_err))
            .spawn()
            .map_err(|e| {
                let _ = clear_firewall_root(backend);
                SuZapretError::Process(format!("не удалось запустить {}: {e}", binary_path.display()))
            })?;

        return Ok((child.id(), backend));
    }

    // Fallback path (unprivileged standalone): combine EVERYTHING into ONE privileged script invocation!
    let nft_tmp = std::env::temp_dir().join("suzapret-nft.conf");
    let pid_tmp = std::env::temp_dir().join("suzapret-nfqws.pid");
    let _ = std::fs::remove_file(&pid_tmp);

    let mut script = String::from("set -e\n");
    script.push_str("pkill -f nfqws 2>/dev/null || true\n");

    match backend {
        ActiveFirewallBackend::Nftables => {
            let conf = build_nftables_conf(&parsed.tcp_ports, &parsed.udp_ports, linux_cfg);
            std::fs::write(&nft_tmp, conf)?;
            script.push_str(&format!(
                "nft delete table {NFT_TABLE_FAMILY} {NFT_TABLE_NAME} 2>/dev/null || true\n"
            ));
            script.push_str(&format!(
                "nft -f {}\n",
                sh_quote(&nft_tmp.to_string_lossy())
            ));
        }
        ActiveFirewallBackend::Iptables => {
            script.push_str(&build_iptables_setup_shell(
                &parsed.tcp_ports,
                &parsed.udp_ports,
                linux_cfg,
            ));
        }
    }

    let quoted_args: Vec<String> = nfqws_args.iter().map(|a| sh_quote(a)).collect();
    script.push_str(&format!(
        "cd {}\nexport EXEDIR={}\nnohup {} {} >> {} 2>&1 </dev/null &\necho $! > {}\n",
        sh_quote(&paths.fake_bins_dir().to_string_lossy()),
        sh_quote(&paths.assets_dir.to_string_lossy()),
        sh_quote(&binary_path.to_string_lossy()),
        quoted_args.join(" "),
        sh_quote(&paths.log_file().to_string_lossy()),
        sh_quote(&pid_tmp.to_string_lossy()),
    ));

    let out = run_privileged_script(&script)?;
    let _ = std::fs::remove_file(&nft_tmp);

    if !out.status.success() {
        let stderr = String::from_utf8_lossy(&out.stderr).trim().to_string();
        return Err(SuZapretError::Process(if stderr.is_empty() {
            "запуск отменён или завершился ошибкой прав".to_string()
        } else {
            stderr
        }));
    }

    let pid_str = std::fs::read_to_string(&pid_tmp).unwrap_or_default();
    let _ = std::fs::remove_file(&pid_tmp);
    let pid: u32 = pid_str
        .trim()
        .parse()
        .map_err(|_| SuZapretError::Process("не удалось определить PID запущенного nfqws".into()))?;

    Ok((pid, backend))
}

fn apply_firewall_root(
    backend: ActiveFirewallBackend,
    tcp_ports: &[String],
    udp_ports: &[String],
    cfg: &LinuxConfig,
) -> Result<()> {
    match backend {
        ActiveFirewallBackend::Nftables => {
            let _ = clear_firewall_root(ActiveFirewallBackend::Nftables);
            let conf = build_nftables_conf(tcp_ports, udp_ports, cfg);
            let tmp = std::env::temp_dir().join("suzapret-nft.conf");
            std::fs::write(&tmp, conf)?;
            let out = Command::new("nft")
                .args(["-f", &tmp.to_string_lossy()])
                .output()?;
            let _ = std::fs::remove_file(&tmp);
            if !out.status.success() {
                return Err(SuZapretError::Firewall {
                    backend: "nftables".into(),
                    message: String::from_utf8_lossy(&out.stderr).trim().to_string(),
                });
            }
            Ok(())
        }
        ActiveFirewallBackend::Iptables => {
            let script = build_iptables_setup_shell(tcp_ports, udp_ports, cfg);
            let out = Command::new("sh").args(["-c", &script]).output()?;
            if !out.status.success() {
                return Err(SuZapretError::Firewall {
                    backend: "iptables".into(),
                    message: String::from_utf8_lossy(&out.stderr).trim().to_string(),
                });
            }
            Ok(())
        }
    }
}

fn clear_firewall_root(backend: ActiveFirewallBackend) -> Result<()> {
    match backend {
        ActiveFirewallBackend::Nftables => {
            let _ = Command::new("nft")
                .args(["delete", "table", NFT_TABLE_FAMILY, NFT_TABLE_NAME])
                .output();
            Ok(())
        }
        ActiveFirewallBackend::Iptables => {
            let script = build_iptables_clear_shell();
            let _ = Command::new("sh").args(["-c", &script]).output();
            Ok(())
        }
    }
}

/// Stop running `nfqws`/`nfqws2` process and clear firewall rules in ONE single call.
pub fn stop_linux(pid: Option<u32>, linux_cfg: &LinuxConfig) -> Result<()> {
    if is_root() {
        if let Some(pid) = pid {
            let _ = Command::new("kill").args(["-TERM", &pid.to_string()]).output();
        }
        let _ = Command::new("pkill").args(["-f", "nfqws"]).output();
        if let Ok(backend) = detect_firewall_backend(linux_cfg.firewall_backend) {
            let _ = clear_firewall_root(backend);
        } else {
            let _ = clear_firewall_root(ActiveFirewallBackend::Nftables);
            let _ = clear_firewall_root(ActiveFirewallBackend::Iptables);
        }
        return Ok(());
    }

    let mut script = String::new();
    if let Some(pid) = pid {
        script.push_str(&format!("kill -TERM {pid} 2>/dev/null || true\n"));
    }
    script.push_str("pkill -f nfqws 2>/dev/null || true\n");
    script.push_str(&format!(
        "nft delete table {NFT_TABLE_FAMILY} {NFT_TABLE_NAME} 2>/dev/null || true\n"
    ));
    script.push_str(&build_iptables_clear_shell());

    let _ = run_privileged_script(&script)?;
    Ok(())
}

pub fn service_status() -> (bool, bool) {
    let unit_path = Path::new("/etc/systemd/system").join(SYSTEMD_SERVICE_NAME);
    let installed = unit_path.exists();
    if !installed || !command_exists("systemctl") {
        return (installed, false);
    }
    let active = Command::new("systemctl")
        .args(["is-active", "--quiet", SYSTEMD_SERVICE_NAME])
        .status()
        .map(|s| s.success())
        .unwrap_or(false);
    (installed, active)
}

/// Installs systemd service running `suzapret daemon` as root so GUI & CLI work with 0 password prompts.
pub fn install_systemd_service(paths: &AppPaths, config: &AppConfig) -> Result<String> {
    if !command_exists("systemctl") {
        return Err(SuZapretError::Service(
            "systemd (systemctl) не обнаружен в системе".to_string(),
        ));
    }

    let cli_exe = crate::ipc::find_core_binary()
        .unwrap_or_else(|_| Path::new("/usr/local/bin/suzapret").to_path_buf());
    let unit = format!(
        r#"[Unit]
Description=SuZapret Core Daemon (KRM Tech Software)
After=network-online.target
Wants=network-online.target

[Service]
Type=simple
Environment=SUZAPRET_CONFIG_DIR={cfg}
Environment=SUZAPRET_DATA_DIR={data}
Environment=SUZAPRET_ASSETS_DIR={assets}
ExecStart={exe} daemon --autostart
ExecStop={exe} stop
Restart=on-failure
RestartSec=3

[Install]
WantedBy=multi-user.target
"#,
        cfg = paths.config_dir.display(),
        data = paths.data_dir().display(),
        assets = paths.assets_dir.display(),
        exe = cli_exe.display(),
    );

    let tmp = std::env::temp_dir().join(SYSTEMD_SERVICE_NAME);
    std::fs::write(&tmp, unit)?;

    let target = format!("/etc/systemd/system/{SYSTEMD_SERVICE_NAME}");
    let script = format!(
        "set -e\ncp {} {}\nrm -f {}\nsystemctl daemon-reload\nsystemctl enable --now {}\n",
        sh_quote(&tmp.to_string_lossy()),
        sh_quote(&target),
        sh_quote(&tmp.to_string_lossy()),
        SYSTEMD_SERVICE_NAME
    );

    let out = run_privileged_script(&script)?;
    let _ = std::fs::remove_file(&tmp);
    if !out.status.success() {
        return Err(SuZapretError::Service(
            String::from_utf8_lossy(&out.stderr).trim().to_string(),
        ));
    }

    Ok(format!(
        "Служба systemd установлена и запущена ({}, стратегия: {})",
        target, config.active_strategy
    ))
}

pub fn remove_systemd_service() -> Result<String> {
    if !command_exists("systemctl") {
        return Err(SuZapretError::Service(
            "systemd (systemctl) не обнаружен в системе".to_string(),
        ));
    }
    let target = format!("/etc/systemd/system/{SYSTEMD_SERVICE_NAME}");
    let script = format!(
        "systemctl disable --now {SYSTEMD_SERVICE_NAME} 2>/dev/null || true\n\
         rm -f {}\n\
         systemctl daemon-reload\n",
        sh_quote(&target)
    );
    let _ = run_privileged_script(&script)?;
    Ok("Служба systemd удалена".to_string())
}

pub fn command_exists(name: &str) -> bool {
    if let Some(paths) = std::env::var_os("PATH") {
        for dir in std::env::split_paths(&paths) {
            if dir.join(name).is_file() {
                return true;
            }
        }
    }
    for sbin in ["/usr/sbin", "/sbin", "/usr/local/sbin"] {
        if Path::new(sbin).join(name).is_file() {
            return true;
        }
    }
    false
}

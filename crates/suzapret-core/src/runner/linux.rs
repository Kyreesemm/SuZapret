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

/// Run a privileged system command (directly if root, else via `sudo -n`, `pkexec`, or `sudo`).
fn run_privileged(program: &str, args: &[String]) -> Result<std::process::Output> {
    if is_root() {
        return Ok(Command::new(program).args(args).output()?);
    }

    // Prefer passwordless sudo first if configured
    if command_exists("sudo") {
        let test = Command::new("sudo").arg("-n").arg("true").status();
        if matches!(test, Ok(s) if s.success()) {
            return Ok(Command::new("sudo")
                .arg("-n")
                .arg(program)
                .args(args)
                .output()?);
        }
    }

    // For GUI environments, pkexec provides a graphical auth dialog
    if std::env::var_os("DISPLAY").is_some() || std::env::var_os("WAYLAND_DISPLAY").is_some() {
        if command_exists("pkexec") {
            return Ok(Command::new("pkexec").arg(program).args(args).output()?);
        }
    }

    if command_exists("sudo") {
        return Ok(Command::new("sudo").arg(program).args(args).output()?);
    }

    Err(SuZapretError::PermissionDenied(format!(
        "требуются права root для запуска `{program}` (запустите с sudo или настройте polkit/sudoers)"
    )))
}

/// Setup firewall rules and spawn `nfqws2`/`nfqws` on Linux.
pub fn start_linux(
    paths: &AppPaths,
    binary_path: &Path,
    parsed: &ParsedStrategy,
    nfqws_args: &[String],
    linux_cfg: &LinuxConfig,
) -> Result<(u32, ActiveFirewallBackend)> {
    let backend = detect_firewall_backend(linux_cfg.firewall_backend)?;

    // Ensure binary has +x permission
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

    setup_firewall(backend, &parsed.tcp_ports, &parsed.udp_ports, linux_cfg)?;

    let log_file = OpenOptions::new()
        .create(true)
        .append(true)
        .open(paths.log_file())?;
    let log_err = log_file.try_clone()?;

    let mut cmd = if is_root() {
        let mut c = Command::new(binary_path);
        c.args(nfqws_args);
        c
    } else if command_exists("sudo") {
        let mut c = Command::new("sudo");
        c.arg("-E").arg(binary_path).args(nfqws_args);
        c
    } else if command_exists("pkexec") {
        let mut c = Command::new("pkexec");
        c.arg(binary_path).args(nfqws_args);
        c
    } else {
        return Err(SuZapretError::PermissionDenied(
            "для запуска nfqws2/nfqws требуются права root".to_string(),
        ));
    };

    let child = cmd
        .current_dir(paths.fake_bins_dir())
        .env("EXEDIR", &paths.assets_dir)
        .stdin(Stdio::null())
        .stdout(Stdio::from(log_file))
        .stderr(Stdio::from(log_err))
        .spawn()
        .map_err(|e| {
            let _ = clear_firewall(backend);
            SuZapretError::Process(format!("не удалось запустить {}: {e}", binary_path.display()))
        })?;

    Ok((child.id(), backend))
}

/// Stop running `nfqws`/`nfqws2` process and clear firewall rules.
pub fn stop_linux(pid: Option<u32>, linux_cfg: &LinuxConfig) -> Result<()> {
    if let Some(pid) = pid {
        let _ = run_privileged("kill", &["-TERM".to_string(), pid.to_string()]);
    }
    let _ = run_privileged("pkill", &["-f".to_string(), "nfqws".to_string()]);

    if let Ok(backend) = detect_firewall_backend(linux_cfg.firewall_backend) {
        let _ = clear_firewall(backend);
    } else {
        let _ = clear_firewall(ActiveFirewallBackend::Nftables);
        let _ = clear_firewall(ActiveFirewallBackend::Iptables);
    }
    Ok(())
}

fn setup_firewall(
    backend: ActiveFirewallBackend,
    tcp_ports: &[String],
    udp_ports: &[String],
    cfg: &LinuxConfig,
) -> Result<()> {
    match backend {
        ActiveFirewallBackend::Nftables => setup_nftables(tcp_ports, udp_ports, cfg),
        ActiveFirewallBackend::Iptables => setup_iptables(tcp_ports, udp_ports, cfg),
    }
}

fn clear_firewall(backend: ActiveFirewallBackend) -> Result<()> {
    match backend {
        ActiveFirewallBackend::Nftables => {
            let _ = run_privileged(
                "nft",
                &[
                    "delete".to_string(),
                    "table".to_string(),
                    NFT_TABLE_FAMILY.to_string(),
                    NFT_TABLE_NAME.to_string(),
                ],
            );
            Ok(())
        }
        ActiveFirewallBackend::Iptables => {
            for bin in ["iptables", "ip6tables"] {
                if !command_exists(bin) {
                    continue;
                }
                for args in [
                    vec!["-t", "mangle", "-D", "POSTROUTING", "-j", IPT_CHAIN_OUT],
                    vec!["-t", "mangle", "-F", IPT_CHAIN_OUT],
                    vec!["-t", "mangle", "-X", IPT_CHAIN_OUT],
                    vec!["-t", "mangle", "-D", "PREROUTING", "-j", IPT_CHAIN_IN],
                    vec!["-t", "mangle", "-F", IPT_CHAIN_IN],
                    vec!["-t", "mangle", "-X", IPT_CHAIN_IN],
                ] {
                    let owned: Vec<String> = args.into_iter().map(String::from).collect();
                    let _ = run_privileged(bin, &owned);
                }
            }
            Ok(())
        }
    }
}

fn setup_nftables(tcp_ports: &[String], udp_ports: &[String], cfg: &LinuxConfig) -> Result<()> {
    // Clean any previous table first
    let _ = clear_firewall(ActiveFirewallBackend::Nftables);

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

    // Apply atomically via `nft -f -` or temp file
    let tmp = std::env::temp_dir().join("suzapret-nft.conf");
    std::fs::write(&tmp, &script)?;
    let out = run_privileged("nft", &["-f".to_string(), tmp.to_string_lossy().to_string()])?;
    let _ = std::fs::remove_file(&tmp);

    if !out.status.success() {
        let stderr = String::from_utf8_lossy(&out.stderr).trim().to_string();
        return Err(SuZapretError::Firewall {
            backend: "nftables".to_string(),
            message: stderr,
        });
    }
    Ok(())
}

fn setup_iptables(tcp_ports: &[String], udp_ports: &[String], cfg: &LinuxConfig) -> Result<()> {
    let _ = clear_firewall(ActiveFirewallBackend::Iptables);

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

    let bins: Vec<&str> = ["iptables", "ip6tables"]
        .into_iter()
        .filter(|b| command_exists(b))
        .collect();

    for bin in bins {
        let create_out: Vec<String> = ["-t", "mangle", "-N", IPT_CHAIN_OUT]
            .into_iter()
            .map(String::from)
            .collect();
        run_privileged(bin, &create_out)?;

        let attach_out: Vec<String> = ["-t", "mangle", "-A", "POSTROUTING", "-j", IPT_CHAIN_OUT]
            .into_iter()
            .map(String::from)
            .collect();
        run_privileged(bin, &attach_out)?;

        if !tcp_spec.is_empty() {
            let mut args = vec!["-t".into(), "mangle".into(), "-A".into(), IPT_CHAIN_OUT.into()];
            if cfg.interface != "any" && !cfg.interface.is_empty() {
                args.push("-o".into());
                args.push(cfg.interface.clone());
            }
            args.extend([
                "-p".into(),
                "tcp".into(),
                "-m".into(),
                "multiport".into(),
                "--dports".into(),
                tcp_spec.clone(),
                "-m".into(),
                "connbytes".into(),
                "--connbytes-dir=original".into(),
                "--connbytes-mode=packets".into(),
                "--connbytes".into(),
                "1:6".into(),
                "-m".into(),
                "mark".into(),
                "!".into(),
                "--mark".into(),
                cfg.fwmark.clone(),
                "-j".into(),
                "NFQUEUE".into(),
                "--queue-num".into(),
                cfg.queue_num.to_string(),
                "--queue-bypass".into(),
            ]);
            let out = run_privileged(bin, &args)?;
            if !out.status.success() {
                return Err(SuZapretError::Firewall {
                    backend: bin.to_string(),
                    message: String::from_utf8_lossy(&out.stderr).trim().to_string(),
                });
            }
        }

        if !udp_spec.is_empty() {
            let mut args = vec!["-t".into(), "mangle".into(), "-A".into(), IPT_CHAIN_OUT.into()];
            if cfg.interface != "any" && !cfg.interface.is_empty() {
                args.push("-o".into());
                args.push(cfg.interface.clone());
            }
            args.extend([
                "-p".into(),
                "udp".into(),
                "-m".into(),
                "multiport".into(),
                "--dports".into(),
                udp_spec.clone(),
                "-m".into(),
                "connbytes".into(),
                "--connbytes-dir=original".into(),
                "--connbytes-mode=packets".into(),
                "--connbytes".into(),
                "1:6".into(),
                "-m".into(),
                "mark".into(),
                "!".into(),
                "--mark".into(),
                cfg.fwmark.clone(),
                "-j".into(),
                "NFQUEUE".into(),
                "--queue-num".into(),
                cfg.queue_num.to_string(),
                "--queue-bypass".into(),
            ]);
            let out = run_privileged(bin, &args)?;
            if !out.status.success() {
                return Err(SuZapretError::Firewall {
                    backend: bin.to_string(),
                    message: String::from_utf8_lossy(&out.stderr).trim().to_string(),
                });
            }
        }

        if !tcp_spec.is_empty() {
            let create_in: Vec<String> = ["-t", "mangle", "-N", IPT_CHAIN_IN]
                .into_iter()
                .map(String::from)
                .collect();
            run_privileged(bin, &create_in)?;

            let attach_in: Vec<String> = ["-t", "mangle", "-A", "PREROUTING", "-j", IPT_CHAIN_IN]
                .into_iter()
                .map(String::from)
                .collect();
            run_privileged(bin, &attach_in)?;

            let mut args = vec!["-t".into(), "mangle".into(), "-A".into(), IPT_CHAIN_IN.into()];
            if cfg.interface != "any" && !cfg.interface.is_empty() {
                args.push("-i".into());
                args.push(cfg.interface.clone());
            }
            args.extend([
                "-p".into(),
                "tcp".into(),
                "-m".into(),
                "multiport".into(),
                "--sports".into(),
                tcp_spec.clone(),
                "-m".into(),
                "connbytes".into(),
                "--connbytes-dir=reply".into(),
                "--connbytes-mode=packets".into(),
                "--connbytes".into(),
                "1:3".into(),
                "-j".into(),
                "NFQUEUE".into(),
                "--queue-num".into(),
                cfg.queue_num.to_string(),
                "--queue-bypass".into(),
            ]);
            let out = run_privileged(bin, &args)?;
            if !out.status.success() {
                return Err(SuZapretError::Firewall {
                    backend: bin.to_string(),
                    message: String::from_utf8_lossy(&out.stderr).trim().to_string(),
                });
            }
        }
    }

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

pub fn install_systemd_service(paths: &AppPaths, config: &AppConfig) -> Result<String> {
    if !command_exists("systemctl") {
        return Err(SuZapretError::Service(
            "systemd (systemctl) не обнаружен в системе".to_string(),
        ));
    }

    let cli_exe = std::env::current_exe().unwrap_or_else(|_| Path::new("/usr/local/bin/suzapret").to_path_buf());
    let unit = format!(
        r#"[Unit]
Description=SuZapret DPI Bypass Service ({strategy})
After=network-online.target
Wants=network-online.target

[Service]
Type=oneshot
RemainAfterExit=yes
Environment=SUZAPRET_ASSETS_DIR={assets}
ExecStart={exe} start --strategy {strategy}
ExecStop={exe} stop
Restart=on-failure

[Install]
WantedBy=multi-user.target
"#,
        strategy = config.active_strategy,
        assets = paths.assets_dir.display(),
        exe = cli_exe.display(),
    );

    let tmp = std::env::temp_dir().join(SYSTEMD_SERVICE_NAME);
    std::fs::write(&tmp, unit)?;

    let target = format!("/etc/systemd/system/{SYSTEMD_SERVICE_NAME}");
    let cp_out = run_privileged("cp", &[tmp.to_string_lossy().to_string(), target.clone()])?;
    let _ = std::fs::remove_file(&tmp);
    if !cp_out.status.success() {
        return Err(SuZapretError::Service(
            String::from_utf8_lossy(&cp_out.stderr).trim().to_string(),
        ));
    }

    let _ = run_privileged("systemctl", &["daemon-reload".to_string()])?;
    let en_out = run_privileged(
        "systemctl",
        &[
            "enable".to_string(),
            "--now".to_string(),
            SYSTEMD_SERVICE_NAME.to_string(),
        ],
    )?;
    if !en_out.status.success() {
        return Err(SuZapretError::Service(
            String::from_utf8_lossy(&en_out.stderr).trim().to_string(),
        ));
    }

    Ok(format!("Служба systemd установлена и запущена: {target}"))
}

pub fn remove_systemd_service() -> Result<String> {
    if !command_exists("systemctl") {
        return Err(SuZapretError::Service(
            "systemd (systemctl) не обнаружен в системе".to_string(),
        ));
    }
    let _ = run_privileged(
        "systemctl",
        &[
            "disable".to_string(),
            "--now".to_string(),
            SYSTEMD_SERVICE_NAME.to_string(),
        ],
    );
    let target = format!("/etc/systemd/system/{SYSTEMD_SERVICE_NAME}");
    let _ = run_privileged("rm", &["-f".to_string(), target]);
    let _ = run_privileged("systemctl", &["daemon-reload".to_string()]);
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

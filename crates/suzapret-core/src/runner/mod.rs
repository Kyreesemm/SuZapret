// Copyright (c) 2026 KRM Tech Software

pub mod linux;
pub mod windows;

use crate::config::AppConfig;
use crate::error::{Result, SuZapretError};
use crate::paths::AppPaths;
use crate::strategy::{Engine, ParseContext, ParsedStrategy, StrategyCatalog, parse_bat_file};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use sysinfo::{Pid, ProcessRefreshKind, RefreshKind, System};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RuntimeState {
    pub pid: u32,
    pub strategy_id: String,
    pub strategy_name: String,
    pub strategy_file: String,
    pub engine: Engine,
    pub binary_path: PathBuf,
    pub firewall_backend: Option<String>,
    pub tcp_ports: Vec<String>,
    pub udp_ports: Vec<String>,
    pub started_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RunnerStatus {
    pub running: bool,
    pub state: Option<RuntimeState>,
    pub platform: String,
    pub engine_v2_installed: bool,
    pub engine_v1_installed: bool,
    pub service_installed: bool,
    pub service_active: bool,
    #[serde(default)]
    pub daemon_connected: bool,
    #[serde(default)]
    pub daemon_privileged: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DryRunPlan {
    pub strategy_id: String,
    pub strategy_name: String,
    pub engine: Engine,
    pub binary_path: PathBuf,
    pub binary_exists: bool,
    pub working_dir: PathBuf,
    pub tcp_ports: Vec<String>,
    pub udp_ports: Vec<String>,
    pub command_args: Vec<String>,
    pub profile_names: Vec<String>,
    pub firewall_backend: Option<String>,
}

/// High-level cross-platform zapret runner.
pub struct ZapretRunner {
    pub paths: AppPaths,
}

impl ZapretRunner {
    pub fn new(paths: AppPaths) -> Self {
        Self { paths }
    }

    /// Check whether the current process has elevated privileges (root on Linux, Admin on Windows).
    pub fn is_privileged() -> bool {
        #[cfg(not(target_os = "windows"))]
        {
            linux::is_root()
        }
        #[cfg(target_os = "windows")]
        {
            windows::is_elevated()
        }
    }

    /// Build a complete execution plan without launching any processes.
    pub fn plan(
        &self,
        catalog: &StrategyCatalog,
        config: &AppConfig,
        strategy_override: Option<&str>,
    ) -> Result<(ParsedStrategy, DryRunPlan)> {
        let query = strategy_override.unwrap_or(&config.active_strategy);
        let entry = catalog.find(query)?;
        if !entry.available {
            return Err(SuZapretError::StrategyNotFound(format!(
                "{} (файл '{}' отсутствует на диске)",
                entry.name, entry.file
            )));
        }

        let ctx = ParseContext::from_app(&self.paths, config);
        let parsed = parse_bat_file(&entry.path, &ctx)?;
        let binary_path = self.paths.engine_binary_path(parsed.engine);
        let binary_exists = binary_path.is_file();

        #[cfg(target_os = "windows")]
        let (command_args, firewall_backend) = (parsed.windows_args.clone(), Some("windivert".to_string()));

        #[cfg(not(target_os = "windows"))]
        let (command_args, firewall_backend) = {
            let args = linux::build_nfqws_args(&parsed, &config.linux);
            let fw = linux::detect_firewall_backend(config.linux.firewall_backend)
                .ok()
                .map(|b| b.as_str().to_string());
            (args, fw)
        };

        let plan = DryRunPlan {
            strategy_id: entry.id.clone(),
            strategy_name: entry.name.clone(),
            engine: parsed.engine,
            binary_path,
            binary_exists,
            working_dir: self.paths.fake_bins_dir(),
            tcp_ports: parsed.tcp_ports.clone(),
            udp_ports: parsed.udp_ports.clone(),
            command_args,
            profile_names: parsed.profile_names.clone(),
            firewall_backend,
        };

        Ok((parsed, plan))
    }

    /// Start zapret using the configured (or overridden) strategy.
    pub fn start(
        &self,
        catalog: &StrategyCatalog,
        config: &AppConfig,
        strategy_override: Option<&str>,
    ) -> Result<RuntimeState> {
        self.paths.ensure_dirs()?;

        let (parsed, plan) = self.plan(catalog, config, strategy_override)?;
        if !plan.binary_exists {
            return Err(SuZapretError::BinaryNotFound {
                path: plan.binary_path,
            });
        }

        let entry = catalog.find(strategy_override.unwrap_or(&config.active_strategy))?;

        #[cfg(target_os = "windows")]
        let (pid, fw_name) = {
            let _ = self.stop(config);
            let pid = windows::start_winws(&self.paths, &plan.binary_path, &plan.command_args)?;
            (pid, Some("windivert".to_string()))
        };

        #[cfg(not(target_os = "windows"))]
        let (pid, fw_name) = {
            // Note: on Linux, `start_linux` atomically clears any previous nfqws & firewall rules
            // in the same single invocation to avoid prompting for root twice!
            let (pid, backend) = linux::start_linux(
                &self.paths,
                &plan.binary_path,
                &parsed,
                &plan.command_args,
                &config.linux,
            )?;
            (pid, Some(backend.as_str().to_string()))
        };

        let state = RuntimeState {
            pid,
            strategy_id: entry.id.clone(),
            strategy_name: entry.name.clone(),
            strategy_file: entry.file.clone(),
            engine: parsed.engine,
            binary_path: plan.binary_path,
            firewall_backend: fw_name,
            tcp_ports: parsed.tcp_ports,
            udp_ports: parsed.udp_ports,
            started_at: Utc::now(),
        };

        self.save_state(&state)?;
        Ok(state)
    }

    /// Stop running zapret process and clean up firewall/driver rules.
    pub fn stop(&self, config: &AppConfig) -> Result<()> {
        let prev = self.load_state().ok().flatten();

        #[cfg(target_os = "windows")]
        {
            let _ = config;
            windows::stop_winws(prev.as_ref().map(|s| s.pid))?;
        }

        #[cfg(not(target_os = "windows"))]
        {
            linux::stop_linux(prev.as_ref().map(|s| s.pid), &config.linux)?;
        }

        let state_file = self.paths.state_file();
        if state_file.exists() {
            let _ = std::fs::remove_file(state_file);
        }
        Ok(())
    }

    /// Check live runner status (verifies PID is actually alive).
    pub fn status(&self) -> RunnerStatus {
        let saved = self.load_state().ok().flatten();
        let live_state = saved.and_then(|st| {
            if is_process_alive(st.pid) {
                Some(st)
            } else {
                let _ = std::fs::remove_file(self.paths.state_file());
                None
            }
        });

        let (service_installed, service_active) = {
            #[cfg(target_os = "windows")]
            {
                windows::service_status()
            }
            #[cfg(not(target_os = "windows"))]
            {
                linux::service_status()
            }
        };

        RunnerStatus {
            running: live_state.is_some(),
            state: live_state,
            platform: format!("{}-{}", std::env::consts::OS, std::env::consts::ARCH),
            engine_v2_installed: self.paths.engine_binary_path(Engine::Zapret2).is_file(),
            engine_v1_installed: self.paths.engine_binary_path(Engine::Zapret1).is_file(),
            service_installed,
            service_active,
            daemon_connected: false,
            daemon_privileged: Self::is_privileged(),
        }
    }

    /// Install system service (systemd on Linux, Windows Service on Windows).
    pub fn install_service(&self, catalog: &StrategyCatalog, config: &AppConfig) -> Result<String> {
        let (_parsed, plan) = self.plan(catalog, config, None)?;
        if !plan.binary_exists {
            return Err(SuZapretError::BinaryNotFound {
                path: plan.binary_path,
            });
        }

        #[cfg(target_os = "windows")]
        {
            windows::install_service(&self.paths, &plan)
        }

        #[cfg(not(target_os = "windows"))]
        {
            linux::install_systemd_service(&self.paths, config)
        }
    }

    /// Remove system service.
    pub fn remove_service(&self) -> Result<String> {
        #[cfg(target_os = "windows")]
        {
            windows::remove_service()
        }

        #[cfg(not(target_os = "windows"))]
        {
            linux::remove_systemd_service()
        }
    }

    /// Read last N lines from the zapret runtime log file.
    pub fn tail_logs(&self, max_lines: usize) -> Result<Vec<String>> {
        let log_file = self.paths.log_file();
        if !log_file.is_file() {
            return Ok(Vec::new());
        }
        let content = std::fs::read_to_string(log_file)?;
        let lines: Vec<String> = content.lines().map(|l| l.to_string()).collect();
        let start = lines.len().saturating_sub(max_lines);
        Ok(lines[start..].to_vec())
    }

    /// List available network interfaces (used on Linux; returns `["any"]` on Windows).
    pub fn list_interfaces() -> Vec<String> {
        #[cfg(not(target_os = "windows"))]
        {
            linux::list_network_interfaces()
        }
        #[cfg(target_os = "windows")]
        {
            vec!["any".to_string()]
        }
    }

    fn save_state(&self, state: &RuntimeState) -> Result<()> {
        std::fs::create_dir_all(&self.paths.config_dir)?;
        let json = serde_json::to_string_pretty(state)?;
        std::fs::write(self.paths.state_file(), json)?;
        Ok(())
    }

    fn load_state(&self) -> Result<Option<RuntimeState>> {
        let file = self.paths.state_file();
        if !file.is_file() {
            return Ok(None);
        }
        let raw = std::fs::read_to_string(file)?;
        let state: RuntimeState = serde_json::from_str(&raw)?;
        Ok(Some(state))
    }
}

pub fn is_process_alive(pid: u32) -> bool {
    let mut sys = System::new_with_specifics(
        RefreshKind::nothing().with_processes(ProcessRefreshKind::nothing()),
    );
    sys.refresh_processes_specifics(
        sysinfo::ProcessesToUpdate::Some(&[Pid::from_u32(pid)]),
        true,
        ProcessRefreshKind::nothing(),
    );
    sys.process(Pid::from_u32(pid)).is_some()
}

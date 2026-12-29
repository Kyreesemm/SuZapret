// Copyright (c) 2026 KRM Tech Software

use crate::error::{Result, SuZapretError};
use crate::paths::AppPaths;
use crate::runner::DryRunPlan;
use std::fs::OpenOptions;
use std::path::Path;
use std::process::{Command, Stdio};

#[cfg(target_os = "windows")]
const WIN_SERVICE_NAME: &str = "SuZapret";

/// Check whether the current process has Windows Administrator privileges.
pub fn is_elevated() -> bool {
    #[cfg(target_os = "windows")]
    {
        Command::new("net")
            .args(["session"])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .map(|s| s.success())
            .unwrap_or(false)
    }
    #[cfg(not(target_os = "windows"))]
    {
        false
    }
}

/// Ensure TCP timestamps are enabled on Windows (required for `tcp_ts` fooling strategies).
pub fn ensure_tcp_timestamps() {
    #[cfg(target_os = "windows")]
    {
        let _ = Command::new("netsh")
            .args(["interface", "tcp", "set", "global", "timestamps=enabled"])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
    }
}

/// Start `winws2.exe` or `winws.exe` on Windows.
pub fn start_winws(paths: &AppPaths, binary_path: &Path, args: &[String]) -> Result<u32> {
    ensure_tcp_timestamps();

    let log_file = OpenOptions::new()
        .create(true)
        .append(true)
        .open(paths.log_file())?;
    let log_err = log_file.try_clone()?;

    let mut cmd = Command::new(binary_path);
    cmd.args(args)
        .current_dir(paths.fake_bins_dir())
        .env("EXEDIR", &paths.assets_dir)
        .stdin(Stdio::null())
        .stdout(Stdio::from(log_file))
        .stderr(Stdio::from(log_err));

    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x08000000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }

    let child = cmd.spawn().map_err(|e| {
        SuZapretError::Process(format!("не удалось запустить {}: {e}", binary_path.display()))
    })?;

    Ok(child.id())
}

/// Stop running `winws2.exe`/`winws.exe` and unload WinDivert driver service.
pub fn stop_winws(pid: Option<u32>) -> Result<()> {
    #[cfg(target_os = "windows")]
    {
        if let Some(pid) = pid {
            let _ = Command::new("taskkill")
                .args(["/PID", &pid.to_string(), "/F"])
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status();
        }
        let _ = Command::new("taskkill")
            .args(["/IM", "winws2.exe", "/IM", "winws.exe", "/F"])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();

        for drv in ["WinDivert", "WinDivert14"] {
            let _ = Command::new("sc")
                .args(["stop", drv])
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status();
            let _ = Command::new("sc")
                .args(["delete", drv])
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status();
        }
    }
    #[cfg(not(target_os = "windows"))]
    {
        let _ = pid;
    }
    Ok(())
}

pub fn service_status() -> (bool, bool) {
    #[cfg(target_os = "windows")]
    {
        let output = Command::new("sc").args(["query", WIN_SERVICE_NAME]).output();
        if let Ok(out) = output {
            if out.status.success() {
                let text = String::from_utf8_lossy(&out.stdout);
                let active = text.contains("RUNNING");
                return (true, active);
            }
        }
    }
    (false, false)
}

pub fn install_service(_paths: &AppPaths, plan: &DryRunPlan) -> Result<String> {
    #[cfg(target_os = "windows")]
    {
        ensure_tcp_timestamps();
        let _ = remove_service();

        let escaped_args: Vec<String> = plan
            .command_args
            .iter()
            .map(|a| {
                if a.contains(' ') {
                    format!("\\\"{}\\\"", a.replace('"', "\\\""))
                } else {
                    a.replace('"', "\\\"")
                }
            })
            .collect();

        let bin_path = format!(
            "\\\"{}\\\" --chdir {}",
            plan.binary_path.display(),
            escaped_args.join(" ")
        );

        let create = Command::new("sc")
            .args([
                "create",
                WIN_SERVICE_NAME,
                &format!("binPath= {bin_path}"),
                "DisplayName= SuZapret DPI Bypass",
                "start= auto",
            ])
            .output()?;

        if !create.status.success() {
            return Err(SuZapretError::Service(
                String::from_utf8_lossy(&create.stderr).trim().to_string(),
            ));
        }

        let _ = Command::new("sc")
            .args(["description", WIN_SERVICE_NAME, "SuZapret DPI bypass service"])
            .status();

        let start = Command::new("sc").args(["start", WIN_SERVICE_NAME]).output()?;
        if !start.status.success() {
            return Err(SuZapretError::Service(
                String::from_utf8_lossy(&start.stderr).trim().to_string(),
            ));
        }

        return Ok(format!(
            "Служба Windows '{WIN_SERVICE_NAME}' установлена и запущена ({})",
            plan.strategy_name
        ));
    }

    #[cfg(not(target_os = "windows"))]
    {
        let _ = plan;
        Err(SuZapretError::Unsupported(
            "Windows Service поддерживается только на Windows".to_string(),
        ))
    }
}

pub fn remove_service() -> Result<String> {
    #[cfg(target_os = "windows")]
    {
        let _ = Command::new("sc").args(["stop", WIN_SERVICE_NAME]).status();
        let _ = Command::new("sc").args(["delete", WIN_SERVICE_NAME]).status();
        let _ = stop_winws(None);
        return Ok(format!("Служба Windows '{WIN_SERVICE_NAME}' удалена"));
    }

    #[cfg(not(target_os = "windows"))]
    {
        Err(SuZapretError::Unsupported(
            "Windows Service поддерживается только на Windows".to_string(),
        ))
    }
}

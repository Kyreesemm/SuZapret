// Copyright (c) 2026 KRM Tech Software

use crate::config::AppConfig;
use crate::paths::AppPaths;
use crate::strategy::{Engine, StrategyCatalog};
use serde::{Deserialize, Serialize};
use sysinfo::{ProcessRefreshKind, RefreshKind, System};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CheckSeverity {
    Ok,
    Warning,
    Error,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DiagnosticItem {
    pub id: String,
    pub title: String,
    pub severity: CheckSeverity,
    pub message: String,
    pub hint: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DoctorReport {
    pub platform: String,
    pub passed: usize,
    pub warnings: usize,
    pub errors: usize,
    pub items: Vec<DiagnosticItem>,
}

/// Run system and configuration diagnostics (inspired by Flowseal diagnostics + Linux checks).
pub fn run_diagnostics(paths: &AppPaths, #[allow(unused_variables)] config: &AppConfig) -> DoctorReport {
    let mut items = Vec::new();

    // 1. Assets & strategies.json check
    match StrategyCatalog::load(paths) {
        Ok(cat) => {
            let avail = cat.available_strategies(None).len();
            if avail > 0 {
                items.push(DiagnosticItem {
                    id: "assets".into(),
                    title: "Каталог стратегий и ассетов".into(),
                    severity: CheckSeverity::Ok,
                    message: format!(
                        "Найдено {avail} доступных стратегий в {}",
                        paths.assets_dir.display()
                    ),
                    hint: None,
                });
            } else {
                items.push(DiagnosticItem {
                    id: "assets".into(),
                    title: "Каталог стратегий и ассетов".into(),
                    severity: CheckSeverity::Error,
                    message: format!("В {} нет .bat стратегий", paths.strategies_dir().display()),
                    hint: Some("Запустите `suzapret update assets` для загрузки стратегий Flowseal.".into()),
                });
            }
        }
        Err(e) => {
            items.push(DiagnosticItem {
                id: "assets".into(),
                title: "Каталог стратегий и ассетов".into(),
                severity: CheckSeverity::Error,
                message: format!("Не удалось загрузить strategies.json: {e}"),
                hint: Some("Проверьте путь SUZAPRET_ASSETS_DIR или целостность assets/strategies.json.".into()),
            });
        }
    }

    // 2. Core binaries check (zapret2 primary, zapret1 optional)
    let v2_bin = paths.engine_binary_path(Engine::Zapret2);
    if v2_bin.is_file() {
        items.push(DiagnosticItem {
            id: "binary_v2".into(),
            title: format!("Ядро zapret2 ({})", Engine::Zapret2.binary_name()),
            severity: CheckSeverity::Ok,
            message: format!("Установлено: {}", v2_bin.display()),
            hint: None,
        });
    } else {
        items.push(DiagnosticItem {
            id: "binary_v2".into(),
            title: format!("Ядро zapret2 ({})", Engine::Zapret2.binary_name()),
            severity: CheckSeverity::Error,
            message: format!("Бинарник не найден: {}", v2_bin.display()),
            hint: Some("Выполните `suzapret update binaries` или нажмите «Скачать ядро» в GUI.".into()),
        });
    }

    let v1_bin = paths.engine_binary_path(Engine::Zapret1);
    items.push(DiagnosticItem {
        id: "binary_v1".into(),
        title: format!("Ядро zapret v1 ({})", Engine::Zapret1.binary_name()),
        severity: if v1_bin.is_file() {
            CheckSeverity::Ok
        } else {
            CheckSeverity::Warning
        },
        message: if v1_bin.is_file() {
            format!("Установлено: {}", v1_bin.display())
        } else {
            "Не установлено (опционально, нужно только для legacy v1 стратегий)".into()
        },
        hint: if v1_bin.is_file() {
            None
        } else {
            Some("Для legacy-стратегий выполните `suzapret update binaries --engine v1`.".into())
        },
    });

    // 3. Proxy environment check
    let proxy_vars = ["HTTP_PROXY", "HTTPS_PROXY", "ALL_PROXY", "http_proxy", "https_proxy"];
    let active_proxies: Vec<String> = proxy_vars
        .iter()
        .filter_map(|k| std::env::var(k).ok().filter(|v| !v.is_empty()).map(|v| format!("{k}={v}")))
        .collect();

    if active_proxies.is_empty() {
        items.push(DiagnosticItem {
            id: "proxy".into(),
            title: "Системные переменные прокси".into(),
            severity: CheckSeverity::Ok,
            message: "Конфликтующие переменные прокси не обнаружены".into(),
            hint: None,
        });
    } else {
        items.push(DiagnosticItem {
            id: "proxy".into(),
            title: "Системные переменные прокси".into(),
            severity: CheckSeverity::Warning,
            message: format!("Обнаружены переменные прокси: {}", active_proxies.join(", ")),
            hint: Some("Убедитесь, что прокси не перехватывает трафик, мешая работе zapret.".into()),
        });
    }

    // 4. Platform-specific checks
    #[cfg(not(target_os = "windows"))]
    check_linux(&mut items, config);

    #[cfg(target_os = "windows")]
    check_windows(&mut items, paths);

    // 5. Conflicting processes check
    let mut sys = System::new_with_specifics(
        RefreshKind::nothing().with_processes(ProcessRefreshKind::nothing()),
    );
    sys.refresh_processes(sysinfo::ProcessesToUpdate::All, true);
    let conflict_names = [
        "adguardsvc",
        "goodbyedpi",
        "byedpi",
        "ciadpi",
        "killernetworkservice",
    ];
    let mut found_conflicts = Vec::new();
    for proc in sys.processes().values() {
        let pname = proc.name().to_string_lossy().to_ascii_lowercase();
        if conflict_names.iter().any(|c| pname.contains(c)) {
            found_conflicts.push(proc.name().to_string_lossy().to_string());
        }
    }
    found_conflicts.sort();
    found_conflicts.dedup();

    if found_conflicts.is_empty() {
        items.push(DiagnosticItem {
            id: "conflicts".into(),
            title: "Конфликтующие процессы".into(),
            severity: CheckSeverity::Ok,
            message: "Конфликтующих DPI/фильтрующих процессов не обнаружено".into(),
            hint: None,
        });
    } else {
        items.push(DiagnosticItem {
            id: "conflicts".into(),
            title: "Конфликтующие процессы".into(),
            severity: CheckSeverity::Warning,
            message: format!("Найдены потенциально конфликтующие процессы: {}", found_conflicts.join(", ")),
            hint: Some("Остановите сторонние DPI-утилиты или добавьте исключения в AdGuard.".into()),
        });
    }

    let passed = items.iter().filter(|i| i.severity == CheckSeverity::Ok).count();
    let warnings = items.iter().filter(|i| i.severity == CheckSeverity::Warning).count();
    let errors = items.iter().filter(|i| i.severity == CheckSeverity::Error).count();

    DoctorReport {
        platform: format!("{}-{}", std::env::consts::OS, std::env::consts::ARCH),
        passed,
        warnings,
        errors,
        items,
    }
}

#[cfg(not(target_os = "windows"))]
fn check_linux(items: &mut Vec<DiagnosticItem>, config: &AppConfig) {
    use crate::runner::linux;

    match linux::detect_firewall_backend(config.linux.firewall_backend) {
        Ok(backend) => items.push(DiagnosticItem {
            id: "firewall".into(),
            title: "Файрвол Linux (NFQUEUE)".into(),
            severity: CheckSeverity::Ok,
            message: format!("Доступен бэкенд: {}", backend.as_str()),
            hint: None,
        }),
        Err(e) => items.push(DiagnosticItem {
            id: "firewall".into(),
            title: "Файрвол Linux (NFQUEUE)".into(),
            severity: CheckSeverity::Error,
            message: e.to_string(),
            hint: Some("Установите пакет `nftables` (рекомендуется) или `iptables`.".into()),
        }),
    }

    let root = linux::is_root();
    let has_sudo = linux::command_exists("sudo");
    let has_pkexec = linux::command_exists("pkexec");
    if root {
        items.push(DiagnosticItem {
            id: "privileges".into(),
            title: "Права доступа".into(),
            severity: CheckSeverity::Ok,
            message: "Запущено от имени root".into(),
            hint: None,
        });
    } else if has_sudo || has_pkexec {
        items.push(DiagnosticItem {
            id: "privileges".into(),
            title: "Права доступа".into(),
            severity: CheckSeverity::Warning,
            message: "Запущено от обычного пользователя; при старте потребуется повышение прав (sudo/pkexec)".into(),
            hint: Some("Для автозапуска без пароля установите systemd-сервис: `suzapret service install`.".into()),
        });
    } else {
        items.push(DiagnosticItem {
            id: "privileges".into(),
            title: "Права доступа".into(),
            severity: CheckSeverity::Error,
            message: "Не найден ни sudo, ни pkexec, а процесс не от root".into(),
            hint: Some("Запускайте SuZapret от имени root или установите sudo/polkit.".into()),
        });
    }
}

#[cfg(target_os = "windows")]
fn check_windows(items: &mut Vec<DiagnosticItem>, paths: &AppPaths) {
    let sys_driver = paths.runtime_bin_dir.join("WinDivert64.sys");
    let dll = paths.runtime_bin_dir.join("WinDivert.dll");
    if sys_driver.is_file() && dll.is_file() {
        items.push(DiagnosticItem {
            id: "windivert".into(),
            title: "Драйвер WinDivert".into(),
            severity: CheckSeverity::Ok,
            message: "WinDivert.dll и WinDivert64.sys найдены".into(),
            hint: None,
        });
    } else {
        items.push(DiagnosticItem {
            id: "windivert".into(),
            title: "Драйвер WinDivert".into(),
            severity: CheckSeverity::Error,
            message: "Файлы WinDivert.dll / WinDivert64.sys отсутствуют".into(),
            hint: Some("Выполните `suzapret update binaries` и добавьте папку bin в исключения антивируса.".into()),
        });
    }

    let path_str = paths.assets_dir.to_string_lossy();
    let has_non_ascii = !path_str.is_ascii();
    if has_non_ascii {
        items.push(DiagnosticItem {
            id: "path_ascii".into(),
            title: "Путь установки (ASCII)".into(),
            severity: CheckSeverity::Warning,
            message: format!("Путь содержит не-ASCII символы: {path_str}"),
            hint: Some("На Windows рекомендуется размещать SuZapret в пути без кириллицы (например, C:\\SuZapret).".into()),
        });
    } else {
        items.push(DiagnosticItem {
            id: "path_ascii".into(),
            title: "Путь установки (ASCII)".into(),
            severity: CheckSeverity::Ok,
            message: format!("Путь корректен: {path_str}"),
            hint: None,
        });
    }
}

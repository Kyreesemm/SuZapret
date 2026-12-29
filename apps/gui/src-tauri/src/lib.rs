use suzapret_core::modules::{
    autotune::{self, AutotuneOptions, AutotuneReport},
    doctor::{self, DoctorReport},
    downloader::{self, AssetsSyncReport, InstalledBinaryInfo},
    lists::{self, ActiveFakeSlot, FakeBlobInfo, ListFileInfo},
};
use suzapret_core::{
    AppConfig, AppPaths, DryRunPlan, Engine, IpsetMode, RunnerStatus, RuntimeState,
    StrategyCatalog, StrategyEntry, ZapretRunner,
};
use tauri::{
    AppHandle, Emitter, Manager,
    menu::{Menu, MenuItem},
    tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent},
};

type CmdResult<T> = std::result::Result<T, String>;

fn load_ctx() -> CmdResult<(AppPaths, AppConfig, StrategyCatalog)> {
    let paths = AppPaths::discover().map_err(|e| e.to_string())?;
    let config = AppConfig::load(&paths).map_err(|e| e.to_string())?;
    let catalog = StrategyCatalog::load(&paths).map_err(|e| e.to_string())?;
    Ok((paths, config, catalog))
}

#[tauri::command]
fn get_status() -> CmdResult<RunnerStatus> {
    let paths = AppPaths::discover().map_err(|e| e.to_string())?;
    let runner = ZapretRunner::new(paths);
    Ok(runner.status())
}

#[tauri::command]
fn get_config() -> CmdResult<AppConfig> {
    let paths = AppPaths::discover().map_err(|e| e.to_string())?;
    let mut cfg = AppConfig::load(&paths).map_err(|e| e.to_string())?;
    cfg.ipset_mode = lists::detect_ipset_mode(&paths);
    Ok(cfg)
}

#[tauri::command]
fn save_config(config: AppConfig) -> CmdResult<AppConfig> {
    let paths = AppPaths::discover().map_err(|e| e.to_string())?;
    config.save(&paths).map_err(|e| e.to_string())?;
    Ok(config)
}

#[tauri::command]
fn list_strategies() -> CmdResult<Vec<StrategyEntry>> {
    let (_paths, _cfg, catalog) = load_ctx()?;
    Ok(catalog.strategies)
}

#[tauri::command]
fn inspect_strategy(strategy: String) -> CmdResult<DryRunPlan> {
    let (paths, cfg, catalog) = load_ctx()?;
    let runner = ZapretRunner::new(paths);
    let (_parsed, plan) = runner
        .plan(&catalog, &cfg, Some(&strategy))
        .map_err(|e| e.to_string())?;
    Ok(plan)
}

#[tauri::command]
fn rename_strategy(
    strategy: String,
    name: String,
    short_name: Option<String>,
    description: Option<String>,
) -> CmdResult<StrategyEntry> {
    let (paths, _cfg, mut catalog) = load_ctx()?;
    let updated = catalog
        .rename_strategy(&strategy, name, short_name, description)
        .map_err(|e| e.to_string())?
        .clone();
    catalog.save(&paths).map_err(|e| e.to_string())?;
    Ok(updated)
}

#[tauri::command]
fn start_zapret(strategy: Option<String>) -> CmdResult<RuntimeState> {
    let (paths, mut cfg, catalog) = load_ctx()?;
    if let Some(ref s) = strategy {
        let entry = catalog.find(s).map_err(|e| e.to_string())?;
        cfg.active_strategy = entry.id.clone();
        cfg.save(&paths).map_err(|e| e.to_string())?;
    }
    let runner = ZapretRunner::new(paths);
    runner
        .start(&catalog, &cfg, strategy.as_deref())
        .map_err(|e| e.to_string())
}

#[tauri::command]
fn stop_zapret() -> CmdResult<()> {
    let (paths, cfg, _catalog) = load_ctx()?;
    let runner = ZapretRunner::new(paths);
    runner.stop(&cfg).map_err(|e| e.to_string())
}

#[tauri::command]
async fn run_autotune(app: AppHandle, options: AutotuneOptions) -> CmdResult<AutotuneReport> {
    let (paths, mut cfg, catalog) = load_ctx()?;
    autotune::run_autotune(&paths, &catalog, &mut cfg, options, move |progress| {
        let _ = app.emit("autotune://progress", &progress);
    })
    .await
    .map_err(|e| e.to_string())
}

#[tauri::command]
fn run_doctor() -> CmdResult<DoctorReport> {
    let (paths, cfg, _catalog) = load_ctx()?;
    Ok(doctor::run_diagnostics(&paths, &cfg))
}

#[tauri::command]
fn list_lists() -> CmdResult<Vec<ListFileInfo>> {
    let paths = AppPaths::discover().map_err(|e| e.to_string())?;
    lists::list_all_lists(&paths).map_err(|e| e.to_string())
}

#[tauri::command]
fn save_list(name: String, content: String) -> CmdResult<()> {
    let paths = AppPaths::discover().map_err(|e| e.to_string())?;
    lists::save_user_list(&paths, &name, &content).map_err(|e| e.to_string())
}

#[tauri::command]
fn set_ipset_mode(mode: IpsetMode) -> CmdResult<IpsetMode> {
    let (paths, mut cfg, _catalog) = load_ctx()?;
    let applied = lists::set_ipset_mode(&paths, mode).map_err(|e| e.to_string())?;
    cfg.ipset_mode = applied;
    cfg.save(&paths).map_err(|e| e.to_string())?;
    Ok(applied)
}

#[tauri::command]
fn list_fakes() -> CmdResult<Vec<FakeBlobInfo>> {
    let paths = AppPaths::discover().map_err(|e| e.to_string())?;
    lists::list_fake_blobs(&paths).map_err(|e| e.to_string())
}

#[tauri::command]
fn set_active_fake(slot: ActiveFakeSlot, file: String) -> CmdResult<()> {
    let paths = AppPaths::discover().map_err(|e| e.to_string())?;
    lists::set_active_fake(&paths, slot, &file).map_err(|e| e.to_string())
}

#[tauri::command]
async fn download_binaries(
    engine: Engine,
    version: Option<String>,
) -> CmdResult<InstalledBinaryInfo> {
    let paths = AppPaths::discover().map_err(|e| e.to_string())?;
    downloader::download_engine_binaries(&paths, engine, version.as_deref())
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
async fn sync_assets() -> CmdResult<AssetsSyncReport> {
    let paths = AppPaths::discover().map_err(|e| e.to_string())?;
    downloader::sync_flowseal_assets(&paths)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
fn install_service() -> CmdResult<String> {
    let (paths, cfg, catalog) = load_ctx()?;
    let runner = ZapretRunner::new(paths);
    runner
        .install_service(&catalog, &cfg)
        .map_err(|e| e.to_string())
}

#[tauri::command]
fn remove_service() -> CmdResult<String> {
    let paths = AppPaths::discover().map_err(|e| e.to_string())?;
    let runner = ZapretRunner::new(paths);
    runner.remove_service().map_err(|e| e.to_string())
}

#[tauri::command]
fn list_interfaces() -> Vec<String> {
    ZapretRunner::list_interfaces()
}

#[tauri::command]
fn tail_logs(lines: usize) -> CmdResult<Vec<String>> {
    let paths = AppPaths::discover().map_err(|e| e.to_string())?;
    let runner = ZapretRunner::new(paths);
    runner.tail_logs(lines).map_err(|e| e.to_string())
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .setup(|app| {
            let show_i = MenuItem::with_id(app, "show", "Открыть SuZapret", true, None::<&str>)?;
            let start_i = MenuItem::with_id(app, "start", "Запустить обход", true, None::<&str>)?;
            let stop_i = MenuItem::with_id(app, "stop", "Остановить обход", true, None::<&str>)?;
            let quit_i = MenuItem::with_id(app, "quit", "Выход", true, None::<&str>)?;
            let menu = Menu::with_items(app, &[&show_i, &start_i, &stop_i, &quit_i])?;

            let mut tray_builder = TrayIconBuilder::new()
                .menu(&menu)
                .tooltip("SuZapret — DPI Bypass")
                .on_menu_event(|app, event| match event.id.as_ref() {
                    "show" => {
                        if let Some(win) = app.get_webview_window("main") {
                            let _ = win.show();
                            let _ = win.set_focus();
                        }
                    }
                    "start" => {
                        if let Ok((paths, cfg, catalog)) = load_ctx() {
                            let runner = ZapretRunner::new(paths);
                            let _ = runner.start(&catalog, &cfg, None);
                            let _ = app.emit("status://changed", ());
                        }
                    }
                    "stop" => {
                        if let Ok((paths, cfg, _)) = load_ctx() {
                            let runner = ZapretRunner::new(paths);
                            let _ = runner.stop(&cfg);
                            let _ = app.emit("status://changed", ());
                        }
                    }
                    "quit" => {
                        app.exit(0);
                    }
                    _ => {}
                })
                .on_tray_icon_event(|tray, event| {
                    if let TrayIconEvent::Click {
                        button: MouseButton::Left,
                        button_state: MouseButtonState::Up,
                        ..
                    } = event
                    {
                        let app = tray.app_handle();
                        if let Some(win) = app.get_webview_window("main") {
                            let _ = win.show();
                            let _ = win.set_focus();
                        }
                    }
                });

            if let Some(icon) = app.default_window_icon() {
                tray_builder = tray_builder.icon(icon.clone());
            }
            let _ = tray_builder.build(app);
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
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

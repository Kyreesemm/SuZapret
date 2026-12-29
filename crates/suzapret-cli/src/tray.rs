// Copyright (c) 2026 KRM Tech Software

use muda::{Menu, MenuEvent, MenuItem};
use std::sync::Arc;
use suzapret_core::error::{Result, SuZapretError};
use suzapret_core::ipc::{IpcClient, IpcRequest, ensure_daemon_running, launch_gui};
use suzapret_core::paths::AppPaths;
use tray_icon::{Icon, MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};

/// Generate a crisp 32x32 RGBA shield-badge icon in memory (zero extra runtime assets needed).
fn generate_tray_icon() -> Result<Icon> {
    const SIZE: u32 = 32;
    let mut rgba = Vec::with_capacity((SIZE * SIZE * 4) as usize);
    let cx = (SIZE as f32 - 1.0) / 2.0;
    let cy = cx;
    let r_outer = SIZE as f32 * 0.45;
    let r_inner = SIZE as f32 * 0.24;

    for y in 0..SIZE {
        for x in 0..SIZE {
            let dx = x as f32 - cx;
            let dy = y as f32 - cy;
            let d = (dx * dx + dy * dy).sqrt();
            if d <= r_outer {
                let t = ((x + y) as f32 / (2.0 * SIZE as f32)).clamp(0.0, 1.0);
                let mut r = (79.0 * (1.0 - t) + 16.0 * t) as u8;
                let mut g = (70.0 * (1.0 - t) + 185.0 * t) as u8;
                let mut b = (229.0 * (1.0 - t) + 129.0 * t) as u8;
                if (d - r_inner).abs() < SIZE as f32 * 0.06
                    || (dx.abs() < SIZE as f32 * 0.055 && dy < 0.0 && d < r_inner)
                {
                    r = 248;
                    g = 250;
                    b = 252;
                }
                rgba.extend_from_slice(&[r, g, b, 255]);
            } else {
                rgba.extend_from_slice(&[0, 0, 0, 0]);
            }
        }
    }

    Icon::from_rgba(rgba, SIZE, SIZE)
        .map_err(|e| SuZapretError::Process(format!("ошибка создания иконки трея: {e}")))
}

/// Run the ultra-lightweight native Rust system tray (Executable #1).
/// Launches Executable #2 (`suzapret-gui`) only on user demand, keeping RAM usage minimal.
pub fn run_tray(paths: AppPaths, open_gui_on_start: bool) -> Result<()> {
    paths.ensure_dirs()?;

    // Record tray PID so duplicate tray icons are never spawned
    let pid_file = paths.config_dir.join("tray.pid");
    if let Ok(raw) = std::fs::read_to_string(&pid_file) {
        if let Ok(existing_pid) = raw.trim().parse::<u32>() {
            if suzapret_core::runner::is_process_alive(existing_pid) {
                if open_gui_on_start {
                    let _ = launch_gui(&paths);
                }
                return Ok(());
            }
        }
    }
    let _ = std::fs::write(&pid_file, std::process::id().to_string());

    // Dedicated lightweight background runtime for IPC requests from tray actions
    let rt = Arc::new(
        tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .build()
            .map_err(|e| SuZapretError::Process(e.to_string()))?,
    );

    // Ensure background IPC daemon is reachable (connects to root daemon if already running)
    {
        let p = paths.clone();
        let _ = rt.block_on(async move { ensure_daemon_running(&p, false).await });
    }

    if open_gui_on_start {
        let _ = launch_gui(&paths);
    }

    let result = run_platform_tray_loop(paths.clone(), rt);

    let _ = std::fs::remove_file(&pid_file);
    result
}

#[cfg(target_os = "linux")]
fn run_platform_tray_loop(paths: AppPaths, rt: Arc<tokio::runtime::Runtime>) -> Result<()> {
    gtk::init().map_err(|e| SuZapretError::Process(format!("ошибка инициализации GTK для трея: {e}")))?;

    let open_item = MenuItem::with_id("open_gui", "Открыть SuZapret", true, None);
    let start_item = MenuItem::with_id("start", "Запустить обход", true, None);
    let stop_item = MenuItem::with_id("stop", "Остановить обход", true, None);
    let elevate_item = MenuItem::with_id("elevate", "Запустить ядро с root (1 раз)", true, None);
    let stop_all_item = MenuItem::with_id("quit_all", "Остановить ядро и выйти", true, None);
    let quit_item = MenuItem::with_id("quit", "Закрыть только трей", true, None);

    let menu = Menu::new();
    let _ = menu.append_items(&[
        &open_item,
        &start_item,
        &stop_item,
        &elevate_item,
        &stop_all_item,
        &quit_item,
    ]);

    let icon = generate_tray_icon()?;
    let _tray_icon = TrayIconBuilder::new()
        .with_menu(Box::new(menu))
        .with_tooltip("SuZapret — KRM Tech Software")
        .with_icon(icon)
        .build()
        .map_err(|e| SuZapretError::Process(format!("ошибка запуска иконки трея: {e}")))?;

    let menu_rx = MenuEvent::receiver();
    let tray_rx = TrayIconEvent::receiver();

    gtk::glib::timeout_add_local(std::time::Duration::from_millis(80), move || {
        while let Ok(ev) = menu_rx.try_recv() {
            match ev.id.as_ref() {
                "open_gui" => {
                    let _ = launch_gui(&paths);
                }
                "start" => {
                    let p = paths.clone();
                    rt.spawn(async move {
                        let _ = ensure_daemon_running(&p, true).await;
                        let client = IpcClient::default();
                        let _ = client
                            .call_typed::<serde_json::Value>(&IpcRequest::StartZapret {
                                strategy: None,
                            })
                            .await;
                    });
                }
                "stop" => {
                    rt.spawn(async move {
                        let client = IpcClient::default();
                        let _ = client
                            .call_typed::<serde_json::Value>(&IpcRequest::StopZapret)
                            .await;
                    });
                }
                "elevate" => {
                    let p = paths.clone();
                    rt.spawn(async move {
                        let _ = ensure_daemon_running(&p, true).await;
                    });
                }
                "quit_all" => {
                    let _ = rt.block_on(async {
                        let client = IpcClient::default();
                        let _ = client
                            .call_typed::<serde_json::Value>(&IpcRequest::Shutdown)
                            .await;
                    });
                    gtk::main_quit();
                    return gtk::glib::ControlFlow::Break;
                }
                "quit" => {
                    gtk::main_quit();
                    return gtk::glib::ControlFlow::Break;
                }
                _ => {}
            }
        }

        while let Ok(ev) = tray_rx.try_recv() {
            if let TrayIconEvent::Click {
                button: MouseButton::Left,
                button_state: MouseButtonState::Up,
                ..
            } = ev
            {
                let _ = launch_gui(&paths);
            }
        }

        gtk::glib::ControlFlow::Continue
    });

    gtk::main();
    Ok(())
}

#[cfg(target_os = "windows")]
fn run_platform_tray_loop(paths: AppPaths, rt: Arc<tokio::runtime::Runtime>) -> Result<()> {
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        DispatchMessageW, MSG, PM_REMOVE, PeekMessageW, TranslateMessage, WM_QUIT,
    };

    let open_item = MenuItem::with_id("open_gui", "Открыть SuZapret", true, None);
    let start_item = MenuItem::with_id("start", "Запустить обход", true, None);
    let stop_item = MenuItem::with_id("stop", "Остановить обход", true, None);
    let stop_all_item = MenuItem::with_id("quit_all", "Остановить ядро и выйти", true, None);
    let quit_item = MenuItem::with_id("quit", "Закрыть только трей", true, None);

    let menu = Menu::new();
    let _ = menu.append_items(&[
        &open_item,
        &start_item,
        &stop_item,
        &stop_all_item,
        &quit_item,
    ]);

    let icon = generate_tray_icon()?;
    let _tray_icon = TrayIconBuilder::new()
        .with_menu(Box::new(menu))
        .with_tooltip("SuZapret — KRM Tech Software")
        .with_icon(icon)
        .build()
        .map_err(|e| SuZapretError::Process(format!("ошибка запуска иконки трея: {e}")))?;

    let menu_rx = MenuEvent::receiver();
    let tray_rx = TrayIconEvent::receiver();

    let mut msg: MSG = unsafe { std::mem::zeroed() };
    loop {
        unsafe {
            while PeekMessageW(&mut msg, std::ptr::null_mut(), 0, 0, PM_REMOVE) != 0 {
                if msg.message == WM_QUIT {
                    return Ok(());
                }
                TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        }

        while let Ok(ev) = menu_rx.try_recv() {
            match ev.id.as_ref() {
                "open_gui" => {
                    let _ = launch_gui(&paths);
                }
                "start" => {
                    let p = paths.clone();
                    rt.spawn(async move {
                        let _ = ensure_daemon_running(&p, true).await;
                        let client = IpcClient::default();
                        let _ = client
                            .call_typed::<serde_json::Value>(&IpcRequest::StartZapret {
                                strategy: None,
                            })
                            .await;
                    });
                }
                "stop" => {
                    rt.spawn(async move {
                        let client = IpcClient::default();
                        let _ = client
                            .call_typed::<serde_json::Value>(&IpcRequest::StopZapret)
                            .await;
                    });
                }
                "quit_all" => {
                    let _ = rt.block_on(async {
                        let client = IpcClient::default();
                        let _ = client
                            .call_typed::<serde_json::Value>(&IpcRequest::Shutdown)
                            .await;
                    });
                    return Ok(());
                }
                "quit" => {
                    return Ok(());
                }
                _ => {}
            }
        }

        while let Ok(ev) = tray_rx.try_recv() {
            if let TrayIconEvent::Click {
                button: MouseButton::Left,
                button_state: MouseButtonState::Up,
                ..
            } = ev
            {
                let _ = launch_gui(&paths);
            }
        }

        std::thread::sleep(std::time::Duration::from_millis(40));
    }
}

#[cfg(not(any(target_os = "linux", target_os = "windows")))]
fn run_platform_tray_loop(_paths: AppPaths, _rt: Arc<tokio::runtime::Runtime>) -> Result<()> {
    Err(SuZapretError::Unsupported(
        "Системный трей поддерживается только на Linux и Windows".into(),
    ))
}

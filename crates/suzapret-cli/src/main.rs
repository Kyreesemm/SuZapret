// Copyright (c) 2026 KRM Tech Software

mod tray;

use clap::{Parser, Subcommand, ValueEnum};
use colored::Colorize;
use std::path::PathBuf;
use suzapret_core::ipc::{
    IpcClient, IpcEvent, IpcRequest, ensure_daemon_running, launch_gui, run_daemon_server,
};
use suzapret_core::modules::{
    autotune::{self, AutotuneOptions, AutotuneReport},
    doctor::{self, CheckSeverity},
    downloader,
    lists::{self, ActiveFakeSlot},
};
use suzapret_core::{
    AppConfig, AppPaths, Engine, FirewallBackendKind, GameFilterMode, IpsetMode, ParseContext,
    RuntimeState, StrategyCatalog, TargetPlatform, YoutubeWsMode, ZapretRunner,
};

#[derive(Parser)]
#[command(
    name = "suzapret",
    version,
    about = "SuZapret (KRM Tech Software) — ядро, CLI, демон и системный трей для zapret"
)]
struct Cli {
    /// Выводить результат в формате JSON (удобно для скриптов)
    #[arg(long, global = true)]
    json: bool,

    #[command(subcommand)]
    command: Commands,
}

#[derive(Subcommand)]
enum Commands {
    /// Запустить фоновый IPC-демон ядра (можно запускать с root 1 раз для работы без паролей)
    Daemon {
        /// Переопределить каталог конфига (передаётся при запуске демона от root)
        #[arg(long)]
        config_dir: Option<PathBuf>,
        /// Переопределить каталог данных (bin, logs, user-lists)
        #[arg(long)]
        data_dir: Option<PathBuf>,
        /// Переопределить каталог ассетов (strategies, lua, lists)
        #[arg(long)]
        assets_dir: Option<PathBuf>,
        /// Автоматически запустить активную стратегию при старте демона
        #[arg(long)]
        autostart: bool,
        /// Перезапустить демон с правами root/Администратора (запросит пароль 1 раз)
        #[arg(long)]
        elevate: bool,
        /// Остановить запущенный фоновый демон ядра (и активный обход)
        #[arg(long)]
        stop: bool,
        /// Показать статус фонового демона ядра
        #[arg(long)]
        status: bool,
    },

    /// Запустить лёгкий нативный системный трей (без GUI/WebView в памяти)
    Tray {
        /// Сразу открыть окно интерфейса (второй исполняемый файл suzapret-gui)
        #[arg(long)]
        open_gui: bool,
    },

    /// Открыть окно интерфейса (исполняемый файл suzapret-gui)
    Gui,

    /// Показать текущий статус обхода, ядра и системного сервиса
    Status,

    /// Запустить обход DPI по выбранной стратегии
    Start {
        /// ID или имя .bat файла стратегии (по умолчанию — активная из конфига)
        #[arg(short, long)]
        strategy: Option<String>,

        /// Показать разобранные параметры и команду запуска без реального старта
        #[arg(long)]
        dry_run: bool,

        /// Сохранить выбранную стратегию как активную в конфиге
        #[arg(long)]
        save: bool,
    },

    /// Остановить zapret и очистить правила файрвола / WinDivert
    Stop,

    /// Управление стратегиями и каталогом strategies.json
    Strategies {
        #[command(subcommand)]
        action: StrategyAction,
    },

    /// Автоматический подбор рабочей стратегии
    Autotune {
        /// Ограничить перебор указанными ID стратегий (через запятую)
        #[arg(long, value_delimiter = ',')]
        strategies: Vec<String>,

        /// Пользовательские URL/домены для проверки (вместо targets.txt)
        #[arg(long, value_delimiter = ',')]
        urls: Vec<String>,

        /// Остановиться на первой стратегии со 100% успешностью
        #[arg(long)]
        stop_first: bool,

        /// Автоматически сохранить и запустить лучшую найденную стратегию
        #[arg(long)]
        apply: bool,

        /// Таймаут проверки одного домена (мс)
        #[arg(long, default_value_t = 4000)]
        timeout_ms: u64,
    },

    /// Диагностика системы и проверка конфликтов
    Doctor,

    /// Просмотр и изменение конфигурации
    Config {
        #[command(subcommand)]
        action: ConfigAction,
    },

    /// Управление системным сервисом (systemd / Windows Service)
    Service {
        #[command(subcommand)]
        action: ServiceAction,
    },

    /// Загрузка и обновление бинарников ядра (bol-van) и стратегий (Flowseal)
    Update {
        #[command(subcommand)]
        action: UpdateAction,
    },

    /// Управление списками доменов/IP, режимом IPSet и активными фейками
    Lists {
        #[command(subcommand)]
        action: ListsAction,
    },

    /// Показать последние строки лога zapret
    Logs {
        #[arg(short = 'n', long, default_value_t = 50)]
        lines: usize,
    },
}

#[derive(Subcommand)]
enum StrategyAction {
    /// Список всех доступных стратегий
    List {
        #[arg(long)]
        engine: Option<CliEngine>,
    },
    /// Разобрать .bat файл стратегии и показать итоговые аргументы запуска
    Inspect {
        strategy: String,
        #[arg(long)]
        platform: Option<CliPlatform>,
    },
    /// Переименовать стратегию или обновить её описание в strategies.json
    Rename {
        strategy: String,
        #[arg(long)]
        name: String,
        #[arg(long)]
        short: Option<String>,
        #[arg(long)]
        description: Option<String>,
    },
}

#[derive(Subcommand)]
enum ConfigAction {
    /// Показать текущую конфигурацию и пути
    Show,
    /// Изменить параметры конфигурации
    Set {
        #[arg(long)]
        strategy: Option<String>,
        #[arg(long)]
        game_filter: Option<CliGameFilter>,
        #[arg(long)]
        game_tcp_range: Option<String>,
        #[arg(long)]
        game_udp_range: Option<String>,
        #[arg(long)]
        youtube_ws: Option<CliYoutubeWs>,
        #[arg(long)]
        interface: Option<String>,
        #[arg(long)]
        firewall: Option<CliFirewall>,
    },
}

#[derive(Subcommand)]
enum ServiceAction {
    Status,
    Install,
    Remove,
}

#[derive(Subcommand)]
enum UpdateAction {
    /// Скачать бинарники ядра (nfqws2/winws2 или nfqws/winws) из официальных релизов
    Binaries {
        #[arg(long, default_value = "v2")]
        engine: CliEngine,
        #[arg(long)]
        version: Option<String>,
    },
    /// Синхронизировать актуальные стратегии, Lua, фейки и списки из Flowseal
    Assets,
}

#[derive(Subcommand)]
enum ListsAction {
    /// Показать сводку по всем спискам доменов/IP
    Show,
    /// Переключить режим IPSet (loaded / any / none)
    Ipset { mode: CliIpsetMode },
    /// Показать доступные .bin фейки и какие из них активны
    Fakes,
    /// Заменить активный UDP-фейк для Discord или GameFilter
    SetFake {
        slot: CliFakeSlot,
        file: String,
    },
}

#[derive(Clone, Copy, ValueEnum)]
enum CliEngine {
    V2,
    V1,
}

impl From<CliEngine> for Engine {
    fn from(v: CliEngine) -> Self {
        match v {
            CliEngine::V2 => Engine::Zapret2,
            CliEngine::V1 => Engine::Zapret1,
        }
    }
}

#[derive(Clone, Copy, ValueEnum)]
enum CliPlatform {
    Linux,
    Windows,
}

impl From<CliPlatform> for TargetPlatform {
    fn from(v: CliPlatform) -> Self {
        match v {
            CliPlatform::Linux => TargetPlatform::Linux,
            CliPlatform::Windows => TargetPlatform::Windows,
        }
    }
}

#[derive(Clone, Copy, ValueEnum)]
enum CliGameFilter {
    Disabled,
    All,
    Tcp,
    Udp,
}

impl From<CliGameFilter> for GameFilterMode {
    fn from(v: CliGameFilter) -> Self {
        match v {
            CliGameFilter::Disabled => GameFilterMode::Disabled,
            CliGameFilter::All => GameFilterMode::All,
            CliGameFilter::Tcp => GameFilterMode::Tcp,
            CliGameFilter::Udp => GameFilterMode::Udp,
        }
    }
}

#[derive(Clone, Copy, ValueEnum)]
enum CliYoutubeWs {
    Disabled,
    WsFake,
    WsDisorder,
    WsDisorder2,
}

impl From<CliYoutubeWs> for YoutubeWsMode {
    fn from(v: CliYoutubeWs) -> Self {
        match v {
            CliYoutubeWs::Disabled => YoutubeWsMode::Disabled,
            CliYoutubeWs::WsFake => YoutubeWsMode::WsFake,
            CliYoutubeWs::WsDisorder => YoutubeWsMode::WsDisorder,
            CliYoutubeWs::WsDisorder2 => YoutubeWsMode::WsDisorder2,
        }
    }
}

#[derive(Clone, Copy, ValueEnum)]
enum CliFirewall {
    Auto,
    Nftables,
    Iptables,
}

impl From<CliFirewall> for FirewallBackendKind {
    fn from(v: CliFirewall) -> Self {
        match v {
            CliFirewall::Auto => FirewallBackendKind::Auto,
            CliFirewall::Nftables => FirewallBackendKind::Nftables,
            CliFirewall::Iptables => FirewallBackendKind::Iptables,
        }
    }
}

#[derive(Clone, Copy, ValueEnum)]
enum CliIpsetMode {
    Loaded,
    Any,
    None,
}

impl From<CliIpsetMode> for IpsetMode {
    fn from(v: CliIpsetMode) -> Self {
        match v {
            CliIpsetMode::Loaded => IpsetMode::Loaded,
            CliIpsetMode::Any => IpsetMode::Any,
            CliIpsetMode::None => IpsetMode::None,
        }
    }
}

#[derive(Clone, Copy, ValueEnum)]
enum CliFakeSlot {
    Discord,
    Game,
}

impl From<CliFakeSlot> for ActiveFakeSlot {
    fn from(v: CliFakeSlot) -> Self {
        match v {
            CliFakeSlot::Discord => ActiveFakeSlot::DiscordUdp,
            CliFakeSlot::Game => ActiveFakeSlot::GameUdp,
        }
    }
}

fn main() {
    tracing_subscriber::fmt()
        .with_env_filter(tracing_subscriber::EnvFilter::from_default_env())
        .with_target(false)
        .init();

    let cli = Cli::parse();

    // `tray` requires owning the main OS GUI thread (GTK/Win32), so run before creating Tokio runtime
    if let Commands::Tray { open_gui } = cli.command {
        let res = AppPaths::discover().and_then(|paths| tray::run_tray(paths, open_gui));
        if let Err(err) = res {
            eprintln!("{} {}", "Ошибка:".red().bold(), err);
            std::process::exit(1);
        }
        return;
    }

    let rt = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .expect("не удалось запустить Tokio runtime");

    if let Err(err) = rt.block_on(run_async(cli)) {
        eprintln!("{} {}", "Ошибка:".red().bold(), err);
        std::process::exit(1);
    }
}

async fn run_async(cli: Cli) -> suzapret_core::Result<()> {
    // Handle `daemon` before `AppPaths::discover()` so explicit dir flags take priority
    if let Commands::Daemon {
        config_dir,
        data_dir,
        assets_dir,
        autostart,
        elevate,
        stop,
        status,
    } = cli.command
    {
        if stop {
            let ipc = IpcClient::default();
            match ipc.call_typed::<serde_json::Value>(&IpcRequest::Shutdown).await {
                Ok(_) => {
                    if cli.json {
                        println!("{}", serde_json::json!({ "stopped": true }));
                    } else {
                        println!(
                            "{} Фоновый демон ядра SuZapret остановлен.",
                            "✓".green().bold()
                        );
                    }
                }
                Err(_) => {
                    if cli.json {
                        println!("{}", serde_json::json!({ "stopped": false, "running": false }));
                    } else {
                        println!("Фоновый демон ядра уже не запущен.");
                    }
                }
            }
            return Ok(());
        }

        if status {
            let ipc = IpcClient::default();
            match ipc.ping().await {
                Ok(info) => {
                    if cli.json {
                        println!("{}", serde_json::to_string_pretty(&info)?);
                    } else {
                        println!(
                            "{} Демон запущен (PID {}, права: {}, endpoint: {})",
                            "✓".green().bold(),
                            info.pid,
                            if info.privileged {
                                "root / Admin".green().bold()
                            } else {
                                "обычный пользователь".yellow().bold()
                            },
                            info.endpoint
                        );
                    }
                }
                Err(_) => {
                    if cli.json {
                        println!("{}", serde_json::json!({ "running": false }));
                    } else {
                        println!("Фоновый демон ядра не запущен.");
                    }
                }
            }
            return Ok(());
        }

        if elevate {
            let paths = AppPaths::discover()?;
            let info = ensure_daemon_running(&paths, true).await?;
            if cli.json {
                println!("{}", serde_json::to_string_pretty(&info)?);
            } else {
                println!(
                    "{} Ядро запущено с повышенными правами (PID {}, endpoint: {})",
                    "✓".green().bold(),
                    info.pid,
                    info.endpoint
                );
            }
            return Ok(());
        }

        let mut paths = AppPaths::discover()?;
        if let Some(c) = config_dir {
            paths.config_dir = c;
        }
        if let Some(d) = data_dir {
            paths.runtime_bin_dir = d.join("bin");
            paths.user_strategies_dir = d.join("custom-strategies");
            paths.user_lists_dir = d.join("user-lists");
            paths.logs_dir = d.join("logs");
        }
        if let Some(a) = assets_dir {
            paths.assets_dir = a;
        }
        return run_daemon_server(paths, autostart).await;
    }

    let paths = AppPaths::discover()?;

    if let Commands::Gui = cli.command {
        launch_gui(&paths)?;
        return Ok(());
    }

    let mut config = AppConfig::load(&paths)?;
    let catalog = StrategyCatalog::load(&paths)?;
    let runner = ZapretRunner::new(paths.clone());
    let ipc = IpcClient::default();

    match cli.command {
        Commands::Daemon { .. } | Commands::Tray { .. } | Commands::Gui => unreachable!(),

        Commands::Status => {
            let status = if let Ok(st) = ipc.call_typed(&IpcRequest::GetStatus).await {
                st
            } else {
                runner.status()
            };
            if cli.json {
                println!("{}", serde_json::to_string_pretty(&status)?);
            } else {
                println!("{}", "SuZapret — Статус".cyan().bold());
                println!("  Платформа:    {}", status.platform);
                println!(
                    "  Демон ядра:   {}",
                    if status.daemon_connected {
                        if status.daemon_privileged {
                            "подключён (привилегированный / 0 паролей)".green().bold()
                        } else {
                            "подключён (обычные права)".yellow().bold()
                        }
                    } else {
                        "не запущен".dimmed()
                    }
                );
                println!(
                    "  Обход:        {}",
                    if status.running {
                        "ЗАПУЩЕН".green().bold()
                    } else {
                        "ОСТАНОВЛЕН".yellow().bold()
                    }
                );
                if let Some(st) = &status.state {
                    println!("  Стратегия:    {} ({})", st.strategy_name.bold(), st.strategy_id);
                    println!("  Движок:       {}", st.engine.display_name());
                    println!("  PID:          {}", st.pid);
                    if let Some(fw) = &st.firewall_backend {
                        println!("  Файрвол:      {fw}");
                    }
                    println!("  TCP порты:    {}", st.tcp_ports.join(", "));
                    println!("  UDP порты:    {}", st.udp_ports.join(", "));
                } else {
                    println!("  Активная:     {} (из конфига)", config.active_strategy);
                }
                println!(
                    "  Ядро v2:      {}",
                    if status.engine_v2_installed {
                        "установлено".green()
                    } else {
                        "не скачано (`suzapret update binaries`)".red()
                    }
                );
                println!(
                    "  Ядро v1:      {}",
                    if status.engine_v1_installed {
                        "установлено".green()
                    } else {
                        "не скачано (опционально)".dimmed()
                    }
                );
                println!(
                    "  Сервис ОС:    {}",
                    match (status.service_installed, status.service_active) {
                        (true, true) => "установлен и активен".green(),
                        (true, false) => "установлен (остановлен)".yellow(),
                        (false, _) => "не установлен".dimmed(),
                    }
                );
            }
        }

        Commands::Start {
            strategy,
            dry_run,
            save,
        } => {
            if let Some(ref s) = strategy {
                if save {
                    let entry = catalog.find(s)?;
                    config.active_strategy = entry.id.clone();
                    config.save(&paths)?;
                }
            }

            if dry_run {
                let (_parsed, plan) = runner.plan(&catalog, &config, strategy.as_deref())?;
                if cli.json {
                    println!("{}", serde_json::to_string_pretty(&plan)?);
                } else {
                    println!("{}", "План запуска (dry-run)".cyan().bold());
                    println!("  Стратегия:   {} [{}]", plan.strategy_name.bold(), plan.strategy_id);
                    println!("  Движок:      {}", plan.engine.display_name());
                    println!(
                        "  Бинарник:    {} ({})",
                        plan.binary_path.display(),
                        if plan.binary_exists {
                            "найден".green()
                        } else {
                            "НЕ НАЙДЕН".red()
                        }
                    );
                    println!("  TCP порты:   {}", plan.tcp_ports.join(", "));
                    println!("  UDP порты:   {}", plan.udp_ports.join(", "));
                    if !plan.profile_names.is_empty() {
                        println!("  Профили:     {}", plan.profile_names.join(", "));
                    }
                    println!("  Аргументов:  {}", plan.command_args.len());
                    println!("\n{} {}", plan.binary_path.display(), plan.command_args.join(" "));
                }
                return Ok(());
            }

            // Prefer running privileged daemon over IPC (zero extra password prompts!)
            let state: RuntimeState = if ipc.ping().await.map(|i| i.privileged).unwrap_or(false) {
                ipc.call_typed(&IpcRequest::StartZapret { strategy }).await?
            } else {
                runner.start(&catalog, &config, strategy.as_deref())?
            };

            if cli.json {
                println!("{}", serde_json::to_string_pretty(&state)?);
            } else {
                println!(
                    "{} Запущена стратегия «{}» (PID {}, движок {})",
                    "✓".green().bold(),
                    state.strategy_name.bold(),
                    state.pid,
                    state.engine.display_name()
                );
            }
        }

        Commands::Stop => {
            if ipc.ping().await.map(|i| i.privileged).unwrap_or(false) {
                let _: serde_json::Value = ipc.call_typed(&IpcRequest::StopZapret).await?;
            } else {
                runner.stop(&config)?;
            }
            if cli.json {
                println!("{}", serde_json::json!({ "stopped": true }));
            } else {
                println!("{} SuZapret остановлен, правила очищены.", "✓".green().bold());
            }
        }

        Commands::Strategies { action } => match action {
            StrategyAction::List { engine } => {
                let list = catalog.available_strategies(engine.map(Into::into));
                if cli.json {
                    println!("{}", serde_json::to_string_pretty(&list)?);
                } else {
                    println!(
                        "{} (найдено: {})\n",
                        "Доступные стратегии".cyan().bold(),
                        list.len()
                    );
                    for s in list {
                        let active = if s.id == config.active_strategy {
                            "●".green().bold()
                        } else {
                            " ".normal()
                        };
                        let rec = if s.recommended {
                            " ★".yellow().bold()
                        } else {
                            "".normal()
                        };
                        let eng = match s.engine {
                            Engine::Zapret2 => "v2".cyan(),
                            Engine::Zapret1 => "v1".magenta(),
                        };
                        println!(
                            "{active} {:<24} [{}] {}{rec}\n    {} — {}",
                            s.id.bold(),
                            eng,
                            s.name,
                            s.file.dimmed(),
                            s.description.dimmed()
                        );
                    }
                }
            }

            StrategyAction::Inspect { strategy, platform } => {
                let entry = catalog.find(&strategy)?;
                let mut ctx = ParseContext::from_app(&paths, &config);
                if let Some(p) = platform {
                    ctx.platform = p.into();
                }
                let parsed = suzapret_core::strategy::parse_bat_file(&entry.path, &ctx)?;
                if cli.json {
                    println!("{}", serde_json::to_string_pretty(&parsed)?);
                } else {
                    println!("{} ({})", entry.name.cyan().bold(), entry.file);
                    println!("  ID:          {}", entry.id);
                    println!("  Движок:      {}", parsed.engine.display_name());
                    println!("  Профилей:    {} ({})", parsed.profile_count, parsed.profile_names.join(", "));
                    println!("  TCP порты:   {}", parsed.tcp_ports_csv());
                    println!("  UDP порты:   {}", parsed.udp_ports_csv());
                    println!("  Lua файлы:   {}", parsed.lua_files.join(", "));
                    println!("  Списки:      {}", parsed.list_files.join(", "));
                    println!("\nАргументы ({:?}):", ctx.platform);
                    for arg in parsed.args_for(ctx.platform) {
                        println!("  {arg}");
                    }
                }
            }

            StrategyAction::Rename {
                strategy,
                name,
                short,
                description,
            } => {
                let mut cat = catalog;
                let updated = cat.rename_strategy(&strategy, name, short, description)?.clone();
                cat.save(&paths)?;
                if cli.json {
                    println!("{}", serde_json::to_string_pretty(&updated)?);
                } else {
                    println!(
                        "{} Обновлена запись '{}' → «{}»",
                        "✓".green().bold(),
                        updated.file,
                        updated.name
                    );
                }
            }
        },

        Commands::Autotune {
            strategies,
            urls,
            stop_first,
            apply,
            timeout_ms,
        } => {
            let opts = AutotuneOptions {
                strategy_ids: strategies,
                custom_urls: urls,
                timeout_ms,
                stop_on_first_perfect: stop_first,
                apply_best: apply,
                ..Default::default()
            };

            let json_mode = cli.json;
            if !json_mode {
                println!("{}", "Запуск автоматического подбора стратегий...".cyan().bold());
            }

            // If not root, elevate the daemon ONCE so autotune tests all 24 strategies with 0 repeated prompts!
            let use_daemon = if ZapretRunner::is_privileged() {
                false
            } else {
                if !json_mode && !ipc.ping().await.map(|i| i.privileged).unwrap_or(false) {
                    println!(
                        "{}",
                        "Запуск привилегированного ядра (пароль потребуется только 1 раз)...".yellow()
                    );
                }
                ensure_daemon_running(&paths, true).await.is_ok()
            };

            let report: AutotuneReport = if use_daemon {
                let val = ipc
                    .call_stream(&IpcRequest::RunAutotune { options: opts }, |ev| {
                        let IpcEvent::AutotuneProgress(prog) = ev;
                        if !json_mode {
                            print_autotune_progress(&prog);
                        }
                    })
                    .await?;
                serde_json::from_value(val)?
            } else {
                autotune::run_autotune(&paths, &catalog, &mut config, opts, |prog| {
                    if !json_mode {
                        print_autotune_progress(&prog);
                    }
                })
                .await?
            };

            if cli.json {
                println!("{}", serde_json::to_string_pretty(&report)?);
            } else {
                println!("\n{}", "Результаты автоподбора (Топ-5):".green().bold());
                for (i, res) in report.results.iter().take(5).enumerate() {
                    println!(
                        "  {}. {:<26} — {}/{} ({:.0}%), средняя задержка {}мс",
                        i + 1,
                        res.strategy_name.bold(),
                        res.passed_count,
                        res.total_count,
                        res.success_rate,
                        res.avg_latency_ms
                    );
                }
                if let Some(best) = &report.best_strategy_name {
                    println!("\n{} Лучшая стратегия: {}", "★".yellow().bold(), best.green().bold());
                    if report.applied {
                        println!("  Стратегия сохранена в конфиг и запущена.");
                    }
                } else {
                    println!("\n{} Ни одна стратегия не смогла пройти проверки.", "!".red().bold());
                }
            }
        }

        Commands::Doctor => {
            let report = doctor::run_diagnostics(&paths, &config);
            if cli.json {
                println!("{}", serde_json::to_string_pretty(&report)?);
            } else {
                println!("{}", "SuZapret — Диагностика системы".cyan().bold());
                for item in &report.items {
                    let icon = match item.severity {
                        CheckSeverity::Ok => "✓".green().bold(),
                        CheckSeverity::Warning => "!".yellow().bold(),
                        CheckSeverity::Error => "✗".red().bold(),
                    };
                    println!("  {icon} {}: {}", item.title.bold(), item.message);
                    if let Some(hint) = &item.hint {
                        println!("      {} {}", "→".dimmed(), hint.dimmed());
                    }
                }
                println!(
                    "\nИтого: {} OK, {} предупреждений, {} ошибок",
                    report.passed.to_string().green(),
                    report.warnings.to_string().yellow(),
                    report.errors.to_string().red()
                );
            }
        }

        Commands::Config { action } => match action {
            ConfigAction::Show => {
                if cli.json {
                    println!(
                        "{}",
                        serde_json::to_string_pretty(&serde_json::json!({
                            "config": config,
                            "paths": paths,
                        }))?
                    );
                } else {
                    println!("{}", "Конфигурация SuZapret".cyan().bold());
                    println!("  Активная стратегия: {}", config.active_strategy.bold());
                    println!(
                        "  GameFilter:         {} (TCP: {}, UDP: {})",
                        config.game_filter.mode.label(),
                        config.game_filter.tcp_range,
                        config.game_filter.udp_range
                    );
                    println!("  YouTube WS:         {}", config.youtube_ws.as_str());
                    println!("  IPSet режим:        {:?}", lists::detect_ipset_mode(&paths));
                    println!(
                        "  Linux:              iface={}, fw={:?}, qnum={}, fwmark={}",
                        config.linux.interface,
                        config.linux.firewall_backend,
                        config.linux.queue_num,
                        config.linux.fwmark
                    );
                    println!("\n{}", "Пути:".cyan());
                    println!("  Config:  {}", paths.config_file().display());
                    println!("  Assets:  {}", paths.assets_dir.display());
                    println!("  Runtime: {}", paths.runtime_bin_dir.display());
                }
            }
            ConfigAction::Set {
                strategy,
                game_filter,
                game_tcp_range,
                game_udp_range,
                youtube_ws,
                interface,
                firewall,
            } => {
                if let Some(s) = strategy {
                    let entry = catalog.find(&s)?;
                    config.active_strategy = entry.id.clone();
                }
                if let Some(gf) = game_filter {
                    config.game_filter.mode = gf.into();
                }
                if let Some(r) = game_tcp_range {
                    config.game_filter.tcp_range = r;
                }
                if let Some(r) = game_udp_range {
                    config.game_filter.udp_range = r;
                }
                if let Some(yt) = youtube_ws {
                    config.youtube_ws = yt.into();
                }
                if let Some(iface) = interface {
                    config.linux.interface = iface;
                }
                if let Some(fw) = firewall {
                    config.linux.firewall_backend = fw.into();
                }
                config.save(&paths)?;
                if cli.json {
                    println!("{}", serde_json::to_string_pretty(&config)?);
                } else {
                    println!("{} Конфигурация сохранена.", "✓".green().bold());
                }
            }
        },

        Commands::Service { action } => match action {
            ServiceAction::Status => {
                let st = runner.status();
                if cli.json {
                    println!(
                        "{}",
                        serde_json::json!({
                            "installed": st.service_installed,
                            "active": st.service_active
                        })
                    );
                } else {
                    println!(
                        "Сервис: установлен={}, активен={}",
                        st.service_installed, st.service_active
                    );
                }
            }
            ServiceAction::Install => {
                let msg = runner.install_service(&catalog, &config)?;
                if cli.json {
                    println!("{}", serde_json::json!({ "message": msg }));
                } else {
                    println!("{} {msg}", "✓".green().bold());
                }
            }
            ServiceAction::Remove => {
                let msg = runner.remove_service()?;
                if cli.json {
                    println!("{}", serde_json::json!({ "message": msg }));
                } else {
                    println!("{} {msg}", "✓".green().bold());
                }
            }
        },

        Commands::Update { action } => match action {
            UpdateAction::Binaries { engine, version } => {
                let eng: Engine = engine.into();
                if !cli.json {
                    println!("Скачивание ядра {}...", eng.display_name());
                }
                let info = downloader::download_engine_binaries(&paths, eng, version.as_deref()).await?;
                if cli.json {
                    println!("{}", serde_json::to_string_pretty(&info)?);
                } else {
                    println!(
                        "{} Установлено ядро {} (версия {}):",
                        "✓".green().bold(),
                        info.engine.display_name(),
                        info.version
                    );
                    for f in &info.files {
                        println!(
                            "  - {} ({} байт, sha256: {}...)",
                            f.path.display(),
                            f.size_bytes,
                            &f.sha256[..16]
                        );
                    }
                }
            }
            UpdateAction::Assets => {
                if !cli.json {
                    println!("Синхронизация стратегий, Lua, фейков и списков из Flowseal...");
                }
                let report = downloader::sync_flowseal_assets(&paths).await?;
                if cli.json {
                    println!("{}", serde_json::to_string_pretty(&report)?);
                } else {
                    println!(
                        "{} Синхронизировано (Flowseal {}): {} стратегий, {} lua, {} фейков, {} списков",
                        "✓".green().bold(),
                        report.version,
                        report.strategies_updated,
                        report.lua_updated,
                        report.blobs_updated,
                        report.lists_updated
                    );
                }
            }
        },

        Commands::Lists { action } => match action {
            ListsAction::Show => {
                let all = lists::list_all_lists(&paths)?;
                if cli.json {
                    println!("{}", serde_json::to_string_pretty(&all)?);
                } else {
                    println!("{}", "Списки доменов и IP".cyan().bold());
                    for l in all {
                        let rw = if l.editable { "RW".green() } else { "RO".dimmed() };
                        println!(
                            "  [{}] {:<26} {:>6} записей — {}",
                            rw,
                            l.name.bold(),
                            l.entry_count,
                            l.description.dimmed()
                        );
                    }
                }
            }
            ListsAction::Ipset { mode } => {
                let applied = lists::set_ipset_mode(&paths, mode.into())?;
                config.ipset_mode = applied;
                config.save(&paths)?;
                if cli.json {
                    println!("{}", serde_json::json!({ "ipset_mode": applied }));
                } else {
                    println!("{} Режим IPSet переключён на {:?}", "✓".green().bold(), applied);
                }
            }
            ListsAction::Fakes => {
                let blobs = lists::list_fake_blobs(&paths)?;
                if cli.json {
                    println!("{}", serde_json::to_string_pretty(&blobs)?);
                } else {
                    println!("{}", "Доступные .bin фейк-пакеты".cyan().bold());
                    for b in blobs {
                        let mut tags = Vec::new();
                        if b.is_active_discord {
                            tags.push("DISCORD".cyan().bold().to_string());
                        }
                        if b.is_active_game {
                            tags.push("GAME".yellow().bold().to_string());
                        }
                        let badge = if tags.is_empty() {
                            String::new()
                        } else {
                            format!(" [{}]", tags.join(", "))
                        };
                        println!("  {:<36} {:>5} Б{badge}", b.file, b.size_bytes);
                    }
                }
            }
            ListsAction::SetFake { slot, file } => {
                lists::set_active_fake(&paths, slot.into(), &file)?;
                if cli.json {
                    println!("{}", serde_json::json!({ "updated": true, "file": file }));
                } else {
                    println!("{} Активный фейк обновлён на {file}", "✓".green().bold());
                }
            }
        },

        Commands::Logs { lines } => {
            let log_lines = runner.tail_logs(lines)?;
            if cli.json {
                println!("{}", serde_json::to_string_pretty(&log_lines)?);
            } else if log_lines.is_empty() {
                println!("Логи пока пусты ({}).", paths.log_file().display());
            } else {
                for l in log_lines {
                    println!("{l}");
                }
            }
        }
    }

    Ok(())
}

fn print_autotune_progress(prog: &autotune::AutotuneProgress) {
    if let Some(prev) = &prog.last_result {
        let summary = if let Some(err) = &prev.start_error {
            format!("ОШИБКА: {err}").red().to_string()
        } else {
            format!(
                "{}/{} ({:.0}%, ~{}мс)",
                prev.passed_count, prev.total_count, prev.success_rate, prev.avg_latency_ms
            )
        };
        println!("    → {}: {summary}", prev.strategy_name.dimmed());
    }
    println!(
        "[{}/{}] Проверка: {} ({})...",
        prog.current_index,
        prog.total_strategies,
        prog.strategy_name.bold(),
        prog.strategy_id
    );
}

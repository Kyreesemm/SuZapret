// Copyright (c) 2026 KRM Tech Software

use crate::config::{AppConfig, GameFilterConfig, YoutubeWsMode};
use crate::error::{Result, SuZapretError};
use crate::paths::AppPaths;
use crate::strategy::Engine;
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TargetPlatform {
    Windows,
    Linux,
}

impl TargetPlatform {
    pub fn current() -> Self {
        #[cfg(target_os = "windows")]
        {
            Self::Windows
        }
        #[cfg(not(target_os = "windows"))]
        {
            Self::Linux
        }
    }
}

/// Context needed to expand `.bat` variables (`%BIN%`, `%LISTS%`, `%LUA%`, `%GameFilterTCP%`, etc.).
#[derive(Debug, Clone)]
pub struct ParseContext {
    pub bin_dir: PathBuf,
    pub lists_dir: PathBuf,
    pub lua_dir: PathBuf,
    pub game_filter: GameFilterConfig,
    pub youtube_ws: YoutubeWsMode,
    pub platform: TargetPlatform,
}

impl ParseContext {
    pub fn from_app(paths: &AppPaths, config: &AppConfig) -> Self {
        Self {
            bin_dir: paths.fake_bins_dir(),
            lists_dir: paths.lists_dir(),
            lua_dir: paths.lua_dir(),
            game_filter: config.game_filter.clone(),
            youtube_ws: config.youtube_ws,
            platform: TargetPlatform::current(),
        }
    }
}

/// Structured result of parsing a `.bat` strategy file.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ParsedStrategy {
    pub source_file: String,
    pub engine: Engine,
    /// TCP ports/ranges extracted from `--wf-tcp` / `--wf-tcp-out` (for Linux nftables/iptables).
    pub tcp_ports: Vec<String>,
    /// UDP ports/ranges extracted from `--wf-udp` / `--wf-udp-out` (for Linux nftables/iptables).
    pub udp_ports: Vec<String>,
    /// Full argv for Windows `winws2.exe` / `winws.exe` (retains `--wf-*`).
    pub windows_args: Vec<String>,
    /// Full argv for Linux `nfqws2` / `nfqws` (strips `--wf-*`; caller prepends `--qnum` & `--fwmark`).
    pub linux_args: Vec<String>,
    /// Named profiles discovered via `--name=...`.
    pub profile_names: Vec<String>,
    /// Number of filter profiles (`--new` segments + 1).
    pub profile_count: usize,
    /// Lua scripts referenced via `--lua-init=@...`.
    pub lua_files: Vec<String>,
    /// Hostlist / ipset files referenced by the strategy.
    pub list_files: Vec<String>,
}

impl ParsedStrategy {
    /// Returns the argv appropriate for the given platform.
    pub fn args_for(&self, platform: TargetPlatform) -> &[String] {
        match platform {
            TargetPlatform::Windows => &self.windows_args,
            TargetPlatform::Linux => &self.linux_args,
        }
    }

    /// Comma-separated TCP ports string (e.g. `80,443,2053,2083,2087,2096,8443`).
    pub fn tcp_ports_csv(&self) -> String {
        self.tcp_ports.join(",")
    }

    /// Comma-separated UDP ports string (e.g. `443,19294-19344,50000-50100`).
    pub fn udp_ports_csv(&self) -> String {
        self.udp_ports.join(",")
    }
}

/// Parse a `.bat` strategy file from disk.
pub fn parse_bat_file(path: &Path, ctx: &ParseContext) -> Result<ParsedStrategy> {
    let raw = std::fs::read_to_string(path)?;
    let filename = path
        .file_name()
        .and_then(|f| f.to_str())
        .unwrap_or("unknown.bat")
        .to_string();
    parse_bat_content(&filename, &raw, ctx)
}

/// Parse raw `.bat` strategy content into a [`ParsedStrategy`].
pub fn parse_bat_content(
    source_file: &str,
    raw_content: &str,
    ctx: &ParseContext,
) -> Result<ParsedStrategy> {
    // 1. Strip UTF-8 BOM and normalize CRLF -> LF
    let cleaned = raw_content
        .trim_start_matches('\u{feff}')
        .replace("\r\n", "\n")
        .replace('\r', "\n");

    // 2. Locate the winws2.exe / winws.exe command and join `^`-continued lines
    let (engine, raw_cmd_tail) = extract_command_tail(source_file, &cleaned)?;

    // 3. Expand variables (%BIN%, %LISTS%, %LUA%, %GameFilter*%, %YoutubeWS*%)
    let expanded_win = expand_variables(&raw_cmd_tail, ctx, TargetPlatform::Windows, engine);
    let expanded_linux = expand_variables(&raw_cmd_tail, ctx, TargetPlatform::Linux, engine);

    // 4. Tokenize Windows & Linux argument lists cleanly
    let mut windows_args = tokenize_bat_args(&expanded_win);
    let mut linux_raw_args = tokenize_bat_args(&expanded_linux);

    normalize_tokens(&mut windows_args);
    normalize_tokens(&mut linux_raw_args);

    // 5. Extract TCP/UDP ports from `--wf-*` flags and strip `--wf-*` for Linux
    let mut tcp_ports = Vec::new();
    let mut udp_ports = Vec::new();
    let mut linux_args = Vec::with_capacity(linux_raw_args.len());

    for arg in linux_raw_args {
        if let Some(val) = arg
            .strip_prefix("--wf-tcp-out=")
            .or_else(|| arg.strip_prefix("--wf-tcp="))
        {
            collect_ports(val, ctx.game_filter.tcp_enabled(), &mut tcp_ports);
            continue;
        }
        if let Some(val) = arg
            .strip_prefix("--wf-udp-out=")
            .or_else(|| arg.strip_prefix("--wf-udp="))
        {
            collect_ports(val, ctx.game_filter.udp_enabled(), &mut udp_ports);
            continue;
        }
        // Any other WinDivert-only flag (`--wf-tcp-in=`, `--wf-tcp-empty=`, `--wf-raw-part=`, etc.)
        if arg.starts_with("--wf-") {
            continue;
        }
        linux_args.push(arg);
    }

    // Fallback: if `--wf-*` wasn't present (rare custom file), collect ports from `--filter-tcp`/`--filter-udp`
    if tcp_ports.is_empty() && udp_ports.is_empty() {
        for arg in &linux_args {
            if let Some(val) = arg.strip_prefix("--filter-tcp=") {
                collect_ports(val, ctx.game_filter.tcp_enabled(), &mut tcp_ports);
            } else if let Some(val) = arg.strip_prefix("--filter-udp=") {
                collect_ports(val, ctx.game_filter.udp_enabled(), &mut udp_ports);
            }
        }
    }

    // Also strip dangling trailing `--new`
    while windows_args.last().map(|s| s.as_str()) == Some("--new") {
        windows_args.pop();
    }
    while linux_args.last().map(|s| s.as_str()) == Some("--new") {
        linux_args.pop();
    }

    if windows_args.is_empty() || linux_args.is_empty() {
        return Err(SuZapretError::StrategyParse {
            file: source_file.to_string(),
            reason: "после разбора не найдено аргументов запуска".to_string(),
        });
    }

    // 6. Extract metadata (profiles, lua scripts, lists)
    let mut profile_names = Vec::new();
    let mut lua_files = Vec::new();
    let mut list_files_set = BTreeSet::new();
    let mut profile_count: usize = 1;

    let inspect_args = match ctx.platform {
        TargetPlatform::Windows => &windows_args,
        TargetPlatform::Linux => &linux_args,
    };

    for arg in inspect_args {
        if arg == "--new" {
            profile_count += 1;
        } else if let Some(name) = arg.strip_prefix("--name=") {
            profile_names.push(name.to_string());
        } else if let Some(lua) = arg.strip_prefix("--lua-init=@") {
            lua_files.push(lua.to_string());
        } else if let Some(list) = arg
            .strip_prefix("--hostlist=")
            .or_else(|| arg.strip_prefix("--hostlist-exclude="))
            .or_else(|| arg.strip_prefix("--ipset="))
            .or_else(|| arg.strip_prefix("--ipset-exclude="))
        {
            list_files_set.insert(list.to_string());
        }
    }

    Ok(ParsedStrategy {
        source_file: source_file.to_string(),
        engine,
        tcp_ports,
        udp_ports,
        windows_args,
        linux_args,
        profile_names,
        profile_count,
        lua_files,
        list_files: list_files_set.into_iter().collect(),
    })
}

/// Finds the `winws2.exe` / `winws.exe` launch line and joins all `^`-continued lines.
fn extract_command_tail(source_file: &str, content: &str) -> Result<(Engine, String)> {
    let lines: Vec<&str> = content.lines().collect();
    let mut start_idx = None;
    let mut detected_engine = Engine::Zapret2;
    let mut first_tail = String::new();

    for (idx, raw_line) in lines.iter().enumerate() {
        let trimmed = raw_line.trim();
        if trimmed.is_empty() || trimmed.starts_with("::") || trimmed.to_ascii_lowercase().starts_with("rem ") {
            continue;
        }
        let lower = trimmed.to_ascii_lowercase();
        if let Some(pos) = lower.find("winws2.exe") {
            detected_engine = Engine::Zapret2;
            let after = &trimmed[pos + "winws2.exe".len()..];
            let after = after.strip_prefix('"').unwrap_or(after);
            first_tail = after.trim().to_string();
            start_idx = Some(idx);
            break;
        }
        if let Some(pos) = lower.find("winws.exe") {
            detected_engine = Engine::Zapret1;
            let after = &trimmed[pos + "winws.exe".len()..];
            let after = after.strip_prefix('"').unwrap_or(after);
            first_tail = after.trim().to_string();
            start_idx = Some(idx);
            break;
        }
    }

    let Some(mut idx) = start_idx else {
        return Err(SuZapretError::StrategyParse {
            file: source_file.to_string(),
            reason: "не найдена строка запуска winws2.exe или winws.exe".to_string(),
        });
    };

    let mut combined = String::new();
    let mut current = first_tail;

    loop {
        let trimmed_end = current.trim_end();
        let continues = trimmed_end.ends_with('^');
        let piece = if continues {
            trimmed_end.strip_suffix('^').unwrap_or(trimmed_end).trim()
        } else {
            trimmed_end.trim()
        };

        if !piece.is_empty() {
            if !combined.is_empty() {
                combined.push(' ');
            }
            combined.push_str(piece);
        }

        if !continues {
            break;
        }

        // Advance to the next non-empty, non-comment line (Flowseal uses blank lines between profiles)
        idx += 1;
        while idx < lines.len() {
            let next = lines[idx].trim();
            if next.is_empty() || next.starts_with("::") {
                idx += 1;
                continue;
            }
            break;
        }
        if idx >= lines.len() {
            break;
        }
        current = lines[idx].trim().to_string();
    }

    Ok((detected_engine, combined))
}

fn dir_with_trailing_sep(path: &Path, platform: TargetPlatform) -> String {
    let raw = path.to_string_lossy().to_string();
    let normalized = match platform {
        TargetPlatform::Windows => raw.replace('/', "\\"),
        TargetPlatform::Linux => raw.replace('\\', "/"),
    };
    let sep = match platform {
        TargetPlatform::Windows => '\\',
        TargetPlatform::Linux => '/',
    };
    if normalized.ends_with(sep) {
        normalized
    } else {
        format!("{normalized}{sep}")
    }
}

fn expand_variables(
    input: &str,
    ctx: &ParseContext,
    platform: TargetPlatform,
    engine: Engine,
) -> String {
    let bin_dir = dir_with_trailing_sep(&ctx.bin_dir, platform);
    let lists_dir = dir_with_trailing_sep(&ctx.lists_dir, platform);
    let lua_dir = dir_with_trailing_sep(&ctx.lua_dir, platform);

    let (yt_options, yt_profile) = if engine == Engine::Zapret2 {
        youtube_ws_expansion(ctx.youtube_ws, &lua_dir, platform)
    } else {
        (String::new(), String::new())
    };

    let gf_tcp = ctx.game_filter.resolved_tcp();
    let gf_udp = ctx.game_filter.resolved_udp();
    let gf_any = if ctx.game_filter.tcp_enabled() {
        gf_tcp
    } else if ctx.game_filter.udp_enabled() {
        gf_udp
    } else {
        GameFilterConfig::DUMMY_OFF_PORT
    };

    let mut out = input.to_string();
    // Replace YouTube WS macros first (they may contain paths)
    out = replace_ci(&out, "%YoutubeWSOptions%", &yt_options);
    out = replace_ci(&out, "%YoutubeWSProfile%", &yt_profile);

    // Replace directory macros
    out = replace_ci(&out, "%BIN%", &bin_dir);
    out = replace_ci(&out, "%LISTS%", &lists_dir);
    out = replace_ci(&out, "%LUA%", &lua_dir);

    // Replace GameFilter macros
    out = replace_ci(&out, "%GameFilterTCP%", gf_tcp);
    out = replace_ci(&out, "%GameFilterUDP%", gf_udp);
    out = replace_ci(&out, "%GameFilter%", gf_any);

    // Unescape Windows batch delayed-expansion escapes
    out = out.replace("^!", "!");

    out
}

fn youtube_ws_expansion(
    mode: YoutubeWsMode,
    lua_dir: &str,
    platform: TargetPlatform,
) -> (String, String) {
    let (actions, extra) = match mode {
        YoutubeWsMode::Disabled => return (String::new(), String::new()),
        YoutubeWsMode::WsFake => (
            "--lua-desync=fake:blob=gz:tcp_seq=-10000:tcp_ack=-66000:ip_id=zero:repeats=5 --lua-desync=multidisorder:pos=1,midsld:ip_id=zero",
            Some("--blob=gz:0x00000000"),
        ),
        YoutubeWsMode::WsDisorder => (
            "--lua-desync=multidisorder:pos=1,midsld-1:ip_id=zero",
            None,
        ),
        YoutubeWsMode::WsDisorder2 => (
            "--lua-desync=multidisorder:pos=1,sld+2,midsld+2,endhost-3:ip_id=zero",
            None,
        ),
    };

    let wssize_lua = format!("{lua_dir}wssize-retry.lua");
    let mut options = match platform {
        TargetPlatform::Windows => {
            format!("--wf-tcp-empty=1 --ipcache-hostname=1 --lua-init=@\"{wssize_lua}\"")
        }
        TargetPlatform::Linux => {
            format!("--ipcache-hostname=1 --lua-init=@\"{wssize_lua}\"")
        }
    };
    if let Some(ex) = extra {
        options.push(' ');
        options.push_str(ex);
    }

    let profile = format!(
        "--name=GooglevideoWS --filter-tcp=443 --hostlist-domains=googlevideo.com --payload=all --lua-desync=wssize_first_retry --lua-desync=wssize_fixer:wsize=1:scale=1 --payload=tls_client_hello {actions} --new"
    );

    (options, profile)
}

/// Case-insensitive string replacement (Windows batch env variables are case-insensitive).
fn replace_ci(haystack: &str, needle: &str, replacement: &str) -> String {
    let haystack_lower = haystack.to_ascii_lowercase();
    let needle_lower = needle.to_ascii_lowercase();
    let mut result = String::with_capacity(haystack.len());
    let mut last = 0;
    for (idx, _) in haystack_lower.match_indices(&needle_lower) {
        result.push_str(&haystack[last..idx]);
        result.push_str(replacement);
        last = idx + needle.len();
    }
    result.push_str(&haystack[last..]);
    result
}

/// Tokenizes a Windows batch command-line string into individual arguments,
/// supporting inline quotes like `--lua-init=@"/path with space/blobs.lua"` and `--name="Domain Quic"`.
fn tokenize_bat_args(input: &str) -> Vec<String> {
    let mut args = Vec::new();
    let mut current = String::new();
    let mut in_quotes = false;
    let mut has_token = false;

    for ch in input.chars() {
        match ch {
            '"' => {
                in_quotes = !in_quotes;
                has_token = true;
            }
            c if c.is_whitespace() && !in_quotes => {
                if has_token {
                    args.push(std::mem::take(&mut current));
                    has_token = false;
                }
            }
            c => {
                current.push(c);
                has_token = true;
            }
        }
    }

    if has_token {
        args.push(current);
    }

    args
}

/// Normalizes known upstream typos in `.bat` files.
fn normalize_tokens(args: &mut [String]) {
    for arg in args.iter_mut() {
        // Typo found in upstream `general_nix1.bat`: `-ipset-exclude=...` instead of `--ipset-exclude=...`
        if let Some(rest) = arg.strip_prefix("-ipset-exclude=") {
            *arg = format!("--ipset-exclude={rest}");
        } else if let Some(rest) = arg.strip_prefix("-hostlist-exclude=") {
            *arg = format!("--hostlist-exclude={rest}");
        }
    }
}

/// Splits comma-separated ports/ranges, deduplicates them preserving order, and strips
/// Flowseal's dummy port `12` when the corresponding GameFilter is disabled.
fn collect_ports(spec: &str, game_filter_enabled: bool, out: &mut Vec<String>) {
    for part in spec.split(',') {
        let p = part.trim();
        if p.is_empty() {
            continue;
        }
        if !game_filter_enabled && p == GameFilterConfig::DUMMY_OFF_PORT {
            continue;
        }
        if !out.iter().any(|existing| existing == p) {
            out.push(p.to_string());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::GameFilterMode;
    use std::path::PathBuf;

    fn test_ctx(platform: TargetPlatform) -> ParseContext {
        ParseContext {
            bin_dir: PathBuf::from("/opt/suzapret/assets/bin"),
            lists_dir: PathBuf::from("/opt/suzapret/assets/lists"),
            lua_dir: PathBuf::from("/opt/suzapret/assets/lua"),
            game_filter: GameFilterConfig::default(),
            youtube_ws: YoutubeWsMode::WsDisorder,
            platform,
        }
    }

    #[test]
    fn parses_all_bundled_bat_strategies() {
        let manifest_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
        let strategies_dir = manifest_dir.join("../../assets/strategies");
        assert!(strategies_dir.is_dir(), "assets/strategies must exist");

        let mut count = 0;
        for entry in std::fs::read_dir(&strategies_dir).unwrap() {
            let path = entry.unwrap().path();
            if path.extension().and_then(|e| e.to_str()) != Some("bat") {
                continue;
            }
            count += 1;

            let linux_parsed =
                parse_bat_file(&path, &test_ctx(TargetPlatform::Linux)).unwrap_or_else(|e| {
                    panic!("Failed to parse {:?} for Linux: {e}", path.file_name());
                });
            let win_parsed =
                parse_bat_file(&path, &test_ctx(TargetPlatform::Windows)).unwrap_or_else(|e| {
                    panic!("Failed to parse {:?} for Windows: {e}", path.file_name());
                });

            assert!(
                !linux_parsed.tcp_ports.is_empty() || !linux_parsed.udp_ports.is_empty(),
                "{:?} should have TCP or UDP ports",
                path.file_name()
            );
            assert!(
                linux_parsed.linux_args.iter().all(|a| !a.starts_with("--wf-")),
                "Linux args for {:?} must not contain --wf-*",
                path.file_name()
            );
            assert!(
                linux_parsed.linux_args.iter().all(|a| !a.contains('%')),
                "Unexpanded variable found in {:?}: {:?}",
                path.file_name(),
                linux_parsed.linux_args
            );
            assert!(
                win_parsed.windows_args.iter().all(|a| !a.contains('%')),
                "Unexpanded variable found in Windows args for {:?}",
                path.file_name()
            );
            assert!(
                linux_parsed.linux_args.last().map(|s| s.as_str()) != Some("--new"),
                "Trailing --new should be stripped in {:?}",
                path.file_name()
            );
            assert!(
                !linux_parsed.tcp_ports.contains(&"12".to_string()),
                "Dummy GameFilter port 12 should be excluded when GameFilter is off"
            );
        }

        assert_eq!(count, 27, "Expected all 27 bundled strategies to be tested");
    }

    #[test]
    fn expands_game_filter_and_youtube_ws_properly() {
        let manifest_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
        let general = manifest_dir.join("../../assets/strategies/general.bat");

        let mut ctx = test_ctx(TargetPlatform::Linux);
        ctx.game_filter.mode = GameFilterMode::All;
        ctx.youtube_ws = YoutubeWsMode::WsFake;

        let parsed = parse_bat_file(&general, &ctx).unwrap();
        assert_eq!(parsed.engine, Engine::Zapret2);
        assert!(parsed.tcp_ports.contains(&"1024-65535".to_string()));
        assert!(parsed.udp_ports.contains(&"1024-65535".to_string()));
        assert!(parsed.linux_args.contains(&"--blob=gz:0x00000000".to_string()));
        assert!(parsed.profile_names.contains(&"GooglevideoWS".to_string()));
        assert!(parsed
            .lua_files
            .iter()
            .any(|f| f.ends_with("wssize-retry.lua")));
    }

    #[test]
    fn handles_zapret1_legacy_strategies_and_typo_fix() {
        let manifest_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
        let nix1 = manifest_dir.join("../../assets/strategies/general_nix1.bat");

        let parsed = parse_bat_file(&nix1, &test_ctx(TargetPlatform::Linux)).unwrap();
        assert_eq!(parsed.engine, Engine::Zapret1);
        assert!(parsed
            .linux_args
            .iter()
            .all(|a| !a.starts_with("-ipset-exclude=")));
        assert!(parsed
            .linux_args
            .iter()
            .any(|a| a.starts_with("--ipset-exclude=")));
    }
}

// Copyright (c) 2026 KRM Tech Software

use crate::config::IpsetMode;
use crate::error::{Result, SuZapretError};
use crate::paths::AppPaths;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::path::Path;

const IPSET_NONE_SENTINEL: &str = "203.0.113.113/32";

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ListFileInfo {
    pub name: String,
    pub editable: bool,
    pub description: String,
    pub entry_count: usize,
    pub content: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FakeBlobInfo {
    pub name: String,
    pub file: String,
    pub size_bytes: u64,
    pub sha256: String,
    pub is_active_discord: bool,
    pub is_active_game: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ActiveFakeSlot {
    DiscordUdp,
    GameUdp,
}

impl ActiveFakeSlot {
    pub fn filename(&self) -> &'static str {
        match self {
            Self::DiscordUdp => "ACTIVE_DISCORD_UDP.bin",
            Self::GameUdp => "ACTIVE_GAME_UDP.bin",
        }
    }
}

/// Detect current IPSet mode from `lists/ipset-all.txt` (compatible with Flowseal).
pub fn detect_ipset_mode(paths: &AppPaths) -> IpsetMode {
    let ipset_file = paths.lists_dir().join("ipset-all.txt");
    let Ok(raw) = std::fs::read_to_string(&ipset_file) else {
        return IpsetMode::None;
    };
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        IpsetMode::Any
    } else if trimmed == IPSET_NONE_SENTINEL {
        IpsetMode::None
    } else {
        IpsetMode::Loaded
    }
}

/// Switch IPSet filter mode (`loaded` / `any` / `none`), automatically backing up `ipset-all.txt`.
pub fn set_ipset_mode(paths: &AppPaths, mode: IpsetMode) -> Result<IpsetMode> {
    let lists_dir = paths.lists_dir();
    std::fs::create_dir_all(&lists_dir)?;

    let ipset_file = lists_dir.join("ipset-all.txt");
    let backup_file = lists_dir.join("ipset-all.txt.backup");

    // Preserve real ipset list into backup if currently loaded
    if detect_ipset_mode(paths) == IpsetMode::Loaded && ipset_file.is_file() {
        std::fs::copy(&ipset_file, &backup_file)?;
    }

    match mode {
        IpsetMode::Any => {
            std::fs::write(&ipset_file, "")?;
        }
        IpsetMode::None => {
            std::fs::write(&ipset_file, format!("{IPSET_NONE_SENTINEL}\n"))?;
        }
        IpsetMode::Loaded => {
            if backup_file.is_file() {
                std::fs::copy(&backup_file, &ipset_file)?;
            } else if !ipset_file.is_file() {
                return Err(SuZapretError::Download(
                    "резервная копия ipset-all.txt.backup не найдена — выполните обновление списков"
                        .to_string(),
                ));
            }
        }
    }

    Ok(detect_ipset_mode(paths))
}

/// Return all domain/IP list files with metadata and content.
pub fn list_all_lists(paths: &AppPaths) -> Result<Vec<ListFileInfo>> {
    paths.ensure_user_list_stubs()?;
    let lists_dir = paths.lists_dir();

    let specs = [
        (
            "list-general-user.txt",
            true,
            "Пользовательские домены для обхода (по одному на строку)",
        ),
        (
            "list-exclude-user.txt",
            true,
            "Пользовательские домены-исключения (не пропускать через обход)",
        ),
        (
            "ipset-exclude-user.txt",
            true,
            "Пользовательские IP/подсети-исключения (CIDR)",
        ),
        (
            "list-general.txt",
            false,
            "Встроенный список доменов (Discord, Twitch, сервисы)",
        ),
        (
            "list-google.txt",
            false,
            "Встроенный список доменов YouTube / Google",
        ),
        (
            "list-exclude.txt",
            false,
            "Встроенные исключения доменов",
        ),
        (
            "ipset-all.txt",
            false,
            "Список IP/подсетей для обхода (зависит от режима IPSet)",
        ),
        (
            "ipset-exclude.txt",
            false,
            "Встроенные исключения IP/подсетей",
        ),
    ];

    let mut result = Vec::with_capacity(specs.len());
    for (name, editable, desc) in specs {
        let path = lists_dir.join(name);
        let content = std::fs::read_to_string(&path).unwrap_or_default();
        let entry_count = content
            .lines()
            .map(str::trim)
            .filter(|l| !l.is_empty() && !l.starts_with('#'))
            .count();

        result.push(ListFileInfo {
            name: name.to_string(),
            editable,
            description: desc.to_string(),
            entry_count,
            content,
        });
    }

    Ok(result)
}

/// Save content of a user-editable list file and sync it to both `user_lists_dir` and `lists_dir`.
pub fn save_user_list(paths: &AppPaths, name: &str, content: &str) -> Result<()> {
    let allowed = [
        "list-general-user.txt",
        "list-exclude-user.txt",
        "ipset-exclude-user.txt",
    ];
    if !allowed.contains(&name) {
        return Err(SuZapretError::Unsupported(format!(
            "файл '{name}' доступен только для чтения; редактируйте *-user.txt"
        )));
    }

    std::fs::create_dir_all(&paths.user_lists_dir)?;
    std::fs::create_dir_all(paths.lists_dir())?;

    let normalized = content.replace("\r\n", "\n");
    std::fs::write(paths.user_lists_dir.join(name), &normalized)?;
    std::fs::write(paths.lists_dir().join(name), &normalized)?;
    Ok(())
}

/// List available `.bin` fake payloads and detect which ones are currently active.
pub fn list_fake_blobs(paths: &AppPaths) -> Result<Vec<FakeBlobInfo>> {
    let bin_dir = paths.fake_bins_dir();
    if !bin_dir.is_dir() {
        return Ok(Vec::new());
    }

    let discord_hash = sha256_file(&bin_dir.join(ActiveFakeSlot::DiscordUdp.filename())).ok();
    let game_hash = sha256_file(&bin_dir.join(ActiveFakeSlot::GameUdp.filename())).ok();

    let mut blobs = Vec::new();
    for entry in std::fs::read_dir(&bin_dir)?.flatten() {
        let path = entry.path();
        if !path.is_file() {
            continue;
        }
        if path.extension().and_then(|e| e.to_str()) != Some("bin") {
            continue;
        }
        let Some(file) = path.file_name().and_then(|f| f.to_str()) else {
            continue;
        };
        if file.starts_with("ACTIVE_") {
            continue;
        }
        let hash = sha256_file(&path)?;
        let size_bytes = entry.metadata()?.len();
        let name = file.strip_suffix(".bin").unwrap_or(file).to_string();

        blobs.push(FakeBlobInfo {
            name,
            file: file.to_string(),
            size_bytes,
            is_active_discord: discord_hash.as_deref() == Some(hash.as_str()),
            is_active_game: game_hash.as_deref() == Some(hash.as_str()),
            sha256: hash,
        });
    }

    blobs.sort_by(|a, b| a.name.cmp(&b.name));
    Ok(blobs)
}

/// Replace `ACTIVE_DISCORD_UDP.bin` or `ACTIVE_GAME_UDP.bin` with a chosen `.bin` payload.
pub fn set_active_fake(paths: &AppPaths, slot: ActiveFakeSlot, source_file: &str) -> Result<()> {
    let bin_dir = paths.fake_bins_dir();
    let filename = if source_file.ends_with(".bin") {
        source_file.to_string()
    } else {
        format!("{source_file}.bin")
    };
    let src = bin_dir.join(&filename);
    if !src.is_file() {
        return Err(SuZapretError::StrategyNotFound(format!(
            "файл фейка '{filename}' не найден"
        )));
    }
    let dst = bin_dir.join(slot.filename());
    std::fs::copy(src, dst)?;
    Ok(())
}

pub fn sha256_file(path: &Path) -> Result<String> {
    let bytes = std::fs::read(path)?;
    let mut hasher = Sha256::new();
    hasher.update(&bytes);
    Ok(hex::encode(hasher.finalize()))
}

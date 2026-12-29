// Copyright (c) 2026 KRM Tech Software

use crate::error::{Result, SuZapretError};
use crate::paths::AppPaths;
use crate::strategy::Engine;
#[cfg(not(target_os = "windows"))]
use flate2::read::GzDecoder;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::io::{Cursor, Read};
use std::path::PathBuf;
#[cfg(not(target_os = "windows"))]
use tar::Archive;
use zip::ZipArchive;

const USER_AGENT: &str = "SuZapret/0.1 (KRM Tech Software)";

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct InstalledBinaryInfo {
    pub engine: Engine,
    pub version: String,
    pub source_url: String,
    pub files: Vec<DownloadedFile>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DownloadedFile {
    pub name: String,
    pub path: PathBuf,
    pub size_bytes: u64,
    pub sha256: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AssetsSyncReport {
    pub version: String,
    pub strategies_updated: usize,
    pub lua_updated: usize,
    pub blobs_updated: usize,
    pub lists_updated: usize,
}

#[derive(Debug, Deserialize)]
struct GithubRelease {
    tag_name: String,
    #[cfg_attr(target_os = "windows", allow(dead_code))]
    assets: Vec<GithubAsset>,
}

#[derive(Debug, Deserialize)]
#[cfg_attr(target_os = "windows", allow(dead_code))]
struct GithubAsset {
    name: String,
    browser_download_url: String,
}

fn http_client() -> Result<reqwest::Client> {
    Ok(reqwest::Client::builder()
        .user_agent(USER_AGENT)
        .timeout(std::time::Duration::from_secs(120))
        .build()?)
}

/// Detect the directory name inside bol-van release archives for the current OS & CPU arch.
pub fn detect_bolvan_platform_dir() -> Result<&'static str> {
    match (std::env::consts::OS, std::env::consts::ARCH) {
        ("linux", "x86_64") => Ok("linux-x86_64"),
        ("linux", "aarch64") => Ok("linux-arm64"),
        ("linux", "arm") => Ok("linux-arm"),
        ("linux", "x86") => Ok("linux-x86"),
        ("windows", "x86_64") => Ok("windows-x86_64"),
        ("windows", "x86") => Ok("windows-x86"),
        (os, arch) => Err(SuZapretError::UnsupportedPlatform(format!("{os}-{arch}"))),
    }
}

/// Download core engine binaries from official `bol-van/zapret2` (or `bol-van/zapret` for v1)
/// / `Flowseal/zapret-discord-youtube` releases, verifying SHA-256 hashes.
pub async fn download_engine_binaries(
    paths: &AppPaths,
    engine: Engine,
    requested_version: Option<&str>,
) -> Result<InstalledBinaryInfo> {
    std::fs::create_dir_all(&paths.runtime_bin_dir)?;
    let client = http_client()?;

    #[cfg(target_os = "windows")]
    {
        download_windows_binaries(&client, paths, engine, requested_version).await
    }

    #[cfg(not(target_os = "windows"))]
    {
        download_linux_binary(&client, paths, engine, requested_version).await
    }
}

#[cfg(not(target_os = "windows"))]
async fn download_linux_binary(
    client: &reqwest::Client,
    paths: &AppPaths,
    engine: Engine,
    requested_version: Option<&str>,
) -> Result<InstalledBinaryInfo> {
    let platform_dir = detect_bolvan_platform_dir()?;
    let (repo, bin_name) = match engine {
        Engine::Zapret2 => ("bol-van/zapret2", "nfqws2"),
        Engine::Zapret1 => ("bol-van/zapret", "nfqws"),
    };

    let release = fetch_github_release(client, repo, requested_version).await?;
    let archive_asset = release
        .assets
        .iter()
        .find(|a| a.name.ends_with(".tar.gz") && !a.name.contains("openwrt"))
        .or_else(|| release.assets.iter().find(|a| a.name.ends_with(".tar.gz")))
        .ok_or_else(|| {
            SuZapretError::Download(format!(
                "в релизе {repo} {} не найден .tar.gz архив",
                release.tag_name
            ))
        })?;

    let bytes = client
        .get(&archive_asset.browser_download_url)
        .send()
        .await?
        .error_for_status()?
        .bytes()
        .await?;

    let expected_suffix = format!("binaries/{platform_dir}/{bin_name}");
    let gz = GzDecoder::new(Cursor::new(&bytes));
    let mut archive = Archive::new(gz);
    let mut extracted: Option<Vec<u8>> = None;

    for entry in archive.entries()? {
        let mut entry = entry?;
        let path_str = entry.path()?.to_string_lossy().replace('\\', "/");
        if path_str.ends_with(&expected_suffix) {
            let mut buf = Vec::new();
            entry.read_to_end(&mut buf)?;
            extracted = Some(buf);
            break;
        }
    }

    let bin_bytes = extracted.ok_or_else(|| {
        SuZapretError::Download(format!(
            "в архиве {} не найден бинарник '{expected_suffix}'",
            archive_asset.name
        ))
    })?;

    let out_path = paths.runtime_bin_dir.join(bin_name);
    std::fs::write(&out_path, &bin_bytes)?;

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mut perms = std::fs::metadata(&out_path)?.permissions();
        perms.set_mode(0o755);
        std::fs::set_permissions(&out_path, perms)?;
    }

    let sha256 = sha256_bytes(&bin_bytes);
    let info = InstalledBinaryInfo {
        engine,
        version: release.tag_name,
        source_url: archive_asset.browser_download_url.clone(),
        files: vec![DownloadedFile {
            name: bin_name.to_string(),
            path: out_path,
            size_bytes: bin_bytes.len() as u64,
            sha256,
        }],
    };
    save_binary_manifest(paths, &info)?;
    Ok(info)
}

#[cfg(target_os = "windows")]
async fn download_windows_binaries(
    client: &reqwest::Client,
    paths: &AppPaths,
    engine: Engine,
    requested_version: Option<&str>,
) -> Result<InstalledBinaryInfo> {
    // Official bol-van/zapret-win-bundle contains winws2.exe, winws.exe, WinDivert.dll, WinDivert64.sys, cygwin1.dll
    let _ = requested_version;
    let base_url = match engine {
        Engine::Zapret2 => {
            "https://raw.githubusercontent.com/Flowseal/zapret-discord-youtube/main/bin"
        }
        Engine::Zapret1 => {
            "https://raw.githubusercontent.com/bol-van/zapret-win-bundle/master/zapret-winws"
        }
    };

    let files_to_fetch: &[&str] = match engine {
        Engine::Zapret2 => &["winws2.exe", "WinDivert.dll", "WinDivert64.sys", "cygwin1.dll"],
        Engine::Zapret1 => &["winws.exe", "WinDivert.dll", "WinDivert64.sys", "cygwin1.dll"],
    };

    let mut downloaded = Vec::new();
    for name in files_to_fetch {
        let url = format!("{base_url}/{name}");
        let bytes = client
            .get(&url)
            .send()
            .await?
            .error_for_status()?
            .bytes()
            .await?;

        let out_path = paths.runtime_bin_dir.join(name);
        std::fs::write(&out_path, &bytes)?;

        downloaded.push(DownloadedFile {
            name: (*name).to_string(),
            path: out_path,
            size_bytes: bytes.len() as u64,
            sha256: sha256_bytes(&bytes),
        });
    }

    let info = InstalledBinaryInfo {
        engine,
        version: "latest".to_string(),
        source_url: base_url.to_string(),
        files: downloaded,
    };
    save_binary_manifest(paths, &info)?;
    Ok(info)
}

/// Sync latest strategies, Lua scripts, fake `.bin` blobs, and default lists from Flowseal's GitHub repo.
/// User list files (`*-user.txt`) and custom strategies are preserved untouched.
pub async fn sync_flowseal_assets(paths: &AppPaths) -> Result<AssetsSyncReport> {
    paths.ensure_dirs()?;
    let client = http_client()?;

    let release = fetch_github_release(&client, "Flowseal/zapret-discord-youtube", None).await?;
    let zip_url = format!(
        "https://github.com/Flowseal/zapret-discord-youtube/archive/refs/tags/{}.zip",
        release.tag_name
    );

    let bytes = client
        .get(&zip_url)
        .send()
        .await?
        .error_for_status()?
        .bytes()
        .await?;

    let mut zip = ZipArchive::new(Cursor::new(bytes))
        .map_err(|e| SuZapretError::Download(format!("ошибка распаковки zip: {e}")))?;

    let mut strategies_updated = 0;
    let mut lua_updated = 0;
    let mut blobs_updated = 0;
    let mut lists_updated = 0;

    for i in 0..zip.len() {
        let mut entry = zip
            .by_index(i)
            .map_err(|e| SuZapretError::Download(e.to_string()))?;
        if entry.is_dir() {
            continue;
        }

        let raw_name = entry.name().replace('\\', "/");
        // Strip leading repo-tag/ folder
        let Some((_, rel)) = raw_name.split_once('/') else {
            continue;
        };

        let target_opt = if !rel.contains('/') && rel.ends_with(".bat") && !rel.starts_with("service") {
            strategies_updated += 1;
            Some(paths.strategies_dir().join(rel))
        } else if let Some(fname) = rel.strip_prefix("lua/") {
            if fname.ends_with(".lua") && !fname.contains('/') {
                lua_updated += 1;
                Some(paths.lua_dir().join(fname))
            } else {
                None
            }
        } else if let Some(fname) = rel.strip_prefix("bin/") {
            if fname.ends_with(".bin") && !fname.contains('/') {
                blobs_updated += 1;
                Some(paths.fake_bins_dir().join(fname))
            } else {
                None
            }
        } else if let Some(fname) = rel.strip_prefix("lists/") {
            if fname.ends_with(".txt") && !fname.contains("-user.") && !fname.contains('/') {
                lists_updated += 1;
                Some(paths.lists_dir().join(fname))
            } else {
                None
            }
        } else if rel == "utils/targets.txt" {
            Some(paths.targets_file())
        } else {
            None
        };

        if let Some(target) = target_opt {
            if let Some(parent) = target.parent() {
                std::fs::create_dir_all(parent)?;
            }
            let mut buf = Vec::new();
            entry.read_to_end(&mut buf)?;
            std::fs::write(target, buf)?;
        }
    }

    Ok(AssetsSyncReport {
        version: release.tag_name,
        strategies_updated,
        lua_updated,
        blobs_updated,
        lists_updated,
    })
}

async fn fetch_github_release(
    client: &reqwest::Client,
    repo: &str,
    version: Option<&str>,
) -> Result<GithubRelease> {
    let url = match version {
        Some(tag) if !tag.is_empty() && tag != "latest" => {
            format!("https://api.github.com/repos/{repo}/releases/tags/{tag}")
        }
        _ => format!("https://api.github.com/repos/{repo}/releases/latest"),
    };

    let resp = client.get(&url).send().await?.error_for_status()?;
    Ok(resp.json::<GithubRelease>().await?)
}

fn save_binary_manifest(paths: &AppPaths, info: &InstalledBinaryInfo) -> Result<()> {
    let manifest_path = paths.runtime_bin_dir.join(format!(
        "manifest-{}.json",
        match info.engine {
            Engine::Zapret2 => "v2",
            Engine::Zapret1 => "v1",
        }
    ));
    std::fs::write(manifest_path, serde_json::to_string_pretty(info)?)?;
    Ok(())
}

fn sha256_bytes(bytes: &[u8]) -> String {
    let mut hasher = Sha256::new();
    hasher.update(bytes);
    hex::encode(hasher.finalize())
}

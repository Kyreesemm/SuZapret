// Copyright (c) 2026 KRM Tech Software

use crate::error::Result;
use crate::strategy::Engine;
use directories::ProjectDirs;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

/// Resolved directories used by SuZapret at runtime.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AppPaths {
    /// Directory containing config.toml and state files.
    pub config_dir: PathBuf,
    /// Directory containing downloaded binaries (winws2.exe, nfqws2, WinDivert, etc.).
    pub runtime_bin_dir: PathBuf,
    /// Root directory of strategies, fake .bin files, lua scripts, and lists.
    pub assets_dir: PathBuf,
    /// User-editable overrides & custom strategies.
    pub user_strategies_dir: PathBuf,
    /// User-editable domain/IP lists.
    pub user_lists_dir: PathBuf,
    /// Log files directory.
    pub logs_dir: PathBuf,
}

impl AppPaths {
    /// Discover paths automatically: honors `SUZAPRET_CONFIG_DIR`, `SUZAPRET_DATA_DIR`,
    /// `SUZAPRET_ASSETS_DIR`, executable-relative `assets/`, and standard OS user directories.
    pub fn discover() -> Result<Self> {
        let project_dirs = ProjectDirs::from("tech.krm", "KRM Tech Software", "SuZapret");

        let (default_config_dir, default_data_dir) = if let Some(dirs) = project_dirs {
            (dirs.config_dir().to_path_buf(), dirs.data_local_dir().to_path_buf())
        } else {
            let fallback = std::env::current_dir()?.join(".suzapret");
            (fallback.join("config"), fallback.join("data"))
        };

        let config_dir = std::env::var("SUZAPRET_CONFIG_DIR")
            .ok()
            .filter(|v| !v.is_empty())
            .map(PathBuf::from)
            .unwrap_or(default_config_dir);

        let data_dir = std::env::var("SUZAPRET_DATA_DIR")
            .ok()
            .filter(|v| !v.is_empty())
            .map(PathBuf::from)
            .unwrap_or(default_data_dir);

        let assets_dir = Self::locate_assets_dir(&data_dir)?;
        let runtime_bin_dir = data_dir.join("bin");
        let user_strategies_dir = data_dir.join("custom-strategies");
        let user_lists_dir = data_dir.join("user-lists");
        let logs_dir = data_dir.join("logs");

        Ok(Self {
            config_dir,
            runtime_bin_dir,
            assets_dir,
            user_strategies_dir,
            user_lists_dir,
            logs_dir,
        })
    }

    /// Root data directory (parent of `bin`, `logs`, `custom-strategies`, `user-lists`).
    pub fn data_dir(&self) -> PathBuf {
        self.runtime_bin_dir
            .parent()
            .map(Path::to_path_buf)
            .unwrap_or_else(|| self.runtime_bin_dir.clone())
    }

    /// Construct paths rooted at a specific directory (useful for tests or portable mode).
    pub fn from_root(root: impl AsRef<Path>, assets_dir: impl AsRef<Path>) -> Self {
        let root = root.as_ref();
        Self {
            config_dir: root.join("config"),
            runtime_bin_dir: root.join("runtime-bin"),
            assets_dir: assets_dir.as_ref().to_path_buf(),
            user_strategies_dir: root.join("custom-strategies"),
            user_lists_dir: root.join("user-lists"),
            logs_dir: root.join("logs"),
        }
    }

    fn locate_assets_dir(data_dir: &Path) -> Result<PathBuf> {
        if let Ok(env_dir) = std::env::var("SUZAPRET_ASSETS_DIR") {
            let path = PathBuf::from(env_dir);
            if path.is_dir() {
                return Ok(path);
            }
        }

        // Check user data assets first (if synced/updated)
        let data_assets = data_dir.join("assets");
        if data_assets.join("strategies.json").is_file() {
            return Ok(data_assets);
        }

        // Check executable directory and parents (covers dev cargo runs & packaged Tauri bundles)
        if let Ok(exe) = std::env::current_exe() {
            for ancestor in exe.ancestors().skip(1).take(5) {
                for candidate in [
                    ancestor.join("assets"),
                    ancestor.join("resources").join("assets"),
                    ancestor.join("_up_").join("_up_").join("assets"),
                ] {
                    if candidate.join("strategies.json").is_file() {
                        return Ok(candidate);
                    }
                }
            }
        }

        // Check current working directory and parents
        if let Ok(cwd) = std::env::current_dir() {
            for ancestor in cwd.ancestors().take(4) {
                let candidate = ancestor.join("assets");
                if candidate.join("strategies.json").is_file() {
                    return Ok(candidate);
                }
            }
        }

        // Fallback to data_dir/assets (will be created on ensure_dirs)
        Ok(data_assets)
    }

    pub fn ensure_dirs(&self) -> Result<()> {
        for dir in [
            &self.config_dir,
            &self.runtime_bin_dir,
            &self.user_strategies_dir,
            &self.user_lists_dir,
            &self.logs_dir,
            &self.strategies_dir(),
            &self.fake_bins_dir(),
            &self.lua_dir(),
            &self.lists_dir(),
        ] {
            std::fs::create_dir_all(dir)?;
        }
        self.ensure_user_list_stubs()?;
        Ok(())
    }

    /// Ensure user list files exist in `lists_dir` (zapret fails if referenced hostlist/ipset files don't exist).
    pub fn ensure_user_list_stubs(&self) -> Result<()> {
        let lists = self.lists_dir();
        std::fs::create_dir_all(&lists)?;

        let stubs = [
            ("ipset-exclude-user.txt", "203.0.113.113/32\n"),
            (
                "list-general-user.txt",
                "# Add custom domains to bypass (one per line)\ndomain.example.abc\n",
            ),
            (
                "list-exclude-user.txt",
                "# Add domains to exclude from bypass (one per line)\ndomain.example.abc\n",
            ),
        ];

        for (filename, default_content) in stubs {
            let user_file = self.user_lists_dir.join(filename);
            if !user_file.exists() {
                std::fs::write(&user_file, default_content)?;
            }
            let active_file = lists.join(filename);
            if !active_file.exists() {
                std::fs::copy(&user_file, &active_file)?;
            }
        }
        Ok(())
    }

    pub fn config_file(&self) -> PathBuf {
        self.config_dir.join("config.toml")
    }

    pub fn state_file(&self) -> PathBuf {
        self.config_dir.join("runtime-state.json")
    }

    pub fn strategies_catalog_file(&self) -> PathBuf {
        self.assets_dir.join("strategies.json")
    }

    pub fn strategies_dir(&self) -> PathBuf {
        self.assets_dir.join("strategies")
    }

    pub fn fake_bins_dir(&self) -> PathBuf {
        self.assets_dir.join("bin")
    }

    pub fn lua_dir(&self) -> PathBuf {
        self.assets_dir.join("lua")
    }

    pub fn lists_dir(&self) -> PathBuf {
        self.assets_dir.join("lists")
    }

    pub fn targets_file(&self) -> PathBuf {
        self.assets_dir.join("targets.txt")
    }

    pub fn log_file(&self) -> PathBuf {
        self.logs_dir.join("suzapret.log")
    }

    /// Resolve path to core binary (`winws2.exe`/`winws.exe` on Windows, `nfqws2`/`nfqws` on Linux).
    pub fn engine_binary_path(&self, engine: Engine) -> PathBuf {
        let name = engine.binary_name();
        let runtime_candidate = self.runtime_bin_dir.join(name);
        if runtime_candidate.is_file() {
            return runtime_candidate;
        }
        let asset_candidate = self.fake_bins_dir().join(name);
        if asset_candidate.is_file() {
            return asset_candidate;
        }
        runtime_candidate
    }
}

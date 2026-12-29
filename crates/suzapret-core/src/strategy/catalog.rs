// Copyright (c) 2026 KRM Tech Software

use crate::error::{Result, SuZapretError};
use crate::paths::AppPaths;
use crate::strategy::Engine;
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "kebab-case")]
pub enum StrategySource {
    #[default]
    Flowseal,
    LinuxCustom,
    User,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct UpstreamInfo {
    pub flowseal_repo: String,
    pub flowseal_version: String,
    pub zapret2_repo: String,
    pub zapret1_repo: String,
    pub zapret1_recommended_version: String,
    pub linux_custom_repo: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StrategyEntry {
    pub id: String,
    /// Original `.bat` filename (e.g. `"general (ALT).bat"`).
    pub file: String,
    /// Human-readable display name shown in GUI/CLI.
    pub name: String,
    /// Compact label for tray/tables.
    pub short_name: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub engine: Engine,
    #[serde(default)]
    pub source: StrategySource,
    #[serde(default = "default_category")]
    pub category: String,
    #[serde(default)]
    pub tags: Vec<String>,
    #[serde(default)]
    pub recommended: bool,
    #[serde(default = "default_order")]
    pub order: u32,
    #[serde(default = "default_true")]
    pub supports_game_filter: bool,
    #[serde(default = "default_true")]
    pub supports_youtube_ws: bool,
    #[serde(default = "default_true")]
    pub autotune_enabled: bool,
    /// Resolved full path on disk (computed at load time, not persisted to JSON).
    #[serde(skip)]
    pub path: PathBuf,
    /// Whether the `.bat` file actually exists on disk.
    #[serde(skip)]
    pub available: bool,
}

fn default_category() -> String {
    "custom".to_string()
}

fn default_order() -> u32 {
    1000
}

fn default_true() -> bool {
    true
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StrategyCatalog {
    #[serde(default = "default_schema_version")]
    pub schema_version: u32,
    #[serde(default)]
    pub upstream: UpstreamInfo,
    #[serde(default)]
    pub strategies: Vec<StrategyEntry>,
}

fn default_schema_version() -> u32 {
    1
}

impl Default for StrategyCatalog {
    fn default() -> Self {
        Self {
            schema_version: 1,
            upstream: UpstreamInfo::default(),
            strategies: Vec::new(),
        }
    }
}

impl StrategyCatalog {
    /// Load `strategies.json` and merge with all `.bat` files found in `assets/strategies`
    /// and `user_strategies_dir`.
    pub fn load(paths: &AppPaths) -> Result<Self> {
        let catalog_file = paths.strategies_catalog_file();
        let mut catalog: StrategyCatalog = if catalog_file.is_file() {
            let raw = std::fs::read_to_string(&catalog_file)?;
            serde_json::from_str(&raw)?
        } else {
            StrategyCatalog::default()
        };

        // Discover all `.bat` files on disk (user strategies override bundled ones with the same filename)
        let mut discovered: HashMap<String, (PathBuf, StrategySource)> = HashMap::new();

        for (dir, source) in [
            (paths.strategies_dir(), StrategySource::Flowseal),
            (paths.user_strategies_dir.clone(), StrategySource::User),
        ] {
            if let Ok(entries) = std::fs::read_dir(&dir) {
                for entry in entries.flatten() {
                    let path = entry.path();
                    if !path.is_file() {
                        continue;
                    }
                    let Some(ext) = path.extension().and_then(|e| e.to_str()) else {
                        continue;
                    };
                    if !ext.eq_ignore_ascii_case("bat") {
                        continue;
                    }
                    let Some(filename) = path.file_name().and_then(|f| f.to_str()) else {
                        continue;
                    };
                    if filename.to_ascii_lowercase().starts_with("service") {
                        continue;
                    }
                    discovered.insert(filename.to_string(), (path, source.clone()));
                }
            }
        }

        // Attach disk paths to entries from strategies.json
        let mut seen_files: HashSet<String> = HashSet::new();
        for entry in &mut catalog.strategies {
            seen_files.insert(entry.file.clone());
            if let Some((path, src)) = discovered.get(&entry.file) {
                entry.path = path.clone();
                entry.available = true;
                if *src == StrategySource::User {
                    entry.source = StrategySource::User;
                }
            } else {
                entry.available = false;
            }
        }

        // Add any newly discovered `.bat` files not yet listed in strategies.json
        let mut next_order = catalog
            .strategies
            .iter()
            .map(|s| s.order)
            .max()
            .unwrap_or(100)
            + 1;

        let mut extra_files: Vec<_> = discovered
            .into_iter()
            .filter(|(name, _)| !seen_files.contains(name))
            .collect();
        extra_files.sort_by(|a, b| a.0.cmp(&b.0));

        for (filename, (path, source)) in extra_files {
            let engine = detect_engine_quick(&path).unwrap_or(Engine::Zapret2);
            let stem = filename
                .strip_suffix(".bat")
                .or_else(|| filename.strip_suffix(".BAT"))
                .unwrap_or(&filename);
            let id = slugify(stem);
            let pretty = prettify_stem(stem);

            catalog.strategies.push(StrategyEntry {
                id,
                file: filename,
                name: pretty.clone(),
                short_name: pretty,
                description: match source {
                    StrategySource::User => "Пользовательская стратегия (.bat)".to_string(),
                    _ => "Автоматически обнаруженная стратегия (.bat)".to_string(),
                },
                engine,
                source,
                category: "custom".to_string(),
                tags: vec!["auto-discovered".to_string()],
                recommended: false,
                order: next_order,
                supports_game_filter: true,
                supports_youtube_ws: engine == Engine::Zapret2,
                autotune_enabled: true,
                path,
                available: true,
            });
            next_order += 1;
        }

        catalog
            .strategies
            .sort_by(|a, b| a.order.cmp(&b.order).then_with(|| a.name.cmp(&b.name)));

        Ok(catalog)
    }

    /// Persist `strategies.json` back to disk (useful when user edits display names or imports presets).
    pub fn save(&self, paths: &AppPaths) -> Result<()> {
        if let Some(parent) = paths.strategies_catalog_file().parent() {
            std::fs::create_dir_all(parent)?;
        }
        let json = serde_json::to_string_pretty(self)?;
        std::fs::write(paths.strategies_catalog_file(), json)?;
        Ok(())
    }

    /// Find strategy by `id`, exact filename, short_name, or case-insensitive stem match.
    pub fn find(&self, query: &str) -> Result<&StrategyEntry> {
        let q = query.trim();
        let q_lower = q.to_ascii_lowercase();
        let q_stem = q_lower.strip_suffix(".bat").unwrap_or(&q_lower);

        // 1. Exact ID or exact filename
        if let Some(found) = self
            .strategies
            .iter()
            .find(|s| s.id.eq_ignore_ascii_case(q) || s.file.eq_ignore_ascii_case(q))
        {
            return Ok(found);
        }

        // 2. Short name or filename stem
        if let Some(found) = self.strategies.iter().find(|s| {
            let file_stem = s
                .file
                .to_ascii_lowercase()
                .strip_suffix(".bat")
                .unwrap_or(&s.file.to_ascii_lowercase())
                .to_string();
            s.short_name.eq_ignore_ascii_case(q)
                || file_stem == q_stem
                || s.name.eq_ignore_ascii_case(q)
        }) {
            return Ok(found);
        }

        Err(SuZapretError::StrategyNotFound(query.to_string()))
    }

    /// Update custom metadata for a strategy entry by ID or filename.
    pub fn rename_strategy(
        &mut self,
        query: &str,
        new_name: String,
        new_short_name: Option<String>,
        new_description: Option<String>,
    ) -> Result<&StrategyEntry> {
        let idx = self
            .strategies
            .iter()
            .position(|s| s.id.eq_ignore_ascii_case(query) || s.file.eq_ignore_ascii_case(query))
            .ok_or_else(|| SuZapretError::StrategyNotFound(query.to_string()))?;

        let entry = &mut self.strategies[idx];
        entry.name = new_name;
        if let Some(short) = new_short_name {
            entry.short_name = short;
        }
        if let Some(desc) = new_description {
            entry.description = desc;
        }
        Ok(&self.strategies[idx])
    }

    /// Return all available strategies on disk, optionally filtered by engine.
    pub fn available_strategies(&self, engine_filter: Option<Engine>) -> Vec<&StrategyEntry> {
        self.strategies
            .iter()
            .filter(|s| s.available)
            .filter(|s| engine_filter.map(|e| s.engine == e).unwrap_or(true))
            .collect()
    }
}

fn detect_engine_quick(path: &Path) -> Result<Engine> {
    let content = std::fs::read_to_string(path)?;
    let lower = content.to_ascii_lowercase();
    if lower.contains("winws2.exe") || lower.contains("--lua-desync") || lower.contains("--wf-tcp-out")
    {
        Ok(Engine::Zapret2)
    } else {
        Ok(Engine::Zapret1)
    }
}

fn slugify(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut last_dash = true;
    for ch in input.chars() {
        if ch.is_ascii_alphanumeric() {
            out.push(ch.to_ascii_lowercase());
            last_dash = false;
        } else if !last_dash {
            out.push('-');
            last_dash = true;
        }
    }
    out.trim_matches('-').to_string()
}

fn prettify_stem(stem: &str) -> String {
    stem.replace('_', " ").trim().to_string()
}

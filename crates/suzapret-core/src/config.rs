// Copyright (c) 2026 KRM Tech Software

use crate::error::{Result, SuZapretError};
use crate::paths::AppPaths;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum GameFilterMode {
    #[default]
    Disabled,
    All,
    Tcp,
    Udp,
}

impl GameFilterMode {
    pub fn label(&self) -> &'static str {
        match self {
            Self::Disabled => "Выключен",
            Self::All => "TCP и UDP",
            Self::Tcp => "Только TCP",
            Self::Udp => "Только UDP",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GameFilterConfig {
    pub mode: GameFilterMode,
    pub tcp_range: String,
    pub udp_range: String,
}

impl Default for GameFilterConfig {
    fn default() -> Self {
        Self {
            mode: GameFilterMode::Disabled,
            tcp_range: "1024-65535".to_string(),
            udp_range: "1024-65535".to_string(),
        }
    }
}

impl GameFilterConfig {
    pub const DUMMY_OFF_PORT: &'static str = "12";

    pub fn tcp_enabled(&self) -> bool {
        matches!(self.mode, GameFilterMode::All | GameFilterMode::Tcp)
    }

    pub fn udp_enabled(&self) -> bool {
        matches!(self.mode, GameFilterMode::All | GameFilterMode::Udp)
    }

    pub fn resolved_tcp(&self) -> &str {
        if self.tcp_enabled() {
            &self.tcp_range
        } else {
            Self::DUMMY_OFF_PORT
        }
    }

    pub fn resolved_udp(&self) -> &str {
        if self.udp_enabled() {
            &self.udp_range
        } else {
            Self::DUMMY_OFF_PORT
        }
    }

    pub fn validate(&self) -> Result<()> {
        validate_port_spec(&self.tcp_range)?;
        validate_port_spec(&self.udp_range)?;
        Ok(())
    }
}

/// Validates comma-separated ports or port ranges like `1024-1934,1936-65535`.
pub fn validate_port_spec(spec: &str) -> Result<()> {
    let trimmed = spec.trim();
    if trimmed.is_empty() {
        return Err(SuZapretError::InvalidPortRange {
            value: spec.to_string(),
            reason: "список портов не может быть пустым".to_string(),
        });
    }
    for part in trimmed.split(',') {
        let part = part.trim();
        if let Some((start_s, end_s)) = part.split_once('-') {
            let start: u16 = start_s.parse().map_err(|_| SuZapretError::InvalidPortRange {
                value: part.to_string(),
                reason: "некорректный начальный порт".to_string(),
            })?;
            let end: u16 = end_s.parse().map_err(|_| SuZapretError::InvalidPortRange {
                value: part.to_string(),
                reason: "некорректный конечный порт".to_string(),
            })?;
            if start == 0 || start > end {
                return Err(SuZapretError::InvalidPortRange {
                    value: part.to_string(),
                    reason: "начальный порт должен быть >= 1 и <= конечного".to_string(),
                });
            }
        } else {
            let port: u16 = part.parse().map_err(|_| SuZapretError::InvalidPortRange {
                value: part.to_string(),
                reason: "некорректный номер порта".to_string(),
            })?;
            if port == 0 {
                return Err(SuZapretError::InvalidPortRange {
                    value: part.to_string(),
                    reason: "порт должен быть >= 1".to_string(),
                });
            }
        }
    }
    Ok(())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "kebab-case")]
pub enum YoutubeWsMode {
    Disabled,
    WsFake,
    #[default]
    WsDisorder,
    WsDisorder2,
}

impl YoutubeWsMode {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Disabled => "disabled",
            Self::WsFake => "ws-fake",
            Self::WsDisorder => "ws-disorder",
            Self::WsDisorder2 => "ws-disorder2",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum IpsetMode {
    #[default]
    Loaded,
    Any,
    None,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum FirewallBackendKind {
    #[default]
    Auto,
    Nftables,
    Iptables,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct LinuxConfig {
    /// Network interface name or `"any"` for all interfaces.
    pub interface: String,
    /// Firewall backend (`auto`, `nftables`, `iptables`).
    pub firewall_backend: FirewallBackendKind,
    /// NFQUEUE queue number (default: 220).
    pub queue_num: u16,
    /// Netfilter fwmark hex string (default: `0x40000000`).
    pub fwmark: String,
}

impl Default for LinuxConfig {
    fn default() -> Self {
        Self {
            interface: "any".to_string(),
            firewall_backend: FirewallBackendKind::Auto,
            queue_num: 220,
            fwmark: "0x40000000".to_string(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct AppConfig {
    /// Active strategy ID or original `.bat` filename.
    pub active_strategy: String,
    pub game_filter: GameFilterConfig,
    pub youtube_ws: YoutubeWsMode,
    pub ipset_mode: IpsetMode,
    pub auto_check_updates: bool,
    pub start_minimized: bool,
    pub linux: LinuxConfig,
}

impl Default for AppConfig {
    fn default() -> Self {
        Self {
            active_strategy: "general".to_string(),
            game_filter: GameFilterConfig::default(),
            youtube_ws: YoutubeWsMode::WsDisorder,
            ipset_mode: IpsetMode::Loaded,
            auto_check_updates: true,
            start_minimized: false,
            linux: LinuxConfig::default(),
        }
    }
}

impl AppConfig {
    pub fn load(paths: &AppPaths) -> Result<Self> {
        let file = paths.config_file();
        if !file.exists() {
            return Ok(Self::default());
        }
        let raw = std::fs::read_to_string(&file)?;
        let cfg: Self = toml::from_str(&raw)?;
        Ok(cfg)
    }

    pub fn save(&self, paths: &AppPaths) -> Result<()> {
        self.game_filter.validate()?;
        std::fs::create_dir_all(&paths.config_dir)?;
        let content = toml::to_string_pretty(self)?;
        std::fs::write(paths.config_file(), content)?;
        Ok(())
    }
}

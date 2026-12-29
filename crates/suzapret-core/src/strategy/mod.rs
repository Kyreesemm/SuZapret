// Copyright (c) 2026 KRM Tech Software

pub mod catalog;
pub mod parser;

pub use catalog::{StrategyCatalog, StrategyEntry, StrategySource, UpstreamInfo};
pub use parser::{ParseContext, ParsedStrategy, TargetPlatform, parse_bat_content, parse_bat_file};

use serde::{Deserialize, Serialize};

/// Generation of the zapret core engine.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum Engine {
    /// bol-van/zapret2 (`winws2.exe` on Windows, `nfqws2` on Linux) — Lua-based, Flowseal v2+.
    #[default]
    Zapret2,
    /// bol-van/zapret v1 (`winws.exe` on Windows, `nfqws` on Linux) — legacy `--dpi-desync`.
    Zapret1,
}

impl Engine {
    pub fn binary_name(&self) -> &'static str {
        #[cfg(target_os = "windows")]
        {
            match self {
                Self::Zapret2 => "winws2.exe",
                Self::Zapret1 => "winws.exe",
            }
        }
        #[cfg(not(target_os = "windows"))]
        {
            match self {
                Self::Zapret2 => "nfqws2",
                Self::Zapret1 => "nfqws",
            }
        }
    }

    pub fn display_name(&self) -> &'static str {
        match self {
            Self::Zapret2 => "zapret2 (winws2 / nfqws2)",
            Self::Zapret1 => "zapret v1 (winws / nfqws)",
        }
    }
}

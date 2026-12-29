// Copyright (c) 2026 KRM Tech Software

pub mod config;
pub mod error;
pub mod ipc;
pub mod modules;
pub mod paths;
pub mod runner;
pub mod strategy;

pub use config::{
    AppConfig, FirewallBackendKind, GameFilterConfig, GameFilterMode, IpsetMode, LinuxConfig,
    YoutubeWsMode,
};
pub use error::{Result, SuZapretError};
pub use paths::AppPaths;
pub use runner::{DryRunPlan, RunnerStatus, RuntimeState, ZapretRunner};
pub use strategy::{
    Engine, ParseContext, ParsedStrategy, StrategyCatalog, StrategyEntry, StrategySource,
    TargetPlatform,
};

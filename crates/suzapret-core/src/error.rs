// Copyright (c) 2026 KRM Tech Software

use std::path::PathBuf;
use thiserror::Error;

pub type Result<T> = std::result::Result<T, SuZapretError>;

#[derive(Debug, Error)]
pub enum SuZapretError {
    #[error("Ошибка ввода-вывода: {0}")]
    Io(#[from] std::io::Error),

    #[error("Ошибка JSON: {0}")]
    Json(#[from] serde_json::Error),

    #[error("Ошибка разбора TOML: {0}")]
    TomlDe(#[from] toml::de::Error),

    #[error("Ошибка сериализации TOML: {0}")]
    TomlSer(#[from] toml::ser::Error),

    #[error("Сетевая ошибка: {0}")]
    Http(#[from] reqwest::Error),

    #[error("Стратегия не найдена: {0}")]
    StrategyNotFound(String),

    #[error("Ошибка парсинга стратегии '{file}': {reason}")]
    StrategyParse { file: String, reason: String },

    #[error("Бинарник ядра не найден по пути: {path}. Запустите загрузку зависимостей (suzapret update binaries).")]
    BinaryNotFound { path: PathBuf },

    #[error("Ошибка валидации портов '{value}': {reason}")]
    InvalidPortRange { value: String, reason: String },

    #[error("Ошибка запуска/управления процессом: {0}")]
    Process(String),

    #[error("Ошибка файрвола ({backend}): {message}")]
    Firewall { backend: String, message: String },

    #[error("Ошибка системного сервиса: {0}")]
    Service(String),

    #[error("Ошибка загрузки/обновления: {0}")]
    Download(String),

    #[error("Неподдерживаемая платформа или архитектура: {0}")]
    UnsupportedPlatform(String),

    #[error("Недостаточно прав: {0}")]
    PermissionDenied(String),

    #[error("Операция не поддерживается: {0}")]
    Unsupported(String),
}

pub mod analytics;
pub mod config;
pub mod migrations;
pub mod repo;
pub mod tmp;

pub use analytics::*;
pub use config::*;
pub use migrations::*;
pub use repo::*;
pub use tmp::*;

use thiserror::Error;

#[derive(Debug, Error)]
pub enum StorageError {
    #[error("sqlite error: {0}")]
    Sqlite(#[from] rusqlite::Error),
    #[error("io error: {0}")]
    Io(#[from] std::io::Error),
    #[error("json error: {0}")]
    Json(#[from] serde_json::Error),
    #[error("toml serialize error: {0}")]
    TomlSer(#[from] toml::ser::Error),
    #[error("toml deserialize error: {0}")]
    TomlDe(#[from] toml::de::Error),
    #[error("blob error: {0}")]
    Blob(#[from] domain::BlobError),
}

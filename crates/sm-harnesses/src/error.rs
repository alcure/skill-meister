//! Error types for harness adapters, materialization, hooks, and backfill.

use thiserror::Error;

/// Errors returned by harness operations.
#[derive(Debug, Error)]
pub enum HarnessError {
    /// Filesystem I/O failure.
    #[error("harness i/o error at {path}: {source}")]
    Io {
        /// Path that failed.
        path: String,
        /// Underlying OS error.
        #[source]
        source: std::io::Error,
    },

    /// JSON parse/serialization failure.
    #[error("json error: {0}")]
    Json(#[from] serde_json::Error),

    /// Vault error.
    #[error("vault error: {0}")]
    Vault(#[from] sm_vault::VaultError),

    /// Store error.
    #[error("store error: {0}")]
    Store(#[from] sm_store::StoreError),

    /// SQLite error while reading harness databases read-only.
    #[error("sqlite read error: {0}")]
    Sqlite(#[from] rusqlite::Error),
}

impl HarnessError {
    pub(crate) fn io(path: impl Into<String>, source: std::io::Error) -> Self {
        Self::Io {
            path: path.into(),
            source,
        }
    }
}

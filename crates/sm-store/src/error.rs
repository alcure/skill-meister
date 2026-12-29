//! Error types for the SQLite store.

use thiserror::Error;

/// Errors returned by SQLite store operations.
#[derive(Debug, Error)]
pub enum StoreError {
    /// Underlying SQLite error.
    #[error("sqlite error: {0}")]
    Sqlite(#[from] rusqlite::Error),

    /// JSON serialization error for stored fields.
    #[error("json error: {0}")]
    Json(#[from] serde_json::Error),

    /// Vault error while rebuilding the derived index.
    #[error("vault error: {0}")]
    Vault(#[from] sm_vault::VaultError),

    /// Failed to initialize or protect the authenticator.
    #[error("authenticator unavailable")]
    Authenticator,
    /// Random byte generation error while minting API tokens.
    #[error("random error: {0}")]
    Random(String),
}

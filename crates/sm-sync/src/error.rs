//! Error types for sync and OS service operations.

use thiserror::Error;

/// Errors returned by sync protocol, HTTP transport, or service management.
#[derive(Debug, Error)]
pub enum SyncError {
    /// Vault error.
    #[error("vault error: {0}")]
    Vault(#[from] sm_vault::VaultError),

    /// Store error.
    #[error("store error: {0}")]
    Store(#[from] sm_store::StoreError),

    /// Harness/spool error.
    #[error("harness error: {0}")]
    Harness(#[from] sm_harnesses::HarnessError),

    /// HTTP request error.
    #[error("http error: {0}")]
    Http(#[from] reqwest::Error),

    /// Remote server rejected request with non-success HTTP status.
    #[error("remote server error ({status}): {body}")]
    RemoteStatus {
        /// HTTP status code.
        status: u16,
        /// Response body summary.
        body: String,
    },

    /// Conflict ID not found.
    #[error("conflict not found: {0}")]
    ConflictNotFound(String),

    /// Missing or invalid configuration.
    #[error("configuration error: {0}")]
    Config(String),

    /// OS I/O or service manager error.
    #[error("service error: {0}")]
    Service(String),
}

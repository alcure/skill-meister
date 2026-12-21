//! Error types for the hybrid ACP/HTTP Judge and Curator crate.

use thiserror::Error;

/// Failures produced by ACP calls, HTTP Judge requests, or plan validation/application.
#[derive(Debug, Error)]
pub enum JudgeError {
    /// Judge backend is disabled in configuration.
    #[error("judge backend is disabled")]
    Disabled,
    /// Required ACP binary could not be located on PATH or standard install locations.
    #[error("ACP harness binary not found: {0}")]
    BinaryNotFound(String),
    /// Required HTTP API key or model name is missing.
    #[error("judge configuration error: {0}")]
    Config(String),
    /// Underlying ACP or subprocess failure.
    #[error("ACP error: {0}")]
    Acp(String),
    /// HTTP transport or remote API error.
    #[error("HTTP error: {0}")]
    Http(String),
    /// Model returned invalid or unexpected JSON.
    #[error("invalid judge response: {0}")]
    InvalidResponse(String),
    /// Requested plan ID was not found in the store.
    #[error("judge plan not found: {0}")]
    PlanNotFound(String),
    /// Operation timed out.
    #[error("judge request timed out after {0}ms")]
    Timeout(u64),
    /// I/O error.
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),
    /// Vault error.
    #[error("vault error: {0}")]
    Vault(#[from] sm_vault::VaultError),
    /// Store error.
    #[error("store error: {0}")]
    Store(#[from] sm_store::StoreError),
    /// JSON error.
    #[error("JSON error: {0}")]
    Json(#[from] serde_json::Error),
}

//! Error types for Vault operations.

use thiserror::Error;

/// Errors emitted by Vault filesystem, Git, import, or GitHub operations.
#[derive(Debug, Error)]
pub enum VaultError {
    /// Filesystem I/O failure.
    #[error("vault i/o error at {path}: {source}")]
    Io {
        /// Path that caused the error.
        path: String,
        /// Underlying OS error.
        #[source]
        source: std::io::Error,
    },

    /// Artifact metadata TOML parse error.
    #[error("failed to parse vault metadata: {0}")]
    TomlDe(#[from] toml::de::Error),

    /// Artifact metadata TOML serialize error.
    #[error("failed to serialize vault metadata: {0}")]
    TomlSer(#[from] toml::ser::Error),

    /// JSON parse error (e.g., importing `catalogo.json` or GitHub API responses).
    #[error("json error: {0}")]
    Json(#[from] serde_json::Error),

    /// Internal Git repository error (`libgit2`).
    #[error("vault git error: {0}")]
    Git(#[from] git2::Error),

    /// HTTP error while fetching external repositories.
    #[error("http error: {0}")]
    Http(#[from] reqwest::Error),

    /// Invalid artifact path or slug (e.g., path traversal).
    #[error("invalid path or identifier: {0}")]
    InvalidPath(String),

    /// Artifact not found in Vault.
    #[error("artifact not found: {0}")]
    NotFound(String),

    /// Invalid or unsupported repository URL.
    #[error("invalid repository url: {0}")]
    InvalidRepoUrl(String),

    /// Core validation error.
    #[error(transparent)]
    Core(#[from] sm_core::CoreError),

    /// Generic external command failure (e.g., `git` CLI fallback).
    #[error("command failed: {0}")]
    Command(String),
}

impl VaultError {
    pub(crate) fn io(path: impl Into<String>, source: std::io::Error) -> Self {
        Self::Io {
            path: path.into(),
            source,
        }
    }
}

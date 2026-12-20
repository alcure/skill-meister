//! Core error types for Skill Meister.

use thiserror::Error;

/// Errors returned by core validation, configuration, or parsing helpers.
#[derive(Debug, Error)]
pub enum CoreError {
    /// An artifact identifier did not conform to slug rules.
    #[error("invalid artifact slug: {0}")]
    InvalidSlug(String),

    /// An unknown artifact kind string was supplied.
    #[error("unknown artifact kind: {0}")]
    UnknownKind(String),

    /// An unknown harness name or alias was supplied.
    #[error("unknown harness: {0}")]
    UnknownHarness(String),

    /// An unknown operating system target was supplied.
    #[error("unknown os target: {0}")]
    UnknownOs(String),

    /// An unknown outcome result was supplied.
    #[error("unknown outcome result: {0}")]
    UnknownOutcome(String),

    /// An unknown experiment verdict was supplied.
    #[error("unknown experiment verdict: {0}")]
    UnknownVerdict(String),

    /// Configuration file read or write failure.
    #[error("config i/o error at {path}: {source}")]
    ConfigIo {
        /// File path that failed.
        path: String,
        /// Underlying OS error.
        #[source]
        source: std::io::Error,
    },

    /// Configuration TOML parse failure.
    #[error("invalid config toml: {0}")]
    ConfigParse(#[from] toml::de::Error),

    /// Configuration TOML serialize failure.
    #[error("failed to serialize config toml: {0}")]
    ConfigSerialize(#[from] toml::ser::Error),
}

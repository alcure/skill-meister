//! Configuration schema and cross-platform path defaults for Skill Meister.

use std::fs;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::CoreError;
use crate::i18n::Lang;

/// Top-level configuration loaded from `~/.config/skill-meister/config.toml` (or OS equivalent).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AppConfig {
    /// Persistent machine UUID generated on `init`.
    #[serde(default = "default_machine_id")]
    pub machine_id: String,
    /// Friendly name for this machine (e.g., `omarchy`, `mac-mini`).
    #[serde(default = "default_machine_name")]
    pub machine_name: String,
    /// Optional explicit UI/CLI language (`en` or `pt-BR`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub language: Option<Lang>,
    /// Optional override for the Vault directory.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub vault_dir: Option<PathBuf>,
    /// Optional override for the data directory (SQLite, spool, backups, auth token).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub data_dir: Option<PathBuf>,
    /// Remote VPS sync settings.
    #[serde(default)]
    pub sync: SyncConfig,
    /// Server mode settings.
    #[serde(default)]
    pub server: ServerConfig,
    /// Privacy settings for usage telemetry.
    #[serde(default)]
    pub privacy: PrivacyConfig,
}

impl Default for AppConfig {
    fn default() -> Self {
        Self {
            machine_id: default_machine_id(),
            machine_name: default_machine_name(),
            language: None,
            vault_dir: None,
            data_dir: None,
            sync: SyncConfig::default(),
            server: ServerConfig::default(),
            privacy: PrivacyConfig::default(),
        }
    }
}

/// Sync client settings for connecting to a Skill Meister VPS server.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SyncConfig {
    /// Base URL of the remote server (e.g., `https://host.ts.net:8445`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub server_url: Option<String>,
    /// Path to owner-only file holding the machine bearer token.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub token_file: Option<PathBuf>,
    /// Optional local OMP-Skills checkout to monitor alongside managed Vault bundles.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub omp_skills_dir: Option<PathBuf>,
    /// Seconds between spool drains in daemon mode.
    #[serde(default = "default_drain_secs")]
    pub drain_interval_secs: u64,
    /// Seconds between catalog sync cycles in daemon mode.
    #[serde(default = "default_sync_secs")]
    pub sync_interval_secs: u64,
    /// Seconds between local harness drift scans in daemon mode.
    #[serde(default = "default_drift_secs")]
    pub drift_interval_secs: u64,
    /// Seconds between upstream GitHub update checks in daemon mode.
    #[serde(default = "default_upstream_secs")]
    pub upstream_check_interval_secs: u64,
}

impl Default for SyncConfig {
    fn default() -> Self {
        Self {
            server_url: None,
            token_file: None,
            omp_skills_dir: None,
            drain_interval_secs: default_drain_secs(),
            sync_interval_secs: default_sync_secs(),
            drift_interval_secs: default_drift_secs(),
            upstream_check_interval_secs: default_upstream_secs(),
        }
    }
}

/// Embedded HTTP/Web/MCP server settings.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ServerConfig {
    /// Bind address (default `127.0.0.1:49400` to avoid collisions with `49374`).
    #[serde(default = "default_bind")]
    pub bind: String,
    /// Enable the opt-in Streamable HTTP `/mcp` endpoint.
    #[serde(default)]
    pub enable_mcp: bool,
}

impl Default for ServerConfig {
    fn default() -> Self {
        Self {
            bind: default_bind(),
            enable_mcp: false,
        }
    }
}

/// Telemetry privacy rules.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PrivacyConfig {
    /// Always hash project working directory paths (default `true`).
    #[serde(default = "default_true")]
    pub hash_project_paths: bool,
    /// Days without usage before a skill is flagged as cold/idle.
    #[serde(default = "default_cold_days")]
    pub cold_days: u64,
}

impl Default for PrivacyConfig {
    fn default() -> Self {
        Self {
            hash_project_paths: true,
            cold_days: default_cold_days(),
        }
    }
}

fn default_machine_id() -> String {
    Uuid::new_v4().to_string()
}

fn default_machine_name() -> String {
    std::env::var("HOSTNAME")
        .or_else(|_| std::env::var("COMPUTERNAME"))
        .ok()
        .map(|s| s.trim().to_ascii_lowercase())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "local-machine".to_owned())
}

const fn default_drain_secs() -> u64 {
    15
}

const fn default_sync_secs() -> u64 {
    60
}

const fn default_drift_secs() -> u64 {
    300
}

const fn default_upstream_secs() -> u64 {
    21_600
}

fn default_bind() -> String {
    "127.0.0.1:49400".to_owned()
}

const fn default_true() -> bool {
    true
}

const fn default_cold_days() -> u64 {
    30
}

/// Default config file path (`~/.config/skill-meister/config.toml` or Windows `%APPDATA%`).
#[must_use]
pub fn default_config_path() -> PathBuf {
    if let Ok(custom) = std::env::var("SKILL_MEISTER_CONFIG") {
        return PathBuf::from(custom);
    }
    if cfg!(target_os = "windows") {
        dirs::config_dir()
            .unwrap_or_else(|| PathBuf::from("."))
            .join("skill-meister")
            .join("config.toml")
    } else {
        dirs::home_dir()
            .unwrap_or_else(|| PathBuf::from("."))
            .join(".config")
            .join("skill-meister")
            .join("config.toml")
    }
}

/// Default data directory (`~/.local/share/skill-meister` or Windows `%LOCALAPPDATA%`).
#[must_use]
pub fn default_data_dir() -> PathBuf {
    if let Ok(custom) = std::env::var("SKILL_MEISTER_DATA_DIR") {
        return PathBuf::from(custom);
    }
    if cfg!(target_os = "windows") {
        dirs::data_local_dir()
            .unwrap_or_else(|| PathBuf::from("."))
            .join("skill-meister")
    } else {
        dirs::home_dir()
            .unwrap_or_else(|| PathBuf::from("."))
            .join(".local")
            .join("share")
            .join("skill-meister")
    }
}

impl AppConfig {
    /// Resolves the effective data directory.
    #[must_use]
    pub fn effective_data_dir(&self) -> PathBuf {
        self.data_dir.clone().unwrap_or_else(default_data_dir)
    }

    /// Resolves the effective private Vault directory.
    #[must_use]
    pub fn effective_vault_dir(&self) -> PathBuf {
        self.vault_dir
            .clone()
            .unwrap_or_else(|| self.effective_data_dir().join("vault"))
    }

    /// Resolves the SQLite database file path.
    #[must_use]
    pub fn db_path(&self) -> PathBuf {
        self.effective_data_dir().join("skill-meister.db")
    }

    /// Resolves the offline hook event spool directory.
    #[must_use]
    pub fn spool_dir(&self) -> PathBuf {
        self.effective_data_dir().join("spool")
    }

    /// Resolves the backups directory created before replacing harness links.
    #[must_use]
    pub fn backups_dir(&self) -> PathBuf {
        self.effective_data_dir().join("backups")
    }

    /// Resolves the bearer token file path for sync/mcp-bridge.
    #[must_use]
    pub fn token_path(&self) -> PathBuf {
        self.sync
            .token_file
            .clone()
            .unwrap_or_else(|| self.effective_data_dir().join("auth-token"))
    }

    /// Resolves the owner-only API key file path for the optional HTTP Judge backend.
    #[must_use]
    pub fn judge_api_key_path(&self) -> PathBuf {
        self.effective_data_dir().join("judge-api-key")
    }

    /// Loads config from `path`, returning `Default` if the file does not yet exist.
    ///
    /// # Errors
    /// Returns [`CoreError`] when reading or parsing an existing config fails.
    pub fn load(path: &Path) -> Result<Self, CoreError> {
        if !path.exists() {
            return Ok(Self::default());
        }
        let raw = fs::read_to_string(path).map_err(|source| CoreError::ConfigIo {
            path: path.display().to_string(),
            source,
        })?;
        Ok(toml::from_str(&raw)?)
    }

    /// Saves config atomically to `path`, creating parent directories as needed.
    ///
    /// # Errors
    /// Returns [`CoreError`] if serialization or writing fails.
    pub fn save(&self, path: &Path) -> Result<(), CoreError> {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).map_err(|source| CoreError::ConfigIo {
                path: parent.display().to_string(),
                source,
            })?;
        }
        let encoded = toml::to_string_pretty(self)?;
        let tmp = path.with_extension("toml.tmp");
        fs::write(&tmp, encoded).map_err(|source| CoreError::ConfigIo {
            path: tmp.display().to_string(),
            source,
        })?;
        fs::rename(&tmp, path).map_err(|source| CoreError::ConfigIo {
            path: path.display().to_string(),
            source,
        })?;
        Ok(())
    }
}

//! OpenAI-compatible HTTP client (e.g., OpenRouter) using an owner-only `0600` key file.

use std::fs;
use std::path::Path;
use std::time::Duration;

use reqwest::Client;
use serde_json::{Value, json};
use sm_core::model::JudgeConfig;
use tracing::warn;

use crate::JudgeError;

/// Returns `true` when an API key is configured on disk or in environment variables.
#[must_use]
pub fn has_api_key(key_path: &Path) -> bool {
    read_api_key(key_path).is_some()
}

/// Reads the HTTP Judge API key from `key_path`, falling back to standard environment variables.
#[must_use]
pub fn read_api_key(key_path: &Path) -> Option<String> {
    if let Ok(raw) = fs::read_to_string(key_path) {
        let trimmed = raw.trim();
        if !trimmed.is_empty() {
            return Some(trimmed.to_owned());
        }
    }
    for var in ["OPENROUTER_API_KEY", "OPENAI_API_KEY"] {
        if let Ok(val) = std::env::var(var) {
            let trimmed = val.trim();
            if !trimmed.is_empty() {
                return Some(trimmed.to_owned());
            }
        }
    }
    None
}

/// Saves an API key atomically to `key_path` with `0o600` permissions on Unix.
///
/// # Errors
/// Returns [`JudgeError`] if the key is empty or filesystem writes fail.
pub fn save_api_key(key_path: &Path, key: &str) -> Result<(), JudgeError> {
    let clean = key.trim();
    if clean.is_empty() {
        return Err(JudgeError::Config("API key cannot be empty".to_owned()));
    }
    if let Some(parent) = key_path.parent() {
        fs::create_dir_all(parent)?;
    }
    let tmp = key_path.with_extension("sm-tmp");
    fs::write(&tmp, clean)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::set_permissions(&tmp, fs::Permissions::from_mode(0o600));
    }
    fs::rename(&tmp, key_path)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::set_permissions(key_path, fs::Permissions::from_mode(0o600));
    }
    Ok(())
}

/// Calls an OpenAI-compatible `/chat/completions` endpoint, falling back across configured models.
///
/// # Errors
/// Returns [`JudgeError`] if credentials/models are missing or every model request fails.
pub async fn run_http_prompt(
    cfg: &JudgeConfig,
    key_path: &Path,
    system_prompt: &str,
    user_prompt: &str,
    timeout: Duration,
) -> Result<(String, String), JudgeError> {
    let key = read_api_key(key_path)
        .ok_or_else(|| JudgeError::Config("HTTP judge API key is not configured".to_owned()))?;
    let mut models = Vec::new();
    if !cfg.model.trim().is_empty() {
        models.push(cfg.model.trim().to_owned());
    }
    for m in &cfg.fallback_models {
        let trimmed = m.trim();
        if !trimmed.is_empty() && !models.iter().any(|x| x == trimmed) {
            models.push(trimmed.to_owned());
        }
    }
    if models.is_empty() {
        return Err(JudgeError::Config(
            "no model configured for HTTP judge backend".to_owned(),
        ));
    }

    let base = cfg.http_base_url.trim().trim_end_matches('/');
    let url = format!("{base}/chat/completions");
    let client = Client::builder()
        .timeout(timeout)
        .build()
        .map_err(|e| JudgeError::Http(e.to_string()))?;

    let mut last_err = None;
    for model in models {
        let body = json!({
            "model": model,
            "temperature": 0.1,
            "messages": [
                { "role": "system", "content": system_prompt },
                { "role": "user", "content": user_prompt }
            ]
        });
        let resp = match client
            .post(&url)
            .bearer_auth(&key)
            .header("X-Title", "Skill Meister")
            .json(&body)
            .send()
            .await
        {
            Ok(r) => r,
            Err(e) => {
                warn!("HTTP judge request failed for {model}: {e}");
                last_err = Some(JudgeError::Http(e.to_string()));
                continue;
            }
        };
        if !resp.status().is_success() {
            let status = resp.status();
            let err_body: String = resp
                .text()
                .await
                .unwrap_or_default()
                .chars()
                .take(240)
                .collect();
            warn!("HTTP judge returned {status} for {model}");
            last_err = Some(JudgeError::Http(format!("status {status}: {err_body}")));
            continue;
        }
        let val: Value = match resp.json().await {
            Ok(v) => v,
            Err(e) => {
                last_err = Some(JudgeError::InvalidResponse(e.to_string()));
                continue;
            }
        };
        if let Some(content) = val
            .pointer("/choices/0/message/content")
            .and_then(Value::as_str)
            && !content.trim().is_empty()
        {
            return Ok((content.to_owned(), model));
        }
        last_err = Some(JudgeError::InvalidResponse(
            "empty HTTP completion".to_owned(),
        ));
    }
    Err(last_err.unwrap_or_else(|| JudgeError::Http("no HTTP judge model succeeded".to_owned())))
}

/// Fetches available model IDs from an OpenAI-compatible `/models` endpoint (capped at 500).
///
/// # Errors
/// Returns [`JudgeError`] if credentials are missing or the endpoint returns an error.
pub async fn fetch_http_models(
    cfg: &JudgeConfig,
    key_path: &Path,
) -> Result<Vec<String>, JudgeError> {
    let key = read_api_key(key_path)
        .ok_or_else(|| JudgeError::Config("HTTP judge API key is not configured".to_owned()))?;
    let base = cfg.http_base_url.trim().trim_end_matches('/');
    let url = format!("{base}/models");
    let client = Client::builder()
        .timeout(Duration::from_secs(15))
        .build()
        .map_err(|e| JudgeError::Http(e.to_string()))?;
    let resp = client
        .get(&url)
        .bearer_auth(&key)
        .send()
        .await
        .map_err(|e| JudgeError::Http(e.to_string()))?;
    if !resp.status().is_success() {
        return Err(JudgeError::Http(format!("status {}", resp.status())));
    }
    let val: Value = resp
        .json()
        .await
        .map_err(|e| JudgeError::InvalidResponse(e.to_string()))?;
    let mut ids: Vec<String> = val
        .get("data")
        .and_then(Value::as_array)
        .map(|arr| {
            arr.iter()
                .filter_map(|item| item.get("id").and_then(Value::as_str))
                .map(str::to_owned)
                .collect()
        })
        .unwrap_or_default();
    ids.sort();
    ids.dedup();
    ids.truncate(500);
    Ok(ids)
}

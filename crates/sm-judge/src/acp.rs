//! Line-delimited JSON-RPC 2.0 ACP client for local coding-agent harnesses.

use std::path::PathBuf;
use std::process::Stdio;
use std::time::Duration;

use serde_json::{Value, json};
use sm_core::model::JudgeConfig;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::process::{ChildStdin, ChildStdout, Command};
use tracing::warn;

use crate::JudgeError;

/// Discovers authenticated models exposed by the configured ACP harness via `session/new`.
///
/// # Errors
/// Returns [`JudgeError`] if the harness binary is missing, times out, or rejects initialization.
pub async fn discover_acp_models(
    cfg: &JudgeConfig,
    timeout: Duration,
) -> Result<Vec<String>, JudgeError> {
    let ms = timeout.as_millis() as u64;
    tokio::time::timeout(timeout, async {
        let mut session = AcpSession::spawn(cfg).await?;
        let (_, models) = session.new_session().await?;
        Ok(models)
    })
    .await
    .map_err(|_| JudgeError::Timeout(ms))?
}

/// Runs a single text prompt over ACP, iterating primary and fallback models via `session/set_config_option`.
///
/// Returns `(response_text, model_used)`.
///
/// # Errors
/// Returns [`JudgeError`] if no candidate model succeeds or the request times out.
pub async fn run_acp_prompt(
    cfg: &JudgeConfig,
    prompt: &str,
    timeout: Duration,
) -> Result<(String, String), JudgeError> {
    let ms = timeout.as_millis() as u64;
    tokio::time::timeout(timeout, async {
        let mut session = AcpSession::spawn(cfg).await?;
        let (sid, discovered) = session.new_session().await?;
        let candidates = build_candidate_models(cfg, &discovered);

        let mut last_err = None;
        for candidate in candidates {
            if !candidate.is_empty()
                && let Err(e) = session.set_model(&sid, &candidate).await
            {
                warn!("ACP model switch failed for {candidate}: {e}");
                last_err = Some(e);
                continue;
            }
            match session.prompt(&sid, prompt).await {
                Ok(text) if !text.trim().is_empty() => {
                    let used = if candidate.is_empty() {
                        "default".to_owned()
                    } else {
                        candidate
                    };
                    return Ok((text, used));
                }
                Ok(_) => {
                    last_err = Some(JudgeError::InvalidResponse("empty ACP response".to_owned()));
                }
                Err(e) => {
                    warn!("ACP prompt failed for {candidate}: {e}");
                    last_err = Some(e);
                }
            }
        }
        Err(last_err.unwrap_or_else(|| JudgeError::Acp("no ACP model succeeded".to_owned())))
    })
    .await
    .map_err(|_| JudgeError::Timeout(ms))?
}

/// Resolves the ACP executable path checking explicit path, `PATH`, and common user install directories.
#[must_use]
pub fn resolve_acp_binary(harness: &str) -> Option<PathBuf> {
    let raw = harness.trim();
    if raw.is_empty() {
        return None;
    }
    let direct = PathBuf::from(raw);
    if direct.is_file() {
        return Some(direct);
    }
    if let Ok(path_env) = std::env::var("PATH") {
        for dir in std::env::split_paths(&path_env) {
            let cand = dir.join(raw);
            if cand.is_file() {
                return Some(cand);
            }
            #[cfg(windows)]
            {
                let exe = dir.join(format!("{raw}.exe"));
                if exe.is_file() {
                    return Some(exe);
                }
            }
        }
    }
    if let Some(home) = dirs::home_dir() {
        let extras = [
            home.join(".local/state/omp/bin").join(raw),
            home.join(".local/bin").join(raw),
            home.join(".minimax-code/bin").join(raw),
            home.join(".opencode/bin").join(raw),
            PathBuf::from("/opt/homebrew/bin").join(raw),
            PathBuf::from("/usr/local/bin").join(raw),
        ];
        for cand in extras {
            if cand.is_file() {
                return Some(cand);
            }
        }
    }
    None
}

fn default_acp_args(harness: &str) -> Vec<String> {
    let name = PathBuf::from(harness)
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or(harness)
        .to_ascii_lowercase();
    if name == "omp" {
        // Never pass --model on omp CLI; switch model via session/set_config_option instead.
        vec![
            "--mode=acp".to_owned(),
            "--no-tools".to_owned(),
            "--no-session".to_owned(),
        ]
    } else {
        vec!["acp".to_owned()]
    }
}

fn build_candidate_models(cfg: &JudgeConfig, discovered: &[String]) -> Vec<String> {
    let mut raw = Vec::new();
    if !cfg.model.trim().is_empty() {
        raw.push(cfg.model.trim().to_owned());
    }
    for m in &cfg.fallback_models {
        let trimmed = m.trim();
        if !trimmed.is_empty() && !raw.iter().any(|x| x == trimmed) {
            raw.push(trimmed.to_owned());
        }
    }
    if raw.is_empty() {
        return vec![String::new()];
    }
    if discovered.is_empty() {
        return raw;
    }
    let matched: Vec<String> = raw
        .iter()
        .filter(|m| discovered.iter().any(|d| d == *m))
        .cloned()
        .collect();
    if matched.is_empty() { raw } else { matched }
}

/// Extracts available model IDs from a `session/new` JSON-RPC result payload.
#[must_use]
pub fn parse_models_from_session_new(result: &Value) -> Vec<String> {
    let mut models = Vec::new();
    if let Some(opts) = result.get("configOptions").and_then(Value::as_array) {
        for opt in opts {
            if opt.get("id").and_then(Value::as_str) != Some("model") {
                continue;
            }
            if let Some(values) = opt.get("options").and_then(Value::as_array) {
                collect_option_values(values, &mut models);
            }
        }
    }
    models.sort();
    models.dedup();
    models
}

fn collect_option_values(items: &[Value], out: &mut Vec<String>) {
    for item in items {
        if let Some(val) = item.get("value").and_then(Value::as_str) {
            let trimmed = val.trim();
            if !trimmed.is_empty() {
                out.push(trimmed.to_owned());
            }
        } else if let Some(nested) = item.get("options").and_then(Value::as_array) {
            collect_option_values(nested, out);
        }
    }
}

/// Extracts text from an ACP `session/update` notification if it is an `agent_message_chunk`.
#[must_use]
pub fn extract_agent_chunk_text(msg: &Value) -> Option<String> {
    let update = msg.pointer("/params/update")?;
    if update.get("sessionUpdate").and_then(Value::as_str) != Some("agent_message_chunk") {
        return None;
    }
    if let Some(text) = update.pointer("/content/text").and_then(Value::as_str) {
        return Some(text.to_owned());
    }
    if let Some(arr) = update.get("content").and_then(Value::as_array) {
        let mut buf = String::new();
        for part in arr {
            if let Some(t) = part.get("text").and_then(Value::as_str) {
                buf.push_str(t);
            }
        }
        if !buf.is_empty() {
            return Some(buf);
        }
    }
    None
}

struct AcpSession {
    _child: tokio::process::Child,
    stdin: ChildStdin,
    stdout: BufReader<ChildStdout>,
    next_id: u64,
}

impl AcpSession {
    async fn spawn(cfg: &JudgeConfig) -> Result<Self, JudgeError> {
        let bin = resolve_acp_binary(&cfg.acp_harness)
            .ok_or_else(|| JudgeError::BinaryNotFound(cfg.acp_harness.clone()))?;
        let args = if cfg.acp_args.is_empty() {
            default_acp_args(&cfg.acp_harness)
        } else {
            cfg.acp_args.clone()
        };
        let mut child = Command::new(&bin)
            .args(&args)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .kill_on_drop(true)
            .spawn()
            .map_err(|e| JudgeError::Acp(format!("failed to spawn {}: {e}", bin.display())))?;
        let stdin = child
            .stdin
            .take()
            .ok_or_else(|| JudgeError::Acp("missing ACP stdin".to_owned()))?;
        let stdout = child
            .stdout
            .take()
            .ok_or_else(|| JudgeError::Acp("missing ACP stdout".to_owned()))?;
        let mut session = Self {
            _child: child,
            stdin,
            stdout: BufReader::new(stdout),
            next_id: 1,
        };
        session.initialize().await?;
        Ok(session)
    }

    async fn send_rpc(&mut self, method: &str, params: Value) -> Result<u64, JudgeError> {
        let id = self.next_id;
        self.next_id += 1;
        let payload = json!({
            "jsonrpc": "2.0",
            "id": id,
            "method": method,
            "params": params,
        });
        let mut line = serde_json::to_string(&payload)?;
        line.push('\n');
        self.stdin.write_all(line.as_bytes()).await?;
        self.stdin.flush().await?;
        Ok(id)
    }

    async fn read_until_id(
        &mut self,
        target_id: u64,
        mut chunks: Option<&mut String>,
    ) -> Result<Value, JudgeError> {
        let mut line = String::new();
        loop {
            line.clear();
            let n = self.stdout.read_line(&mut line).await?;
            if n == 0 {
                return Err(JudgeError::Acp(
                    "ACP process closed stdout unexpectedly".to_owned(),
                ));
            }
            let Ok(msg) = serde_json::from_str::<Value>(line.trim()) else {
                continue;
            };
            if let Some(ref mut buf) = chunks
                && let Some(txt) = extract_agent_chunk_text(&msg)
            {
                buf.push_str(&txt);
            }
            if msg.get("id").and_then(Value::as_u64) == Some(target_id) {
                if let Some(err) = msg.get("error") {
                    return Err(JudgeError::Acp(err.to_string()));
                }
                return Ok(msg.get("result").cloned().unwrap_or(Value::Null));
            }
        }
    }

    async fn initialize(&mut self) -> Result<(), JudgeError> {
        let id = self
            .send_rpc(
                "initialize",
                json!({
                    "protocolVersion": 1,
                    "clientCapabilities": {},
                    "clientInfo": {
                        "name": "skill-meister",
                        "version": env!("CARGO_PKG_VERSION")
                    }
                }),
            )
            .await?;
        let _ = self.read_until_id(id, None).await?;
        Ok(())
    }

    async fn new_session(&mut self) -> Result<(String, Vec<String>), JudgeError> {
        let cwd = std::env::temp_dir().display().to_string();
        let id = self
            .send_rpc(
                "session/new",
                json!({
                    "cwd": cwd,
                    "mcpServers": []
                }),
            )
            .await?;
        let result = self.read_until_id(id, None).await?;
        let sid = result
            .get("sessionId")
            .and_then(Value::as_str)
            .ok_or_else(|| JudgeError::Acp("session/new missing sessionId".to_owned()))?
            .to_owned();
        let models = parse_models_from_session_new(&result);
        Ok((sid, models))
    }

    async fn set_model(&mut self, session_id: &str, model: &str) -> Result<(), JudgeError> {
        let id = self
            .send_rpc(
                "session/set_config_option",
                json!({
                    "sessionId": session_id,
                    "configId": "model",
                    "value": model
                }),
            )
            .await?;
        let _ = self.read_until_id(id, None).await?;
        Ok(())
    }

    async fn prompt(&mut self, session_id: &str, prompt: &str) -> Result<String, JudgeError> {
        let id = self
            .send_rpc(
                "session/prompt",
                json!({
                    "sessionId": session_id,
                    "prompt": [{ "type": "text", "text": prompt }]
                }),
            )
            .await?;
        let mut collected = String::new();
        let _ = self.read_until_id(id, Some(&mut collected)).await?;
        Ok(collected)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_acp_config_options_and_chunks() {
        let session_new = json!({
            "sessionId": "s-1",
            "configOptions": [
                {
                    "id": "model",
                    "options": [
                        { "value": "provider/alpha", "name": "Alpha" },
                        {
                            "group": "Tier 2",
                            "options": [{ "value": "provider/beta", "name": "Beta" }]
                        }
                    ]
                }
            ]
        });
        let models = parse_models_from_session_new(&session_new);
        assert_eq!(
            models,
            vec!["provider/alpha".to_owned(), "provider/beta".to_owned()]
        );

        let chunk = json!({
            "jsonrpc": "2.0",
            "method": "session/update",
            "params": {
                "update": {
                    "sessionUpdate": "agent_message_chunk",
                    "content": { "type": "text", "text": "{\"ok\":true}" }
                }
            }
        });
        assert_eq!(
            extract_agent_chunk_text(&chunk).as_deref(),
            Some("{\"ok\":true}")
        );

        let ignored = json!({
            "jsonrpc": "2.0",
            "method": "session/update",
            "params": { "update": { "sessionUpdate": "thought_chunk", "content": { "text": "x" } } }
        });
        assert!(extract_agent_chunk_text(&ignored).is_none());
    }
}

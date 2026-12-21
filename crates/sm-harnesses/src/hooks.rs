//! 0-token passive hook receiver and format-preserving multi-harness hook installer.

use std::fs;
use std::path::{Path, PathBuf};

use regex::Regex;
use serde::Serialize;
use serde_json::{Value, json};
use sm_core::model::{
    ArtifactKind, HarnessId, UsageEvent, UsageSource, hash_project_path, is_valid_slug,
    now_rfc3339, short_sha256,
};
use std::sync::LazyLock;

use crate::{HarnessError, write_spool_event};

static SKILL_PATH_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?:^|[/\\])skills[/\\]([a-z0-9][a-z0-9_-]*)[/\\]SKILL\.md").expect("valid regex")
});
static OMP_INVOKE_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"User invoked the "([a-z0-9][a-z0-9_-]*)" skill"#).expect("valid regex")
});

/// Entry describing a planned or executed hook installation.
#[derive(Debug, Clone, Serialize)]
pub struct HookInstallEntry {
    /// Harness identifier.
    pub harness: HarnessId,
    /// Config/extension file touched.
    pub target_path: PathBuf,
    /// Status (`installed`, `already_current`, `would_install`, `skipped`).
    pub status: String,
}

/// Extracts zero or more metadata-only [`UsageEvent`]s from a hook JSON payload.
///
/// Guarantees ZERO prompt text, tool output, or raw directory paths ever enter the returned events.
#[must_use]
pub fn parse_hook_payload(
    harness: HarnessId,
    event: &str,
    raw_json: &str,
    machine_id: &str,
    machine_name: &str,
) -> Vec<UsageEvent> {
    let Ok(val) = serde_json::from_str::<Value>(raw_json) else {
        return Vec::new();
    };
    let cwd = val
        .get("cwd")
        .or_else(|| val.get("workspace"))
        .and_then(Value::as_str)
        .unwrap_or("");
    let project_hash = hash_project_path(cwd);
    let session_hash = val
        .get("session_id")
        .or_else(|| val.get("sessionId"))
        .or_else(|| val.get("conversation_id"))
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .map(|s| short_sha256(s, 16));
    let call_id = val
        .get("tool_use_id")
        .or_else(|| val.get("callID"))
        .or_else(|| val.pointer("/extra/tool_call_id"))
        .and_then(Value::as_str)
        .unwrap_or("");

    let mut skills = Vec::new();

    // 1. Direct skill field (Claude `Skill` tool or TS extension direct emitter).
    if let Some(s) = val.get("skill").and_then(Value::as_str) {
        push_unique(&mut skills, s);
    }
    let tool_name = val
        .get("tool_name")
        .or_else(|| val.get("tool"))
        .or_else(|| val.pointer("/toolCall/name"))
        .and_then(Value::as_str)
        .unwrap_or("");
    if tool_name.eq_ignore_ascii_case("Skill")
        && let Some(s) = val
            .pointer("/tool_input/skill")
            .or_else(|| val.pointer("/args/skill"))
            .or_else(|| val.pointer("/toolCall/args/skill"))
            .and_then(Value::as_str)
    {
        push_unique(&mut skills, s);
    }

    // 2. File-read / shell paths targeting `.../skills/<slug>/SKILL.md`.
    for candidate in [
        val.pointer("/tool_input/file_path"),
        val.pointer("/tool_input/path"),
        val.pointer("/tool_input/command"),
        val.pointer("/args/path"),
        val.pointer("/args/file_path"),
        val.pointer("/args/command"),
        val.pointer("/toolCall/args/Path"),
        val.pointer("/toolCall/args/path"),
        val.pointer("/toolCall/args/AbsolutePath"),
        val.pointer("/toolCall/args/CommandLine"),
    ]
    .into_iter()
    .flatten()
    .filter_map(Value::as_str)
    {
        for cap in SKILL_PATH_RE.captures_iter(candidate) {
            if let Some(m) = cap.get(1) {
                push_unique(&mut skills, m.as_str());
            }
        }
    }

    // 3. Explicit `/skill` prompt expansion (OMP / Pi). Never stores the prompt itself.
    if matches!(
        event,
        "user-prompt-submit" | "before-agent-start" | "pre-invocation"
    ) {
        for candidate in [val.get("prompt"), val.get("message")]
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
        {
            for cap in OMP_INVOKE_RE.captures_iter(candidate) {
                if let Some(m) = cap.get(1) {
                    push_unique(&mut skills, m.as_str());
                }
            }
        }
    }

    let ts = now_rfc3339();
    skills
        .into_iter()
        .map(|skill_id| {
            let key_seed = if !call_id.is_empty() {
                format!("{}:{harness}:{skill_id}:{call_id}", machine_id)
            } else {
                let ts_bucket: String = ts.chars().take(19).collect();
                format!(
                    "{}:{harness}:{skill_id}:{project_hash}:{ts_bucket}",
                    machine_id
                )
            };
            UsageEvent {
                ingest_key: short_sha256(&key_seed, 32),
                ts: ts.clone(),
                skill_id,
                artifact_kind: ArtifactKind::Skill,
                skill_hash: None,
                skill_version: None,
                harness,
                machine_id: machine_id.to_owned(),
                machine_name: machine_name.to_owned(),
                project_hash: project_hash.clone(),
                project_alias: None,
                source: UsageSource::Hook,
                session_hash: session_hash.clone(),
            }
        })
        .collect()
}

/// Parses a hook payload from stdin and writes any detected skill usages atomically to `spool_dir`.
///
/// # Errors
/// Returns [`HarnessError`] only on spool write errors; unparseable payloads emit zero events.
pub fn record_hook_event_to_spool(
    spool_dir: &Path,
    harness: HarnessId,
    event: &str,
    raw_json: &str,
    machine_id: &str,
    machine_name: &str,
) -> Result<usize, HarnessError> {
    let events = parse_hook_payload(harness, event, raw_json, machine_id, machine_name);
    for ev in &events {
        write_spool_event(spool_dir, ev)?;
    }
    Ok(events.len())
}

/// Formats on-demand skill suggestions for a harness `UserPromptSubmit` hook response.
#[must_use]
pub fn format_prompt_hook_output(
    harness: HarnessId,
    matches: &[(String, String)],
) -> Option<String> {
    if matches.is_empty() {
        return None;
    }
    let items: Vec<String> = matches
        .iter()
        .map(|(id, desc)| {
            let short: String = desc.chars().take(80).collect();
            if short.is_empty() {
                id.clone()
            } else {
                format!("{id} ({short})")
            }
        })
        .collect();
    let msg = format!(
        "[Skill Meister] Relevant on-demand skills: {}. Load with `skill-meister read <id>` or MCP `skill_read`.",
        items.join("; ")
    );
    let payload = match harness {
        HarnessId::Cursor => json!({ "additional_context": msg }),
        HarnessId::Claude
        | HarnessId::Codex
        | HarnessId::Antigravity
        | HarnessId::Grok
        | HarnessId::Mcode => json!({
            "hookSpecificOutput": {
                "hookEventName": "UserPromptSubmit",
                "additionalContext": msg
            }
        }),
        _ => json!({ "additionalContext": msg }),
    };
    serde_json::to_string(&payload).ok()
}

/// Installs non-destructive, format-preserving 0-token hooks across detected harnesses.
///
/// Preserves existing `ai-memory`, `herdr`, and user hooks verbatim.
///
/// # Errors
/// Returns [`HarnessError`] if reading or writing a config file fails.
pub fn install_hooks(
    home: &Path,
    bin_path: &Path,
    dry_run: bool,
) -> Result<Vec<HookInstallEntry>, HarnessError> {
    let bin = bin_path.display().to_string();
    let mut results = Vec::new();

    // 1. Claude Code (`~/.claude/settings.json`)
    if home.join(".claude").is_dir() {
        let p = home.join(".claude/settings.json");
        let post = format!("{bin} hook --harness claude --event post-tool-use");
        let sess = format!("{bin} hook --harness claude --event session-start");
        let prompt = format!("{bin} hook --harness claude --event prompt-submit");
        let status = merge_claude_style_hooks(
            &p,
            &[
                ("PostToolUse", &post, "Skill|Read|Bash"),
                ("SessionStart", &sess, ""),
                ("UserPromptSubmit", &prompt, ""),
            ],
            dry_run,
        )?;
        results.push(HookInstallEntry {
            harness: HarnessId::Claude,
            target_path: p,
            status,
        });
    }

    // 2. Codex (`~/.codex/hooks.json`)
    if home.join(".codex").is_dir() {
        let p = home.join(".codex/hooks.json");
        let post = format!("{bin} hook --harness codex --event post-tool-use");
        let sess = format!("{bin} hook --harness codex --event session-start");
        let prompt = format!("{bin} hook --harness codex --event prompt-submit");
        let status = merge_claude_style_hooks(
            &p,
            &[
                ("PostToolUse", &post, ""),
                ("SessionStart", &sess, ""),
                ("UserPromptSubmit", &prompt, ""),
            ],
            dry_run,
        )?;
        results.push(HookInstallEntry {
            harness: HarnessId::Codex,
            target_path: p,
            status,
        });
    }

    // 3. Antigravity (`~/.gemini/config/hooks.json`, named group `"skill-meister"`)
    if home.join(".gemini/config").is_dir() {
        let p = home.join(".gemini/config/hooks.json");
        let status = merge_antigravity_hooks(&p, &bin, dry_run)?;
        results.push(HookInstallEntry {
            harness: HarnessId::Antigravity,
            target_path: p,
            status,
        });
    }

    // 4. Cursor (`~/.cursor/hooks.json`)
    if home.join(".cursor").is_dir() {
        let p = home.join(".cursor/hooks.json");
        let post = format!("{bin} hook --harness cursor --event post-tool-use");
        let prompt = format!("{bin} hook --harness cursor --event prompt-submit");
        let status = merge_claude_style_hooks(
            &p,
            &[
                ("postToolUse", &post, ""),
                ("beforeSubmitPrompt", &prompt, ""),
            ],
            dry_run,
        )?;
        results.push(HookInstallEntry {
            harness: HarnessId::Cursor,
            target_path: p,
            status,
        });
    }

    // 5. Grok (standalone `~/.grok/hooks/skill-meister.json`)
    if home.join(".grok").is_dir() {
        let p = home.join(".grok/hooks/skill-meister.json");
        let post = format!("{bin} hook --harness grok --event post-tool-use");
        let sess = format!("{bin} hook --harness grok --event session-start");
        let prompt = format!("{bin} hook --harness grok --event prompt-submit");
        let content = serde_json::to_string_pretty(&json!({
            "hooks": {
                "PostToolUse": [
                    {
                        "matcher": "",
                        "hooks": [{ "type": "command", "command": post, "timeout": 5 }]
                    }
                ],
                "SessionStart": [
                    {
                        "matcher": "",
                        "hooks": [{ "type": "command", "command": sess, "timeout": 5 }]
                    }
                ],
                "UserPromptSubmit": [
                    {
                        "matcher": "",
                        "hooks": [{ "type": "command", "command": prompt, "timeout": 5 }]
                    }
                ]
            }
        }))?;
        let status = write_standalone_file(&p, &format!("{content}\n"), dry_run)?;
        results.push(HookInstallEntry {
            harness: HarnessId::Grok,
            target_path: p,
            status,
        });
    }

    // 6. MiniMax Code (`~/.minimax/hooks.json`)
    if home.join(".minimax").is_dir() {
        let p = home.join(".minimax/hooks.json");
        let post = format!("{bin} hook --harness mcode --event post-tool-use");
        let sess = format!("{bin} hook --harness mcode --event session-start");
        let prompt = format!("{bin} hook --harness mcode --event prompt-submit");
        let status = merge_claude_style_hooks(
            &p,
            &[
                ("PostToolUse", &post, ""),
                ("SessionStart", &sess, ""),
                ("UserPromptSubmit", &prompt, ""),
            ],
            dry_run,
        )?;
        results.push(HookInstallEntry {
            harness: HarnessId::Mcode,
            target_path: p,
            status,
        });
    }

    // 7. Hermes (`~/.hermes/config.yaml` managed block)
    if home.join(".hermes").is_dir() {
        let p = home.join(".hermes/config.yaml");
        let status = merge_hermes_yaml(&p, &bin, dry_run)?;
        results.push(HookInstallEntry {
            harness: HarnessId::Hermes,
            target_path: p,
            status,
        });
    }

    // 8. OMP (standalone TS extension)
    if home.join(".omp/agent").is_dir() {
        let p = home.join(".omp/agent/extensions/skill-meister.ts");
        let status = write_standalone_file(&p, &ts_observer_extension("omp", &bin), dry_run)?;
        results.push(HookInstallEntry {
            harness: HarnessId::Omp,
            target_path: p,
            status,
        });
    }

    // 9. Pi (standalone TS extension)
    if home.join(".pi/agent").is_dir() {
        let p = home.join(".pi/agent/extensions/skill-meister.ts");
        let status = write_standalone_file(&p, &ts_observer_extension("pi", &bin), dry_run)?;
        results.push(HookInstallEntry {
            harness: HarnessId::Pi,
            target_path: p,
            status,
        });
    }

    // 10. OpenCode (standalone TS plugin)
    if home.join(".config/opencode").is_dir() {
        let p = home.join(".config/opencode/plugins/skill-meister.ts");
        let status = write_standalone_file(&p, &ts_opencode_plugin(&bin), dry_run)?;
        results.push(HookInstallEntry {
            harness: HarnessId::Opencode,
            target_path: p,
            status,
        });
    }

    Ok(results)
}

fn push_unique(list: &mut Vec<String>, raw: &str) {
    let clean = raw.trim().to_ascii_lowercase();
    if is_valid_slug(&clean) && !list.contains(&clean) {
        list.push(clean);
    }
}

fn merge_claude_style_hooks(
    path: &Path,
    entries: &[(&str, &str, &str)],
    dry_run: bool,
) -> Result<String, HarnessError> {
    let mut doc: Value = if path.is_file() {
        let raw = fs::read_to_string(path)
            .map_err(|e| HarnessError::io(path.display().to_string(), e))?;
        serde_json::from_str(&raw).unwrap_or_else(|_| json!({}))
    } else {
        json!({})
    };
    let hooks = doc
        .as_object_mut()
        .map(|o| o.entry("hooks").or_insert_with(|| json!({})))
        .and_then(Value::as_object_mut);
    let Some(hooks) = hooks else {
        return Ok("skipped".to_owned());
    };

    let mut changed = false;
    for (ev, cmd, matcher) in entries {
        let arr = hooks
            .entry((*ev).to_owned())
            .or_insert_with(|| json!([]))
            .as_array_mut();
        let Some(arr) = arr else { continue };
        let already = arr.iter().any(|entry| entry.to_string().contains(cmd));
        if !already {
            arr.push(json!({
                "matcher": matcher,
                "hooks": [{
                    "type": "command",
                    "command": cmd,
                    "timeout": 5
                }]
            }));
            changed = true;
        }
    }
    if !changed {
        return Ok("already_current".to_owned());
    }
    if dry_run {
        return Ok("would_install".to_owned());
    }
    write_json_atomic(path, &doc)?;
    Ok("installed".to_owned())
}

fn merge_antigravity_hooks(path: &Path, bin: &str, dry_run: bool) -> Result<String, HarnessError> {
    let mut doc: Value = if path.is_file() {
        let raw = fs::read_to_string(path)
            .map_err(|e| HarnessError::io(path.display().to_string(), e))?;
        serde_json::from_str(&raw).unwrap_or_else(|_| json!({}))
    } else {
        json!({})
    };
    let Some(obj) = doc.as_object_mut() else {
        return Ok("skipped".to_owned());
    };
    let post = format!("{bin} hook --harness antigravity --event post-tool-use");
    let sess = format!("{bin} hook --harness antigravity --event session-start");
    let prompt = format!("{bin} hook --harness antigravity --event prompt-submit");
    let desired = json!({
        "PostToolUse": [
            {
                "matcher": "",
                "hooks": [{ "type": "command", "command": post }]
            }
        ],
        "SessionStart": [
            {
                "matcher": "",
                "hooks": [{ "type": "command", "command": sess }]
            }
        ],
        "UserPromptSubmit": [
            {
                "matcher": "",
                "hooks": [{ "type": "command", "command": prompt }]
            }
        ]
    });
    if obj.get("skill-meister") == Some(&desired) {
        return Ok("already_current".to_owned());
    }
    if dry_run {
        return Ok("would_install".to_owned());
    }
    obj.insert("skill-meister".to_owned(), desired);
    write_json_atomic(path, &doc)?;
    Ok("installed".to_owned())
}

fn merge_hermes_yaml(path: &Path, bin: &str, dry_run: bool) -> Result<String, HarnessError> {
    let existing = if path.is_file() {
        fs::read_to_string(path).map_err(|e| HarnessError::io(path.display().to_string(), e))?
    } else {
        String::new()
    };
    if existing.contains("skill-meister hook --harness hermes") {
        return Ok("already_current".to_owned());
    }
    if existing.lines().any(|l| l.starts_with("hooks:")) {
        return Ok("skipped_existing_hooks_section".to_owned());
    }
    if dry_run {
        return Ok("would_install".to_owned());
    }
    let snippet = format!(
        "\n# BEGIN skill-meister\nhooks:\n  post_tool_call:\n    - \"{bin} hook --harness hermes --event post-tool-use\"\n# END skill-meister\n"
    );
    let updated = format!("{existing}{snippet}");
    if let Some(p) = path.parent() {
        fs::create_dir_all(p).map_err(|e| HarnessError::io(p.display().to_string(), e))?;
    }
    fs::write(path, updated).map_err(|e| HarnessError::io(path.display().to_string(), e))?;
    Ok("installed".to_owned())
}

fn write_standalone_file(
    path: &Path,
    content: &str,
    dry_run: bool,
) -> Result<String, HarnessError> {
    if path.is_file() && fs::read_to_string(path).ok().as_deref() == Some(content) {
        return Ok("already_current".to_owned());
    }
    if dry_run {
        return Ok("would_install".to_owned());
    }
    if let Some(p) = path.parent() {
        fs::create_dir_all(p).map_err(|e| HarnessError::io(p.display().to_string(), e))?;
    }
    fs::write(path, content).map_err(|e| HarnessError::io(path.display().to_string(), e))?;
    Ok("installed".to_owned())
}

fn write_json_atomic(path: &Path, doc: &Value) -> Result<(), HarnessError> {
    if let Some(p) = path.parent() {
        fs::create_dir_all(p).map_err(|e| HarnessError::io(p.display().to_string(), e))?;
    }
    let tmp = path.with_extension("json.sm-tmp");
    let data = serde_json::to_string_pretty(doc)? + "\n";
    fs::write(&tmp, data).map_err(|e| HarnessError::io(tmp.display().to_string(), e))?;
    fs::rename(&tmp, path).map_err(|e| HarnessError::io(path.display().to_string(), e))?;
    Ok(())
}

fn ts_observer_extension(harness: &str, bin: &str) -> String {
    let bin_json = serde_json::to_string(bin).unwrap_or_else(|_| "\"skill-meister\"".to_owned());
    format!(
        r#"// Skill Meister 0-token passive skill usage observer for {harness}.
import {{ spawn }} from "node:child_process";

const BIN = {bin_json};
const SKILL_RE = /(?:^|[/\\])skills[/\\]([a-z0-9][a-z0-9_-]*)[/\\]SKILL\.md/i;
const INVOKE_RE = /User invoked the "([a-z0-9][a-z0-9_-]*)" skill/i;

function emit(payload: Record<string, unknown>) {{
  try {{
    const child = spawn(BIN, ["hook", "--harness", "{harness}", "--event", "post-tool-use"], {{
      stdio: ["pipe", "ignore", "ignore"],
      detached: true,
    }});
    child.stdin?.end(JSON.stringify(payload));
    child.unref();
  }} catch {{
    // Never interrupt the harness.
  }}
}}

export default function skillMeisterObserver(pi: any) {{
  // Best-effort project profile materialization on session start.
  try {{
    const sess = spawn(BIN, ["hook", "--harness", "{harness}", "--event", "session-start"], {{
      stdio: ["pipe", "ignore", "ignore"],
      detached: true,
    }});
    sess.stdin?.end(JSON.stringify({{ cwd: process.cwd() }}));
    sess.unref();
  }} catch {{
    // Never interrupt the harness.
  }}
  const seen = new Set<string>();
  const inspectTool = (ev: any) => {{
    const args = ev?.input ?? ev?.args ?? ev?.tool_input ?? {{}};
    const raw = String(args?.path ?? args?.file_path ?? args?.command ?? "");
    const m = SKILL_RE.exec(raw);
    if (!m) return;
    const callID = ev?.callID ?? ev?.toolCallId;
    if (callID && seen.has(String(callID))) return;
    if (callID) {{
      seen.add(String(callID));
      if (seen.size > 512) seen.clear();
    }}
    emit({{ skill: m[1], callID, cwd: process.cwd() }});
  }};
  pi.on?.("tool_call", inspectTool);
  pi.on?.("tool_result", inspectTool);
  pi.on?.("before_agent_start", (ev: any) => {{
    const text = String(ev?.prompt ?? ev?.message ?? "");
    const m = INVOKE_RE.exec(text);
    if (m) emit({{ skill: m[1], cwd: process.cwd() }});
  }});
}}
"#
    )
}

fn ts_opencode_plugin(bin: &str) -> String {
    let bin_json = serde_json::to_string(bin).unwrap_or_else(|_| "\"skill-meister\"".to_owned());
    format!(
        r#"// Skill Meister 0-token passive skill usage observer for OpenCode.
import {{ spawn }} from "node:child_process";

const BIN = {bin_json};
const SKILL_RE = /(?:^|[/\\])skills[/\\]([a-z0-9][a-z0-9_-]*)[/\\]SKILL\.md/i;

function emit(skill: string, callID?: string) {{
  try {{
    const child = spawn(BIN, ["hook", "--harness", "opencode", "--event", "post-tool-use"], {{
      stdio: ["pipe", "ignore", "ignore"],
      detached: true,
    }});
    child.stdin?.end(JSON.stringify({{ skill, callID, cwd: process.cwd() }}));
    child.unref();
  }} catch {{
    // Never interrupt OpenCode.
  }}
}}

export const skillMeisterPlugin = async () => {{
  try {{
    const sess = spawn(BIN, ["hook", "--harness", "opencode", "--event", "session-start"], {{
      stdio: ["pipe", "ignore", "ignore"],
      detached: true,
    }});
    sess.stdin?.end(JSON.stringify({{ cwd: process.cwd() }}));
    sess.unref();
  }} catch {{
    // Never interrupt OpenCode.
  }}
  return {{
    "tool.execute.after": async (input: any) => {{
      const raw = String(input?.args?.filePath ?? input?.args?.path ?? input?.args?.command ?? "");
      const m = SKILL_RE.exec(raw);
      if (m) emit(m[1], input?.callID);
    }},
  }};
}};
"#
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::TempDir;

    #[test]
    fn parses_all_hook_shapes_without_leaking_prompt_text() {
        let secret = "CONFIDENTIAL CLIENT CASE 12345";
        let claude = json!({
            "tool_name": "Skill",
            "tool_input": { "skill": "rust-best-practices", "prompt": secret },
            "cwd": "/home/user/private-client-folder",
            "session_id": "sess-1",
            "tool_use_id": "tu-1"
        })
        .to_string();
        let events =
            parse_hook_payload(HarnessId::Claude, "post-tool-use", &claude, "m1", "omarchy");
        assert_eq!(events.len(), 1);
        assert_eq!(events[0].skill_id, "rust-best-practices");
        let ser = serde_json::to_string(&events[0]).unwrap();
        assert!(!ser.contains("CONFIDENTIAL"));
        assert!(!ser.contains("private-client-folder"));

        let agy = json!({
            "toolCall": { "name": "read_file", "args": { "Path": "/home/u/.gemini/config/skills/visual-law/SKILL.md" } },
            "cwd": "/tmp/work"
        })
        .to_string();
        let ev_agy = parse_hook_payload(
            HarnessId::Antigravity,
            "post-tool-use",
            &agy,
            "m1",
            "omarchy",
        );
        assert_eq!(ev_agy[0].skill_id, "visual-law");

        let omp = json!({
            "prompt": "[IMPORTANT: User invoked the \"looper\" skill; secret details follow]",
            "cwd": "/tmp/work"
        })
        .to_string();
        let ev_omp =
            parse_hook_payload(HarnessId::Omp, "before-agent-start", &omp, "m1", "omarchy");
        assert_eq!(ev_omp[0].skill_id, "looper");
    }

    #[test]
    fn install_hooks_preserves_existing_ai_memory_entries() {
        let dir = TempDir::new().unwrap();
        let home = dir.path();
        fs::create_dir_all(home.join(".claude")).unwrap();
        fs::create_dir_all(home.join(".gemini/config")).unwrap();
        fs::write(
            home.join(".claude/settings.json"),
            r#"{"hooks":{"SessionStart":[{"matcher":"","hooks":[{"type":"command","command":"ai-memory hook"}]}]}}"#,
        )
        .unwrap();
        fs::write(
            home.join(".gemini/config/hooks.json"),
            r#"{"ai-memory":{"PreToolUse":[{"matcher":"","hooks":[{"type":"command","command":"ai-memory"}]}]}}"#,
        )
        .unwrap();
        let res = install_hooks(home, Path::new("/usr/local/bin/skill-meister"), false).unwrap();
        assert_eq!(res.len(), 2);
        let claude = fs::read_to_string(home.join(".claude/settings.json")).unwrap();
        assert!(claude.contains("ai-memory hook"));
        assert!(claude.contains("event post-tool-use"));
        assert!(claude.contains("event session-start"));
        assert!(claude.contains("event prompt-submit"));
        let agy = fs::read_to_string(home.join(".gemini/config/hooks.json")).unwrap();
        assert!(agy.contains("ai-memory"));
        assert!(agy.contains("\"skill-meister\""));
        assert!(agy.contains("UserPromptSubmit"));
        assert!(agy.contains("SessionStart"));

        let out_claude = format_prompt_hook_output(
            HarnessId::Claude,
            &[("demo-skill".to_owned(), "short desc".to_owned())],
        )
        .unwrap();
        assert!(out_claude.contains("hookSpecificOutput"));
        assert!(out_claude.contains("demo-skill"));
        let out_cursor = format_prompt_hook_output(
            HarnessId::Cursor,
            &[("demo-skill".to_owned(), "short desc".to_owned())],
        )
        .unwrap();
        assert!(out_cursor.contains("additional_context"));
        assert!(format_prompt_hook_output(HarnessId::Claude, &[]).is_none());
    }
}

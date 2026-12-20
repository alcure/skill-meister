//! Read-only historical transcript backfill and legacy `telemetria.py` JSONL importer.

use std::fs::{self, File};
use std::io::{BufRead, BufReader, Read};
use std::path::Path;
use std::sync::LazyLock;

use regex::Regex;
use rusqlite::{Connection, OpenFlags};
use serde::Serialize;
use serde_json::Value;
use sm_core::model::{
    ArtifactKind, ExperimentRecord, ExperimentVerdict, HarnessId, OutcomeRecord, OutcomeResult,
    UsageEvent, UsageSource, hash_project_path, is_valid_slug, now_rfc3339, short_sha256,
};
use sm_store::Store;
use walkdir::WalkDir;

use crate::HarnessError;

static SKILL_PATH_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?:^|[/\\])skills[/\\]([a-z0-9][a-z0-9_-]*)[/\\]SKILL\.md").expect("valid regex")
});
static CLAUDE_SKILL_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#""name"\s*:\s*"Skill"[^}]{0,240}"skill"\s*:\s*"([a-z0-9][a-z0-9_-]*)""#)
        .expect("valid regex")
});

/// Report returned by [`backfill_transcripts`].
#[derive(Debug, Clone, Default, Serialize)]
pub struct BackfillReport {
    /// Files inspected.
    pub files_scanned: usize,
    /// Metadata-only usage events inserted (deduplicated).
    pub events_inserted: usize,
}

/// Scans local session transcripts read-only for skill reads/invocations and records metadata-only events.
///
/// Never modifies harness logs and never copies prompt text into the store.
///
/// # Errors
/// Returns [`HarnessError`] on SQLite write errors.
pub fn backfill_transcripts(
    home: &Path,
    store: &Store,
    machine_id: &str,
    machine_name: &str,
) -> Result<BackfillReport, HarnessError> {
    let mut report = BackfillReport::default();

    let scan_specs: &[(HarnessId, &str, usize)] = &[
        (HarnessId::Claude, ".claude/projects", 4),
        (HarnessId::Codex, ".codex/sessions", 5),
        (HarnessId::Omp, ".omp/agent/sessions", 4),
        (HarnessId::Pi, ".pi/agent/sessions", 4),
        (HarnessId::Grok, ".grok/sessions", 4),
        (HarnessId::Antigravity, ".gemini/antigravity-cli/brain", 5),
        (HarnessId::Antigravity, ".gemini/antigravity/brain", 5),
    ];

    for (harness, rel, depth) in scan_specs {
        let root = home.join(rel);
        if !root.is_dir() {
            continue;
        }
        for entry in WalkDir::new(&root).max_depth(*depth).into_iter().flatten() {
            if !entry.file_type().is_file() {
                continue;
            }
            let p = entry.path();
            let fname = entry.file_name().to_string_lossy();
            let is_jsonl = fname.ends_with(".jsonl");
            let is_zst = fname.ends_with(".jsonl.zst");
            if !is_jsonl && !is_zst {
                continue;
            }
            report.files_scanned += 1;
            let events = scan_transcript_file(p, *harness, is_zst, machine_id, machine_name);
            if !events.is_empty() {
                report.events_inserted += store.record_usage_batch(&events)?;
            }
        }
    }

    // OpenCode V1/V2 SQLite read-only fallback.
    let opencode_db = home.join(".local/share/opencode/opencode.db");
    if opencode_db.is_file() {
        report.files_scanned += 1;
        let events = scan_opencode_db(&opencode_db, machine_id, machine_name);
        if !events.is_empty() {
            report.events_inserted += store.record_usage_batch(&events)?;
        }
    }

    Ok(report)
}

fn scan_transcript_file(
    path: &Path,
    harness: HarnessId,
    is_zst: bool,
    machine_id: &str,
    machine_name: &str,
) -> Vec<UsageEvent> {
    let text = if is_zst {
        let Ok(file) = File::open(path) else {
            return Vec::new();
        };
        let Ok(decoder) = ruzstd::decoding::StreamingDecoder::new(file) else {
            return Vec::new();
        };
        let mut buf = String::new();
        if decoder
            .take(16 * 1024 * 1024)
            .read_to_string(&mut buf)
            .is_err()
        {
            return Vec::new();
        }
        buf
    } else {
        let Ok(file) = File::open(path) else {
            return Vec::new();
        };
        let reader = BufReader::new(file);
        let mut lines_buf = String::new();
        for line in reader.lines().take(25_000).flatten() {
            if is_actionable_transcript_line(&line) {
                lines_buf.push_str(&line);
                lines_buf.push('\n');
            }
        }
        lines_buf
    };

    let session_hash = Some(short_sha256(&path.display().to_string(), 16));
    let project_hash = hash_project_path(
        path.parent()
            .and_then(|p| p.file_name())
            .and_then(|n| n.to_str())
            .unwrap_or("unknown"),
    );

    let mut events = Vec::new();
    for (idx, line) in text.lines().enumerate() {
        if !is_actionable_transcript_line(line) {
            continue;
        }
        let ts = serde_json::from_str::<Value>(line)
            .ok()
            .and_then(|v| {
                v.get("timestamp")
                    .or_else(|| v.get("ts"))
                    .or_else(|| v.get("created_at"))
                    .and_then(Value::as_str)
                    .map(str::to_owned)
            })
            .unwrap_or_else(now_rfc3339);

        let mut matched = Vec::new();
        for cap in SKILL_PATH_RE.captures_iter(line) {
            if let Some(m) = cap.get(1) {
                let s = m.as_str().to_ascii_lowercase();
                if is_valid_slug(&s) && !matched.contains(&s) {
                    matched.push(s);
                }
            }
        }
        for cap in CLAUDE_SKILL_RE.captures_iter(line) {
            if let Some(m) = cap.get(1) {
                let s = m.as_str().to_ascii_lowercase();
                if is_valid_slug(&s) && !matched.contains(&s) {
                    matched.push(s);
                }
            }
        }
        for skill_id in matched {
            let key = short_sha256(
                &format!(
                    "bf:{}:{harness}:{skill_id}:{}:{idx}",
                    machine_id,
                    session_hash.as_deref().unwrap_or("")
                ),
                32,
            );
            events.push(UsageEvent {
                ingest_key: key,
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
                source: UsageSource::TranscriptBackfill,
                session_hash: session_hash.clone(),
            });
        }
    }
    events
}

fn is_actionable_transcript_line(line: &str) -> bool {
    if !line.contains("SKILL.md") && !line.contains("\"Skill\"") {
        return false;
    }
    // Skip injected skill catalogs and system reminders so passive listings never inflate counts.
    if line.contains("<system-reminder>")
        || line.contains("<available_skills>")
        || line.contains("The following skills are available")
        || line.contains("## Available skills")
        || line.contains("available_skills")
    {
        return false;
    }
    line.contains("\"tool_use\"")
        || line.contains("\"toolCall\"")
        || line.contains("\"function_call\"")
        || line.contains("\"custom_tool_call\"")
        || line.contains("\"read_file\"")
        || line.contains("\"view_file\"")
        || line.contains("\"Read\"")
        || line.contains("\"Skill\"")
        || line.contains("User invoked the ")
}

fn scan_opencode_db(db_path: &Path, machine_id: &str, machine_name: &str) -> Vec<UsageEvent> {
    let Ok(conn) = Connection::open_with_flags(db_path, OpenFlags::SQLITE_OPEN_READ_ONLY) else {
        return Vec::new();
    };
    let mut events = Vec::new();
    if let Ok(mut stmt) =
        conn.prepare("SELECT id, data FROM part WHERE data LIKE '%SKILL.md%' LIMIT 2000")
        && let Ok(rows) =
            stmt.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))
    {
        for (part_id, data) in rows.flatten() {
            for cap in SKILL_PATH_RE.captures_iter(&data) {
                if let Some(m) = cap.get(1) {
                    let skill_id = m.as_str().to_ascii_lowercase();
                    if !is_valid_slug(&skill_id) {
                        continue;
                    }
                    let key = short_sha256(&format!("bf-oc:{machine_id}:{part_id}:{skill_id}"), 32);
                    events.push(UsageEvent {
                        ingest_key: key,
                        ts: now_rfc3339(),
                        skill_id,
                        artifact_kind: ArtifactKind::Skill,
                        skill_hash: None,
                        skill_version: None,
                        harness: HarnessId::Opencode,
                        machine_id: machine_id.to_owned(),
                        machine_name: machine_name.to_owned(),
                        project_hash: hash_project_path("opencode"),
                        project_alias: None,
                        source: UsageSource::TranscriptBackfill,
                        session_hash: Some(short_sha256(&part_id, 16)),
                    });
                }
            }
        }
    }
    events
}

/// Imports historical `OMP-Skills/telemetria/*.jsonl` outcome and experiment logs idempotently.
///
/// # Errors
/// Returns [`HarnessError`] on SQLite write error.
pub fn import_legacy_telemetria(
    home: &Path,
    store: &Store,
    machine_name: &str,
) -> Result<(usize, usize), HarnessError> {
    let dir = home.join(".local/state/OMP-Skills/telemetria");
    if !dir.is_dir() {
        return Ok((0, 0));
    }
    let mut outcomes = Vec::new();
    let mut experiments = Vec::new();
    let Ok(entries) = fs::read_dir(&dir) else {
        return Ok((0, 0));
    };
    for entry in entries.flatten() {
        let p = entry.path();
        if p.extension().and_then(|e| e.to_str()) != Some("jsonl") {
            continue;
        }
        let Ok(raw) = fs::read_to_string(&p) else {
            continue;
        };
        for (idx, line) in raw.lines().enumerate() {
            let trimmed = line.trim();
            if trimmed.is_empty() {
                continue;
            }
            let Ok(v) = serde_json::from_str::<Value>(trimmed) else {
                continue;
            };
            let key = short_sha256(
                &format!(
                    "legacy:{}:{idx}:{trimmed}",
                    p.file_name().and_then(|n| n.to_str()).unwrap_or("")
                ),
                32,
            );
            match v.get("tipo").and_then(Value::as_str) {
                Some("desfecho") => {
                    let Some(skill) = v.get("skill").and_then(Value::as_str) else {
                        continue;
                    };
                    let Some(ts) = v.get("ts").and_then(Value::as_str) else {
                        continue;
                    };
                    let harness = v
                        .get("harness")
                        .and_then(Value::as_str)
                        .unwrap_or("unknown");
                    let resultado = v
                        .get("resultado")
                        .and_then(Value::as_str)
                        .and_then(|s| s.parse::<OutcomeResult>().ok())
                        .unwrap_or(OutcomeResult::Aceito);
                    outcomes.push(OutcomeRecord {
                        ingest_key: key,
                        ts: ts.to_owned(),
                        skill: skill.to_owned(),
                        harness: harness.to_owned(),
                        resultado,
                        rodadas: v.get("rodadas").and_then(Value::as_i64),
                        checagem: v.get("checagem").and_then(Value::as_str).map(str::to_owned),
                        duracao_s: v.get("duracao_s").and_then(Value::as_i64),
                        modelo_familia: v
                            .get("modelo_familia")
                            .and_then(Value::as_str)
                            .map(str::to_owned),
                        tarefa_hash: v
                            .get("tarefa_hash")
                            .and_then(Value::as_str)
                            .map(str::to_owned),
                        tarefa_bytes: v.get("tarefa_bytes").and_then(Value::as_i64),
                        machine_name: machine_name.to_owned(),
                    });
                }
                Some("experimento") => {
                    let Some(id) = v.get("id").and_then(Value::as_str) else {
                        continue;
                    };
                    let Some(ts) = v.get("ts").and_then(Value::as_str) else {
                        continue;
                    };
                    experiments.push(ExperimentRecord {
                        ingest_key: key,
                        ts: ts.to_owned(),
                        id: id.to_owned(),
                        metrica: v.get("metrica").and_then(Value::as_str).map(str::to_owned),
                        limiar: v.get("limiar").and_then(Value::as_str).map(str::to_owned),
                        prazo: v.get("prazo").and_then(Value::as_str).map(str::to_owned),
                        veredito: v
                            .get("veredito")
                            .and_then(Value::as_str)
                            .and_then(|s| s.parse::<ExperimentVerdict>().ok()),
                        data_veredito: v
                            .get("data_veredito")
                            .and_then(Value::as_str)
                            .map(str::to_owned),
                    });
                }
                _ => {}
            }
        }
    }
    let o = store.record_outcome_batch(&outcomes)?;
    let e = store.record_experiment_batch(&experiments)?;
    Ok((o, e))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn backfill_filters_system_reminders_and_keeps_real_tool_reads() {
        let dir = tempfile::TempDir::new().unwrap();
        let file = dir.path().join("session.jsonl");
        let reminder = r#"{"timestamp":"2026-12-20T10:00:00Z","content":"<system-reminder><skills>- pdf: /home/u/.claude/skills/pdf/SKILL.md</skills></system-reminder>"}"#;
        let real_read = r#"{"timestamp":"2026-12-20T10:05:00Z","type":"tool_use","name":"read_file","input":{"path":"/home/u/.claude/skills/rust-best-practices/SKILL.md"}}"#;
        let real_skill = r#"{"timestamp":"2026-12-20T10:06:00Z","type":"tool_use","name":"Skill","input":{"skill":"visual-law"}}"#;
        fs::write(&file, format!("{reminder}\n{real_read}\n{real_skill}\n")).unwrap();
        let evs = scan_transcript_file(&file, HarnessId::Claude, false, "m1", "test");
        let ids: Vec<&str> = evs.iter().map(|e| e.skill_id.as_str()).collect();
        assert!(
            !ids.contains(&"pdf"),
            "reminder catalog must not count: {ids:?}"
        );
        assert!(ids.contains(&"rust-best-practices"));
        assert!(ids.contains(&"visual-law"));
    }
}

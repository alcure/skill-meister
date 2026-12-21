//! Curator planner, structural-only project auto-detector, guardrails, and plan applier.

use std::collections::BTreeSet;
use std::fs;
use std::path::Path;
use std::time::Duration;

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sm_core::model::{
    ArtifactKind, JudgeActionKind, JudgeBackend, JudgePlan, JudgePlanAction, ProjectProfile,
    SkillDelivery, SkillGroup, hash_project_path, now_rfc3339,
};
use sm_store::{ArtifactFilter, Store};
use sm_vault::Vault;
use uuid::Uuid;

use crate::{JudgeError, acp, http};

/// Structural-only workspace summary collected without reading document contents or secrets.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProjectSignals {
    /// Directory basename used as default project name.
    pub project_name: String,
    /// Privacy-preserving 16-hex hash of the workspace path.
    pub project_hash: String,
    /// Detected build/ecosystem marker filenames (e.g., `Cargo.toml`, `package.json`).
    pub detected_markers: Vec<String>,
    /// Top-level entry names (capped at 60, excluding dotfiles except `.github`).
    pub top_level_entries: Vec<String>,
    /// True when directory names or extensions indicate confidential/legal materials.
    pub likely_sensitive: bool,
}

/// Inspects ONLY filenames and manifest presence in `dir`. Never opens or reads file contents.
#[must_use]
pub fn collect_project_signals(dir: &Path) -> ProjectSignals {
    const MARKERS: &[&str] = &[
        "Cargo.toml",
        "package.json",
        "pyproject.toml",
        "requirements.txt",
        "go.mod",
        "Gemfile",
        "pom.xml",
        "build.gradle",
        "CMakeLists.txt",
        "Dockerfile",
        "docker-compose.yml",
        "docker-compose.yaml",
        ".github",
        "tsconfig.json",
        "composer.json",
        "mix.exs",
        "flake.nix",
        "Makefile",
    ];
    const SENSITIVE_HINTS: &[&str] = &[
        "cliente",
        "clientes",
        "processo",
        "processos",
        "juridico",
        "advocacia",
        "confidencial",
        "privado",
        "sigilo",
        "legal",
        "contracts",
        "medical",
        "tax",
        "patient",
    ];

    let project_name = dir
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("project")
        .to_owned();
    let project_hash = hash_project_path(&dir.to_string_lossy());
    let mut detected_markers = Vec::new();
    for m in MARKERS {
        if dir.join(m).exists() {
            detected_markers.push((*m).to_owned());
        }
    }

    let mut top_level_entries = Vec::new();
    let mut doc_files = 0usize;
    let mut code_markers = !detected_markers.is_empty();
    if let Ok(entries) = fs::read_dir(dir) {
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().to_string();
            let lower = name.to_ascii_lowercase();
            if lower.ends_with(".sln") || lower.ends_with(".csproj") {
                detected_markers.push(name.clone());
                code_markers = true;
            }
            if lower.ends_with(".docx") || lower.ends_with(".pdf") || lower.ends_with(".odt") {
                doc_files += 1;
            }
            if (name.starts_with('.') && name != ".github") || top_level_entries.len() >= 60 {
                continue;
            }
            top_level_entries.push(name);
        }
    }
    top_level_entries.sort();
    detected_markers.sort();
    detected_markers.dedup();

    let path_lower = dir.to_string_lossy().to_ascii_lowercase();
    let name_sensitive = SENSITIVE_HINTS.iter().any(|h| path_lower.contains(h));
    let likely_sensitive = name_sensitive || (doc_files >= 2 && !code_markers);

    ProjectSignals {
        project_name,
        project_hash,
        detected_markers,
        top_level_entries,
        likely_sensitive,
    }
}

/// Extracts the outermost balanced JSON object from raw model output (stripping markdown fences).
///
/// # Errors
/// Returns [`JudgeError::InvalidResponse`] if no valid JSON object is found.
pub fn extract_json_object(raw: &str) -> Result<Value, JudgeError> {
    let stripped = strip_code_fences(raw);
    let trimmed = stripped.trim();
    if let Ok(v) = serde_json::from_str::<Value>(trimmed)
        && v.is_object()
    {
        return Ok(v);
    }
    let start = trimmed
        .find('{')
        .ok_or_else(|| JudgeError::InvalidResponse("no JSON object found".to_owned()))?;
    let mut depth = 0usize;
    let mut in_str = false;
    let mut esc = false;
    let mut end_byte = None;
    for (offset, ch) in trimmed[start..].char_indices() {
        if in_str {
            if esc {
                esc = false;
            } else if ch == '\\' {
                esc = true;
            } else if ch == '"' {
                in_str = false;
            }
            continue;
        }
        match ch {
            '"' => in_str = true,
            '{' => depth += 1,
            '}' => {
                depth = depth.saturating_sub(1);
                if depth == 0 {
                    end_byte = Some(start + offset + 1);
                    break;
                }
            }
            _ => {}
        }
    }
    let end = end_byte
        .ok_or_else(|| JudgeError::InvalidResponse("unterminated JSON object".to_owned()))?;
    let val: Value = serde_json::from_str(&trimmed[start..end])?;
    if !val.is_object() {
        return Err(JudgeError::InvalidResponse(
            "expected JSON object".to_owned(),
        ));
    }
    Ok(val)
}

fn strip_code_fences(raw: &str) -> String {
    let t = raw.trim();
    if let Some(after) = t.strip_prefix("```") {
        let after_lang = after.find('\n').map_or(after, |idx| &after[idx + 1..]);
        if let Some(end) = after_lang.rfind("```") {
            return after_lang[..end].trim().to_owned();
        }
    }
    t.to_owned()
}

/// Generates a reviewable catalog curation plan using the configured ACP or HTTP Judge.
///
/// Always protects `Origin::Builtin` skills and all skills/groups pinned global in `JudgeConfig`.
///
/// # Errors
/// Returns [`JudgeError`] if backend is disabled, unreachable, or returns invalid JSON.
pub async fn run_curate_judge(
    vault: &Vault,
    store: &Store,
    key_path: &Path,
) -> Result<JudgePlan, JudgeError> {
    let cfg = vault.get_judge_config()?;
    if cfg.backend == JudgeBackend::Disabled {
        return Err(JudgeError::Disabled);
    }
    let rows = store.list_artifacts(
        &ArtifactFilter {
            kind: Some(ArtifactKind::Skill),
            ..Default::default()
        },
        30,
    )?;
    let groups = vault.list_groups()?;
    let projects = vault.list_projects()?;
    let pinned = vault.pinned_global_skill_ids()?;

    let skill_summaries: Vec<Value> = rows
        .iter()
        .map(|r| {
            let desc: String = r.meta.description.chars().take(160).collect();
            json!({
                "id": r.meta.id,
                "collection": r.meta.collection,
                "delivery": r.meta.delivery.as_str(),
                "enabled": r.meta.enabled,
                "tokens": r.catalog_tokens,
                "uses": r.use_count,
                "last_use": r.last_use,
                "pinned_global": pinned.contains(&r.meta.id),
                "description": desc,
            })
        })
        .collect();
    let group_summaries: Vec<Value> = groups
        .iter()
        .map(|g| {
            json!({
                "id": g.id,
                "name": g.name,
                "enabled": g.enabled,
                "members": g.members,
            })
        })
        .collect();
    let project_summaries: Vec<Value> = projects
        .iter()
        .map(|p| {
            json!({
                "id": p.id,
                "name": p.name,
                "groups": p.groups,
                "sensitive": p.sensitive,
            })
        })
        .collect();
    let pinned_vec: Vec<&String> = pinned.iter().collect();

    let desc_rule = if cfg.allow_description_edits {
        "You may include concise \"edit_description\" actions when a skill description is overly verbose (>180 chars) or unclear."
    } else {
        "Do NOT propose \"edit_description\" actions."
    };
    let system_prompt = "You are Skill Meister's catalog curator. Respond ONLY with a single valid JSON object matching {\"summary\":\"...\",\"actions\":[{\"kind\":\"set_delivery|set_enabled|create_group|update_group|upsert_project|edit_description\",\"target_id\":\"slug\",\"summary\":\"short human label\",\"reason\":\"why\",\"payload\":{...}}]}.";
    let user_prompt = format!(
        "Analyze the catalog below and propose practical optimizations: lower prompt token budget by moving unused or domain-specific native skills to on_demand, group cohesive skills, propose sensible project profiles if helpful, and keep frequently used skills native.\n\nCRITICAL RULE: The following skills are PINNED GLOBAL and MUST remain native and enabled globally: {}. NEVER propose set_delivery=on_demand, set_enabled=false, or project-only relocation for any pinned skill.\n{}\n\nPayload schemas:\n- set_delivery: {{\"delivery\":\"native\"|\"on_demand\"}}\n- set_enabled: {{\"enabled\":true|false}}\n- create_group / update_group: {{\"name\":\"...\",\"description\":\"...\",\"members\":[\"id1\"]}}\n- upsert_project: {{\"name\":\"...\",\"description\":\"...\",\"path_patterns\":[],\"groups\":[],\"enable_skills\":[],\"disable_skills\":[],\"sensitive\":false}}\n- edit_description: {{\"description\":\"concise single line <=160 chars\"}}\n\nKeep the plan concise (at most 25 highest-impact actions).\n\nCATALOG:\n{}",
        serde_json::to_string(&pinned_vec)?,
        desc_rule,
        serde_json::to_string(&json!({
            "skills": skill_summaries,
            "groups": group_summaries,
            "projects": project_summaries,
        }))?
    );

    let (raw, model_used) = match cfg.backend {
        JudgeBackend::Acp => {
            let combined = format!("{system_prompt}\n\n{user_prompt}");
            acp::run_acp_prompt(&cfg, &combined, Duration::from_secs(90)).await?
        }
        JudgeBackend::Http => {
            http::run_http_prompt(
                &cfg,
                key_path,
                system_prompt,
                &user_prompt,
                Duration::from_secs(90),
            )
            .await?
        }
        JudgeBackend::Disabled => return Err(JudgeError::Disabled),
    };

    let parsed = extract_json_object(&raw)?;
    let valid_skills: BTreeSet<String> = rows.iter().map(|r| r.meta.id.clone()).collect();
    let plan = build_curate_plan(
        &parsed,
        cfg.backend.as_str(),
        &model_used,
        &valid_skills,
        &pinned,
        cfg.allow_description_edits,
    );
    store.save_judge_plan(&plan)?;
    Ok(plan)
}

/// Filters and validates raw JSON Curator output into a safe [`JudgePlan`].
#[must_use]
pub fn build_curate_plan(
    parsed: &Value,
    backend_used: &str,
    model_used: &str,
    valid_skills: &BTreeSet<String>,
    pinned_global: &BTreeSet<String>,
    allow_description_edits: bool,
) -> JudgePlan {
    let summary = parsed
        .get("summary")
        .and_then(Value::as_str)
        .unwrap_or("Proposed catalog optimization plan")
        .to_owned();
    let mut actions = Vec::new();
    if let Some(arr) = parsed.get("actions").and_then(Value::as_array) {
        for item in arr {
            let Some(kind_s) = item.get("kind").and_then(Value::as_str) else {
                continue;
            };
            let kind = match kind_s {
                "set_delivery" => JudgeActionKind::SetDelivery,
                "set_enabled" => JudgeActionKind::SetEnabled,
                "create_group" => JudgeActionKind::CreateGroup,
                "update_group" => JudgeActionKind::UpdateGroup,
                "upsert_project" => JudgeActionKind::UpsertProject,
                "edit_description" => JudgeActionKind::EditDescription,
                _ => continue,
            };
            let Some(target_id) = item
                .get("target_id")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
            else {
                continue;
            };
            let payload = item.get("payload").cloned().unwrap_or_else(|| json!({}));

            // Guardrails: never edit unknown skills, never demote/disable pinned global skills.
            match kind {
                JudgeActionKind::SetDelivery => {
                    if !valid_skills.contains(target_id) {
                        continue;
                    }
                    let d = payload
                        .get("delivery")
                        .and_then(Value::as_str)
                        .unwrap_or("");
                    if d == "on_demand" && pinned_global.contains(target_id) {
                        continue;
                    }
                    if d != "native" && d != "on_demand" {
                        continue;
                    }
                }
                JudgeActionKind::SetEnabled => {
                    if !valid_skills.contains(target_id) {
                        continue;
                    }
                    let Some(en) = payload.get("enabled").and_then(Value::as_bool) else {
                        continue;
                    };
                    if !en && pinned_global.contains(target_id) {
                        continue;
                    }
                }
                JudgeActionKind::EditDescription => {
                    if !allow_description_edits || !valid_skills.contains(target_id) {
                        continue;
                    }
                    if payload
                        .get("description")
                        .and_then(Value::as_str)
                        .is_none_or(|d| d.trim().is_empty())
                    {
                        continue;
                    }
                }
                JudgeActionKind::CreateGroup
                | JudgeActionKind::UpdateGroup
                | JudgeActionKind::UpsertProject => {}
            }

            let action_summary = item
                .get("summary")
                .and_then(Value::as_str)
                .unwrap_or(target_id)
                .to_owned();
            let reason = item
                .get("reason")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_owned();
            actions.push(JudgePlanAction {
                index: actions.len(),
                kind,
                target_id: target_id.to_owned(),
                summary: action_summary,
                reason,
                payload,
                selected: true,
                applied: false,
            });
        }
    }

    JudgePlan {
        id: Uuid::new_v4().to_string(),
        scope: "curate".to_owned(),
        status: "pending_review".to_owned(),
        backend_used: backend_used.to_owned(),
        model_used: model_used.to_owned(),
        summary,
        actions,
        created_at: now_rfc3339(),
        applied_at: None,
        git_commit_before: None,
    }
}

/// Proposes a [`ProjectProfile`] from structural directory signals (local heuristic for sensitive repos).
///
/// # Errors
/// Returns [`JudgeError`] if reading Vault/Store fails.
pub async fn run_project_auto_judge(
    vault: &Vault,
    store: &Store,
    project_dir: &Path,
    key_path: &Path,
) -> Result<JudgePlan, JudgeError> {
    let signals = collect_project_signals(project_dir);
    let cfg = vault.get_judge_config()?;
    let groups = vault.list_groups()?;
    let proj_id = slugify(&signals.project_name);

    // Never send sensitive workspaces to external LLMs; use purely local structural heuristics.
    if signals.likely_sensitive || cfg.backend == JudgeBackend::Disabled {
        let mut matched_groups = Vec::new();
        for g in &groups {
            let gid = g.id.to_ascii_lowercase();
            if signals.detected_markers.iter().any(|m| m == "Cargo.toml") && gid.contains("rust") {
                matched_groups.push(g.id.clone());
            }
            if signals
                .detected_markers
                .iter()
                .any(|m| m == "package.json" || m == "tsconfig.json")
                && (gid.contains("design") || gid.contains("frontend") || gid.contains("web"))
            {
                matched_groups.push(g.id.clone());
            }
            if signals.likely_sensitive && (gid.contains("jurid") || gid.contains("legal")) {
                matched_groups.push(g.id.clone());
            }
        }
        matched_groups.sort();
        matched_groups.dedup();
        let reason = if signals.likely_sensitive {
            "Detected locally without calling any external LLM because workspace looks sensitive."
        } else {
            "Detected locally from repository manifest filenames."
        };
        let plan = JudgePlan {
            id: Uuid::new_v4().to_string(),
            scope: "project_auto".to_owned(),
            status: "pending_review".to_owned(),
            backend_used: "local_heuristic".to_owned(),
            model_used: String::new(),
            summary: format!("Auto-detected project profile for {}", signals.project_name),
            actions: vec![JudgePlanAction {
                index: 0,
                kind: JudgeActionKind::UpsertProject,
                target_id: proj_id.clone(),
                summary: format!("Create/update project profile '{proj_id}'"),
                reason: reason.to_owned(),
                payload: json!({
                    "name": signals.project_name,
                    "description": format!("Markers: {}", signals.detected_markers.join(", ")),
                    "project_hashes": [signals.project_hash],
                    "path_patterns": [format!("**/{}", signals.project_name)],
                    "groups": matched_groups,
                    "enable_skills": [],
                    "disable_skills": [],
                    "sensitive": signals.likely_sensitive,
                }),
                selected: true,
                applied: false,
            }],
            created_at: now_rfc3339(),
            applied_at: None,
            git_commit_before: None,
        };
        store.save_judge_plan(&plan)?;
        return Ok(plan);
    }

    let group_ids: Vec<&String> = groups.iter().map(|g| &g.id).collect();
    let system_prompt = "You propose a Skill Meister ProjectProfile from structural filenames ONLY. Respond ONLY with JSON: {\"summary\":\"...\",\"name\":\"...\",\"description\":\"...\",\"groups\":[],\"enable_skills\":[],\"disable_skills\":[],\"sensitive\":false}.";
    let user_prompt = format!(
        "Project structural signals (no file contents):\n{}\nAvailable group IDs: {}\nSelect only relevant groups for this repository stack.",
        serde_json::to_string(&signals)?,
        serde_json::to_string(&group_ids)?,
    );
    let (raw, model_used) = match cfg.backend {
        JudgeBackend::Acp => {
            acp::run_acp_prompt(
                &cfg,
                &format!("{system_prompt}\n\n{user_prompt}"),
                Duration::from_secs(45),
            )
            .await?
        }
        JudgeBackend::Http => {
            http::run_http_prompt(
                &cfg,
                key_path,
                system_prompt,
                &user_prompt,
                Duration::from_secs(45),
            )
            .await?
        }
        JudgeBackend::Disabled => unreachable!(),
    };
    let parsed = extract_json_object(&raw)?;
    let chosen_groups: Vec<String> = parsed
        .get("groups")
        .and_then(Value::as_array)
        .map(|arr| {
            arr.iter()
                .filter_map(Value::as_str)
                .filter(|id| groups.iter().any(|g| g.id == *id))
                .map(str::to_owned)
                .collect()
        })
        .unwrap_or_default();
    let sensitive = parsed
        .get("sensitive")
        .and_then(Value::as_bool)
        .unwrap_or(signals.likely_sensitive);
    let plan = JudgePlan {
        id: Uuid::new_v4().to_string(),
        scope: "project_auto".to_owned(),
        status: "pending_review".to_owned(),
        backend_used: cfg.backend.as_str().to_owned(),
        model_used,
        summary: parsed
            .get("summary")
            .and_then(Value::as_str)
            .unwrap_or("Proposed project profile")
            .to_owned(),
        actions: vec![JudgePlanAction {
            index: 0,
            kind: JudgeActionKind::UpsertProject,
            target_id: proj_id.clone(),
            summary: format!("Create/update project profile '{proj_id}'"),
            reason: "Matched from structural repository manifests.".to_owned(),
            payload: json!({
                "name": parsed.get("name").and_then(Value::as_str).unwrap_or(&signals.project_name),
                "description": parsed.get("description").and_then(Value::as_str).unwrap_or(""),
                "project_hashes": [signals.project_hash],
                "path_patterns": [format!("**/{}", signals.project_name)],
                "groups": chosen_groups,
                "enable_skills": parsed.get("enable_skills").cloned().unwrap_or_else(|| json!([])),
                "disable_skills": parsed.get("disable_skills").cloned().unwrap_or_else(|| json!([])),
                "sensitive": sensitive,
            }),
            selected: true,
            applied: false,
        }],
        created_at: now_rfc3339(),
        applied_at: None,
        git_commit_before: None,
    };
    store.save_judge_plan(&plan)?;
    Ok(plan)
}

/// Applies selected actions from a saved [`JudgePlan`] to the Vault, enforcing pinned-global protection.
///
/// # Errors
/// Returns [`JudgeError`] if the plan is missing or Vault/Store updates fail.
pub fn apply_judge_plan(
    vault: &Vault,
    store: &Store,
    plan_id: &str,
    selected_indices: Option<&[usize]>,
    machine_name: &str,
) -> Result<JudgePlan, JudgeError> {
    let mut plan = store
        .get_judge_plan(plan_id)?
        .ok_or_else(|| JudgeError::PlanNotFound(plan_id.to_owned()))?;
    let pinned = vault.pinned_global_skill_ids()?;
    let commit_before = plan
        .git_commit_before
        .clone()
        .or_else(|| vault.head_commit_sha());
    let mut applied_any = false;
    let mut skipped_any = false;

    for action in &mut plan.actions {
        if action.applied {
            continue;
        }
        let chosen = match selected_indices {
            Some(list) => list.contains(&action.index),
            None => action.selected,
        };
        action.selected = chosen;
        if !chosen {
            skipped_any = true;
            continue;
        }

        match action.kind {
            JudgeActionKind::SetDelivery => {
                let d_str = action
                    .payload
                    .get("delivery")
                    .and_then(Value::as_str)
                    .unwrap_or("native");
                if d_str == "on_demand" && pinned.contains(&action.target_id) {
                    skipped_any = true;
                    continue;
                }
                let delivery = if d_str == "on_demand" {
                    SkillDelivery::OnDemand
                } else {
                    SkillDelivery::Native
                };
                if vault
                    .set_artifact_delivery(
                        ArtifactKind::Skill,
                        &action.target_id,
                        delivery,
                        machine_name,
                    )
                    .is_ok()
                {
                    action.applied = true;
                    applied_any = true;
                }
            }
            JudgeActionKind::SetEnabled => {
                let en = action
                    .payload
                    .get("enabled")
                    .and_then(Value::as_bool)
                    .unwrap_or(true);
                if !en && pinned.contains(&action.target_id) {
                    skipped_any = true;
                    continue;
                }
                if vault
                    .set_artifact_enabled(ArtifactKind::Skill, &action.target_id, en, machine_name)
                    .is_ok()
                {
                    action.applied = true;
                    applied_any = true;
                }
            }
            JudgeActionKind::CreateGroup | JudgeActionKind::UpdateGroup => {
                let existing = vault
                    .list_groups()
                    .unwrap_or_default()
                    .into_iter()
                    .find(|g| g.id == action.target_id);
                let name = action
                    .payload
                    .get("name")
                    .and_then(Value::as_str)
                    .map(str::to_owned)
                    .or_else(|| existing.as_ref().map(|g| g.name.clone()))
                    .unwrap_or_else(|| action.target_id.clone());
                let description = action
                    .payload
                    .get("description")
                    .and_then(Value::as_str)
                    .map(str::to_owned)
                    .or_else(|| existing.as_ref().map(|g| g.description.clone()))
                    .unwrap_or_default();
                let members = string_vec_from_value(action.payload.get("members"))
                    .or_else(|| existing.as_ref().map(|g| g.members.clone()))
                    .unwrap_or_default();
                if vault
                    .upsert_group(
                        SkillGroup {
                            id: action.target_id.clone(),
                            name,
                            description,
                            enabled: true,
                            members,
                            updated_at: now_rfc3339(),
                        },
                        &format!("judge plan group {}", action.target_id),
                    )
                    .is_ok()
                {
                    action.applied = true;
                    applied_any = true;
                }
            }
            JudgeActionKind::UpsertProject => {
                let name = action
                    .payload
                    .get("name")
                    .and_then(Value::as_str)
                    .unwrap_or(&action.target_id)
                    .to_owned();
                let description = action
                    .payload
                    .get("description")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_owned();
                let profile = ProjectProfile {
                    id: slugify(&action.target_id),
                    name,
                    description,
                    path_patterns: string_vec_from_value(action.payload.get("path_patterns"))
                        .unwrap_or_default(),
                    project_hashes: string_vec_from_value(action.payload.get("project_hashes"))
                        .unwrap_or_default(),
                    groups: string_vec_from_value(action.payload.get("groups")).unwrap_or_default(),
                    enable_skills: string_vec_from_value(action.payload.get("enable_skills"))
                        .unwrap_or_default(),
                    disable_skills: string_vec_from_value(action.payload.get("disable_skills"))
                        .unwrap_or_default(),
                    sensitive: action
                        .payload
                        .get("sensitive")
                        .and_then(Value::as_bool)
                        .unwrap_or(false),
                    enabled: true,
                    deleted: false,
                    updated_at: now_rfc3339(),
                };
                if vault
                    .upsert_project(profile, &format!("judge plan project {}", action.target_id))
                    .is_ok()
                {
                    action.applied = true;
                    applied_any = true;
                }
            }
            JudgeActionKind::EditDescription => {
                if let Some(desc) = action.payload.get("description").and_then(Value::as_str)
                    && vault
                        .update_skill_description(&action.target_id, desc, machine_name)
                        .is_ok()
                {
                    action.applied = true;
                    applied_any = true;
                }
            }
        }
    }

    if applied_any {
        store.rebuild_from_vault(vault)?;
    }
    let status = if applied_any && skipped_any {
        "partially_applied"
    } else if applied_any {
        "applied"
    } else {
        plan.status.as_str()
    };
    let applied_at = applied_any.then(now_rfc3339);
    plan.status = status.to_owned();
    plan.applied_at = applied_at.clone();
    plan.git_commit_before = commit_before.clone();
    store.update_judge_plan_status(
        &plan.id,
        &plan.status,
        &plan.actions,
        applied_at.as_deref(),
        commit_before.as_deref(),
    )?;
    Ok(plan)
}

fn string_vec_from_value(v: Option<&Value>) -> Option<Vec<String>> {
    let arr = v?.as_array()?;
    Some(
        arr.iter()
            .filter_map(Value::as_str)
            .map(|s| s.trim().to_owned())
            .filter(|s| !s.is_empty())
            .collect(),
    )
}

fn slugify(raw: &str) -> String {
    let mut out = String::new();
    let mut prev_dash = false;
    for ch in raw.trim().chars() {
        if ch.is_ascii_alphanumeric() {
            out.push(ch.to_ascii_lowercase());
            prev_dash = false;
        } else if !prev_dash && !out.is_empty() {
            out.push('-');
            prev_dash = true;
        }
    }
    let cleaned = out.trim_matches('-').to_owned();
    if cleaned.is_empty() {
        "project".to_owned()
    } else {
        cleaned
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::TempDir;

    #[test]
    fn extract_json_object_handles_fences_and_chatter() {
        let raw = "Sure! Here is the plan:\n```json\n{\"summary\":\"ok\",\"actions\":[{\"kind\":\"set_delivery\"}]}\n```\nDone.";
        let val = extract_json_object(raw).unwrap();
        assert_eq!(val["summary"], "ok");
    }

    #[test]
    fn curate_guardrail_blocks_demoting_pinned_global_and_builtin_skills() {
        let parsed = json!({
            "summary": "test plan",
            "actions": [
                {
                    "kind": "set_delivery",
                    "target_id": "global-pinned",
                    "summary": "demote pinned",
                    "payload": { "delivery": "on_demand" }
                },
                {
                    "kind": "set_enabled",
                    "target_id": "skill-meister",
                    "summary": "disable builtin",
                    "payload": { "enabled": false }
                },
                {
                    "kind": "set_delivery",
                    "target_id": "domain-unused",
                    "summary": "move unused",
                    "payload": { "delivery": "on_demand" }
                },
                {
                    "kind": "edit_description",
                    "target_id": "domain-unused",
                    "summary": "trim desc",
                    "payload": { "description": "Short description" }
                }
            ]
        });
        let valid = BTreeSet::from([
            "global-pinned".to_owned(),
            "skill-meister".to_owned(),
            "domain-unused".to_owned(),
        ]);
        let pinned = BTreeSet::from(["global-pinned".to_owned(), "skill-meister".to_owned()]);
        let plan = build_curate_plan(&parsed, "acp", "mock", &valid, &pinned, false);
        assert_eq!(plan.actions.len(), 1);
        assert_eq!(plan.actions[0].target_id, "domain-unused");
        assert_eq!(plan.actions[0].kind, JudgeActionKind::SetDelivery);
    }

    #[test]
    fn collect_project_signals_detects_rust_and_sensitive_without_reading_files() {
        let dir = TempDir::new().unwrap();
        let rust_dir = dir.path().join("my-rust-app");
        fs::create_dir_all(&rust_dir).unwrap();
        fs::write(rust_dir.join("Cargo.toml"), "[package]\nname='x'\n").unwrap();
        let sig = collect_project_signals(&rust_dir);
        assert!(sig.detected_markers.contains(&"Cargo.toml".to_owned()));
        assert!(!sig.likely_sensitive);

        let legal_dir = dir.path().join("clientes/caso-1");
        fs::create_dir_all(&legal_dir).unwrap();
        fs::write(legal_dir.join("peticao.docx"), "SECRET").unwrap();
        let legal_sig = collect_project_signals(&legal_dir);
        assert!(legal_sig.likely_sensitive);
    }
}

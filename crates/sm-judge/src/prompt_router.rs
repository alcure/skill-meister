//! Hybrid 2-layer prompt router (`fast_only` BM25 default, optional `hybrid` escalation).

use std::collections::BTreeSet;
use std::path::Path;
use std::time::{Duration, Instant};

use serde::Serialize;
use serde_json::{Value, json};
use sm_core::model::{JudgeBackend, PromptJudgeMode};
use sm_store::Store;
use sm_vault::Vault;

use crate::{acp, http, planner::extract_json_object};

/// Result returned by [`evaluate_prompt`]. Never contains the original prompt text.
#[derive(Debug, Clone, Default, Serialize)]
pub struct PromptJudgeResult {
    /// Ordered `(skill_id, short_description)` suggestions for `on_demand` loading.
    pub suggestions: Vec<(String, String)>,
    /// Layer that produced the decision (`off`, `fast_bm25`, `hybrid_acp`, `hybrid_http`).
    pub layer_used: String,
    /// Total latency in milliseconds.
    pub elapsed_ms: u64,
}

/// Evaluates a user prompt against `on_demand` skills using Layer 1 (BM25) and optional Layer 2 (ACP/HTTP).
///
/// Never logs or persists `prompt`. Workspaces marked `sensitive = true` always stay strictly local.
pub async fn evaluate_prompt(
    vault: &Vault,
    store: &Store,
    cwd: Option<&Path>,
    prompt: &str,
    key_path: &Path,
) -> PromptJudgeResult {
    let started = Instant::now();
    let cfg = vault.get_judge_config().unwrap_or_default();
    if cfg.prompt_mode == PromptJudgeMode::Off || prompt.trim().chars().count() < 8 {
        return PromptJudgeResult {
            suggestions: Vec::new(),
            layer_used: "off".to_owned(),
            elapsed_ms: started.elapsed().as_millis() as u64,
        };
    }

    let project = cwd.and_then(|d| vault.match_project(d).ok().flatten());
    let sensitive = project.as_ref().is_some_and(|p| p.sensitive);
    let mut exclude_ids = BTreeSet::new();
    if let Some(ref p) = project
        && let Ok(skills) = vault.resolve_project_skills(p)
    {
        for s in skills {
            exclude_ids.insert(s.id);
        }
    }

    let max_out = cfg.max_prompt_suggestions.clamp(1, 8);
    let matches = store
        .rank_on_demand_for_prompt(prompt, &exclude_ids, 6)
        .unwrap_or_default();

    let bm25_clear = matches.first().is_some_and(|top| {
        let second = matches.get(1).map_or(0.0, |m| m.score);
        top.score >= 3.0 && (matches.len() == 1 || top.score >= second * 1.35)
    });

    let should_escalate = cfg.prompt_mode == PromptJudgeMode::Hybrid
        && !sensitive
        && cfg.backend != JudgeBackend::Disabled
        && !bm25_clear
        && !matches.is_empty();

    if should_escalate {
        let snippet: String = prompt.chars().take(400).collect();
        let candidates: Vec<Value> = matches
            .iter()
            .take(15)
            .map(|m| {
                let d: String = m.description.chars().take(120).collect();
                json!({ "id": m.skill_id, "desc": d })
            })
            .collect();
        let sys = "Select up to the requested number of relevant skill IDs from the candidate list. Respond ONLY with JSON: {\"skills\":[\"id1\",\"id2\"]}.";
        let user = format!(
            "Max: {max_out}\nRequest snippet: {snippet}\nCandidates: {}",
            serde_json::to_string(&candidates).unwrap_or_default()
        );
        let timeout = Duration::from_millis(cfg.hybrid_timeout_ms.clamp(500, 5000));
        let llm_res = match cfg.backend {
            JudgeBackend::Acp => acp::run_acp_prompt(&cfg, &format!("{sys}\n\n{user}"), timeout)
                .await
                .map(|(txt, _)| (txt, "hybrid_acp")),
            JudgeBackend::Http => http::run_http_prompt(&cfg, key_path, sys, &user, timeout)
                .await
                .map(|(txt, _)| (txt, "hybrid_http")),
            JudgeBackend::Disabled => unreachable!(),
        };
        if let Ok((raw, layer)) = llm_res
            && let Ok(val) = extract_json_object(&raw)
            && let Some(arr) = val.get("skills").and_then(Value::as_array)
        {
            let mut picked = Vec::new();
            for item in arr {
                if let Some(id) = item.as_str()
                    && let Some(m) = matches.iter().find(|m| m.skill_id == id)
                    && !picked.iter().any(|(existing, _)| existing == id)
                {
                    picked.push((m.skill_id.clone(), m.description.clone()));
                }
                if picked.len() >= max_out {
                    break;
                }
            }
            if !picked.is_empty() {
                return PromptJudgeResult {
                    suggestions: picked,
                    layer_used: layer.to_owned(),
                    elapsed_ms: started.elapsed().as_millis() as u64,
                };
            }
        }
    }

    let suggestions = matches
        .into_iter()
        .take(max_out)
        .map(|m| (m.skill_id, m.description))
        .collect();
    PromptJudgeResult {
        suggestions,
        layer_used: "fast_bm25".to_owned(),
        elapsed_ms: started.elapsed().as_millis() as u64,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use sm_core::model::{
        ArtifactKind, ArtifactMeta, Origin, ProjectProfile, SkillDelivery, Visibility, now_rfc3339,
    };
    use std::collections::BTreeMap;
    use tempfile::TempDir;

    #[tokio::test]
    async fn evaluate_prompt_fast_only_and_sensitive_blocks_escalation() {
        let dir = TempDir::new().unwrap();
        let vault = Vault::open_or_init(dir.path().join("vault")).unwrap();
        let store = Store::open_in_memory().unwrap();
        let meta = ArtifactMeta {
            id: "imobiliario-test".to_owned(),
            kind: ArtifactKind::Skill,
            name: "imobiliario-test".to_owned(),
            description: "Usucapiao e registro imobiliario".to_owned(),
            collection: "legal".to_owned(),
            tags: Vec::new(),
            clients: None,
            os: None,
            delivery: SkillDelivery::OnDemand,
            enabled: true,
            visibility: Visibility::Private,
            license: None,
            origin: Origin::Local,
            destination: None,
            gate_scope: None,
            legal_gate: false,
            windows_source: None,
            windows_launcher: None,
            installed_key: None,
            omp_group: None,
            content_hash: String::new(),
            revision: 1,
            base_revision: 0,
            updated_at: now_rfc3339(),
            updated_by_machine: "test".to_owned(),
        };
        let files = BTreeMap::from([(
            "SKILL.md".to_owned(),
            (
                b"# Imob\nusucapiao extraordinaria matricula\n".to_vec(),
                false,
            ),
        )]);
        vault.write_artifact_files(meta, &files, "init").unwrap();
        store.rebuild_from_vault(&vault).unwrap();

        let proj_dir = dir.path().join("secret-case");
        std::fs::create_dir_all(&proj_dir).unwrap();
        vault
            .upsert_project(
                ProjectProfile {
                    id: "secret-case".to_owned(),
                    name: "Secret".to_owned(),
                    description: String::new(),
                    path_patterns: vec!["**/secret-case".to_owned()],
                    project_hashes: Vec::new(),
                    groups: Vec::new(),
                    enable_skills: Vec::new(),
                    disable_skills: Vec::new(),
                    sensitive: true,
                    enabled: true,
                    deleted: false,
                    updated_at: now_rfc3339(),
                },
                "proj",
            )
            .unwrap();
        let mut jc = vault.get_judge_config().unwrap();
        jc.prompt_mode = PromptJudgeMode::Hybrid;
        jc.backend = JudgeBackend::Http;
        vault.save_judge_config(jc, "hybrid").unwrap();

        // Even with Hybrid+HTTP configured, sensitive workspace stays on local fast_bm25.
        let res = evaluate_prompt(
            &vault,
            &store,
            Some(&proj_dir),
            "preciso fazer usucapiao extraordinaria",
            &dir.path().join("nonexistent-key"),
        )
        .await;
        assert_eq!(res.layer_used, "fast_bm25");
        assert_eq!(res.suggestions[0].0, "imobiliario-test");
    }
}

//! Lean JSON-RPC 2.0 MCP server powering on-demand skill reads and chat-based management.

use std::collections::BTreeMap;
use std::path::Path;

use serde_json::{Value, json};
use sm_core::model::{
    ArtifactKind, ArtifactMeta, HarnessId, Origin, OutcomeRecord, OutcomeResult, SkillDelivery,
    UsageEvent, UsageSource, Visibility, hash_project_path, is_valid_slug, now_rfc3339,
    short_sha256,
};
use sm_harnesses::{detect_installed_harnesses, scan_drift};
use sm_store::{ArtifactFilter, Store};
use sm_vault::{GitHubSpec, Vault, import_github_repo};

/// Stateless JSON-RPC 2.0 MCP handler backed by a Vault and Store.
#[derive(Clone, Debug)]
pub struct McpServer {
    vault: Vault,
    store: Store,
    machine_id: String,
    machine_name: String,
}

impl McpServer {
    /// Creates a new [`McpServer`].
    #[must_use]
    pub fn new(vault: Vault, store: Store, machine_id: String, machine_name: String) -> Self {
        Self {
            vault,
            store,
            machine_id,
            machine_name,
        }
    }

    /// Processes a single JSON-RPC 2.0 request and returns an optional response (`None` for notifications).
    pub async fn handle_message(&self, msg: &Value, home: &Path) -> Option<Value> {
        let method = msg.get("method").and_then(Value::as_str).unwrap_or("");
        let id = msg.get("id").cloned();

        // Notifications have no `id`.
        if id.is_none() || method.starts_with("notifications/") {
            return None;
        }
        let id = id.unwrap_or(Value::Null);

        match method {
            "initialize" => Some(json!({
                "jsonrpc": "2.0",
                "id": id,
                "result": {
                    "protocolVersion": "2025-03-26",
                    "capabilities": { "tools": { "listChanged": false } },
                    "serverInfo": {
                        "name": "skill-meister",
                        "version": env!("CARGO_PKG_VERSION")
                    },
                    "instructions": "Use skill_search and skill_read to load on-demand skills without bloating prompts. Usage tracking is passive via hooks — never call MCP just to log usage."
                }
            })),
            "ping" => Some(json!({ "jsonrpc": "2.0", "id": id, "result": {} })),
            "tools/list" => Some(json!({
                "jsonrpc": "2.0",
                "id": id,
                "result": { "tools": tool_definitions() }
            })),
            "tools/call" => {
                let name = msg
                    .pointer("/params/name")
                    .and_then(Value::as_str)
                    .unwrap_or("");
                let args = msg
                    .pointer("/params/arguments")
                    .cloned()
                    .unwrap_or_else(|| json!({}));
                let res = self.call_tool(name, &args, home).await;
                match res {
                    Ok(value) => Some(json!({
                        "jsonrpc": "2.0",
                        "id": id,
                        "result": {
                            "content": [{ "type": "text", "text": serde_json::to_string_pretty(&value).unwrap_or_default() }],
                            "isError": false
                        }
                    })),
                    Err(err) => Some(json!({
                        "jsonrpc": "2.0",
                        "id": id,
                        "result": {
                            "content": [{ "type": "text", "text": err }],
                            "isError": true
                        }
                    })),
                }
            }
            _ => Some(json!({
                "jsonrpc": "2.0",
                "id": id,
                "error": { "code": -32601, "message": format!("method not found: {method}") }
            })),
        }
    }

    async fn call_tool(&self, name: &str, args: &Value, home: &Path) -> Result<Value, String> {
        match name {
            "skill_search" => {
                let query = args.get("query").and_then(Value::as_str).map(str::to_owned);
                let kind = args
                    .get("kind")
                    .and_then(Value::as_str)
                    .and_then(|s| s.parse::<ArtifactKind>().ok());
                let delivery = args
                    .get("delivery")
                    .and_then(Value::as_str)
                    .and_then(|s| match s {
                        "native" => Some(SkillDelivery::Native),
                        "on_demand" => Some(SkillDelivery::OnDemand),
                        _ => None,
                    });
                let rows = self
                    .store
                    .list_artifacts(
                        &ArtifactFilter {
                            query,
                            kind,
                            delivery,
                            ..Default::default()
                        },
                        30,
                    )
                    .map_err(|e| e.to_string())?;
                let items: Vec<Value> = rows
                    .into_iter()
                    .take(30)
                    .map(|r| {
                        json!({
                            "id": r.meta.id,
                            "kind": r.meta.kind.as_str(),
                            "description": r.meta.description,
                            "collection": r.meta.collection,
                            "delivery": r.meta.delivery.as_str(),
                            "enabled": r.meta.enabled,
                            "catalog_tokens": r.catalog_tokens,
                            "use_count": r.use_count,
                            "last_use": r.last_use,
                        })
                    })
                    .collect();
                Ok(json!({ "items": items }))
            }
            "skill_read" => {
                let id = args
                    .get("id")
                    .and_then(Value::as_str)
                    .ok_or_else(|| "missing 'id'".to_owned())?;
                let kind = args
                    .get("kind")
                    .and_then(Value::as_str)
                    .and_then(|s| s.parse::<ArtifactKind>().ok())
                    .unwrap_or(ArtifactKind::Skill);
                let file = args
                    .get("file")
                    .and_then(Value::as_str)
                    .unwrap_or("SKILL.md");
                let content = self
                    .vault
                    .read_bundle_file(kind, id, file)
                    .map_err(|e| e.to_string())?;
                let files = self.vault.list_bundle_files(kind, id).unwrap_or_default();
                let meta = self.vault.load_meta(kind, id).ok();
                let harness = args
                    .get("harness")
                    .and_then(Value::as_str)
                    .and_then(|s| s.parse::<HarnessId>().ok())
                    .unwrap_or(HarnessId::Claude);
                let ev = UsageEvent {
                    ingest_key: short_sha256(
                        &format!(
                            "mcp:{}:{}:{}:{}",
                            self.machine_id,
                            id,
                            now_rfc3339(),
                            uuid::Uuid::new_v4()
                        ),
                        32,
                    ),
                    ts: now_rfc3339(),
                    skill_id: id.to_owned(),
                    artifact_kind: kind,
                    skill_hash: meta.as_ref().map(|m| m.content_hash.clone()),
                    skill_version: None,
                    harness,
                    machine_id: self.machine_id.clone(),
                    machine_name: self.machine_name.clone(),
                    project_hash: hash_project_path("mcp"),
                    project_alias: None,
                    source: UsageSource::McpRead,
                    session_hash: None,
                };
                let _ = self.store.record_usage_batch(&[ev]);
                Ok(
                    json!({ "id": id, "kind": kind.as_str(), "file": file, "files": files, "content": content }),
                )
            }
            "skill_save" => {
                let id = args
                    .get("id")
                    .and_then(Value::as_str)
                    .ok_or_else(|| "missing 'id'".to_owned())?;
                if !is_valid_slug(id) {
                    return Err(format!("invalid slug: {id}"));
                }
                let kind = args
                    .get("kind")
                    .and_then(Value::as_str)
                    .and_then(|s| s.parse::<ArtifactKind>().ok())
                    .unwrap_or(ArtifactKind::Skill);
                let file = args
                    .get("file")
                    .and_then(Value::as_str)
                    .unwrap_or("SKILL.md");
                let content = args
                    .get("content")
                    .and_then(Value::as_str)
                    .ok_or_else(|| "missing 'content'".to_owned())?;
                let meta = if self.vault.load_meta(kind, id).is_ok() {
                    self.vault
                        .save_bundle_file(kind, id, file, content, &self.machine_name)
                        .map_err(|e| e.to_string())?
                } else {
                    let fm = sm_core::frontmatter::parse_frontmatter(content);
                    let m = ArtifactMeta {
                        id: id.to_owned(),
                        kind,
                        name: fm.name.unwrap_or_else(|| id.to_owned()),
                        description: fm.description.unwrap_or_default(),
                        collection: args
                            .get("collection")
                            .and_then(Value::as_str)
                            .unwrap_or("general")
                            .to_owned(),
                        tags: Vec::new(),
                        clients: None,
                        os: None,
                        delivery: SkillDelivery::Native,
                        enabled: true,
                        visibility: Visibility::Private,
                        license: fm.license,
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
                        updated_by_machine: self.machine_name.clone(),
                    };
                    let files =
                        BTreeMap::from([(file.to_owned(), (content.as_bytes().to_vec(), false))]);
                    self.vault
                        .write_artifact_files(m, &files, &format!("mcp create {kind}:{id}"))
                        .map_err(|e| e.to_string())?
                };
                self.store
                    .upsert_artifact_from_vault(&self.vault, &meta)
                    .map_err(|e| e.to_string())?;
                Ok(
                    json!({ "saved": true, "id": meta.id, "revision": meta.revision, "content_hash": meta.content_hash }),
                )
            }
            "skill_import_github" => {
                let url = args
                    .get("url")
                    .and_then(Value::as_str)
                    .ok_or_else(|| "missing 'url'".to_owned())?;
                let collection = args
                    .get("collection")
                    .and_then(Value::as_str)
                    .unwrap_or("external");
                let spec = GitHubSpec::parse(url).map_err(|e| e.to_string())?;
                let imported = import_github_repo(
                    &self.vault,
                    &spec,
                    collection,
                    Visibility::Private,
                    None,
                    &self.machine_name,
                    None,
                )
                .await
                .map_err(|e| e.to_string())?;
                for m in &imported {
                    let _ = self.store.upsert_artifact_from_vault(&self.vault, m);
                }
                let ids: Vec<&str> = imported.iter().map(|m| m.id.as_str()).collect();
                Ok(json!({ "imported": ids }))
            }
            "skill_usage_report" => {
                let cold_days = args.get("cold_days").and_then(Value::as_u64).unwrap_or(30);
                let stats = self
                    .store
                    .dashboard_stats(cold_days)
                    .map_err(|e| e.to_string())?;
                let usage = self.store.usage_summary().map_err(|e| e.to_string())?;
                let budgets = self
                    .store
                    .harness_token_budgets()
                    .map_err(|e| e.to_string())?;
                Ok(json!({
                    "stats": stats,
                    "top_skills": usage.into_iter().take(20).collect::<Vec<_>>(),
                    "harness_budgets": budgets
                }))
            }
            "skill_drift_status" => {
                let harnesses = detect_installed_harnesses(home);
                let drift =
                    scan_drift(&self.vault, home, &harnesses, None).map_err(|e| e.to_string())?;
                let conflicts = self.store.list_conflicts(true).map_err(|e| e.to_string())?;
                Ok(json!({ "drift": drift, "open_conflicts": conflicts }))
            }
            "skill_set_delivery" => {
                let id = args
                    .get("id")
                    .and_then(Value::as_str)
                    .ok_or_else(|| "missing 'id'".to_owned())?;
                let mut meta = self
                    .vault
                    .load_meta(ArtifactKind::Skill, id)
                    .map_err(|e| e.to_string())?;
                if let Some(mode) = args.get("delivery").and_then(Value::as_str) {
                    meta.delivery = match mode {
                        "native" => SkillDelivery::Native,
                        "on_demand" => SkillDelivery::OnDemand,
                        other => return Err(format!("invalid delivery mode: {other}")),
                    };
                }
                if let Some(en) = args.get("enabled").and_then(Value::as_bool) {
                    meta.enabled = en;
                }
                meta.base_revision = meta.revision;
                meta.revision += 1;
                meta.updated_at = now_rfc3339();
                meta.updated_by_machine = self.machine_name.clone();
                let saved = self
                    .vault
                    .save_meta(meta, &format!("update lifecycle {id}"))
                    .map_err(|e| e.to_string())?;
                self.store
                    .upsert_artifact_from_vault(&self.vault, &saved)
                    .map_err(|e| e.to_string())?;
                Ok(json!({
                    "id": saved.id,
                    "delivery": saved.delivery.as_str(),
                    "enabled": saved.enabled,
                    "revision": saved.revision
                }))
            }
            "skill_outcome_record" => {
                let skill = args
                    .get("skill")
                    .and_then(Value::as_str)
                    .ok_or_else(|| "missing 'skill'".to_owned())?;
                let harness = args
                    .get("harness")
                    .and_then(Value::as_str)
                    .unwrap_or("unknown");
                let res_s = args
                    .get("result")
                    .and_then(Value::as_str)
                    .ok_or_else(|| "missing 'result'".to_owned())?;
                let resultado = res_s.parse::<OutcomeResult>().map_err(|e| e.to_string())?;
                let rec = OutcomeRecord {
                    ingest_key: short_sha256(
                        &format!("oc:{}:{}:{}", skill, now_rfc3339(), uuid::Uuid::new_v4()),
                        32,
                    ),
                    ts: now_rfc3339(),
                    skill: skill.to_owned(),
                    harness: harness.to_owned(),
                    resultado,
                    rodadas: args.get("rounds").and_then(Value::as_i64),
                    checagem: args
                        .get("check")
                        .and_then(Value::as_str)
                        .map(|s| s.chars().take(200).collect()),
                    duracao_s: args.get("duration_s").and_then(Value::as_i64),
                    modelo_familia: args
                        .get("model_family")
                        .and_then(Value::as_str)
                        .map(str::to_owned),
                    tarefa_hash: None,
                    tarefa_bytes: None,
                    machine_name: self.machine_name.clone(),
                };
                self.store
                    .record_outcome_batch(&[rec])
                    .map_err(|e| e.to_string())?;
                Ok(json!({ "recorded": true }))
            }
            other => Err(format!("unknown tool: {other}")),
        }
    }
}

/// Returns the 8 lean MCP tool definitions exposed by Skill Meister.
#[must_use]
pub fn tool_definitions() -> Vec<Value> {
    vec![
        json!({
            "name": "skill_search",
            "description": "Search catalog artifacts (including on-demand skills) via FTS5.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "query": { "type": "string" },
                    "kind": { "type": "string" },
                    "delivery": { "type": "string", "enum": ["native", "on_demand"] }
                }
            }
        }),
        json!({
            "name": "skill_read",
            "description": "Read a skill's SKILL.md or bundled file on demand (records McpRead usage).",
            "inputSchema": {
                "type": "object",
                "required": ["id"],
                "properties": {
                    "id": { "type": "string" },
                    "kind": { "type": "string" },
                    "file": { "type": "string" },
                    "harness": { "type": "string" }
                }
            }
        }),
        json!({
            "name": "skill_save",
            "description": "Create or edit a skill/artifact file in the Vault and commit to Git.",
            "inputSchema": {
                "type": "object",
                "required": ["id", "content"],
                "properties": {
                    "id": { "type": "string" },
                    "kind": { "type": "string" },
                    "file": { "type": "string" },
                    "collection": { "type": "string" },
                    "content": { "type": "string" }
                }
            }
        }),
        json!({
            "name": "skill_import_github",
            "description": "Import skill(s) from a GitHub owner/repo or URL into the Vault.",
            "inputSchema": {
                "type": "object",
                "required": ["url"],
                "properties": {
                    "url": { "type": "string" },
                    "collection": { "type": "string" }
                }
            }
        }),
        json!({
            "name": "skill_usage_report",
            "description": "Return KPIs, top used skills, and per-harness token budgets.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "cold_days": { "type": "integer" }
                }
            }
        }),
        json!({
            "name": "skill_drift_status",
            "description": "List open sync conflicts and local harness drift.",
            "inputSchema": { "type": "object", "properties": {} }
        }),
        json!({
            "name": "skill_set_delivery",
            "description": "Switch a skill between native/on_demand or enable/disable it across harnesses.",
            "inputSchema": {
                "type": "object",
                "required": ["id"],
                "properties": {
                    "id": { "type": "string" },
                    "delivery": { "type": "string", "enum": ["native", "on_demand"] },
                    "enabled": { "type": "boolean" }
                }
            }
        }),
        json!({
            "name": "skill_outcome_record",
            "description": "Record optional metadata-only outcome telemetry for a skill.",
            "inputSchema": {
                "type": "object",
                "required": ["skill", "result"],
                "properties": {
                    "skill": { "type": "string" },
                    "harness": { "type": "string" },
                    "result": { "type": "string", "enum": ["aceito", "retrabalho", "revertido", "abandonado", "bloqueado"] },
                    "rounds": { "type": "integer" },
                    "check": { "type": "string" }
                }
            }
        }),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::TempDir;

    #[tokio::test]
    async fn mcp_handshake_and_on_demand_read_logs_usage() {
        let dir = TempDir::new().unwrap();
        let vault = Vault::open_or_init(dir.path().join("vault")).unwrap();
        vault.ensure_builtin_skill().unwrap();
        let store = Store::open_in_memory().unwrap();
        store.rebuild_from_vault(&vault).unwrap();
        let server = McpServer::new(vault, store.clone(), "m1".to_owned(), "test".to_owned());

        let init = server
            .handle_message(
                &json!({"jsonrpc":"2.0","id":1,"method":"initialize"}),
                dir.path(),
            )
            .await
            .unwrap();
        assert_eq!(init["result"]["serverInfo"]["name"], "skill-meister");

        let list = server
            .handle_message(
                &json!({"jsonrpc":"2.0","id":2,"method":"tools/list"}),
                dir.path(),
            )
            .await
            .unwrap();
        assert_eq!(list["result"]["tools"].as_array().unwrap().len(), 8);

        let read = server
            .handle_message(
                &json!({"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":"skill_read","arguments":{"id":"skill-meister"}}}),
                dir.path(),
            )
            .await
            .unwrap();
        assert_eq!(read["result"]["isError"], false);
        assert_eq!(store.usage_summary().unwrap()[0].use_count, 1);
    }
}

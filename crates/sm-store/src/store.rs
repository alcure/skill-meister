//! Thread-safe SQLite store serving as the derived index and telemetry database.

mod delivery;
pub use delivery::{Delivery, Receipts};
mod recovery;
pub use recovery::Enrollment;

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::Path;
use std::sync::{Arc, Mutex};

use jiff::Timestamp;
use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use subtle::ConstantTimeEq;
use uuid::Uuid;

use sm_core::model::{
    ArtifactKind, ArtifactMeta, ConflictKind, ConflictRecord, DiscoveredModels, ExperimentRecord,
    ExperimentVerdict, HarnessId, JudgeJob, JudgePlan, JudgePlanAction, MachineInfo, Origin,
    OsTarget, OutcomeRecord, OutcomeResult, RecommendationAction, SkillDelivery,
    SkillRecommendation, Tombstone, UsageEvent, Visibility, now_rfc3339,
};
use sm_vault::Vault;

use crate::StoreError;

/// Thread-safe handle to the Skill Meister SQLite database.
#[derive(Clone, Debug)]
pub struct Store {
    conn: Arc<Mutex<Connection>>,
}

/// Filter parameters for catalog listing and FTS5 search.
#[derive(Debug, Clone, Default)]
pub struct ArtifactFilter {
    /// Full-text search query.
    pub query: Option<String>,
    /// Optional artifact kind filter.
    pub kind: Option<ArtifactKind>,
    /// Optional collection filter.
    pub collection: Option<String>,
    /// Optional harness filter.
    pub harness: Option<HarnessId>,
    /// Optional delivery filter.
    pub delivery: Option<SkillDelivery>,
    /// Optional enabled/disabled filter.
    pub enabled: Option<bool>,
    /// Optional visibility filter.
    pub visibility: Option<Visibility>,
    /// Only return artifacts with an upstream update available.
    pub updates_only: bool,
    /// Optional explicit allowlist of IDs (e.g., members of a skill group).
    pub only_ids: Option<Vec<String>>,
}

/// Local BM25 relevance match returned by the fast prompt router.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PromptMatch {
    /// Skill slug identifier.
    pub skill_id: String,
    /// Display name.
    pub name: String,
    /// Concise skill description.
    pub description: String,
    /// Collection name.
    pub collection: String,
    /// Positive relevance score (higher is better).
    pub score: f64,
}

/// Combined catalog metadata + token estimates + usage aggregates.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ArtifactRow {
    /// Full artifact metadata.
    pub meta: ArtifactMeta,
    /// Estimated prompt-catalog tokens per turn.
    pub catalog_tokens: u64,
    /// Estimated full body tokens.
    pub body_tokens: u64,
    /// Bundle size in bytes.
    pub bundle_bytes: u64,
    /// Total recorded uses.
    pub use_count: u64,
    /// First usage timestamp (RFC 3339), if ever used.
    pub first_use: Option<String>,
    /// Last usage timestamp (RFC 3339), if ever used.
    pub last_use: Option<String>,
    /// Distinct harnesses that accessed this artifact.
    pub harnesses_used: Vec<String>,
    /// Distinct machines that accessed this artifact.
    pub machines_used: Vec<String>,
    /// True if unused for longer than the configured cold window.
    pub is_cold: bool,
}

/// Aggregated usage row per skill.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SkillUsageSummary {
    /// Skill identifier.
    pub skill_id: String,
    /// Total uses.
    pub use_count: u64,
    /// Earliest use timestamp.
    pub first_use: String,
    /// Latest use timestamp.
    pub last_use: String,
    /// Last observed version/hash.
    pub last_hash: Option<String>,
    /// Harnesses that invoked this skill.
    pub harnesses: Vec<String>,
    /// Machines that invoked this skill.
    pub machines: Vec<String>,
}

/// Usage count grouped by harness.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UsageByHarnessRow {
    /// Harness ID string.
    pub harness: String,
    /// Total usage events.
    pub event_count: u64,
    /// Distinct skills used.
    pub distinct_skills: u64,
}

/// Prompt-catalog token budget for one harness.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HarnessBudgetRow {
    /// Harness identifier.
    pub harness: HarnessId,
    /// Number of natively installed skills for this harness.
    pub native_skills: u64,
    /// Number of skills kept on-demand (0 prompt tokens).
    pub on_demand_skills: u64,
    /// Number of disabled skills (0 prompt tokens).
    pub disabled_skills: u64,
    /// Estimated active catalog tokens injected on every turn.
    pub active_catalog_tokens: u64,
    /// Estimated tokens saved by switching skills to on-demand or disabling them.
    pub saved_catalog_tokens: u64,
}

/// Outcome rollup per skill (matching `telemetria.py`).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OutcomeSkillSummary {
    /// Skill name.
    pub skill: String,
    /// Total outcomes.
    pub total: u64,
    /// Accepted outcomes.
    pub aceito: u64,
    /// Rework outcomes.
    pub retrabalho: u64,
    /// Reverted outcomes.
    pub revertido: u64,
    /// Abandoned outcomes.
    pub abandonado: u64,
    /// Blocked outcomes.
    pub bloqueado: u64,
    /// Rework+revert rate (0.0..=1.0).
    pub taxa_retrabalho: f64,
    /// Average rounds, when recorded.
    pub rodadas_media: Option<f64>,
}

/// Experiment rollup summary (matching `telemetria.py`).
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ExperimentSummary {
    /// Total declared experiments.
    pub declarados: u64,
    /// Experiments whose deadline is in the past.
    pub prazo_vencido: u64,
    /// Overdue experiments killed on or before deadline.
    pub mortos_no_prazo: u64,
    /// Fraction killed on time (`mortos_no_prazo / prazo_vencido`).
    pub fracao_mortos_no_prazo: Option<f64>,
}

/// Top-level outcome & experiment telemetry summary.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct OutcomeSummary {
    /// Total outcomes in window.
    pub desfechos: u64,
    /// Revert rate (`revertido / desfechos`).
    pub taxa_revert: f64,
    /// Rework rate (`retrabalho / desfechos`).
    pub taxa_retrabalho: f64,
    /// Per-skill outcome table.
    pub skills: Vec<OutcomeSkillSummary>,
    /// Experiment rollup.
    pub experimentos: ExperimentSummary,
}

/// Public token metadata (never includes the plaintext token or full hash).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ApiTokenInfo {
    /// Token record UUID.
    pub id: String,
    /// Friendly label (e.g., `omarchy`, `mac-mini`, `admin-web`).
    pub label: String,
    /// Role (`client` or `admin`).
    pub role: String,
    /// Creation timestamp (RFC 3339).
    pub created_at: String,
    /// Last successful authentication timestamp.
    pub last_used_at: Option<String>,
    /// Revocation timestamp, if revoked.
    pub revoked_at: Option<String>,
}

/// Overview KPI counts for dashboards and TUIs.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct DashboardStats {
    /// Total skills in catalog.
    pub total_skills: u64,
    /// Total artifacts across all kinds.
    pub total_artifacts: u64,
    /// Skills delivered natively.
    pub native_skills: u64,
    /// Skills set to on-demand.
    pub on_demand_skills: u64,
    /// Skills currently disabled.
    pub disabled_skills: u64,
    /// Skills idle beyond cold window.
    pub cold_skills: u64,
    /// Total estimated catalog tokens across active native skills.
    pub active_catalog_tokens: u64,
    /// Total estimated catalog tokens saved by on-demand or disabled skills.
    pub saved_catalog_tokens: u64,
    /// Active native prompt tokens that could be reclaimed from idle/unused skills.
    pub reclaimable_tokens: u64,
    /// Open sync conflicts and drift entries.
    pub open_conflicts: u64,
    /// External skills with upstream updates available.
    pub updates_available: u64,
    /// Total recorded usage events.
    pub total_usage_events: u64,
    /// Total connected machines.
    pub total_machines: u64,
}

impl Store {
    /// Opens or creates a SQLite database at `path` and applies migrations.
    ///
    /// # Errors
    /// Returns [`StoreError`] if opening or migrating fails.
    pub fn open(path: &Path) -> Result<Self, StoreError> {
        if let Some(parent) = path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        let conn = Connection::open(path)?;
        let store = Self {
            conn: Arc::new(Mutex::new(conn)),
        };
        store.init_schema()?;
        Ok(store)
    }

    /// Opens an in-memory SQLite store (used in tests).
    ///
    /// # Errors
    /// Returns [`StoreError`] if schema initialization fails.
    pub fn open_in_memory() -> Result<Self, StoreError> {
        let conn = Connection::open_in_memory()?;
        let store = Self {
            conn: Arc::new(Mutex::new(conn)),
        };
        store.init_schema()?;
        Ok(store)
    }

    fn init_schema(&self) -> Result<(), StoreError> {
        let conn = self.conn.lock().expect("store lock poisoned");
        conn.execute_batch(
            "PRAGMA journal_mode = WAL;
             PRAGMA synchronous = NORMAL;
             PRAGMA busy_timeout = 5000;

             CREATE TABLE IF NOT EXISTS artifacts (
                 kind TEXT NOT NULL,
                 id TEXT NOT NULL,
                 name TEXT NOT NULL,
                 description TEXT NOT NULL,
                 collection TEXT NOT NULL,
                 delivery TEXT NOT NULL,
                 visibility TEXT NOT NULL,
                 content_hash TEXT NOT NULL,
                 revision INTEGER NOT NULL,
                 base_revision INTEGER NOT NULL,
                 updated_at TEXT NOT NULL,
                 updated_by_machine TEXT NOT NULL,
                 catalog_tokens INTEGER NOT NULL DEFAULT 0,
                 body_tokens INTEGER NOT NULL DEFAULT 0,
                 bundle_bytes INTEGER NOT NULL DEFAULT 0,
                 meta_json TEXT NOT NULL,
                 PRIMARY KEY (kind, id)
             );

             CREATE TABLE IF NOT EXISTS skill_history (
                 seq INTEGER PRIMARY KEY, skill TEXT NOT NULL, rev INTEGER NOT NULL,
                 digest TEXT NOT NULL, source TEXT NOT NULL, seen TEXT NOT NULL,
                 baseline INTEGER NOT NULL, mode TEXT NOT NULL, stamp TEXT NOT NULL, UNIQUE(skill,rev,digest,mode,stamp)
             );
             CREATE TABLE IF NOT EXISTS skill_receipts (
                 event INTEGER NOT NULL, machine TEXT NOT NULL, received TEXT NOT NULL,
                 PRIMARY KEY(event,machine)
             );
             CREATE TRIGGER IF NOT EXISTS skill_observed AFTER INSERT ON artifacts
             WHEN NEW.kind='skill' BEGIN
                 INSERT INTO skill_history(skill,rev,digest,source,seen,baseline,mode,stamp)
                 VALUES(NEW.id,NEW.revision,NEW.content_hash,NEW.updated_by_machine,
                     strftime('%Y-%m-%dT%H:%M:%fZ','now'),0,
                     CASE WHEN json_extract(NEW.meta_json,'$.enabled')=0 THEN 'disabled' ELSE NEW.delivery END,NEW.updated_at)
                 ON CONFLICT DO NOTHING;
             END;
             INSERT OR IGNORE INTO skill_history(skill,rev,digest,source,seen,baseline,mode,stamp)
             SELECT id,revision,content_hash,updated_by_machine,strftime('%Y-%m-%dT%H:%M:%fZ','now'),1,
                 CASE WHEN json_extract(meta_json,'$.enabled')=0 THEN 'disabled' ELSE delivery END,updated_at
             FROM artifacts WHERE kind='skill' AND NOT EXISTS(SELECT 1 FROM skill_history) ORDER BY updated_at;

             CREATE VIRTUAL TABLE IF NOT EXISTS artifacts_fts USING fts5(
                 kind UNINDEXED,
                 id,
                 name,
                 description,
                 collection,
                 tags,
                 body_preview
             );

             CREATE TABLE IF NOT EXISTS tombstones (
                 kind TEXT NOT NULL,
                 id TEXT NOT NULL,
                 destination TEXT,
                 retired_at TEXT NOT NULL,
                 reason TEXT NOT NULL,
                 legal_gate INTEGER NOT NULL DEFAULT 0,
                 PRIMARY KEY (kind, id)
             );

             CREATE TABLE IF NOT EXISTS usage_events (
                 ingest_key TEXT PRIMARY KEY,
                 ts TEXT NOT NULL,
                 skill_id TEXT NOT NULL,
                 artifact_kind TEXT NOT NULL,
                 skill_hash TEXT,
                 skill_version TEXT,
                 harness TEXT NOT NULL,
                 machine_id TEXT NOT NULL,
                 machine_name TEXT NOT NULL,
                 project_hash TEXT NOT NULL,
                 project_alias TEXT,
                 source TEXT NOT NULL,
                 session_hash TEXT
             );
             CREATE INDEX IF NOT EXISTS idx_usage_skill_ts ON usage_events(skill_id, ts);
             CREATE INDEX IF NOT EXISTS idx_usage_harness ON usage_events(harness);
             CREATE INDEX IF NOT EXISTS idx_usage_machine ON usage_events(machine_name);

             CREATE TABLE IF NOT EXISTS outcomes (
                 ingest_key TEXT PRIMARY KEY,
                 ts TEXT NOT NULL,
                 skill TEXT NOT NULL,
                 harness TEXT NOT NULL,
                 resultado TEXT NOT NULL,
                 rodadas INTEGER,
                 checagem TEXT,
                 duracao_s INTEGER,
                 modelo_familia TEXT,
                 tarefa_hash TEXT,
                 tarefa_bytes INTEGER,
                 machine_name TEXT NOT NULL DEFAULT ''
             );

             CREATE TABLE IF NOT EXISTS experiments (
                 ingest_key TEXT PRIMARY KEY,
                 ts TEXT NOT NULL,
                 exp_id TEXT NOT NULL,
                 metrica TEXT,
                 limiar TEXT,
                 prazo TEXT,
                 veredito TEXT,
                 data_veredito TEXT
             );

             CREATE TABLE IF NOT EXISTS conflicts (
                 id TEXT PRIMARY KEY,
                 conflict_kind TEXT NOT NULL,
                 artifact_id TEXT NOT NULL,
                 artifact_kind TEXT NOT NULL,
                 local_hash TEXT NOT NULL,
                 remote_hash TEXT NOT NULL,
                 diff_text TEXT NOT NULL,
                 local_payload_b64 TEXT,
                 remote_payload_b64 TEXT,
                 source_path TEXT,
                 harness TEXT,
                 created_at TEXT NOT NULL,
                 status TEXT NOT NULL
             );

             CREATE TABLE IF NOT EXISTS machines (
                 machine_id TEXT PRIMARY KEY,
                 machine_name TEXT NOT NULL,
                 os TEXT NOT NULL,
                 harnesses_json TEXT NOT NULL,
                 catalog_revision INTEGER NOT NULL DEFAULT 0,
                 last_seen_at TEXT NOT NULL,
                 version TEXT NOT NULL DEFAULT ''
             );

             CREATE TABLE IF NOT EXISTS api_tokens (
                 id TEXT PRIMARY KEY,
                 label TEXT NOT NULL,
                 role TEXT NOT NULL,
                 token_hash TEXT NOT NULL UNIQUE,
                 created_at TEXT NOT NULL,
                 last_used_at TEXT,
                 revoked_at TEXT
             );

             CREATE TABLE IF NOT EXISTS token_recovery (
                 token_id TEXT NOT NULL REFERENCES api_tokens(id) ON DELETE CASCADE,
                 pending INTEGER NOT NULL,
                 key_hash TEXT UNIQUE NOT NULL,
                 sealed_seed BLOB NOT NULL,
                 expires INTEGER NOT NULL,
                 last_step INTEGER NOT NULL DEFAULT -1,
                 failures INTEGER NOT NULL DEFAULT 0,
                 locked_until INTEGER NOT NULL DEFAULT 0,
                 PRIMARY KEY(token_id, pending)
             );

             CREATE TABLE IF NOT EXISTS cursors (
                 cursor_key TEXT PRIMARY KEY,
                 cursor_value TEXT NOT NULL,
                 updated_at TEXT NOT NULL
             );

             CREATE TABLE IF NOT EXISTS project_aliases (
                 project_hash TEXT PRIMARY KEY,
                 alias TEXT NOT NULL
             );

             CREATE TABLE IF NOT EXISTS judge_plans (
                 id TEXT PRIMARY KEY,
                 scope TEXT NOT NULL,
                 status TEXT NOT NULL,
                 backend_used TEXT NOT NULL,
                 model_used TEXT NOT NULL,
                 summary TEXT NOT NULL,
                 actions_json TEXT NOT NULL,
                 created_at TEXT NOT NULL,
                 applied_at TEXT,
                 git_commit_before TEXT
             );

             CREATE TABLE IF NOT EXISTS judge_jobs (
                 id TEXT PRIMARY KEY,
                 job_type TEXT NOT NULL,
                 status TEXT NOT NULL,
                 payload_json TEXT NOT NULL,
                 claimed_by TEXT,
                 result_plan_id TEXT,
                 error TEXT,
                 created_at TEXT NOT NULL,
                 updated_at TEXT NOT NULL
             );

             CREATE TABLE IF NOT EXISTS judge_models_cache (
                 harness TEXT PRIMARY KEY,
                 machine_name TEXT NOT NULL,
                 models_json TEXT NOT NULL,
                 updated_at TEXT NOT NULL
             );",
        )?;
        Ok(())
    }

    /// Rebuilds the derived artifact index, FTS5 table, and tombstones completely from `vault`.
    ///
    /// # Errors
    /// Returns [`StoreError`] on Vault read or SQLite write failure.
    pub fn rebuild_from_vault(&self, vault: &Vault) -> Result<usize, StoreError> {
        let artifacts = vault.list_artifacts()?;
        let manifest = vault.load_manifest()?;
        let mut conn = self.conn.lock().expect("store lock poisoned");
        let tx = conn.transaction()?;
        tx.execute("DELETE FROM artifacts", [])?;
        tx.execute("DELETE FROM artifacts_fts", [])?;
        tx.execute("DELETE FROM tombstones", [])?;

        for meta in &artifacts {
            let (est, body) = vault.estimate_tokens(meta);
            let meta_json = serde_json::to_string(meta)?;
            let preview: String = body.chars().take(4000).collect();
            let tags_str = meta.tags.join(" ");
            tx.execute(
                "INSERT INTO artifacts (
                    kind, id, name, description, collection, delivery, visibility,
                    content_hash, revision, base_revision, updated_at, updated_by_machine,
                    catalog_tokens, body_tokens, bundle_bytes, meta_json
                ) VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15,?16)",
                params![
                    meta.kind.as_str(),
                    meta.id,
                    meta.name,
                    meta.description,
                    meta.collection,
                    meta.delivery.as_str(),
                    meta.visibility.as_str(),
                    meta.content_hash,
                    meta.revision as i64,
                    meta.base_revision as i64,
                    meta.updated_at,
                    meta.updated_by_machine,
                    est.catalog_tokens as i64,
                    est.body_tokens as i64,
                    est.bundle_bytes as i64,
                    meta_json,
                ],
            )?;
            tx.execute(
                "INSERT INTO artifacts_fts (kind, id, name, description, collection, tags, body_preview)
                 VALUES (?1,?2,?3,?4,?5,?6,?7)",
                params![
                    meta.kind.as_str(),
                    meta.id,
                    meta.name,
                    meta.description,
                    meta.collection,
                    tags_str,
                    preview,
                ],
            )?;
        }

        for t in &manifest.tombstones {
            tx.execute(
                "INSERT OR REPLACE INTO tombstones (kind, id, destination, retired_at, reason, legal_gate)
                 VALUES (?1,?2,?3,?4,?5,?6)",
                params![
                    t.kind.as_str(),
                    t.id,
                    t.destination,
                    t.retired_at,
                    t.reason,
                    i64::from(t.legal_gate),
                ],
            )?;
        }

        tx.commit()?;
        Ok(artifacts.len())
    }

    /// Indexes or updates a single artifact from `vault`.
    ///
    /// # Errors
    /// Returns [`StoreError`] on SQLite error.
    pub fn upsert_artifact_from_vault(
        &self,
        vault: &Vault,
        meta: &ArtifactMeta,
    ) -> Result<(), StoreError> {
        let (est, body) = vault.estimate_tokens(meta);
        let meta_json = serde_json::to_string(meta)?;
        let preview: String = body.chars().take(4000).collect();
        let tags_str = meta.tags.join(" ");
        let mut conn = self.conn.lock().expect("store lock poisoned");
        let tx = conn.transaction()?;
        tx.execute(
            "INSERT OR REPLACE INTO artifacts (
                kind, id, name, description, collection, delivery, visibility,
                content_hash, revision, base_revision, updated_at, updated_by_machine,
                catalog_tokens, body_tokens, bundle_bytes, meta_json
            ) VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15,?16)",
            params![
                meta.kind.as_str(),
                meta.id,
                meta.name,
                meta.description,
                meta.collection,
                meta.delivery.as_str(),
                meta.visibility.as_str(),
                meta.content_hash,
                meta.revision as i64,
                meta.base_revision as i64,
                meta.updated_at,
                meta.updated_by_machine,
                est.catalog_tokens as i64,
                est.body_tokens as i64,
                est.bundle_bytes as i64,
                meta_json,
            ],
        )?;
        tx.execute(
            "DELETE FROM artifacts_fts WHERE kind = ?1 AND id = ?2",
            params![meta.kind.as_str(), meta.id],
        )?;
        tx.execute(
            "INSERT INTO artifacts_fts (kind, id, name, description, collection, tags, body_preview)
             VALUES (?1,?2,?3,?4,?5,?6,?7)",
            params![
                meta.kind.as_str(),
                meta.id,
                meta.name,
                meta.description,
                meta.collection,
                tags_str,
                preview,
            ],
        )?;
        tx.commit()?;
        Ok(())
    }

    /// Removes one artifact from the index.
    ///
    /// # Errors
    /// Returns [`StoreError`] on SQLite failure.
    pub fn delete_artifact(&self, kind: ArtifactKind, id: &str) -> Result<(), StoreError> {
        let conn = self.conn.lock().expect("store lock poisoned");
        conn.execute(
            "DELETE FROM artifacts WHERE kind = ?1 AND id = ?2",
            params![kind.as_str(), id],
        )?;
        conn.execute(
            "DELETE FROM artifacts_fts WHERE kind = ?1 AND id = ?2",
            params![kind.as_str(), id],
        )?;
        Ok(())
    }

    /// Lists indexed artifacts joined with usage aggregates and cold-skill flags.
    ///
    /// # Errors
    /// Returns [`StoreError`] on SQLite failure.
    pub fn list_artifacts(
        &self,
        filter: &ArtifactFilter,
        cold_days: u64,
    ) -> Result<Vec<ArtifactRow>, StoreError> {
        let usage_map = self.load_usage_aggregates()?;
        let cold_cutoff = (Timestamp::now()
            - jiff::SignedDuration::from_hours((cold_days * 24) as i64))
        .to_string();

        let conn = self.conn.lock().expect("store lock poisoned");
        let matched_ids: Option<HashMap<(String, String), bool>> = if let Some(ref q) = filter.query
            && !q.trim().is_empty()
        {
            let fts_query = sanitize_fts_query(q);
            if fts_query.is_empty() {
                None
            } else {
                let mut stmt = conn
                    .prepare("SELECT kind, id FROM artifacts_fts WHERE artifacts_fts MATCH ?1")?;
                let rows = stmt.query_map(params![fts_query], |r| {
                    Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
                })?;
                let mut set = HashMap::new();
                for pair in rows.flatten() {
                    set.insert(pair, true);
                }
                Some(set)
            }
        } else {
            None
        };

        let mut stmt = conn.prepare(
            "SELECT kind, id, catalog_tokens, body_tokens, bundle_bytes, meta_json
             FROM artifacts ORDER BY kind, id",
        )?;
        let mut out = Vec::new();
        let iter = stmt.query_map([], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, i64>(2)?,
                r.get::<_, i64>(3)?,
                r.get::<_, i64>(4)?,
                r.get::<_, String>(5)?,
            ))
        })?;
        for row in iter {
            let (kind_s, id_s, cat_tok, body_tok, bytes, json) = row?;
            if let Some(ref set) = matched_ids
                && !set.contains_key(&(kind_s.clone(), id_s.clone()))
            {
                continue;
            }
            let meta: ArtifactMeta = serde_json::from_str(&json)?;
            if let Some(k) = filter.kind
                && meta.kind != k
            {
                continue;
            }
            if let Some(ref c) = filter.collection
                && !c.is_empty()
                && !meta.collection.eq_ignore_ascii_case(c)
            {
                continue;
            }
            if let Some(h) = filter.harness
                && !meta.allows_harness(h)
            {
                continue;
            }
            if let Some(d) = filter.delivery
                && meta.delivery != d
            {
                continue;
            }
            if let Some(en) = filter.enabled
                && meta.enabled != en
            {
                continue;
            }
            if let Some(v) = filter.visibility
                && meta.visibility != v
            {
                continue;
            }
            if filter.updates_only && !meta.origin.has_update() {
                continue;
            }
            if let Some(ref ids) = filter.only_ids
                && !ids.iter().any(|id| id == &meta.id)
            {
                continue;
            }

            let agg = usage_map.get(&meta.id);
            let use_count = agg.map_or(0, |a| a.use_count);
            let first_use = agg.map(|a| a.first_use.clone());
            let last_use = agg.map(|a| a.last_use.clone());
            let is_cold = meta.kind == ArtifactKind::Skill
                && meta.origin != Origin::Builtin
                && match last_use {
                    Some(ref ts) => ts.as_str() < cold_cutoff.as_str(),
                    None => true,
                };
            out.push(ArtifactRow {
                meta,
                catalog_tokens: cat_tok.max(0) as u64,
                body_tokens: body_tok.max(0) as u64,
                bundle_bytes: bytes.max(0) as u64,
                use_count,
                first_use,
                last_use,
                harnesses_used: agg.map_or_else(Vec::new, |a| a.harnesses.clone()),
                machines_used: agg.map_or_else(Vec::new, |a| a.machines.clone()),
                is_cold,
            });
        }
        Ok(out)
    }

    /// Inserts usage events idempotently (duplicates ignored by `ingest_key`).
    ///
    /// # Errors
    /// Returns [`StoreError`] on SQLite error.
    pub fn record_usage_batch(&self, events: &[UsageEvent]) -> Result<usize, StoreError> {
        let mut conn = self.conn.lock().expect("store lock poisoned");
        let tx = conn.transaction()?;
        let mut inserted = 0usize;
        for ev in events {
            let changed = tx.execute(
                "INSERT OR IGNORE INTO usage_events (
                    ingest_key, ts, skill_id, artifact_kind, skill_hash, skill_version,
                    harness, machine_id, machine_name, project_hash, project_alias, source, session_hash
                ) VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13)",
                params![
                    ev.ingest_key,
                    ev.ts,
                    ev.skill_id,
                    ev.artifact_kind.as_str(),
                    ev.skill_hash,
                    ev.skill_version,
                    ev.harness.as_str(),
                    ev.machine_id,
                    ev.machine_name,
                    ev.project_hash,
                    ev.project_alias,
                    ev.source.as_str(),
                    ev.session_hash,
                ],
            )?;
            inserted += changed;
        }
        tx.commit()?;
        Ok(inserted)
    }

    /// Returns aggregated usage summary per skill sorted by descending count.
    ///
    /// # Errors
    /// Returns [`StoreError`] on SQLite failure.
    pub fn usage_summary(&self) -> Result<Vec<SkillUsageSummary>, StoreError> {
        let map = self.load_usage_aggregates()?;
        let mut list: Vec<SkillUsageSummary> = map.into_values().collect();
        list.sort_by(|a, b| {
            b.use_count
                .cmp(&a.use_count)
                .then(a.skill_id.cmp(&b.skill_id))
        });
        Ok(list)
    }

    /// Returns usage counts grouped by harness.
    ///
    /// # Errors
    /// Returns [`StoreError`] on SQLite failure.
    pub fn usage_by_harness(&self) -> Result<Vec<UsageByHarnessRow>, StoreError> {
        let conn = self.conn.lock().expect("store lock poisoned");
        let mut stmt = conn.prepare(
            "SELECT harness, COUNT(*), COUNT(DISTINCT skill_id)
             FROM usage_events GROUP BY harness ORDER BY COUNT(*) DESC",
        )?;
        let rows = stmt.query_map([], |r| {
            Ok(UsageByHarnessRow {
                harness: r.get(0)?,
                event_count: r.get::<_, i64>(1)?.max(0) as u64,
                distinct_skills: r.get::<_, i64>(2)?.max(0) as u64,
            })
        })?;
        Ok(rows.filter_map(Result::ok).collect())
    }

    /// Returns active prompt-catalog token budgets and savings per harness.
    ///
    /// # Errors
    /// Returns [`StoreError`] on SQLite failure.
    pub fn harness_token_budgets(&self) -> Result<Vec<HarnessBudgetRow>, StoreError> {
        let artifacts = self.list_artifacts(&ArtifactFilter::default(), 30)?;
        let mut out = Vec::new();
        for harness in HarnessId::ALL {
            let mut native_skills = 0u64;
            let mut on_demand_skills = 0u64;
            let mut disabled_skills = 0u64;
            let mut active_catalog_tokens = 0u64;
            let mut saved_catalog_tokens = 0u64;
            for row in &artifacts {
                if row.meta.kind != ArtifactKind::Skill || !row.meta.allows_harness(*harness) {
                    continue;
                }
                if !row.meta.enabled {
                    disabled_skills += 1;
                    saved_catalog_tokens += row.catalog_tokens;
                    continue;
                }
                match row.meta.delivery {
                    SkillDelivery::Native => {
                        native_skills += 1;
                        active_catalog_tokens += row.catalog_tokens;
                    }
                    SkillDelivery::OnDemand => {
                        on_demand_skills += 1;
                        saved_catalog_tokens += row.catalog_tokens;
                    }
                }
            }
            out.push(HarnessBudgetRow {
                harness: *harness,
                native_skills,
                on_demand_skills,
                disabled_skills,
                active_catalog_tokens,
                saved_catalog_tokens,
            });
        }
        Ok(out)
    }

    /// Computes overview KPIs for dashboards and TUIs.
    ///
    /// # Errors
    /// Returns [`StoreError`] on SQLite failure.
    pub fn dashboard_stats(&self, cold_days: u64) -> Result<DashboardStats, StoreError> {
        let rows = self.list_artifacts(&ArtifactFilter::default(), cold_days)?;
        let mut stats = DashboardStats {
            total_artifacts: rows.len() as u64,
            ..Default::default()
        };
        for row in &rows {
            if row.meta.origin.has_update() {
                stats.updates_available += 1;
            }
            if row.meta.kind == ArtifactKind::Skill {
                stats.total_skills += 1;
                if !row.meta.enabled {
                    stats.disabled_skills += 1;
                    stats.saved_catalog_tokens += row.catalog_tokens;
                } else {
                    match row.meta.delivery {
                        SkillDelivery::Native => {
                            stats.native_skills += 1;
                            stats.active_catalog_tokens += row.catalog_tokens;
                            if row.is_cold || row.use_count == 0 {
                                stats.reclaimable_tokens += row.catalog_tokens;
                            }
                        }
                        SkillDelivery::OnDemand => {
                            stats.on_demand_skills += 1;
                            stats.saved_catalog_tokens += row.catalog_tokens;
                        }
                    }
                    if row.is_cold {
                        stats.cold_skills += 1;
                    }
                }
            }
        }
        let conn = self.conn.lock().expect("store lock poisoned");
        stats.open_conflicts = conn.query_row(
            "SELECT COUNT(*) FROM conflicts WHERE status = 'open'",
            [],
            |r| r.get::<_, i64>(0),
        )? as u64;
        stats.total_usage_events = conn.query_row("SELECT COUNT(*) FROM usage_events", [], |r| {
            r.get::<_, i64>(0)
        })? as u64;
        stats.total_machines =
            conn.query_row("SELECT COUNT(*) FROM machines", [], |r| r.get::<_, i64>(0))? as u64;
        Ok(stats)
    }

    /// Generates explainable cleanup recommendations based on usage and outcome history.
    ///
    /// # Errors
    /// Returns [`StoreError`] on SQLite failure.
    pub fn recommendations(&self, cold_days: u64) -> Result<Vec<SkillRecommendation>, StoreError> {
        self.recommendations_excluding(cold_days, &BTreeSet::new())
    }

    /// Generates cleanup recommendations while protecting `excluded_ids` (e.g., pinned global skills).
    ///
    /// # Errors
    /// Returns [`StoreError`] on SQLite failure.
    pub fn recommendations_excluding(
        &self,
        cold_days: u64,
        excluded_ids: &BTreeSet<String>,
    ) -> Result<Vec<SkillRecommendation>, StoreError> {
        let rows = self.list_artifacts(
            &ArtifactFilter {
                kind: Some(ArtifactKind::Skill),
                ..Default::default()
            },
            cold_days,
        )?;
        let outcomes = self.outcome_summary(90).unwrap_or_default();
        let outcome_map: HashMap<&str, &OutcomeSkillSummary> = outcomes
            .skills
            .iter()
            .map(|o| (o.skill.as_str(), o))
            .collect();

        let mut recs = Vec::new();
        for row in rows {
            if row.meta.origin == Origin::Builtin || excluded_ids.contains(&row.meta.id) {
                continue;
            }
            let oc = outcome_map.get(row.meta.id.as_str()).copied();
            let high_rework = oc.is_some_and(|o| o.total >= 3 && o.taxa_retrabalho >= 0.45);
            let rec = if !row.meta.enabled && row.use_count == 0 {
                Some((
                    RecommendationAction::ConsiderRemove,
                    "Disabled and never used across synced machines.".to_owned(),
                    0u64,
                ))
            } else if row.meta.enabled && high_rework {
                let pct = oc.map_or(0.0, |o| o.taxa_retrabalho * 100.0);
                Some((
                    RecommendationAction::Disable,
                    format!("High rework or revert rate ({pct:.0}% over 90 days)."),
                    if row.meta.delivery == SkillDelivery::Native {
                        row.catalog_tokens
                    } else {
                        0
                    },
                ))
            } else if row.meta.enabled
                && row.meta.delivery == SkillDelivery::Native
                && row.use_count == 0
            {
                Some((
                    RecommendationAction::SwitchOnDemand,
                    "Never used yet. Move to on-demand to reclaim prompt tokens while keeping it searchable.".to_owned(),
                    row.catalog_tokens,
                ))
            } else if row.meta.enabled && row.meta.delivery == SkillDelivery::Native && row.is_cold
            {
                Some((
                    RecommendationAction::SwitchOnDemand,
                    format!(
                        "Idle for more than {cold_days} days. Move to on-demand to save prompt tokens."
                    ),
                    row.catalog_tokens,
                ))
            } else if row.meta.enabled
                && row.meta.delivery == SkillDelivery::OnDemand
                && row.use_count == 0
            {
                Some((
                    RecommendationAction::Disable,
                    "On-demand and never accessed. Safe candidate to disable.".to_owned(),
                    0,
                ))
            } else {
                None
            };

            if let Some((action, reason, reclaimable_tokens)) = rec {
                recs.push(SkillRecommendation {
                    skill_id: row.meta.id,
                    action,
                    reason,
                    use_count: row.use_count,
                    last_use: row.last_use,
                    catalog_tokens: row.catalog_tokens,
                    reclaimable_tokens,
                    collection: row.meta.collection,
                });
            }
        }

        recs.sort_by(|a, b| {
            b.reclaimable_tokens
                .cmp(&a.reclaimable_tokens)
                .then(a.use_count.cmp(&b.use_count))
                .then(a.skill_id.cmp(&b.skill_id))
        });
        Ok(recs)
    }

    /// Removes only `transcript_backfill` usage events so clean re-backfill does not affect live hooks.
    /// When `machine_id` is `Some`, only rows originating from that machine are cleared.
    ///
    /// # Errors
    /// Returns [`StoreError`] on SQLite failure.
    pub fn clear_backfill_events(&self, machine_id: Option<&str>) -> Result<usize, StoreError> {
        let conn = self.conn.lock().expect("store lock poisoned");
        match machine_id {
            Some(mid) => Ok(conn.execute(
                "DELETE FROM usage_events WHERE source = 'transcript_backfill' AND machine_id = ?1",
                params![mid],
            )?),
            None => Ok(conn.execute(
                "DELETE FROM usage_events WHERE source = 'transcript_backfill'",
                [],
            )?),
        }
    }

    /// Inserts outcome records idempotently.
    ///
    /// # Errors
    /// Returns [`StoreError`] on SQLite error.
    pub fn record_outcome_batch(&self, records: &[OutcomeRecord]) -> Result<usize, StoreError> {
        let mut conn = self.conn.lock().expect("store lock poisoned");
        let tx = conn.transaction()?;
        let mut inserted = 0usize;
        for r in records {
            let changed = tx.execute(
                "INSERT OR IGNORE INTO outcomes (
                    ingest_key, ts, skill, harness, resultado, rodadas, checagem,
                    duracao_s, modelo_familia, tarefa_hash, tarefa_bytes, machine_name
                ) VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12)",
                params![
                    r.ingest_key,
                    r.ts,
                    r.skill,
                    r.harness,
                    r.resultado.as_str(),
                    r.rodadas,
                    r.checagem,
                    r.duracao_s,
                    r.modelo_familia,
                    r.tarefa_hash,
                    r.tarefa_bytes,
                    r.machine_name,
                ],
            )?;
            inserted += changed;
        }
        tx.commit()?;
        Ok(inserted)
    }

    /// Inserts experiment records idempotently.
    ///
    /// # Errors
    /// Returns [`StoreError`] on SQLite error.
    pub fn record_experiment_batch(
        &self,
        records: &[ExperimentRecord],
    ) -> Result<usize, StoreError> {
        let mut conn = self.conn.lock().expect("store lock poisoned");
        let tx = conn.transaction()?;
        let mut inserted = 0usize;
        for r in records {
            let changed = tx.execute(
                "INSERT OR IGNORE INTO experiments (
                    ingest_key, ts, exp_id, metrica, limiar, prazo, veredito, data_veredito
                ) VALUES (?1,?2,?3,?4,?5,?6,?7,?8)",
                params![
                    r.ingest_key,
                    r.ts,
                    r.id,
                    r.metrica,
                    r.limiar,
                    r.prazo,
                    r.veredito.map(ExperimentVerdict::as_str),
                    r.data_veredito,
                ],
            )?;
            inserted += changed;
        }
        tx.commit()?;
        Ok(inserted)
    }

    /// Computes outcome and experiment rollups matching `OMP-Skills/Scripts/telemetria.py`.
    ///
    /// # Errors
    /// Returns [`StoreError`] on SQLite failure.
    pub fn outcome_summary(&self, days: u64) -> Result<OutcomeSummary, StoreError> {
        let since =
            (Timestamp::now() - jiff::SignedDuration::from_hours((days * 24) as i64)).to_string();
        let today = Timestamp::now()
            .to_string()
            .chars()
            .take(10)
            .collect::<String>();
        let conn = self.conn.lock().expect("store lock poisoned");

        let mut stmt =
            conn.prepare("SELECT skill, resultado, rodadas FROM outcomes WHERE ts >= ?1")?;
        #[derive(Default)]
        struct Bucket {
            total: u64,
            aceito: u64,
            retrabalho: u64,
            revertido: u64,
            abandonado: u64,
            bloqueado: u64,
            rodadas_sum: i64,
            rodadas_n: u64,
        }
        let mut by_skill: BTreeMap<String, Bucket> = BTreeMap::new();
        let rows = stmt.query_map(params![since], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, Option<i64>>(2)?,
            ))
        })?;
        let mut total = 0u64;
        let mut revertido_total = 0u64;
        let mut retrabalho_total = 0u64;
        for row in rows.flatten() {
            let (skill, res_s, rodadas) = row;
            let b = by_skill.entry(skill).or_default();
            b.total += 1;
            total += 1;
            match res_s.parse::<OutcomeResult>().ok() {
                Some(OutcomeResult::Aceito) => b.aceito += 1,
                Some(OutcomeResult::Retrabalho) => {
                    b.retrabalho += 1;
                    retrabalho_total += 1;
                }
                Some(OutcomeResult::Revertido) => {
                    b.revertido += 1;
                    revertido_total += 1;
                }
                Some(OutcomeResult::Abandonado) => b.abandonado += 1,
                Some(OutcomeResult::Bloqueado) => b.bloqueado += 1,
                None => {}
            }
            if let Some(n) = rodadas {
                b.rodadas_sum += n;
                b.rodadas_n += 1;
            }
        }
        let skills = by_skill
            .into_iter()
            .map(|(skill, b)| OutcomeSkillSummary {
                skill,
                total: b.total,
                aceito: b.aceito,
                retrabalho: b.retrabalho,
                revertido: b.revertido,
                abandonado: b.abandonado,
                bloqueado: b.bloqueado,
                taxa_retrabalho: if b.total > 0 {
                    ((b.retrabalho + b.revertido) as f64 / b.total as f64 * 1000.0).round() / 1000.0
                } else {
                    0.0
                },
                rodadas_media: if b.rodadas_n > 0 {
                    Some((b.rodadas_sum as f64 / b.rodadas_n as f64 * 100.0).round() / 100.0)
                } else {
                    None
                },
            })
            .collect();

        let mut estmt =
            conn.prepare("SELECT exp_id, prazo, veredito, data_veredito FROM experiments")?;
        let mut declared: HashMap<String, Option<String>> = HashMap::new();
        let mut verdicts: HashMap<String, Vec<(String, Option<String>)>> = HashMap::new();
        let erows = estmt.query_map([], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, Option<String>>(1)?,
                r.get::<_, Option<String>>(2)?,
                r.get::<_, Option<String>>(3)?,
            ))
        })?;
        for row in erows.flatten() {
            let (id, prazo, veredito, data_v) = row;
            if let Some(v) = veredito {
                verdicts.entry(id).or_default().push((v, data_v));
            } else {
                declared.insert(id, prazo);
            }
        }
        let mut overdue = 0u64;
        let mut killed_on_time = 0u64;
        for (id, prazo) in &declared {
            let Some(limit) = prazo else { continue };
            if limit.as_str() > today.as_str() {
                continue;
            }
            overdue += 1;
            if let Some(vs) = verdicts.get(id)
                && vs.iter().any(|(v, dv)| {
                    v == "matou" && dv.as_deref().is_none_or(|d| d <= limit.as_str())
                })
            {
                killed_on_time += 1;
            }
        }

        Ok(OutcomeSummary {
            desfechos: total,
            taxa_revert: if total > 0 {
                (revertido_total as f64 / total as f64 * 1000.0).round() / 1000.0
            } else {
                0.0
            },
            taxa_retrabalho: if total > 0 {
                (retrabalho_total as f64 / total as f64 * 1000.0).round() / 1000.0
            } else {
                0.0
            },
            skills,
            experimentos: ExperimentSummary {
                declarados: declared.len() as u64,
                prazo_vencido: overdue,
                mortos_no_prazo: killed_on_time,
                fracao_mortos_no_prazo: if overdue > 0 {
                    Some((killed_on_time as f64 / overdue as f64 * 1000.0).round() / 1000.0)
                } else {
                    None
                },
            },
        })
    }

    /// Inserts or updates a conflict or drift entry.
    ///
    /// # Errors
    /// Returns [`StoreError`] on SQLite error.
    pub fn upsert_conflict(&self, c: &ConflictRecord) -> Result<(), StoreError> {
        let conn = self.conn.lock().expect("store lock poisoned");
        conn.execute(
            "INSERT OR REPLACE INTO conflicts (
                id, conflict_kind, artifact_id, artifact_kind, local_hash, remote_hash,
                diff_text, local_payload_b64, remote_payload_b64, source_path, harness,
                created_at, status
            ) VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13)",
            params![
                c.id,
                match c.conflict_kind {
                    ConflictKind::SyncDivergence => "sync_divergence",
                    ConflictKind::HarnessDrift => "harness_drift",
                },
                c.artifact_id,
                c.artifact_kind.as_str(),
                c.local_hash,
                c.remote_hash,
                c.diff_text,
                c.local_payload_b64,
                c.remote_payload_b64,
                c.source_path,
                c.harness.map(HarnessId::as_str),
                c.created_at,
                c.status,
            ],
        )?;
        Ok(())
    }

    /// Lists conflicts, optionally restricted to `open`.
    ///
    /// # Errors
    /// Returns [`StoreError`] on SQLite failure.
    pub fn list_conflicts(&self, open_only: bool) -> Result<Vec<ConflictRecord>, StoreError> {
        let conn = self.conn.lock().expect("store lock poisoned");
        let sql = if open_only {
            "SELECT id, conflict_kind, artifact_id, artifact_kind, local_hash, remote_hash,
                    diff_text, local_payload_b64, remote_payload_b64, source_path, harness,
                    created_at, status
             FROM conflicts WHERE status = 'open' ORDER BY created_at DESC"
        } else {
            "SELECT id, conflict_kind, artifact_id, artifact_kind, local_hash, remote_hash,
                    diff_text, local_payload_b64, remote_payload_b64, source_path, harness,
                    created_at, status
             FROM conflicts ORDER BY created_at DESC"
        };
        let mut stmt = conn.prepare(sql)?;
        let rows = stmt.query_map([], |r| {
            let ck: String = r.get(1)?;
            let ak: String = r.get(3)?;
            let hs: Option<String> = r.get(10)?;
            Ok(ConflictRecord {
                id: r.get(0)?,
                conflict_kind: if ck == "harness_drift" {
                    ConflictKind::HarnessDrift
                } else {
                    ConflictKind::SyncDivergence
                },
                artifact_id: r.get(2)?,
                artifact_kind: ak.parse().unwrap_or(ArtifactKind::Skill),
                local_hash: r.get(4)?,
                remote_hash: r.get(5)?,
                diff_text: r.get(6)?,
                local_payload_b64: r.get(7)?,
                remote_payload_b64: r.get(8)?,
                source_path: r.get(9)?,
                harness: hs.and_then(|s| s.parse().ok()),
                created_at: r.get(11)?,
                status: r.get(12)?,
            })
        })?;
        Ok(rows.filter_map(Result::ok).collect())
    }

    /// Marks a conflict record with a new resolution status.
    ///
    /// # Errors
    /// Returns [`StoreError`] on SQLite failure.
    pub fn set_conflict_status(&self, id: &str, status: &str) -> Result<(), StoreError> {
        let conn = self.conn.lock().expect("store lock poisoned");
        conn.execute(
            "UPDATE conflicts SET status = ?1 WHERE id = ?2",
            params![status, id],
        )?;
        Ok(())
    }

    /// Retrieves one conflict record by ID.
    ///
    /// # Errors
    /// Returns [`StoreError`] on SQLite failure.
    pub fn get_conflict(&self, id: &str) -> Result<Option<ConflictRecord>, StoreError> {
        Ok(self.list_conflicts(false)?.into_iter().find(|c| c.id == id))
    }

    /// Upserts a connected machine heartbeat.
    ///
    /// # Errors
    /// Returns [`StoreError`] on SQLite failure.
    pub fn upsert_machine(&self, m: &MachineInfo) -> Result<(), StoreError> {
        let conn = self.conn.lock().expect("store lock poisoned");
        let harnesses_json = serde_json::to_string(&m.harnesses)?;
        conn.execute(
            "INSERT OR REPLACE INTO machines (
                machine_id, machine_name, os, harnesses_json, catalog_revision, last_seen_at, version
            ) VALUES (?1,?2,?3,?4,?5,?6,?7)",
            params![
                m.machine_id,
                m.machine_name,
                m.os.as_str(),
                harnesses_json,
                m.catalog_revision as i64,
                m.last_seen_at,
                m.version,
            ],
        )?;
        Ok(())
    }

    /// Lists all machines ordered by most recently seen.
    ///
    /// # Errors
    /// Returns [`StoreError`] on SQLite failure.
    pub fn list_machines(&self) -> Result<Vec<MachineInfo>, StoreError> {
        let conn = self.conn.lock().expect("store lock poisoned");
        let mut stmt = conn.prepare(
            "SELECT machine_id, machine_name, os, harnesses_json, catalog_revision, last_seen_at, version
             FROM machines ORDER BY last_seen_at DESC",
        )?;
        let rows = stmt.query_map([], |r| {
            let os_s: String = r.get(2)?;
            let h_json: String = r.get(3)?;
            let harnesses: Vec<HarnessId> = serde_json::from_str(&h_json).unwrap_or_default();
            Ok(MachineInfo {
                machine_id: r.get(0)?,
                machine_name: r.get(1)?,
                os: os_s.parse().unwrap_or(OsTarget::Linux),
                harnesses,
                catalog_revision: r.get::<_, i64>(4)?.max(0) as u64,
                last_seen_at: r.get(5)?,
                version: r.get(6)?,
            })
        })?;
        Ok(rows.filter_map(Result::ok).collect())
    }

    /// Mints a new revocable API bearer token, returning `(info, plaintext_token)`.
    ///
    /// # Errors
    /// Returns [`StoreError`] if randomness or SQLite write fails.
    pub fn create_token(
        &self,
        label: &str,
        role: &str,
    ) -> Result<(ApiTokenInfo, String), StoreError> {
        let token = mint_token()?;
        let token_hash = hash_token(&token);
        let info = ApiTokenInfo {
            id: Uuid::new_v4().to_string(),
            label: label.to_owned(),
            role: role.to_owned(),
            created_at: now_rfc3339(),
            last_used_at: None,
            revoked_at: None,
        };
        let conn = self.conn.lock().expect("store lock poisoned");
        conn.execute(
            "INSERT INTO api_tokens (id, label, role, token_hash, created_at)
             VALUES (?1,?2,?3,?4,?5)",
            params![info.id, info.label, info.role, token_hash, info.created_at],
        )?;
        Ok((info, token))
    }

    /// Verifies a bearer token in constant time and updates `last_used_at`.
    ///
    /// # Errors
    /// Returns [`StoreError`] on SQLite failure.
    pub fn verify_token(&self, candidate: &str) -> Result<Option<ApiTokenInfo>, StoreError> {
        let cand_hash = hash_token(candidate.trim());
        let conn = self.conn.lock().expect("store lock poisoned");
        let mut stmt = conn.prepare(
            "SELECT id, label, role, token_hash, created_at, last_used_at, revoked_at
             FROM api_tokens WHERE revoked_at IS NULL",
        )?;
        let rows = stmt.query_map([], |r| {
            Ok((
                ApiTokenInfo {
                    id: r.get(0)?,
                    label: r.get(1)?,
                    role: r.get(2)?,
                    created_at: r.get(4)?,
                    last_used_at: r.get(5)?,
                    revoked_at: r.get(6)?,
                },
                r.get::<_, String>(3)?,
            ))
        })?;
        let mut matched = None;
        for row in rows.flatten() {
            let (info, stored_hash) = row;
            if stored_hash.as_bytes().ct_eq(cand_hash.as_bytes()).into() {
                matched = Some(info);
            }
        }
        if let Some(ref info) = matched {
            let now = now_rfc3339();
            let _ = conn.execute(
                "UPDATE api_tokens SET last_used_at = ?1 WHERE id = ?2",
                params![now, info.id],
            );
        }
        Ok(matched)
    }

    /// Lists all API tokens (never exposing token plaintext or hashes).
    ///
    /// # Errors
    /// Returns [`StoreError`] on SQLite failure.
    pub fn list_tokens(&self) -> Result<Vec<ApiTokenInfo>, StoreError> {
        let conn = self.conn.lock().expect("store lock poisoned");
        let mut stmt = conn.prepare(
            "SELECT id, label, role, created_at, last_used_at, revoked_at
             FROM api_tokens ORDER BY created_at DESC",
        )?;
        let rows = stmt.query_map([], |r| {
            Ok(ApiTokenInfo {
                id: r.get(0)?,
                label: r.get(1)?,
                role: r.get(2)?,
                created_at: r.get(3)?,
                last_used_at: r.get(4)?,
                revoked_at: r.get(5)?,
            })
        })?;
        Ok(rows.filter_map(Result::ok).collect())
    }

    /// Revokes an API token by ID or label.
    ///
    /// # Errors
    /// Returns [`StoreError`] on SQLite failure.
    pub fn revoke_token(&self, id_or_label: &str) -> Result<usize, StoreError> {
        let conn = self.conn.lock().expect("store lock poisoned");
        let now = now_rfc3339();
        let changed = conn.execute(
            "UPDATE api_tokens SET revoked_at = ?1 WHERE (id = ?2 OR label = ?2) AND revoked_at IS NULL",
            params![now, id_or_label],
        )?;
        Ok(changed)
    }

    /// Reads a cursor string (used by transcript backfill and sync).
    ///
    /// # Errors
    /// Returns [`StoreError`] on SQLite failure.
    pub fn get_cursor(&self, key: &str) -> Result<Option<String>, StoreError> {
        let conn = self.conn.lock().expect("store lock poisoned");
        Ok(conn
            .query_row(
                "SELECT cursor_value FROM cursors WHERE cursor_key = ?1",
                params![key],
                |r| r.get(0),
            )
            .optional()?)
    }

    /// Stores a cursor string atomically.
    ///
    /// # Errors
    /// Returns [`StoreError`] on SQLite failure.
    pub fn set_cursor(&self, key: &str, value: &str) -> Result<(), StoreError> {
        let conn = self.conn.lock().expect("store lock poisoned");
        conn.execute(
            "INSERT OR REPLACE INTO cursors (cursor_key, cursor_value, updated_at)
             VALUES (?1,?2,?3)",
            params![key, value, now_rfc3339()],
        )?;
        Ok(())
    }

    /// Sets a user-friendly alias for a privacy-hashed project ID.
    ///
    /// # Errors
    /// Returns [`StoreError`] on SQLite failure.
    pub fn set_project_alias(&self, project_hash: &str, alias: &str) -> Result<(), StoreError> {
        let conn = self.conn.lock().expect("store lock poisoned");
        conn.execute(
            "INSERT OR REPLACE INTO project_aliases (project_hash, alias) VALUES (?1,?2)",
            params![project_hash, alias],
        )?;
        Ok(())
    }

    /// Lists all configured project hash aliases.
    ///
    /// # Errors
    /// Returns [`StoreError`] on SQLite failure.
    pub fn project_aliases(&self) -> Result<BTreeMap<String, String>, StoreError> {
        let conn = self.conn.lock().expect("store lock poisoned");
        let mut stmt =
            conn.prepare("SELECT project_hash, alias FROM project_aliases ORDER BY project_hash")?;
        let rows = stmt.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))?;
        Ok(rows.filter_map(Result::ok).collect())
    }

    /// Returns tombstones mirrored in SQLite.
    ///
    /// # Errors
    /// Returns [`StoreError`] on SQLite failure.
    pub fn list_tombstones(&self) -> Result<Vec<Tombstone>, StoreError> {
        let conn = self.conn.lock().expect("store lock poisoned");
        let mut stmt = conn.prepare(
            "SELECT kind, id, destination, retired_at, reason, legal_gate FROM tombstones ORDER BY kind, id",
        )?;
        let rows = stmt.query_map([], |r| {
            let ks: String = r.get(0)?;
            Ok(Tombstone {
                kind: ks.parse().unwrap_or(ArtifactKind::Skill),
                id: r.get(1)?,
                destination: r.get(2)?,
                retired_at: r.get(3)?,
                reason: r.get(4)?,
                legal_gate: r.get::<_, i64>(5)? != 0,
            })
        })?;
        Ok(rows.filter_map(Result::ok).collect())
    }

    /// Lists recent usage events for inspection and API export.
    ///
    /// # Errors
    /// Returns [`StoreError`] on SQLite failure.
    pub fn recent_outcomes(&self, limit: usize) -> Result<Vec<OutcomeRecord>, StoreError> {
        let conn = self.conn.lock().expect("store lock poisoned");
        let mut stmt = conn.prepare(
            "SELECT ingest_key, ts, skill, harness, resultado, rodadas, checagem,
                    duracao_s, modelo_familia, tarefa_hash, tarefa_bytes, machine_name
             FROM outcomes ORDER BY ts DESC LIMIT ?1",
        )?;
        let rows = stmt.query_map(params![limit as i64], |r| {
            let res_s: String = r.get(4)?;
            Ok(OutcomeRecord {
                ingest_key: r.get(0)?,
                ts: r.get(1)?,
                skill: r.get(2)?,
                harness: r.get(3)?,
                resultado: res_s.parse().unwrap_or(OutcomeResult::Aceito),
                rodadas: r.get(5)?,
                checagem: r.get(6)?,
                duracao_s: r.get(7)?,
                modelo_familia: r.get(8)?,
                tarefa_hash: r.get(9)?,
                tarefa_bytes: r.get(10)?,
                machine_name: r.get(11)?,
            })
        })?;
        Ok(rows.filter_map(Result::ok).collect())
    }

    /// Lists all recorded experiments for sync export.
    ///
    /// # Errors
    /// Returns [`StoreError`] on SQLite failure.
    pub fn all_experiments(&self) -> Result<Vec<ExperimentRecord>, StoreError> {
        let conn = self.conn.lock().expect("store lock poisoned");
        let mut stmt = conn.prepare(
            "SELECT ingest_key, ts, exp_id, metrica, limiar, prazo, veredito, data_veredito
             FROM experiments ORDER BY ts DESC",
        )?;
        let rows = stmt.query_map([], |r| {
            let v_s: Option<String> = r.get(6)?;
            Ok(ExperimentRecord {
                ingest_key: r.get(0)?,
                ts: r.get(1)?,
                id: r.get(2)?,
                metrica: r.get(3)?,
                limiar: r.get(4)?,
                prazo: r.get(5)?,
                veredito: v_s.and_then(|s| s.parse().ok()),
                data_veredito: r.get(7)?,
            })
        })?;
        Ok(rows.filter_map(Result::ok).collect())
    }

    /// Lists recent usage events for inspection and API export.
    ///
    /// # Errors
    /// Returns [`StoreError`] on SQLite failure.
    pub fn recent_usage_events(&self, limit: usize) -> Result<Vec<UsageEvent>, StoreError> {
        let conn = self.conn.lock().expect("store lock poisoned");
        let mut stmt = conn.prepare(
            "SELECT ingest_key, ts, skill_id, artifact_kind, skill_hash, skill_version,
                    harness, machine_id, machine_name, project_hash, project_alias, source, session_hash
             FROM usage_events ORDER BY ts DESC LIMIT ?1",
        )?;
        let rows = stmt.query_map(params![limit as i64], |r| {
            let ak: String = r.get(3)?;
            let hs: String = r.get(6)?;
            let src: String = r.get(11)?;
            Ok(UsageEvent {
                ingest_key: r.get(0)?,
                ts: r.get(1)?,
                skill_id: r.get(2)?,
                artifact_kind: ak.parse().unwrap_or(ArtifactKind::Skill),
                skill_hash: r.get(4)?,
                skill_version: r.get(5)?,
                harness: hs.parse().unwrap_or(HarnessId::Claude),
                machine_id: r.get(7)?,
                machine_name: r.get(8)?,
                project_hash: r.get(9)?,
                project_alias: r.get(10)?,
                source: match src.as_str() {
                    "transcript_backfill" => sm_core::UsageSource::TranscriptBackfill,
                    "mcp_read" => sm_core::UsageSource::McpRead,
                    "cli" => sm_core::UsageSource::Cli,
                    _ => sm_core::UsageSource::Hook,
                },
                session_hash: r.get(12)?,
            })
        })?;
        Ok(rows.filter_map(Result::ok).collect())
    }

    /// Saves or replaces a [`JudgePlan`] record.
    ///
    /// # Errors
    /// Returns [`StoreError`] on serialization or SQLite failure.
    pub fn save_judge_plan(&self, plan: &JudgePlan) -> Result<(), StoreError> {
        let actions_json = serde_json::to_string(&plan.actions)?;
        let conn = self.conn.lock().expect("store lock poisoned");
        conn.execute(
            "INSERT OR REPLACE INTO judge_plans (
                id, scope, status, backend_used, model_used, summary,
                actions_json, created_at, applied_at, git_commit_before
            ) VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10)",
            params![
                plan.id,
                plan.scope,
                plan.status,
                plan.backend_used,
                plan.model_used,
                plan.summary,
                actions_json,
                plan.created_at,
                plan.applied_at,
                plan.git_commit_before,
            ],
        )?;
        Ok(())
    }

    /// Fetches one [`JudgePlan`] by ID.
    ///
    /// # Errors
    /// Returns [`StoreError`] on SQLite failure.
    pub fn get_judge_plan(&self, id: &str) -> Result<Option<JudgePlan>, StoreError> {
        let conn = self.conn.lock().expect("store lock poisoned");
        conn.query_row(
            "SELECT id, scope, status, backend_used, model_used, summary,
                    actions_json, created_at, applied_at, git_commit_before
             FROM judge_plans WHERE id = ?1",
            params![id],
            row_to_judge_plan,
        )
        .optional()
        .map_err(Into::into)
    }

    /// Lists recent [`JudgePlan`] records newest first.
    ///
    /// # Errors
    /// Returns [`StoreError`] on SQLite failure.
    pub fn list_judge_plans(&self, limit: usize) -> Result<Vec<JudgePlan>, StoreError> {
        let conn = self.conn.lock().expect("store lock poisoned");
        let mut stmt = conn.prepare(
            "SELECT id, scope, status, backend_used, model_used, summary,
                    actions_json, created_at, applied_at, git_commit_before
             FROM judge_plans ORDER BY created_at DESC LIMIT ?1",
        )?;
        let rows = stmt.query_map(params![limit as i64], row_to_judge_plan)?;
        Ok(rows.filter_map(Result::ok).collect())
    }

    /// Updates status, actions, application timestamp, and rollback commit SHA on a [`JudgePlan`].
    ///
    /// # Errors
    /// Returns [`StoreError`] on serialization or SQLite failure.
    pub fn update_judge_plan_status(
        &self,
        id: &str,
        status: &str,
        actions: &[JudgePlanAction],
        applied_at: Option<&str>,
        git_commit_before: Option<&str>,
    ) -> Result<(), StoreError> {
        let actions_json = serde_json::to_string(actions)?;
        let conn = self.conn.lock().expect("store lock poisoned");
        conn.execute(
            "UPDATE judge_plans
             SET status = ?2, actions_json = ?3, applied_at = ?4, git_commit_before = ?5
             WHERE id = ?1",
            params![id, status, actions_json, applied_at, git_commit_before],
        )?;
        Ok(())
    }

    /// Enqueues a new pending [`JudgeJob`] for execution by an online daemon.
    ///
    /// # Errors
    /// Returns [`StoreError`] on SQLite failure.
    pub fn enqueue_judge_job(
        &self,
        job_type: &str,
        payload_json: &str,
    ) -> Result<JudgeJob, StoreError> {
        let now = now_rfc3339();
        let job = JudgeJob {
            id: Uuid::new_v4().to_string(),
            job_type: job_type.to_owned(),
            status: "pending".to_owned(),
            payload_json: payload_json.to_owned(),
            claimed_by: None,
            result_plan_id: None,
            error: None,
            created_at: now.clone(),
            updated_at: now,
        };
        let conn = self.conn.lock().expect("store lock poisoned");
        conn.execute(
            "INSERT INTO judge_jobs (
                id, job_type, status, payload_json, claimed_by, result_plan_id, error, created_at, updated_at
            ) VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9)",
            params![
                job.id,
                job.job_type,
                job.status,
                job.payload_json,
                job.claimed_by,
                job.result_plan_id,
                job.error,
                job.created_at,
                job.updated_at,
            ],
        )?;
        Ok(job)
    }

    /// Lists recent [`JudgeJob`] rows newest first.
    ///
    /// # Errors
    /// Returns [`StoreError`] on SQLite failure.
    pub fn list_judge_jobs(&self, limit: usize) -> Result<Vec<JudgeJob>, StoreError> {
        let conn = self.conn.lock().expect("store lock poisoned");
        let mut stmt = conn.prepare(
            "SELECT id, job_type, status, payload_json, claimed_by, result_plan_id, error, created_at, updated_at
             FROM judge_jobs ORDER BY created_at DESC LIMIT ?1",
        )?;
        let rows = stmt.query_map(params![limit as i64], row_to_judge_job)?;
        Ok(rows.filter_map(Result::ok).collect())
    }

    /// Atomically claims the oldest pending job (or reclaims a stale claimed job older than 10 minutes).
    ///
    /// # Errors
    /// Returns [`StoreError`] on SQLite failure.
    pub fn claim_next_judge_job(&self, machine_name: &str) -> Result<Option<JudgeJob>, StoreError> {
        let stale_cutoff = (Timestamp::now() - jiff::SignedDuration::from_mins(10)).to_string();
        let now = now_rfc3339();
        let mut conn = self.conn.lock().expect("store lock poisoned");
        let tx = conn.transaction()?;
        let found: Option<String> = tx
            .query_row(
                "SELECT id FROM judge_jobs
                 WHERE status = 'pending' OR (status = 'claimed' AND updated_at < ?1)
                 ORDER BY created_at ASC LIMIT 1",
                params![stale_cutoff],
                |r| r.get(0),
            )
            .optional()?;
        let Some(job_id) = found else {
            tx.commit()?;
            return Ok(None);
        };
        tx.execute(
            "UPDATE judge_jobs SET status = 'claimed', claimed_by = ?2, updated_at = ?3 WHERE id = ?1",
            params![job_id, machine_name, now],
        )?;
        let job = tx.query_row(
            "SELECT id, job_type, status, payload_json, claimed_by, result_plan_id, error, created_at, updated_at
             FROM judge_jobs WHERE id = ?1",
            params![job_id],
            row_to_judge_job,
        )?;
        tx.commit()?;
        Ok(Some(job))
    }

    /// Marks a [`JudgeJob`] completed and links its optional resulting plan ID.
    ///
    /// # Errors
    /// Returns [`StoreError`] on SQLite failure.
    pub fn complete_judge_job(
        &self,
        job_id: &str,
        result_plan_id: Option<&str>,
    ) -> Result<(), StoreError> {
        let conn = self.conn.lock().expect("store lock poisoned");
        conn.execute(
            "UPDATE judge_jobs SET status = 'completed', result_plan_id = ?2, error = NULL, updated_at = ?3
             WHERE id = ?1",
            params![job_id, result_plan_id, now_rfc3339()],
        )?;
        Ok(())
    }

    /// Marks a [`JudgeJob`] failed with a concise diagnostic message.
    ///
    /// # Errors
    /// Returns [`StoreError`] on SQLite failure.
    pub fn fail_judge_job(&self, job_id: &str, error: &str) -> Result<(), StoreError> {
        let truncated: String = error.chars().take(500).collect();
        let conn = self.conn.lock().expect("store lock poisoned");
        conn.execute(
            "UPDATE judge_jobs SET status = 'failed', error = ?2, updated_at = ?3
             WHERE id = ?1",
            params![job_id, truncated, now_rfc3339()],
        )?;
        Ok(())
    }

    /// Stores discovered model IDs for a harness or `"http"` endpoint.
    ///
    /// # Errors
    /// Returns [`StoreError`] on serialization or SQLite failure.
    pub fn save_discovered_models(&self, entry: &DiscoveredModels) -> Result<(), StoreError> {
        let json = serde_json::to_string(&entry.models)?;
        let conn = self.conn.lock().expect("store lock poisoned");
        conn.execute(
            "INSERT OR REPLACE INTO judge_models_cache (harness, machine_name, models_json, updated_at)
             VALUES (?1,?2,?3,?4)",
            params![entry.harness, entry.machine_name, json, entry.updated_at],
        )?;
        Ok(())
    }

    /// Lists all cached discovered-model entries.
    ///
    /// # Errors
    /// Returns [`StoreError`] on SQLite failure.
    pub fn list_discovered_models(&self) -> Result<Vec<DiscoveredModels>, StoreError> {
        let conn = self.conn.lock().expect("store lock poisoned");
        let mut stmt = conn.prepare(
            "SELECT harness, machine_name, models_json, updated_at
             FROM judge_models_cache ORDER BY harness ASC",
        )?;
        let rows = stmt.query_map([], |r| {
            let json: String = r.get(2)?;
            let models: Vec<String> = serde_json::from_str(&json).unwrap_or_default();
            Ok(DiscoveredModels {
                harness: r.get(0)?,
                machine_name: r.get(1)?,
                models,
                updated_at: r.get(3)?,
            })
        })?;
        Ok(rows.filter_map(Result::ok).collect())
    }

    /// Ranks enabled `on_demand` skills against `prompt` using local SQLite FTS5 BM25.
    ///
    /// Never logs, stores, or persists `prompt`.
    ///
    /// # Errors
    /// Returns [`StoreError`] on SQLite failure.
    pub fn rank_on_demand_for_prompt(
        &self,
        prompt: &str,
        exclude_ids: &BTreeSet<String>,
        limit: usize,
    ) -> Result<Vec<PromptMatch>, StoreError> {
        let fts_query = build_prompt_fts_query(prompt);
        if fts_query.is_empty() || limit == 0 {
            return Ok(Vec::new());
        }
        let conn = self.conn.lock().expect("store lock poisoned");
        let fetch_limit = (limit * 4).max(16) as i64;
        let mut stmt = conn.prepare(
            "SELECT a.id, a.name, a.description, a.collection, a.meta_json,
                    bm25(artifacts_fts, 0.0, 4.0, 5.0, 6.0, 2.0, 3.0, 1.0) AS rank
             FROM artifacts_fts
             JOIN artifacts a ON a.kind = artifacts_fts.kind AND a.id = artifacts_fts.id
             WHERE artifacts_fts MATCH ?1
               AND a.kind = 'skill'
               AND a.delivery = 'on_demand'
             ORDER BY rank ASC
             LIMIT ?2",
        )?;
        let rows = stmt.query_map(params![fts_query, fetch_limit], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, String>(2)?,
                r.get::<_, String>(3)?,
                r.get::<_, String>(4)?,
                r.get::<_, f64>(5)?,
            ))
        })?;
        let mut out = Vec::new();
        for item in rows.flatten() {
            let (skill_id, name, description, collection, meta_json, raw_bm25) = item;
            if exclude_ids.contains(&skill_id) {
                continue;
            }
            if let Ok(meta) = serde_json::from_str::<ArtifactMeta>(&meta_json)
                && !meta.enabled
            {
                continue;
            }
            out.push(PromptMatch {
                skill_id,
                name,
                description,
                collection,
                score: -raw_bm25,
            });
            if out.len() >= limit {
                break;
            }
        }
        out.sort_by(|a, b| {
            b.score
                .partial_cmp(&a.score)
                .unwrap_or(std::cmp::Ordering::Equal)
        });
        Ok(out)
    }

    fn load_usage_aggregates(&self) -> Result<HashMap<String, SkillUsageSummary>, StoreError> {
        let conn = self.conn.lock().expect("store lock poisoned");
        let mut stmt = conn.prepare(
            "SELECT skill_id, ts, skill_hash, harness, machine_name
             FROM usage_events ORDER BY ts ASC",
        )?;
        let mut map: HashMap<String, SkillUsageSummary> = HashMap::new();
        let rows = stmt.query_map([], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, Option<String>>(2)?,
                r.get::<_, String>(3)?,
                r.get::<_, String>(4)?,
            ))
        })?;
        for row in rows.flatten() {
            let (skill_id, ts, hash, harness, machine) = row;
            let entry = map
                .entry(skill_id.clone())
                .or_insert_with(|| SkillUsageSummary {
                    skill_id,
                    use_count: 0,
                    first_use: ts.clone(),
                    last_use: ts.clone(),
                    last_hash: None,
                    harnesses: Vec::new(),
                    machines: Vec::new(),
                });
            entry.use_count += 1;
            if ts < entry.first_use {
                entry.first_use = ts.clone();
            }
            if ts >= entry.last_use {
                entry.last_use = ts;
                if hash.is_some() {
                    entry.last_hash = hash;
                }
            }
            if !entry.harnesses.contains(&harness) {
                entry.harnesses.push(harness);
            }
            if !entry.machines.contains(&machine) {
                entry.machines.push(machine);
            }
        }
        Ok(map)
    }
}

fn row_to_judge_plan(r: &rusqlite::Row<'_>) -> rusqlite::Result<JudgePlan> {
    let actions_json: String = r.get(6)?;
    let actions: Vec<JudgePlanAction> = serde_json::from_str(&actions_json).unwrap_or_default();
    Ok(JudgePlan {
        id: r.get(0)?,
        scope: r.get(1)?,
        status: r.get(2)?,
        backend_used: r.get(3)?,
        model_used: r.get(4)?,
        summary: r.get(5)?,
        actions,
        created_at: r.get(7)?,
        applied_at: r.get(8)?,
        git_commit_before: r.get(9)?,
    })
}

fn row_to_judge_job(r: &rusqlite::Row<'_>) -> rusqlite::Result<JudgeJob> {
    Ok(JudgeJob {
        id: r.get(0)?,
        job_type: r.get(1)?,
        status: r.get(2)?,
        payload_json: r.get(3)?,
        claimed_by: r.get(4)?,
        result_plan_id: r.get(5)?,
        error: r.get(6)?,
        created_at: r.get(7)?,
        updated_at: r.get(8)?,
    })
}

fn build_prompt_fts_query(raw: &str) -> String {
    const STOPWORDS: &[&str] = &[
        "the", "and", "for", "with", "this", "that", "from", "have", "need", "want", "how", "make",
        "help", "can", "you", "your", "our", "into", "about", "when", "what", "please", "use",
        "using", "para", "com", "uma", "uns", "umas", "que", "por", "como", "fazer", "preciso",
        "quero", "pode", "isso", "esse", "essa", "este", "esta", "dos", "das", "nos", "nas",
        "pelo", "pela", "sobre", "meu", "minha", "seu", "sua", "mais", "tem", "ter", "nao", "não",
        "sim", "vai", "ser", "foi",
    ];
    let mut terms = Vec::new();
    let mut buf = String::new();
    for ch in raw.chars() {
        if ch.is_alphanumeric() {
            for lc in ch.to_lowercase() {
                buf.push(lc);
            }
        } else if !buf.is_empty() {
            push_prompt_term(&mut terms, &buf, STOPWORDS);
            buf.clear();
        }
    }
    if !buf.is_empty() {
        push_prompt_term(&mut terms, &buf, STOPWORDS);
    }
    terms
        .into_iter()
        .take(12)
        .map(|t| format!("\"{t}\"*"))
        .collect::<Vec<_>>()
        .join(" OR ")
}

fn push_prompt_term(terms: &mut Vec<String>, raw: &str, stopwords: &[&str]) {
    if raw.chars().count() < 3 || stopwords.contains(&raw) {
        return;
    }
    if !terms.iter().any(|t| t == raw) {
        terms.push(raw.to_owned());
    }
}

fn mint_token() -> Result<String, StoreError> {
    let mut raw = [0u8; 32];
    getrandom::fill(&mut raw).map_err(|e| StoreError::Random(e.to_string()))?;
    Ok(format!("sm_{}", hex::encode(raw)))
}

fn hash_token(token: &str) -> String {
    hex::encode(Sha256::digest(token.as_bytes()))
}

fn sanitize_fts_query(raw: &str) -> String {
    raw.split_whitespace()
        .map(|tok| {
            let clean: String = tok
                .chars()
                .filter(|c| c.is_alphanumeric() || *c == '-' || *c == '_')
                .collect();
            if clean.is_empty() {
                String::new()
            } else {
                format!("\"{clean}\"*")
            }
        })
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;
    use sm_core::{UsageSource, hash_project_path};

    #[test]
    fn idempotent_usage_and_token_auth() {
        let store = Store::open_in_memory().unwrap();
        let ev = UsageEvent {
            ingest_key: "k1".to_owned(),
            ts: now_rfc3339(),
            skill_id: "rust-best-practices".to_owned(),
            artifact_kind: ArtifactKind::Skill,
            skill_hash: Some("abc".to_owned()),
            skill_version: None,
            harness: HarnessId::Claude,
            machine_id: "m1".to_owned(),
            machine_name: "omarchy".to_owned(),
            project_hash: hash_project_path("/tmp/demo"),
            project_alias: None,
            source: UsageSource::Hook,
            session_hash: None,
        };
        assert_eq!(
            store.record_usage_batch(std::slice::from_ref(&ev)).unwrap(),
            1
        );
        assert_eq!(store.record_usage_batch(&[ev]).unwrap(), 0);
        let summary = store.usage_summary().unwrap();
        assert_eq!(summary[0].use_count, 1);

        let (info, plain) = store.create_token("omarchy", "client").unwrap();
        assert!(store.verify_token(&plain).unwrap().is_some());
        assert!(store.verify_token("sm_wrong").unwrap().is_none());
        store.revoke_token(&info.id).unwrap();
        assert!(store.verify_token(&plain).unwrap().is_none());
    }

    #[test]
    fn outcome_and_experiment_rollup_matches_telemetria_py() {
        let store = Store::open_in_memory().unwrap();
        let now = now_rfc3339();
        store
            .record_outcome_batch(&[
                OutcomeRecord {
                    ingest_key: "o1".to_owned(),
                    ts: now.clone(),
                    skill: "demo".to_owned(),
                    harness: "codex".to_owned(),
                    resultado: OutcomeResult::Aceito,
                    rodadas: Some(1),
                    checagem: None,
                    duracao_s: None,
                    modelo_familia: None,
                    tarefa_hash: None,
                    tarefa_bytes: None,
                    machine_name: "omarchy".to_owned(),
                },
                OutcomeRecord {
                    ingest_key: "o2".to_owned(),
                    ts: now.clone(),
                    skill: "demo".to_owned(),
                    harness: "codex".to_owned(),
                    resultado: OutcomeResult::Revertido,
                    rodadas: Some(3),
                    checagem: None,
                    duracao_s: None,
                    modelo_familia: None,
                    tarefa_hash: None,
                    tarefa_bytes: None,
                    machine_name: "omarchy".to_owned(),
                },
            ])
            .unwrap();
        store
            .record_experiment_batch(&[
                ExperimentRecord {
                    ingest_key: "e1".to_owned(),
                    ts: now.clone(),
                    id: "exp-1".to_owned(),
                    metrica: Some("uses".to_owned()),
                    limiar: Some("5".to_owned()),
                    prazo: Some("2020-01-01".to_owned()),
                    veredito: None,
                    data_veredito: None,
                },
                ExperimentRecord {
                    ingest_key: "e2".to_owned(),
                    ts: now,
                    id: "exp-1".to_owned(),
                    metrica: None,
                    limiar: None,
                    prazo: None,
                    veredito: Some(ExperimentVerdict::Matou),
                    data_veredito: Some("2019-12-30".to_owned()),
                },
            ])
            .unwrap();
        let sum = store.outcome_summary(30).unwrap();
        assert_eq!(sum.desfechos, 2);
        assert!((sum.taxa_revert - 0.5).abs() < 1e-6);
        assert_eq!(sum.experimentos.prazo_vencido, 1);
        assert_eq!(sum.experimentos.mortos_no_prazo, 1);
    }

    #[test]
    fn rank_on_demand_for_prompt_and_pinned_recommendations() {
        let dir = tempfile::TempDir::new().unwrap();
        let vault = Vault::open_or_init(dir.path().join("vault")).unwrap();
        let store = Store::open_in_memory().unwrap();

        let make = |id: &str, desc: &str, delivery: SkillDelivery, enabled: bool| ArtifactMeta {
            id: id.to_owned(),
            kind: ArtifactKind::Skill,
            name: id.to_owned(),
            description: desc.to_owned(),
            collection: "test".to_owned(),
            tags: Vec::new(),
            clients: None,
            os: None,
            delivery,
            enabled,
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

        let files_imob = BTreeMap::from([(
            "SKILL.md".to_owned(),
            (
                b"# Imobiliario\nusucapiao extraordinaria matricula registro\n".to_vec(),
                false,
            ),
        )]);
        vault
            .write_artifact_files(
                make(
                    "imobiliario-demo",
                    "Usucapiao, compra e venda e registro de imoveis",
                    SkillDelivery::OnDemand,
                    true,
                ),
                &files_imob,
                "imob",
            )
            .unwrap();
        let files_native = BTreeMap::from([(
            "SKILL.md".to_owned(),
            (b"# Native\nusucapiao\n".to_vec(), false),
        )]);
        vault
            .write_artifact_files(
                make(
                    "native-pinned",
                    "Usucapiao native skill",
                    SkillDelivery::Native,
                    true,
                ),
                &files_native,
                "nat",
            )
            .unwrap();
        let files_dis = BTreeMap::from([(
            "SKILL.md".to_owned(),
            (b"# Disabled\nusucapiao\n".to_vec(), false),
        )]);
        vault
            .write_artifact_files(
                make(
                    "disabled-demo",
                    "Usucapiao disabled",
                    SkillDelivery::OnDemand,
                    false,
                ),
                &files_dis,
                "dis",
            )
            .unwrap();
        store.rebuild_from_vault(&vault).unwrap();

        let hits = store
            .rank_on_demand_for_prompt(
                "preciso redigir uma peticao de usucapiao extraordinaria",
                &BTreeSet::new(),
                5,
            )
            .unwrap();
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].skill_id, "imobiliario-demo");
        assert!(hits[0].score > 0.0);

        let excluded = BTreeSet::from(["native-pinned".to_owned()]);
        let recs = store.recommendations_excluding(30, &excluded).unwrap();
        assert!(recs.iter().all(|r| r.skill_id != "native-pinned"));
    }

    #[test]
    fn judge_jobs_claim_complete_and_plans_crud() {
        let store = Store::open_in_memory().unwrap();
        let job = store.enqueue_judge_job("curate", "{}").unwrap();
        let claimed = store.claim_next_judge_job("omarchy").unwrap().unwrap();
        assert_eq!(claimed.id, job.id);
        assert_eq!(claimed.status, "claimed");
        assert_eq!(claimed.claimed_by.as_deref(), Some("omarchy"));
        assert!(store.claim_next_judge_job("mac-mini").unwrap().is_none());

        let plan = JudgePlan {
            id: "plan-1".to_owned(),
            scope: "curate".to_owned(),
            status: "pending_review".to_owned(),
            backend_used: "acp".to_owned(),
            model_used: "mock-model".to_owned(),
            summary: "Sample plan".to_owned(),
            actions: Vec::new(),
            created_at: now_rfc3339(),
            applied_at: None,
            git_commit_before: None,
        };
        store.save_judge_plan(&plan).unwrap();
        store.complete_judge_job(&job.id, Some(&plan.id)).unwrap();
        let jobs = store.list_judge_jobs(5).unwrap();
        assert_eq!(jobs[0].status, "completed");
        assert_eq!(jobs[0].result_plan_id.as_deref(), Some("plan-1"));
        assert_eq!(store.list_judge_plans(5).unwrap().len(), 1);

        store
            .save_discovered_models(&DiscoveredModels {
                harness: "omp".to_owned(),
                machine_name: "omarchy".to_owned(),
                models: vec!["model-a".to_owned(), "model-b".to_owned()],
                updated_at: now_rfc3339(),
            })
            .unwrap();
        assert_eq!(store.list_discovered_models().unwrap()[0].models.len(), 2);
    }
}

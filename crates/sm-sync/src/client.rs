//! Sync HTTP client, spool drainer, and conflict resolution engine.

use std::collections::BTreeMap;
use std::fs;
use std::path::Path;
use std::time::Duration;

use reqwest::Client;
use sm_core::AppConfig;
use sm_core::model::{
    ArtifactKind, ConflictKind, ConflictRecord, DiscoveredModels, JudgeJob, JudgePlan, MachineInfo,
    OsTarget, now_rfc3339,
};
use sm_harnesses::{detect_installed_harnesses, read_spool_batch, remove_spool_files};
use sm_store::Store;
use sm_vault::omp_import::{acknowledge, pending_parent};
use sm_vault::{Vault, compute_bundle_hash};
use uuid::Uuid;

use crate::SyncError;
use crate::protocol::{
    ArtifactKey, EventsBatchRequest, ManifestEntry, PullRequest, PullResponse, PushBundle,
    PushRequest, PushResponse, SyncManifest, SyncReport,
};

const DRAIN_BATCH_SIZE: usize = 256;

/// HTTP client communicating with a remote Skill Meister VPS server.
#[derive(Clone, Debug)]
pub struct SyncClient {
    base_url: String,
    token: String,
    http: Client,
}

impl SyncClient {
    /// Builds a [`SyncClient`] from `AppConfig`, returning `Ok(None)` in standalone mode.
    ///
    /// # Errors
    /// Returns [`SyncError`] if the server URL is set but the token file is missing/unreadable.
    pub fn from_config(cfg: &AppConfig) -> Result<Option<Self>, SyncError> {
        let Some(ref url) = cfg.sync.server_url else {
            return Ok(None);
        };
        let url = url.trim().trim_end_matches('/').to_owned();
        if url.is_empty() {
            return Ok(None);
        }
        let token_path = cfg.token_path();
        let token = fs::read_to_string(&token_path).map_err(|e| {
            SyncError::Config(format!(
                "failed to read auth token at {}: {e}",
                token_path.display()
            ))
        })?;
        let token = token.trim().to_owned();
        if token.is_empty() {
            return Err(SyncError::Config(format!(
                "auth token file {} is empty",
                token_path.display()
            )));
        }
        let http = Client::builder().timeout(Duration::from_secs(60)).build()?;
        Ok(Some(Self {
            base_url: url,
            token,
            http,
        }))
    }

    /// Creates a client explicitly from URL and token (used in tests and `mcp-bridge`).
    ///
    /// # Errors
    /// Returns [`SyncError::Http`] if HTTP client construction fails.
    pub fn new(base_url: &str, token: &str) -> Result<Self, SyncError> {
        let http = Client::builder().timeout(Duration::from_secs(60)).build()?;
        Ok(Self {
            base_url: base_url.trim().trim_end_matches('/').to_owned(),
            token: token.trim().to_owned(),
            http,
        })
    }

    /// Base URL configured on this client.
    #[must_use]
    pub fn base_url(&self) -> &str {
        &self.base_url
    }

    /// Checks server `/healthz`.
    ///
    /// # Errors
    /// Returns [`SyncError`] if unreachable or non-2xx.
    pub async fn healthz(&self) -> Result<(), SyncError> {
        let resp = self
            .http
            .get(format!("{}/healthz", self.base_url))
            .send()
            .await?;
        if !resp.status().is_success() {
            return Err(SyncError::RemoteStatus {
                status: resp.status().as_u16(),
                body: resp.text().await.unwrap_or_default(),
            });
        }
        Ok(())
    }

    /// Fetches the remote server's catalog manifest.
    ///
    /// # Errors
    /// Returns [`SyncError`] on transport or HTTP errors.
    pub async fn fetch_manifest(&self) -> Result<SyncManifest, SyncError> {
        let resp = self
            .http
            .get(format!("{}/api/v1/sync/manifest", self.base_url))
            .bearer_auth(&self.token)
            .send()
            .await?;
        check_json(resp).await
    }

    /// Pushes bundles and tombstones to the server.
    ///
    /// # Errors
    /// Returns [`SyncError`] on transport or HTTP errors.
    pub async fn push(&self, req: &PushRequest) -> Result<PushResponse, SyncError> {
        let resp = self
            .http
            .post(format!("{}/api/v1/sync/push", self.base_url))
            .bearer_auth(&self.token)
            .json(req)
            .send()
            .await?;
        check_json(resp).await
    }

    /// Pulls requested bundles from the server.
    ///
    /// # Errors
    /// Returns [`SyncError`] on transport or HTTP errors.
    pub async fn pull(&self, req: &PullRequest) -> Result<PullResponse, SyncError> {
        let resp = self
            .http
            .post(format!("{}/api/v1/sync/pull", self.base_url))
            .bearer_auth(&self.token)
            .json(req)
            .send()
            .await?;
        check_json(resp).await
    }

    /// Uploads a batch of usage events idempotently.
    ///
    /// # Errors
    /// Returns [`SyncError`] on transport or HTTP errors (including `429`).
    pub async fn send_events(&self, req: &EventsBatchRequest) -> Result<usize, SyncError> {
        let resp = self
            .http
            .post(format!("{}/api/v1/events/batch", self.base_url))
            .bearer_auth(&self.token)
            .json(req)
            .send()
            .await?;
        let val: serde_json::Value = check_json(resp).await?;
        Ok(val.get("inserted").and_then(|v| v.as_u64()).unwrap_or(0) as usize)
    }

    /// Uploads a batch of outcome and experiment records idempotently.
    ///
    /// # Errors
    /// Returns [`SyncError`] on transport or HTTP errors.
    pub async fn send_outcomes(
        &self,
        req: &crate::protocol::OutcomesBatchRequest,
    ) -> Result<usize, SyncError> {
        let resp = self
            .http
            .post(format!("{}/api/v1/outcomes/batch", self.base_url))
            .bearer_auth(&self.token)
            .json(req)
            .send()
            .await?;
        let val: serde_json::Value = check_json(resp).await?;
        let o = val
            .get("outcomes_inserted")
            .and_then(|v| v.as_u64())
            .unwrap_or(0);
        let e = val
            .get("experiments_inserted")
            .and_then(|v| v.as_u64())
            .unwrap_or(0);
        Ok((o + e) as usize)
    }

    /// Clears stale `transcript_backfill` events on the remote server so a clean re-backfill replaces them.
    /// When `machine_id` is `Some`, only events from that machine are removed.
    ///
    /// # Errors
    /// Returns [`SyncError`] on transport or HTTP errors.
    pub async fn reset_remote_backfill(
        &self,
        machine_id: Option<&str>,
    ) -> Result<usize, SyncError> {
        let mut req = self
            .http
            .post(format!("{}/api/v1/events/reset-backfill", self.base_url))
            .bearer_auth(&self.token);
        if let Some(mid) = machine_id {
            req = req.query(&[("machine_id", mid)]);
        }
        let resp = req.send().await?;
        let val: serde_json::Value = check_json(resp).await?;
        Ok(val.get("deleted").and_then(|v| v.as_u64()).unwrap_or(0) as usize)
    }

    /// Acknowledge verified bundles only after a successful application cycle.
    pub async fn confirm_skills(
        &self,
        vault: &Vault,
        cfg: &AppConfig,
        home: &Path,
    ) -> Result<(), SyncError> {
        let harnesses = detect_installed_harnesses(home);
        let drift = sm_harnesses::scan_drift(vault, home, &harnesses, None)?;
        let mut skills = Vec::new();
        for m in vault.list_artifacts()? {
            if m.kind != ArtifactKind::Skill || (m.enabled && drift.iter().any(|d| d.name == m.id))
            {
                continue;
            }
            let dir = vault.bundle_dir(m.kind, &m.id);
            if dir.join("SKILL.md").is_file()
                && compute_bundle_hash(&dir).is_ok_and(|hash| hash == m.content_hash)
            {
                let mode = if m.enabled {
                    m.delivery.as_str()
                } else {
                    "disabled"
                };
                skills.push((
                    m.id,
                    m.revision,
                    m.content_hash,
                    mode.to_owned(),
                    m.updated_at,
                ));
            }
        }
        let response = self
            .http
            .post(format!("{}/api/v1/sync/receipts", self.base_url))
            .bearer_auth(&self.token)
            .json(&sm_store::store::Receipts {
                machine_id: cfg.machine_id.clone(),
                skills,
            })
            .send()
            .await?;
        if response.status() != reqwest::StatusCode::NOT_FOUND {
            response.error_for_status()?;
        }
        Ok(())
    }

    /// Sends a heartbeat describing this machine and its detected harnesses.
    ///
    /// # Errors
    /// Returns [`SyncError`] on transport or HTTP errors.
    pub async fn heartbeat(&self, info: &MachineInfo) -> Result<(), SyncError> {
        let resp = self
            .http
            .post(format!("{}/api/v1/machines/heartbeat", self.base_url))
            .bearer_auth(&self.token)
            .json(info)
            .send()
            .await?;
        if !resp.status().is_success() {
            return Err(SyncError::RemoteStatus {
                status: resp.status().as_u16(),
                body: resp.text().await.unwrap_or_default(),
            });
        }
        Ok(())
    }

    /// Performs a raw authenticated JSON-RPC call against `/mcp` (used by `mcp-bridge`).
    ///
    /// # Errors
    /// Returns [`SyncError`] on transport or HTTP errors.
    pub async fn mcp_call(&self, body: &serde_json::Value) -> Result<serde_json::Value, SyncError> {
        let resp = self
            .http
            .post(format!("{}/mcp", self.base_url))
            .bearer_auth(&self.token)
            .json(body)
            .send()
            .await?;
        check_json(resp).await
    }

    /// Claims the next pending Judge job from the remote server for execution on this machine.
    ///
    /// # Errors
    /// Returns [`SyncError`] on transport or HTTP errors.
    pub async fn claim_judge_job(&self, machine_name: &str) -> Result<Option<JudgeJob>, SyncError> {
        let resp = self
            .http
            .post(format!("{}/api/v1/judge/jobs/claim", self.base_url))
            .bearer_auth(&self.token)
            .json(&serde_json::json!({ "machine_name": machine_name }))
            .send()
            .await?;
        let val: serde_json::Value = check_json(resp).await?;
        if val.get("job").is_none_or(serde_json::Value::is_null) {
            return Ok(None);
        }
        let job: JudgeJob = serde_json::from_value(val["job"].clone())
            .map_err(|e| SyncError::Config(format!("invalid claimed job: {e}")))?;
        Ok(Some(job))
    }

    /// Reports completion of a claimed Judge job (optionally uploading the produced [`JudgePlan`]).
    ///
    /// # Errors
    /// Returns [`SyncError`] on transport or HTTP errors.
    pub async fn complete_judge_job(
        &self,
        job_id: &str,
        plan: Option<&JudgePlan>,
    ) -> Result<(), SyncError> {
        let resp = self
            .http
            .post(format!(
                "{}/api/v1/judge/jobs/{job_id}/complete",
                self.base_url
            ))
            .bearer_auth(&self.token)
            .json(&serde_json::json!({ "plan": plan }))
            .send()
            .await?;
        if !resp.status().is_success() {
            return Err(SyncError::RemoteStatus {
                status: resp.status().as_u16(),
                body: resp.text().await.unwrap_or_default(),
            });
        }
        Ok(())
    }

    /// Reports failure of a claimed Judge job.
    ///
    /// # Errors
    /// Returns [`SyncError`] on transport or HTTP errors.
    pub async fn fail_judge_job(&self, job_id: &str, error: &str) -> Result<(), SyncError> {
        let resp = self
            .http
            .post(format!("{}/api/v1/judge/jobs/{job_id}/fail", self.base_url))
            .bearer_auth(&self.token)
            .json(&serde_json::json!({ "error": error }))
            .send()
            .await?;
        if !resp.status().is_success() {
            return Err(SyncError::RemoteStatus {
                status: resp.status().as_u16(),
                body: resp.text().await.unwrap_or_default(),
            });
        }
        Ok(())
    }

    /// Uploads discovered ACP or HTTP models to the remote server cache.
    ///
    /// # Errors
    /// Returns [`SyncError`] on transport or HTTP errors.
    pub async fn report_discovered_models(
        &self,
        entry: &DiscoveredModels,
    ) -> Result<(), SyncError> {
        let resp = self
            .http
            .post(format!("{}/api/v1/judge/models/report", self.base_url))
            .bearer_auth(&self.token)
            .json(entry)
            .send()
            .await?;
        if !resp.status().is_success() {
            return Err(SyncError::RemoteStatus {
                status: resp.status().as_u16(),
                body: resp.text().await.unwrap_or_default(),
            });
        }
        Ok(())
    }

    /// Fetches combined live status from the remote server with a short timeout
    /// so desktop tray/bar widgets never stall when offline.
    ///
    /// # Errors
    /// Returns [`SyncError`] on timeout, transport, or HTTP errors.
    pub async fn fetch_remote_status(&self) -> Result<RemoteStatusBundle, SyncError> {
        let fast = Client::builder()
            .timeout(Duration::from_millis(2500))
            .build()?;
        let usage = check_json(
            fast.get(format!("{}/api/v1/usage", self.base_url))
                .bearer_auth(&self.token)
                .send()
                .await?,
        )
        .await?;
        let advisor = check_json(
            fast.get(format!("{}/api/v1/advisor", self.base_url))
                .bearer_auth(&self.token)
                .send()
                .await?,
        )
        .await?;
        let groups = check_json(
            fast.get(format!("{}/api/v1/groups", self.base_url))
                .bearer_auth(&self.token)
                .send()
                .await?,
        )
        .await?;
        let machines = check_json(
            fast.get(format!("{}/api/v1/machines", self.base_url))
                .bearer_auth(&self.token)
                .send()
                .await?,
        )
        .await?;
        Ok(RemoteStatusBundle {
            usage,
            advisor,
            groups,
            machines,
        })
    }
}

/// Combined read-only status snapshot fetched from the remote server.
#[derive(Debug, Clone)]
pub struct RemoteStatusBundle {
    /// Raw JSON returned by `GET /api/v1/usage`.
    pub usage: serde_json::Value,
    /// Raw JSON returned by `GET /api/v1/advisor`.
    pub advisor: serde_json::Value,
    /// Raw JSON returned by `GET /api/v1/groups`.
    pub groups: serde_json::Value,
    /// Raw JSON returned by `GET /api/v1/machines`.
    pub machines: serde_json::Value,
}

/// Drains local spool files into `store` (and optionally to the remote VPS server).
///
/// # Errors
/// Returns [`SyncError`] on spool or store errors. HTTP 429 leaves files spooled for retry.
pub async fn drain_spool_to_local(
    spool_dir: &Path,
    store: &Store,
    client: Option<&SyncClient>,
) -> Result<usize, SyncError> {
    let mut total = 0usize;
    loop {
        let (paths, events) = read_spool_batch(spool_dir, DRAIN_BATCH_SIZE)?;
        if events.is_empty() {
            break;
        }
        store.record_usage_batch(&events)?;
        if let Some(c) = client {
            match c.send_events(&EventsBatchRequest { events }).await {
                Ok(_) => {
                    remove_spool_files(&paths);
                    total += paths.len();
                }
                Err(SyncError::RemoteStatus { status: 429, .. }) => break,
                Err(_) => break,
            }
        } else {
            remove_spool_files(&paths);
            total += paths.len();
        }
        if paths.len() < DRAIN_BATCH_SIZE {
            break;
        }
    }
    Ok(total)
}

// Editors and other front ends can save while network requests are in flight.
fn unchanged(vault: &Vault, entry: &ManifestEntry) -> bool {
    entry.kind != ArtifactKind::Skill
        || (vault
            .load_meta(entry.kind, &entry.id)
            .is_ok_and(|m| m.revision == entry.revision && m.content_hash == entry.content_hash)
            && compute_bundle_hash(&vault.bundle_dir(entry.kind, &entry.id))
                .is_ok_and(|hash| hash == entry.content_hash))
}

/// Executes a full bidirectional sync between local `vault`/`store` and remote `client`.
///
/// # Errors
/// Returns [`SyncError`] on network, Vault, or SQLite errors.
pub async fn sync_vault_with_server(
    vault: &Vault,
    store: &Store,
    client: &SyncClient,
    cfg: &AppConfig,
    home: &Path,
) -> Result<SyncReport, SyncError> {
    let mut report = SyncReport {
        events_drained: drain_spool_to_local(&cfg.spool_dir(), store, Some(client)).await?,
        ..Default::default()
    };

    let remote_manifest = client.fetch_manifest().await?;
    let local_manifest = crate::build_manifest(vault)?;
    let local_map: BTreeMap<(ArtifactKind, String), &ManifestEntry> = local_manifest
        .entries
        .iter()
        .map(|e| ((e.kind, e.id.clone()), e))
        .collect();
    let remote_map: BTreeMap<(ArtifactKind, String), &ManifestEntry> = remote_manifest
        .entries
        .iter()
        .map(|e| ((e.kind, e.id.clone()), e))
        .collect();

    let conflicts = store.list_conflicts(true)?;
    let mut to_push = Vec::new();
    let mut to_pull = Vec::new();

    for (key, local) in &local_map {
        if key.0 == ArtifactKind::Skill
            && conflicts.iter().any(|c| {
                c.conflict_kind == ConflictKind::SyncDivergence
                    && c.artifact_kind == key.0
                    && c.artifact_id == key.1
            })
        {
            report.conflicts += 1;
            continue;
        }
        match remote_map.get(key) {
            None => to_push.push(key.clone()),
            Some(remote) => {
                if local.content_hash == remote.content_hash && local.revision == remote.revision {
                    if key.0 == ArtifactKind::Skill && pending_parent(vault, &key.1)?.is_some() {
                        acknowledge(vault, &key.1)?;
                    }
                    continue;
                }
                if !unchanged(vault, local) {
                    continue;
                }
                let parent = if key.0 == ArtifactKind::Skill {
                    pending_parent(vault, &key.1)?
                } else {
                    None
                };
                let concurrent = parent.as_ref().is_some_and(|(rev, hash)| {
                    *rev != remote.revision || *hash != remote.content_hash
                });
                if !concurrent
                    && local.base_revision >= remote.revision
                    && local.revision > remote.revision
                {
                    to_push.push(key.clone());
                } else if parent.is_none()
                    && remote.base_revision >= local.revision
                    && remote.revision > local.revision
                {
                    to_pull.push(ArtifactKey {
                        kind: key.0,
                        id: key.1.clone(),
                    });
                } else {
                    // Concurrent divergence — preserve both sides via conflict queue.
                    let local_b64 = vault.pack_artifact_b64(key.0, &key.1).ok();
                    let pulled = client
                        .pull(&PullRequest {
                            keys: vec![ArtifactKey {
                                kind: key.0,
                                id: key.1.clone(),
                            }],
                        })
                        .await
                        .ok();
                    let remote_b64 = pulled
                        .and_then(|p| p.bundles.into_iter().next())
                        .map(|b| b.payload_b64);
                    store.upsert_conflict(&ConflictRecord {
                        id: Uuid::new_v4().to_string(),
                        conflict_kind: ConflictKind::SyncDivergence,
                        artifact_id: key.1.clone(),
                        artifact_kind: key.0,
                        local_hash: local.content_hash.clone(),
                        remote_hash: remote.content_hash.clone(),
                        diff_text: format!(
                            "Diverged {}:{} (local rev {} vs remote rev {})",
                            key.0, key.1, local.revision, remote.revision
                        ),
                        local_payload_b64: local_b64,
                        remote_payload_b64: remote_b64,
                        source_path: None,
                        harness: None,
                        created_at: now_rfc3339(),
                        status: "open".to_owned(),
                    })?;
                    report.conflicts += 1;
                }
            }
        }
    }

    for key in remote_map.keys() {
        if !local_map.contains_key(key) {
            to_pull.push(ArtifactKey {
                kind: key.0,
                id: key.1.clone(),
            });
        }
    }

    // Push in byte-bounded batches so bundles with fonts/schemas stay responsive through proxies.
    let mut pending = Vec::new();
    let mut pending_bytes = 0usize;
    for (kind, id) in &to_push {
        let mut meta = vault.load_meta(*kind, id)?;
        let payload_b64 = vault.pack_artifact_b64(*kind, id)?;
        if !unchanged(vault, local_map[&(*kind, id.clone())]) {
            continue;
        }
        if *kind == ArtifactKind::Skill
            && let Some((rev, _)) = pending_parent(vault, id)?
        {
            meta.base_revision = rev;
        }
        let est_bytes = payload_b64.len() + 1024;
        if !pending.is_empty() && (pending.len() >= 10 || pending_bytes + est_bytes > 1_500_000) {
            let push_resp = client
                .push(&PushRequest {
                    bundles: std::mem::take(&mut pending),
                    tombstones: Vec::new(),
                    legal_gate_components: Vec::new(),
                    machine_name: cfg.machine_name.clone(),
                    groups: Vec::new(),
                    projects: Vec::new(),
                    judge: None,
                })
                .await?;
            report.pushed += push_resp.applied;
            report.conflicts += push_resp.conflicts;
            pending_bytes = 0;
        }
        pending_bytes += est_bytes;
        pending.push(PushBundle { meta, payload_b64 });
    }
    if !pending.is_empty()
        || !local_manifest.tombstones.is_empty()
        || !local_manifest.legal_gate_components.is_empty()
        || !local_manifest.groups.is_empty()
        || !local_manifest.projects.is_empty()
        || local_manifest.judge.is_some()
    {
        let push_resp = client
            .push(&PushRequest {
                bundles: pending,
                tombstones: local_manifest.tombstones.clone(),
                legal_gate_components: local_manifest.legal_gate_components.clone(),
                machine_name: cfg.machine_name.clone(),
                groups: local_manifest.groups.clone(),
                projects: local_manifest.projects.clone(),
                judge: local_manifest.judge.clone(),
            })
            .await?;
        report.pushed += push_resp.applied;
        report.conflicts += push_resp.conflicts;
    }

    if report.conflicts == 0 {
        for key in &to_push {
            if key.0 == ArtifactKind::Skill && unchanged(vault, local_map[key]) {
                acknowledge(vault, &key.1)?;
            }
        }
    }

    if !to_pull.is_empty() {
        for chunk in to_pull.chunks(25) {
            let pull_resp = client
                .pull(&PullRequest {
                    keys: chunk.to_vec(),
                })
                .await?;
            for bundle in pull_resp.bundles {
                if bundle.meta.kind == ArtifactKind::Skill {
                    let key = (bundle.meta.kind, bundle.meta.id.clone());
                    if let Some(local) = local_map.get(&key) {
                        if !unchanged(vault, local) {
                            continue;
                        }
                    } else if vault.bundle_dir(key.0, &key.1).exists() {
                        continue;
                    }
                }
                let stored = vault.apply_packed_artifact(
                    bundle.meta,
                    &bundle.payload_b64,
                    "sync pull from server",
                )?;
                store.upsert_artifact_from_vault(vault, &stored)?;
                report.pulled += 1;
            }
            for tomb in pull_resp.tombstones {
                vault.add_tombstone(tomb)?;
                report.tombstones += 1;
            }
        }
    }

    if !remote_manifest.legal_gate_components.is_empty() {
        let mut lm = vault.load_manifest()?;
        if lm.legal_gate_components.is_empty() {
            lm.legal_gate_components = remote_manifest.legal_gate_components;
            vault.save_manifest(&lm)?;
        }
    }

    for tomb in &remote_manifest.tombstones {
        vault.add_tombstone(tomb.clone())?;
    }

    if !remote_manifest.groups.is_empty() {
        let mut lm = vault.load_manifest()?;
        let mut changed = false;
        for rg in &remote_manifest.groups {
            match lm.groups.iter_mut().find(|g| g.id == rg.id) {
                Some(cur) if rg.updated_at > cur.updated_at => {
                    *cur = rg.clone();
                    changed = true;
                }
                None => {
                    lm.groups.push(rg.clone());
                    changed = true;
                }
                _ => {}
            }
        }
        if changed {
            lm.groups.sort_by(|a, b| a.id.cmp(&b.id));
            vault.save_manifest(&lm)?;
        }
    }

    if !remote_manifest.projects.is_empty() {
        let mut lm = vault.load_manifest()?;
        let mut changed = false;
        for rp in &remote_manifest.projects {
            match lm.projects.iter_mut().find(|p| p.id == rp.id) {
                Some(cur) if rp.updated_at > cur.updated_at => {
                    *cur = rp.clone();
                    changed = true;
                }
                None => {
                    lm.projects.push(rp.clone());
                    changed = true;
                }
                _ => {}
            }
        }
        if changed {
            lm.projects.sort_by(|a, b| a.id.cmp(&b.id));
            vault.save_manifest(&lm)?;
        }
    }

    if let Some(ref rj) = remote_manifest.judge
        && !rj.updated_at.is_empty()
    {
        let mut lm = vault.load_manifest()?;
        if rj.updated_at > lm.judge.updated_at {
            lm.judge = rj.clone();
            vault.save_manifest(&lm)?;
        }
    }

    if report.pulled > 0 || !remote_manifest.tombstones.is_empty() {
        store.rebuild_from_vault(vault)?;
    }

    let outcomes = store.recent_outcomes(2000).unwrap_or_default();
    let experiments = store.all_experiments().unwrap_or_default();
    if !outcomes.is_empty() || !experiments.is_empty() {
        let _ = client
            .send_outcomes(&crate::protocol::OutcomesBatchRequest {
                outcomes,
                experiments,
            })
            .await;
    }

    let final_manifest = crate::build_manifest(vault)?;
    let hb = MachineInfo {
        machine_id: cfg.machine_id.clone(),
        machine_name: cfg.machine_name.clone(),
        os: OsTarget::current(),
        harnesses: detect_installed_harnesses(home),
        catalog_revision: final_manifest.catalog_revision,
        last_seen_at: now_rfc3339(),
        version: env!("CARGO_PKG_VERSION").to_owned(),
    };
    let _ = client.heartbeat(&hb).await;
    store.upsert_machine(&hb)?;

    Ok(report)
}

/// Resolves an open conflict or drift entry (`keep_local`, `accept_remote`, `import`, `dismiss`).
///
/// # Errors
/// Returns [`SyncError`] if conflict is missing or applying fails.
pub fn resolve_conflict(
    vault: &Vault,
    store: &Store,
    conflict_id: &str,
    resolution: &str,
    machine_name: &str,
) -> Result<(), SyncError> {
    let Some(c) = store.get_conflict(conflict_id)? else {
        return Err(SyncError::ConflictNotFound(conflict_id.to_owned()));
    };
    match resolution {
        "keep_local" => {
            if let Ok(mut meta) = vault.load_meta(c.artifact_kind, &c.artifact_id) {
                meta.base_revision = meta.revision + 1;
                meta.revision += 2;
                meta.updated_at = now_rfc3339();
                meta.updated_by_machine = machine_name.to_owned();
                let saved = vault.save_meta(
                    meta,
                    &format!("resolve conflict keep_local {}", c.artifact_id),
                )?;
                store.upsert_artifact_from_vault(vault, &saved)?;
            }
            if c.artifact_kind == ArtifactKind::Skill {
                acknowledge(vault, &c.artifact_id)?;
            }
            store.set_conflict_status(conflict_id, "resolved_local")?;
        }
        "accept_remote" => {
            if let Some(ref b64) = c.remote_payload_b64 {
                let mut meta = vault
                    .load_meta(c.artifact_kind, &c.artifact_id)
                    .unwrap_or_else(|_| sm_core::ArtifactMeta {
                        id: c.artifact_id.clone(),
                        kind: c.artifact_kind,
                        name: c.artifact_id.clone(),
                        description: String::new(),
                        collection: "general".to_owned(),
                        tags: Vec::new(),
                        clients: None,
                        os: None,
                        delivery: sm_core::SkillDelivery::Native,
                        enabled: true,
                        visibility: sm_core::Visibility::Private,
                        license: None,
                        origin: sm_core::Origin::Local,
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
                        updated_by_machine: machine_name.to_owned(),
                    });
                meta.base_revision = meta.revision;
                meta.revision += 1;
                meta.updated_at = now_rfc3339();
                meta.updated_by_machine = machine_name.to_owned();
                let saved = vault.apply_packed_artifact(
                    meta,
                    b64,
                    &format!("resolve conflict accept_remote {}", c.artifact_id),
                )?;
                store.upsert_artifact_from_vault(vault, &saved)?;
            }
            if c.artifact_kind == ArtifactKind::Skill {
                acknowledge(vault, &c.artifact_id)?;
            }
            store.set_conflict_status(conflict_id, "resolved_remote")?;
        }
        "import" => {
            if let Some(ref src) = c.source_path {
                let p = Path::new(src);
                if p.is_dir() && p.join("SKILL.md").is_file() {
                    let skill_md = fs::read_to_string(p.join("SKILL.md")).unwrap_or_default();
                    let fm = sm_core::frontmatter::parse_frontmatter(&skill_md);
                    let meta = sm_core::ArtifactMeta {
                        id: c.artifact_id.clone(),
                        kind: c.artifact_kind,
                        name: fm.name.unwrap_or_else(|| c.artifact_id.clone()),
                        description: fm.description.unwrap_or_default(),
                        collection: "imported-drift".to_owned(),
                        tags: vec!["drift".to_owned()],
                        clients: None,
                        os: None,
                        delivery: sm_core::SkillDelivery::Native,
                        enabled: true,
                        visibility: sm_core::Visibility::Private,
                        license: fm.license,
                        origin: sm_core::Origin::Local,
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
                        updated_by_machine: machine_name.to_owned(),
                    };
                    let saved = vault.write_artifact_from_source(
                        meta,
                        p,
                        &format!("import untracked drift {}", c.artifact_id),
                    )?;
                    store.upsert_artifact_from_vault(vault, &saved)?;
                }
            }
            store.set_conflict_status(conflict_id, "imported")?;
        }
        _ => {
            store.set_conflict_status(conflict_id, "dismissed")?;
        }
    }
    Ok(())
}

async fn check_json<T: serde::de::DeserializeOwned>(
    resp: reqwest::Response,
) -> Result<T, SyncError> {
    let status = resp.status();
    if !status.is_success() {
        return Err(SyncError::RemoteStatus {
            status: status.as_u16(),
            body: resp.text().await.unwrap_or_default(),
        });
    }
    Ok(resp.json().await?)
}

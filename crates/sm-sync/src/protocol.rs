//! Shared wire protocol types and server-side sync logic.

use serde::{Deserialize, Serialize};
use sm_core::model::{
    ArtifactKind, ArtifactMeta, ConflictKind, ConflictRecord, ExperimentRecord, JudgeConfig,
    OutcomeRecord, ProjectProfile, SkillGroup, Tombstone, UsageEvent, now_rfc3339,
};
use sm_store::Store;
use sm_vault::Vault;
use uuid::Uuid;

use crate::SyncError;

/// Composite identifier for an artifact in sync manifests.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct ArtifactKey {
    /// Artifact kind.
    pub kind: ArtifactKind,
    /// Artifact ID.
    pub id: String,
}

/// Lightweight manifest row describing one artifact's revision state.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ManifestEntry {
    /// Artifact kind.
    pub kind: ArtifactKind,
    /// Artifact ID.
    pub id: String,
    /// Bundle SHA-256 content hash.
    pub content_hash: String,
    /// Current revision number.
    pub revision: u64,
    /// Base revision number.
    pub base_revision: u64,
    /// Last modification timestamp.
    pub updated_at: String,
    /// Machine that produced the revision.
    pub updated_by_machine: String,
}

/// Manifest returned by `/api/v1/sync/manifest`.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct SyncManifest {
    /// Vault UUID.
    pub vault_id: String,
    /// Highest revision observed across all artifacts.
    pub catalog_revision: u64,
    /// Entries currently stored.
    pub entries: Vec<ManifestEntry>,
    /// Tombstones for retired artifacts.
    pub tombstones: Vec<Tombstone>,
    /// Optional component list for conditional gate bundles.
    #[serde(default)]
    pub legal_gate_components: Vec<String>,
    /// User-defined skill groups synced across machines.
    #[serde(default)]
    pub groups: Vec<SkillGroup>,
    /// Per-project profiles synced across machines (including soft-delete tombstones).
    #[serde(default)]
    pub projects: Vec<ProjectProfile>,
    /// Vault-synced Judge/Curator configuration when explicitly set.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub judge: Option<JudgeConfig>,
}

/// Full serialized artifact bundle sent during sync push/pull.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PushBundle {
    /// Artifact metadata.
    pub meta: ArtifactMeta,
    /// Base64-encoded tar.gz bundle payload.
    pub payload_b64: String,
}

/// Request sent to `/api/v1/sync/push`.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct PushRequest {
    /// Bundles to store/update.
    pub bundles: Vec<PushBundle>,
    /// New tombstones to apply.
    #[serde(default)]
    pub tombstones: Vec<Tombstone>,
    /// Optional gate component list update.
    #[serde(default)]
    pub legal_gate_components: Vec<String>,
    /// Machine performing the push.
    #[serde(default)]
    pub machine_name: String,
    /// Skill groups to merge (latest `updated_at` wins).
    #[serde(default)]
    pub groups: Vec<SkillGroup>,
    /// Project profiles to merge (latest `updated_at` wins).
    #[serde(default)]
    pub projects: Vec<ProjectProfile>,
    /// Judge configuration to merge (latest `updated_at` wins).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub judge: Option<JudgeConfig>,
}

/// Response returned by `/api/v1/sync/push`.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct PushResponse {
    /// Number of bundles applied cleanly.
    pub applied: usize,
    /// Number of conflicts recorded for manual resolution.
    pub conflicts: usize,
    /// Artifact keys whose push conflicted.
    pub conflict_keys: Vec<ArtifactKey>,
}

/// Request sent to `/api/v1/sync/pull`.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct PullRequest {
    /// Artifact keys to fetch.
    pub keys: Vec<ArtifactKey>,
}

/// Response returned by `/api/v1/sync/pull`.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct PullResponse {
    /// Full requested bundles.
    pub bundles: Vec<PushBundle>,
    /// Current server tombstones.
    pub tombstones: Vec<Tombstone>,
    /// Current server skill groups.
    #[serde(default)]
    pub groups: Vec<SkillGroup>,
    /// Current server project profiles.
    #[serde(default)]
    pub projects: Vec<ProjectProfile>,
    /// Current server Judge configuration when explicitly set.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub judge: Option<JudgeConfig>,
}

/// Batch of usage events sent to `/api/v1/events/batch`.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct EventsBatchRequest {
    /// Metadata-only usage events.
    pub events: Vec<UsageEvent>,
}

/// Batch of outcomes/experiments sent to `/api/v1/outcomes/batch`.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct OutcomesBatchRequest {
    /// Outcome records.
    #[serde(default)]
    pub outcomes: Vec<OutcomeRecord>,
    /// Experiment records.
    #[serde(default)]
    pub experiments: Vec<ExperimentRecord>,
}

/// Summary returned after a client sync cycle.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct SyncReport {
    /// Artifacts pushed to server.
    pub pushed: usize,
    /// Artifacts pulled from server.
    pub pulled: usize,
    /// Conflicts queued for human resolution.
    pub conflicts: usize,
    /// Tombstones propagated.
    pub tombstones: usize,
    /// Spooled usage events drained.
    pub events_drained: usize,
}

/// Builds a [`SyncManifest`] from the given Vault.
///
/// # Errors
/// Returns [`SyncError`] if reading the Vault fails.
pub fn build_manifest(vault: &Vault) -> Result<SyncManifest, SyncError> {
    let manifest = vault.load_manifest()?;
    let artifacts = vault.list_artifacts()?;
    let mut catalog_revision = 0u64;
    let entries = artifacts
        .into_iter()
        .map(|m| {
            catalog_revision = catalog_revision.max(m.revision);
            ManifestEntry {
                kind: m.kind,
                id: m.id,
                content_hash: m.content_hash,
                revision: m.revision,
                base_revision: m.base_revision,
                updated_at: m.updated_at,
                updated_by_machine: m.updated_by_machine,
            }
        })
        .collect();
    Ok(SyncManifest {
        vault_id: manifest.vault_id,
        catalog_revision,
        entries,
        tombstones: manifest.tombstones,
        legal_gate_components: manifest.legal_gate_components,
        groups: manifest.groups,
        projects: manifest.projects,
        judge: (!manifest.judge.updated_at.is_empty()).then_some(manifest.judge),
    })
}

/// Applies pushed bundles onto the server Vault and Store, queueing conflicts on concurrent divergence.
///
/// # Errors
/// Returns [`SyncError`] on Vault or SQLite error.
pub fn apply_server_push(
    vault: &Vault,
    store: &Store,
    req: &PushRequest,
) -> Result<PushResponse, SyncError> {
    let mut resp = PushResponse::default();
    if !req.legal_gate_components.is_empty() {
        let mut manifest = vault.load_manifest()?;
        if manifest.legal_gate_components.is_empty() {
            manifest.legal_gate_components = req.legal_gate_components.clone();
            vault.save_manifest(&manifest)?;
        }
    }

    for bundle in &req.bundles {
        let incoming = &bundle.meta;
        match vault.load_meta(incoming.kind, &incoming.id) {
            Err(_) => {
                let stored = vault.apply_packed_artifact(
                    incoming.clone(),
                    &bundle.payload_b64,
                    &format!("sync push new {}:{}", incoming.kind, incoming.id),
                )?;
                store.upsert_artifact_from_vault(vault, &stored)?;
                resp.applied += 1;
            }
            Ok(existing) => {
                if existing.content_hash == incoming.content_hash
                    && existing.revision == incoming.revision
                {
                    continue;
                }
                let is_ff = incoming.base_revision >= existing.revision
                    && incoming.revision > existing.revision;
                if is_ff {
                    let stored = vault.apply_packed_artifact(
                        incoming.clone(),
                        &bundle.payload_b64,
                        &format!("sync push ff {}:{}", incoming.kind, incoming.id),
                    )?;
                    store.upsert_artifact_from_vault(vault, &stored)?;
                    resp.applied += 1;
                } else {
                    let server_b64 = vault.pack_artifact_b64(existing.kind, &existing.id).ok();
                    let server_text = vault
                        .read_bundle_file(existing.kind, &existing.id, "SKILL.md")
                        .unwrap_or_default();
                    let diff = format!(
                        "Concurrent edit on {}:{} (server rev {} hash {}, client rev {} hash {})",
                        existing.kind,
                        existing.id,
                        existing.revision,
                        existing.content_hash.chars().take(8).collect::<String>(),
                        incoming.revision,
                        incoming.content_hash.chars().take(8).collect::<String>(),
                    );
                    let diff_text = if !server_text.is_empty() {
                        format!("{diff}\n(open conflict center to inspect full bundles)")
                    } else {
                        diff
                    };
                    store.upsert_conflict(&ConflictRecord {
                        id: Uuid::new_v4().to_string(),
                        conflict_kind: ConflictKind::SyncDivergence,
                        artifact_id: incoming.id.clone(),
                        artifact_kind: incoming.kind,
                        local_hash: existing.content_hash,
                        remote_hash: incoming.content_hash.clone(),
                        diff_text,
                        local_payload_b64: server_b64,
                        remote_payload_b64: Some(bundle.payload_b64.clone()),
                        source_path: None,
                        harness: None,
                        created_at: now_rfc3339(),
                        status: "open".to_owned(),
                    })?;
                    resp.conflicts += 1;
                    resp.conflict_keys.push(ArtifactKey {
                        kind: incoming.kind,
                        id: incoming.id.clone(),
                    });
                }
            }
        }
    }

    for g in &req.groups {
        let mut manifest = vault.load_manifest()?;
        match manifest.groups.iter_mut().find(|cur| cur.id == g.id) {
            Some(existing) if g.updated_at > existing.updated_at => {
                *existing = g.clone();
                vault.save_manifest(&manifest)?;
            }
            None => {
                manifest.groups.push(g.clone());
                manifest.groups.sort_by(|a, b| a.id.cmp(&b.id));
                vault.save_manifest(&manifest)?;
            }
            _ => {}
        }
    }

    for p in &req.projects {
        let mut manifest = vault.load_manifest()?;
        match manifest.projects.iter_mut().find(|cur| cur.id == p.id) {
            Some(existing) if p.updated_at > existing.updated_at => {
                *existing = p.clone();
                vault.save_manifest(&manifest)?;
            }
            None => {
                manifest.projects.push(p.clone());
                manifest.projects.sort_by(|a, b| a.id.cmp(&b.id));
                vault.save_manifest(&manifest)?;
            }
            _ => {}
        }
    }

    if let Some(ref incoming_judge) = req.judge
        && !incoming_judge.updated_at.is_empty()
    {
        let mut manifest = vault.load_manifest()?;
        if incoming_judge.updated_at > manifest.judge.updated_at {
            manifest.judge = incoming_judge.clone();
            vault.save_manifest(&manifest)?;
        }
    }

    for t in &req.tombstones {
        vault.add_tombstone(t.clone())?;
    }
    if !req.tombstones.is_empty() {
        store.rebuild_from_vault(vault)?;
    }

    Ok(resp)
}

#[cfg(test)]
mod tests {
    use super::*;
    use sm_core::model::{Origin, SkillDelivery, Visibility};
    use std::collections::BTreeMap;
    use tempfile::TempDir;

    fn sample_meta(id: &str, rev: u64, base: u64) -> ArtifactMeta {
        ArtifactMeta {
            id: id.to_owned(),
            kind: ArtifactKind::Skill,
            name: id.to_owned(),
            description: "sync test".to_owned(),
            collection: "general".to_owned(),
            tags: Vec::new(),
            clients: None,
            os: None,
            delivery: SkillDelivery::Native,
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
            revision: rev,
            base_revision: base,
            updated_at: now_rfc3339(),
            updated_by_machine: "test".to_owned(),
        }
    }

    #[test]
    fn fast_forward_push_and_concurrent_conflict_detection() {
        let dir = TempDir::new().unwrap();
        let server_vault = Vault::open_or_init(dir.path().join("srv")).unwrap();
        let server_store = Store::open_in_memory().unwrap();
        let client_vault = Vault::open_or_init(dir.path().join("cli")).unwrap();

        let v1_files = BTreeMap::from([("SKILL.md".to_owned(), (b"# v1\n".to_vec(), false))]);
        let m1 = client_vault
            .write_artifact_files(sample_meta("sync-demo", 1, 0), &v1_files, "v1")
            .unwrap();
        let p1 = client_vault
            .pack_artifact_b64(ArtifactKind::Skill, "sync-demo")
            .unwrap();
        let r1 = apply_server_push(
            &server_vault,
            &server_store,
            &PushRequest {
                bundles: vec![PushBundle {
                    meta: m1,
                    payload_b64: p1,
                }],
                ..Default::default()
            },
        )
        .unwrap();
        assert_eq!(r1.applied, 1);
        assert_eq!(r1.conflicts, 0);

        // Fast-forward push (base=1, rev=2) succeeds cleanly.
        let v2_files = BTreeMap::from([("SKILL.md".to_owned(), (b"# v2\n".to_vec(), false))]);
        let m2 = client_vault
            .write_artifact_files(sample_meta("sync-demo", 2, 1), &v2_files, "v2")
            .unwrap();
        let p2 = client_vault
            .pack_artifact_b64(ArtifactKind::Skill, "sync-demo")
            .unwrap();
        let r2 = apply_server_push(
            &server_vault,
            &server_store,
            &PushRequest {
                bundles: vec![PushBundle {
                    meta: m2,
                    payload_b64: p2,
                }],
                ..Default::default()
            },
        )
        .unwrap();
        assert_eq!(r2.applied, 1);
        assert_eq!(r2.conflicts, 0);

        // Concurrent push (base=0, rev=2) conflicts and preserves server state.
        let v_div = BTreeMap::from([("SKILL.md".to_owned(), (b"# diverged\n".to_vec(), false))]);
        let m_div = client_vault
            .write_artifact_files(sample_meta("sync-demo", 2, 0), &v_div, "div")
            .unwrap();
        let p_div = client_vault
            .pack_artifact_b64(ArtifactKind::Skill, "sync-demo")
            .unwrap();
        let r3 = apply_server_push(
            &server_vault,
            &server_store,
            &PushRequest {
                bundles: vec![PushBundle {
                    meta: m_div,
                    payload_b64: p_div,
                }],
                ..Default::default()
            },
        )
        .unwrap();
        assert_eq!(r3.conflicts, 1);
        assert_eq!(server_store.list_conflicts(true).unwrap().len(), 1);
        let kept = server_vault
            .read_bundle_file(ArtifactKind::Skill, "sync-demo", "SKILL.md")
            .unwrap();
        assert_eq!(kept, "# v2\n");
    }

    #[test]
    fn fast_forward_metadata_only_delivery_change_updates_vault_and_store() {
        let dir = TempDir::new().unwrap();
        let server_vault = Vault::open_or_init(dir.path().join("srv")).unwrap();
        let server_store = Store::open_in_memory().unwrap();
        let client_vault = Vault::open_or_init(dir.path().join("cli")).unwrap();

        let files = BTreeMap::from([("SKILL.md".to_owned(), (b"# same\n".to_vec(), false))]);
        let m1 = client_vault
            .write_artifact_files(sample_meta("meta-sync", 1, 0), &files, "v1")
            .unwrap();
        let payload = client_vault
            .pack_artifact_b64(ArtifactKind::Skill, "meta-sync")
            .unwrap();
        let r1 = apply_server_push(
            &server_vault,
            &server_store,
            &PushRequest {
                bundles: vec![PushBundle {
                    meta: m1,
                    payload_b64: payload.clone(),
                }],
                ..Default::default()
            },
        )
        .unwrap();
        assert_eq!(r1.applied, 1);
        assert_eq!(r1.conflicts, 0);

        let m2 = client_vault
            .set_artifact_delivery(
                ArtifactKind::Skill,
                "meta-sync",
                SkillDelivery::OnDemand,
                "test",
            )
            .unwrap();
        assert_eq!(m2.revision, 2);
        assert_eq!(m2.base_revision, 1);
        assert_eq!(
            m2.content_hash,
            server_vault
                .load_meta(ArtifactKind::Skill, "meta-sync")
                .unwrap()
                .content_hash
        );

        let r2 = apply_server_push(
            &server_vault,
            &server_store,
            &PushRequest {
                bundles: vec![PushBundle {
                    meta: m2,
                    payload_b64: payload,
                }],
                ..Default::default()
            },
        )
        .unwrap();
        assert_eq!(r2.applied, 1);
        assert_eq!(r2.conflicts, 0);

        let srv_meta = server_vault
            .load_meta(ArtifactKind::Skill, "meta-sync")
            .unwrap();
        assert_eq!(srv_meta.delivery, SkillDelivery::OnDemand);
        assert_eq!(srv_meta.revision, 2);

        let rows = server_store
            .list_artifacts(&sm_store::ArtifactFilter::default(), 30)
            .unwrap();
        let row = rows.iter().find(|r| r.meta.id == "meta-sync").unwrap();
        assert_eq!(row.meta.delivery, SkillDelivery::OnDemand);
        assert_eq!(row.meta.revision, 2);
    }

    #[test]
    fn sync_merges_projects_and_judge_config_latest_wins() {
        let dir = TempDir::new().unwrap();
        let srv_vault = Vault::open_or_init(dir.path().join("srv")).unwrap();
        let srv_store = Store::open_in_memory().unwrap();

        let p_old = ProjectProfile {
            id: "app".to_owned(),
            name: "App Old".to_owned(),
            description: String::new(),
            path_patterns: vec!["**/app".to_owned()],
            project_hashes: Vec::new(),
            groups: Vec::new(),
            enable_skills: Vec::new(),
            disable_skills: Vec::new(),
            sensitive: false,
            enabled: true,
            deleted: false,
            updated_at: "2026-01-01T00:00:00Z".to_owned(),
        };
        let p_new = ProjectProfile {
            name: "App New".to_owned(),
            sensitive: true,
            updated_at: "2026-02-01T00:00:00Z".to_owned(),
            ..p_old.clone()
        };
        let j_new = JudgeConfig {
            model: "demo-model".to_owned(),
            updated_at: "2026-02-01T00:00:00Z".to_owned(),
            ..JudgeConfig::default()
        };

        apply_server_push(
            &srv_vault,
            &srv_store,
            &PushRequest {
                projects: vec![p_old],
                ..Default::default()
            },
        )
        .unwrap();
        apply_server_push(
            &srv_vault,
            &srv_store,
            &PushRequest {
                projects: vec![p_new],
                judge: Some(j_new),
                ..Default::default()
            },
        )
        .unwrap();

        let projects = srv_vault.list_projects().unwrap();
        assert_eq!(projects.len(), 1);
        assert_eq!(projects[0].name, "App New");
        assert!(projects[0].sensitive);
        assert_eq!(srv_vault.get_judge_config().unwrap().model, "demo-model");
    }
}

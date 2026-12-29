//! Directory-bundle Vault with automatic internal Git history and tar.gz serialization.

use std::collections::{BTreeMap, BTreeSet};
use std::fs::{self, File};
use std::io::{Read, Write};
use std::path::{Component, Path, PathBuf};

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as BASE64;
use flate2::Compression;
use flate2::read::GzDecoder;
use flate2::write::GzEncoder;
use git2::{Commit, IndexAddOption, Oid, Repository, Signature};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use similar::TextDiff;
use tar::{Archive, Builder, Header};
use uuid::Uuid;
use walkdir::WalkDir;

use sm_core::builtin::{BUILTIN_SKILL_MD, BUILTIN_SKILL_NAME};
use sm_core::frontmatter::{parse_frontmatter, upsert_frontmatter_scalar};
use sm_core::model::{
    ArtifactKind, ArtifactMeta, JudgeConfig, Origin, ProjectProfile, SkillDelivery, SkillGroup,
    Tombstone, Visibility, hash_project_path, now_rfc3339,
};
use sm_core::tokens::{TokenEstimate, estimate_artifact_tokens};

use crate::VaultError;

const VAULT_MANIFEST_FILE: &str = "vault.toml";
const META_FILE: &str = ".sm-meta.toml";
const ARTIFACTS_DIR: &str = "artifacts";
const BUNDLE_DIR: &str = "bundle";

/// Persistent manifest stored at `<vault_dir>/vault.toml`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VaultManifest {
    /// Vault schema version.
    #[serde(default = "default_version")]
    pub version: u32,
    /// Stable Vault UUID.
    pub vault_id: String,
    /// Optional private Git remote URL for off-box backup.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub backup_remote: Option<String>,
    /// Component names that activate the optional conditional gate bundle.
    #[serde(default)]
    pub legal_gate_components: Vec<String>,
    /// Retired artifact tombstones propagated across machines.
    #[serde(default)]
    pub tombstones: Vec<Tombstone>,
    /// User-defined logical skill groups for bulk enable/disable/delivery management.
    #[serde(default)]
    pub groups: Vec<SkillGroup>,
    /// Per-project skill activation profiles synced across machines.
    #[serde(default)]
    pub projects: Vec<ProjectProfile>,
    /// Curator and prompt-router Judge configuration synced across machines.
    #[serde(default)]
    pub judge: JudgeConfig,
}

const fn default_version() -> u32 {
    1
}

impl Default for VaultManifest {
    fn default() -> Self {
        Self {
            version: 1,
            vault_id: Uuid::new_v4().to_string(),
            backup_remote: None,
            legal_gate_components: Vec::new(),
            tombstones: Vec::new(),
            groups: Vec::new(),
            projects: Vec::new(),
            judge: JudgeConfig::default(),
        }
    }
}

/// Summary of one Git commit in the Vault's internal history.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GitRevision {
    /// Full 40-char commit SHA.
    pub commit: String,
    /// Short 8-char SHA.
    pub short_commit: String,
    /// Commit summary line.
    pub message: String,
    /// Author name.
    pub author: String,
    /// Unix timestamp in seconds.
    pub timestamp: i64,
}

/// Handle to a private directory-bundle Vault backed by internal Git history.
#[derive(Debug, Clone)]
pub struct Vault {
    root: PathBuf,
}

impl Vault {
    /// Opens an existing Vault or creates and initializes a new one with Git history.
    ///
    /// # Errors
    /// Returns [`VaultError`] if directories, manifest, or Git initialization fail.
    pub fn open_or_init(root: impl Into<PathBuf>) -> Result<Self, VaultError> {
        let root = root.into();
        fs::create_dir_all(root.join(ARTIFACTS_DIR))
            .map_err(|e| VaultError::io(root.display().to_string(), e))?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = fs::set_permissions(&root, fs::Permissions::from_mode(0o700));
        }
        let vault = Self { root };
        let manifest_path = vault.manifest_path();
        if !manifest_path.exists() {
            vault.save_manifest(&VaultManifest::default())?;
        }
        vault.ensure_git_repo()?;
        Ok(vault)
    }

    /// Root path of the Vault on disk.
    #[must_use]
    pub fn root(&self) -> &Path {
        &self.root
    }

    /// Path to `vault.toml`.
    #[must_use]
    pub fn manifest_path(&self) -> PathBuf {
        self.root.join(VAULT_MANIFEST_FILE)
    }

    /// Path to an imported OMP roles policy stored privately inside the Vault.
    #[must_use]
    pub fn omp_roles_path(&self) -> PathBuf {
        self.root.join("omp-roles").join("roles.json")
    }

    /// Directory containing `.sm-meta.toml` and `bundle/` for one artifact.
    #[must_use]
    pub fn artifact_dir(&self, kind: ArtifactKind, id: &str) -> PathBuf {
        self.root.join(ARTIFACTS_DIR).join(kind.as_str()).join(id)
    }

    /// Directory holding the artifact's raw files.
    #[must_use]
    pub fn bundle_dir(&self, kind: ArtifactKind, id: &str) -> PathBuf {
        self.artifact_dir(kind, id).join(BUNDLE_DIR)
    }

    /// Loads `vault.toml`.
    ///
    /// # Errors
    /// Returns [`VaultError`] if reading or parsing fails.
    pub fn load_manifest(&self) -> Result<VaultManifest, VaultError> {
        let p = self.manifest_path();
        if !p.exists() {
            return Ok(VaultManifest::default());
        }
        let raw = fs::read_to_string(&p).map_err(|e| VaultError::io(p.display().to_string(), e))?;
        Ok(toml::from_str(&raw)?)
    }

    /// Writes `vault.toml` atomically.
    ///
    /// # Errors
    /// Returns [`VaultError`] if serialization or writing fails.
    pub fn save_manifest(&self, manifest: &VaultManifest) -> Result<(), VaultError> {
        let p = self.manifest_path();
        let encoded = toml::to_string_pretty(manifest)?;
        write_atomic(&p, encoded.as_bytes())
    }

    /// Records a tombstone if not already present.
    ///
    /// # Errors
    /// Returns [`VaultError`] if reading, writing, or committing fails.
    pub fn add_tombstone(&self, tombstone: Tombstone) -> Result<(), VaultError> {
        let mut manifest = self.load_manifest()?;
        let exists = manifest.tombstones.iter().any(|t| {
            t.kind == tombstone.kind
                && t.id == tombstone.id
                && t.destination == tombstone.destination
        });
        if !exists {
            manifest.tombstones.push(tombstone);
            manifest
                .tombstones
                .sort_by(|a, b| (a.kind, &a.id).cmp(&(b.kind, &b.id)));
            self.save_manifest(&manifest)?;
        }
        Ok(())
    }

    /// Lists all user-defined skill groups stored in `vault.toml`.
    ///
    /// # Errors
    /// Returns [`VaultError`] if reading `vault.toml` fails.
    pub fn list_groups(&self) -> Result<Vec<SkillGroup>, VaultError> {
        let mut groups = self.load_manifest()?.groups;
        groups.sort_by_key(|a| a.name.to_lowercase());
        Ok(groups)
    }

    /// Creates or updates a skill group in `vault.toml` and commits to Git.
    ///
    /// # Errors
    /// Returns [`VaultError`] if validation, writing, or committing fails.
    pub fn upsert_group(
        &self,
        mut group: SkillGroup,
        commit_msg: &str,
    ) -> Result<SkillGroup, VaultError> {
        validate_id(&group.id)?;
        group.members.sort();
        group.members.dedup();
        group.updated_at = now_rfc3339();
        let mut manifest = self.load_manifest()?;
        if let Some(slot) = manifest.groups.iter_mut().find(|g| g.id == group.id) {
            *slot = group.clone();
        } else {
            manifest.groups.push(group.clone());
        }
        manifest.groups.sort_by(|a, b| a.id.cmp(&b.id));
        self.save_manifest(&manifest)?;
        if !commit_msg.is_empty() {
            self.commit_all(commit_msg)?;
        }
        Ok(group)
    }

    /// Deletes a skill group definition without deleting its member skills.
    ///
    /// # Errors
    /// Returns [`VaultError`] if reading, writing, or committing fails.
    pub fn delete_group(&self, group_id: &str, commit_msg: &str) -> Result<bool, VaultError> {
        let mut manifest = self.load_manifest()?;
        let before = manifest.groups.len();
        manifest.groups.retain(|g| g.id != group_id);
        let removed = manifest.groups.len() < before;
        if removed {
            self.save_manifest(&manifest)?;
            if !commit_msg.is_empty() {
                self.commit_all(commit_msg)?;
            }
        }
        Ok(removed)
    }

    /// Lists all active (non-deleted) per-project profiles sorted by lowercase name.
    ///
    /// # Errors
    /// Returns [`VaultError`] if reading `vault.toml` fails.
    pub fn list_projects(&self) -> Result<Vec<ProjectProfile>, VaultError> {
        let mut projects: Vec<ProjectProfile> = self
            .load_manifest()?
            .projects
            .into_iter()
            .filter(|p| !p.deleted)
            .collect();
        projects.sort_by_key(|p| p.name.to_lowercase());
        Ok(projects)
    }

    /// Lists all project profiles including soft-deleted tombstones (for sync).
    ///
    /// # Errors
    /// Returns [`VaultError`] if reading `vault.toml` fails.
    pub fn list_all_projects_including_deleted(&self) -> Result<Vec<ProjectProfile>, VaultError> {
        Ok(self.load_manifest()?.projects)
    }

    /// Creates or updates a project profile in `vault.toml` and commits to Git.
    ///
    /// # Errors
    /// Returns [`VaultError`] if validation, writing, or committing fails.
    pub fn upsert_project(
        &self,
        mut project: ProjectProfile,
        commit_msg: &str,
    ) -> Result<ProjectProfile, VaultError> {
        validate_id(&project.id)?;
        sort_dedup(&mut project.path_patterns);
        sort_dedup(&mut project.project_hashes);
        sort_dedup(&mut project.groups);
        sort_dedup(&mut project.enable_skills);
        sort_dedup(&mut project.disable_skills);
        project.deleted = false;
        project.updated_at = now_rfc3339();
        let mut manifest = self.load_manifest()?;
        if let Some(slot) = manifest.projects.iter_mut().find(|p| p.id == project.id) {
            *slot = project.clone();
        } else {
            manifest.projects.push(project.clone());
        }
        manifest.projects.sort_by(|a, b| a.id.cmp(&b.id));
        self.save_manifest(&manifest)?;
        if !commit_msg.is_empty() {
            self.commit_all(commit_msg)?;
        }
        Ok(project)
    }

    /// Soft-deletes a project profile so the deletion propagates cleanly on sync.
    ///
    /// # Errors
    /// Returns [`VaultError`] if reading, writing, or committing fails.
    pub fn delete_project(&self, project_id: &str, commit_msg: &str) -> Result<bool, VaultError> {
        let mut manifest = self.load_manifest()?;
        let mut changed = false;
        if let Some(slot) = manifest
            .projects
            .iter_mut()
            .find(|p| p.id == project_id && !p.deleted)
        {
            slot.deleted = true;
            slot.enabled = false;
            slot.updated_at = now_rfc3339();
            changed = true;
        }
        if changed {
            self.save_manifest(&manifest)?;
            if !commit_msg.is_empty() {
                self.commit_all(commit_msg)?;
            }
        }
        Ok(changed)
    }

    /// Matches a working directory against Vault project profiles and optional `.skill-meister.toml`.
    ///
    /// # Errors
    /// Returns [`VaultError`] if reading `vault.toml` fails.
    pub fn match_project(&self, cwd: &Path) -> Result<Option<ProjectProfile>, VaultError> {
        let manifest = self.load_manifest()?;
        let cwd_str = cwd.to_string_lossy().replace('\\', "/");
        let cwd_norm = cwd_str.trim_end_matches('/');
        let cwd_hash = hash_project_path(cwd_norm);

        let mut matched = manifest.projects.into_iter().find(|p| {
            !p.deleted
                && p.enabled
                && (p.project_hashes.iter().any(|h| h == &cwd_hash)
                    || p.path_patterns.iter().any(|pat| glob_match(pat, cwd_norm)))
        });

        let override_path = cwd.join(".skill-meister.toml");
        if override_path.is_file()
            && let Ok(raw) = fs::read_to_string(&override_path)
            && let Ok(ov) = toml::from_str::<ProjectOverride>(&raw)
        {
            let fallback_name = cwd
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("project")
                .to_owned();
            let fallback_id = slugify_simple(&fallback_name);
            let mut base = matched.take().unwrap_or_else(|| ProjectProfile {
                id: ov.id.clone().unwrap_or_else(|| fallback_id.clone()),
                name: ov.name.clone().unwrap_or_else(|| fallback_name.clone()),
                description: String::new(),
                path_patterns: Vec::new(),
                project_hashes: vec![cwd_hash.clone()],
                groups: Vec::new(),
                enable_skills: Vec::new(),
                disable_skills: Vec::new(),
                sensitive: false,
                enabled: true,
                deleted: false,
                updated_at: now_rfc3339(),
            });
            if let Some(id) = ov.id
                && !id.trim().is_empty()
            {
                base.id = id;
            }
            if let Some(name) = ov.name
                && !name.trim().is_empty()
            {
                base.name = name;
            }
            if let Some(groups) = ov.groups {
                base.groups = groups;
                sort_dedup(&mut base.groups);
            }
            if let Some(en) = ov.enable_skills {
                base.enable_skills = en;
                sort_dedup(&mut base.enable_skills);
            }
            if let Some(dis) = ov.disable_skills {
                base.disable_skills = dis;
                sort_dedup(&mut base.disable_skills);
            }
            if let Some(sensitive) = ov.sensitive {
                base.sensitive = sensitive;
            }
            matched = Some(base);
        }

        Ok(matched)
    }

    /// Expands a [`ProjectProfile`] into enabled Vault skill metadata entries.
    ///
    /// # Errors
    /// Returns [`VaultError`] if reading `vault.toml` fails.
    pub fn resolve_project_skills(
        &self,
        profile: &ProjectProfile,
    ) -> Result<Vec<ArtifactMeta>, VaultError> {
        let manifest = self.load_manifest()?;
        let mut ids = BTreeSet::new();
        for skill_id in &profile.enable_skills {
            ids.insert(skill_id.clone());
        }
        for group_id in &profile.groups {
            if let Some(group) = manifest.groups.iter().find(|g| g.id == *group_id) {
                for member in &group.members {
                    ids.insert(member.clone());
                }
            }
        }
        for excluded in &profile.disable_skills {
            ids.remove(excluded);
        }
        let mut out = Vec::new();
        for id in ids {
            if let Ok(meta) = self.load_meta(ArtifactKind::Skill, &id)
                && meta.enabled
            {
                out.push(meta);
            }
        }
        Ok(out)
    }

    /// Loads the Judge/Curator configuration stored in `vault.toml`.
    ///
    /// # Errors
    /// Returns [`VaultError`] if reading `vault.toml` fails.
    pub fn get_judge_config(&self) -> Result<JudgeConfig, VaultError> {
        Ok(self.load_manifest()?.judge)
    }

    /// Saves the Judge/Curator configuration into `vault.toml` and commits to Git.
    ///
    /// # Errors
    /// Returns [`VaultError`] if writing or committing fails.
    pub fn save_judge_config(
        &self,
        mut cfg: JudgeConfig,
        commit_msg: &str,
    ) -> Result<JudgeConfig, VaultError> {
        dedup_preserve_order(&mut cfg.fallback_models);
        sort_dedup(&mut cfg.pinned_global_groups);
        sort_dedup(&mut cfg.pinned_global_skills);
        cfg.updated_at = now_rfc3339();
        let mut manifest = self.load_manifest()?;
        manifest.judge = cfg.clone();
        self.save_manifest(&manifest)?;
        if !commit_msg.is_empty() {
            self.commit_all(commit_msg)?;
        }
        Ok(cfg)
    }

    /// Returns skill IDs protected as always-global and native (builtins + pinned skills/groups).
    ///
    /// # Errors
    /// Returns [`VaultError`] if reading `vault.toml` or artifact metadata fails.
    pub fn pinned_global_skill_ids(&self) -> Result<BTreeSet<String>, VaultError> {
        let manifest = self.load_manifest()?;
        let mut pinned = BTreeSet::new();
        for s in &manifest.judge.pinned_global_skills {
            pinned.insert(s.clone());
        }
        for group_id in &manifest.judge.pinned_global_groups {
            if let Some(group) = manifest.groups.iter().find(|g| g.id == *group_id) {
                for member in &group.members {
                    pinned.insert(member.clone());
                }
            }
        }
        for meta in self.list_artifacts()? {
            if meta.kind == ArtifactKind::Skill && meta.origin == Origin::Builtin {
                pinned.insert(meta.id);
            }
        }
        Ok(pinned)
    }

    /// Updates only the YAML frontmatter `description` of a skill's `SKILL.md` and commits.
    ///
    /// # Errors
    /// Returns [`VaultError`] if missing or saving fails.
    pub fn update_skill_description(
        &self,
        id: &str,
        new_description: &str,
        machine_name: &str,
    ) -> Result<ArtifactMeta, VaultError> {
        let raw = self.read_bundle_file(ArtifactKind::Skill, id, "SKILL.md")?;
        let updated = upsert_frontmatter_scalar(&raw, "description", new_description.trim());
        self.save_bundle_file(ArtifactKind::Skill, id, "SKILL.md", &updated, machine_name)
    }

    /// Returns the current Vault Git HEAD commit SHA, if any commits exist yet.
    #[must_use]
    pub fn head_commit_sha(&self) -> Option<String> {
        let repo = self.ensure_git_repo().ok()?;
        let head = repo.head().ok()?;
        head.target().map(|o| o.to_string())
    }

    /// Restores the Vault working tree to `commit_sha` and records a forward revert commit.
    ///
    /// # Errors
    /// Returns [`VaultError`] if the commit is missing or Git operations fail.
    pub fn rollback_to_commit(
        &self,
        commit_sha: &str,
        message: &str,
    ) -> Result<String, VaultError> {
        let repo = self.ensure_git_repo()?;
        let oid = Oid::from_str(commit_sha)?;
        let commit = repo.find_commit(oid)?;
        let tree = commit.tree()?;
        let mut opts = git2::build::CheckoutBuilder::new();
        opts.force();
        repo.checkout_tree(tree.as_object(), Some(&mut opts))?;

        // Remove artifacts created after `commit_sha` so manifest and bundles stay consistent.
        let artifacts_root = self.root.join(ARTIFACTS_DIR);
        if artifacts_root.is_dir() {
            for kind in ArtifactKind::ALL {
                let kind_dir = artifacts_root.join(kind.as_str());
                if !kind_dir.is_dir() {
                    continue;
                }
                let Ok(entries) = fs::read_dir(&kind_dir) else {
                    continue;
                };
                for entry in entries.flatten() {
                    let name = entry.file_name().to_string_lossy().to_string();
                    let rel = format!("{ARTIFACTS_DIR}/{}/{name}", kind.as_str());
                    if tree.get_path(Path::new(&rel)).is_err() && entry.path().is_dir() {
                        let _ = fs::remove_dir_all(entry.path());
                    }
                }
            }
        }

        let new_sha = self
            .commit_all(message)?
            .unwrap_or_else(|| commit_sha.to_owned());
        Ok(new_sha)
    }

    /// Enables or disables one artifact and commits to Git.
    ///
    /// # Errors
    /// Returns [`VaultError`] if missing or saving fails.
    pub fn set_artifact_enabled(
        &self,
        kind: ArtifactKind,
        id: &str,
        enabled: bool,
        machine_name: &str,
    ) -> Result<ArtifactMeta, VaultError> {
        let mut meta = self.load_meta(kind, id)?;
        if meta.enabled == enabled {
            return Ok(meta);
        }
        meta.enabled = enabled;
        meta.base_revision = meta.revision;
        meta.revision += 1;
        meta.updated_at = now_rfc3339();
        meta.updated_by_machine = machine_name.to_owned();
        let verb = if enabled { "enable" } else { "disable" };
        self.save_meta(meta, &format!("{verb} {kind}:{id}"))
    }

    /// Changes delivery mode (`native`/`on_demand`) for one skill and commits to Git.
    ///
    /// # Errors
    /// Returns [`VaultError`] if missing or saving fails.
    pub fn set_artifact_delivery(
        &self,
        kind: ArtifactKind,
        id: &str,
        delivery: SkillDelivery,
        machine_name: &str,
    ) -> Result<ArtifactMeta, VaultError> {
        let mut meta = self.load_meta(kind, id)?;
        if meta.delivery == delivery {
            return Ok(meta);
        }
        meta.delivery = delivery;
        meta.base_revision = meta.revision;
        meta.revision += 1;
        meta.updated_at = now_rfc3339();
        meta.updated_by_machine = machine_name.to_owned();
        self.save_meta(meta, &format!("set delivery {kind}:{id} -> {delivery}"))
    }

    /// Enables or disables every member skill in a group in one commit.
    ///
    /// # Errors
    /// Returns [`VaultError`] if group is missing or saving fails.
    pub fn apply_group_enabled(
        &self,
        group_id: &str,
        enabled: bool,
        machine_name: &str,
    ) -> Result<Vec<ArtifactMeta>, VaultError> {
        let mut manifest = self.load_manifest()?;
        let Some(group) = manifest.groups.iter_mut().find(|g| g.id == group_id) else {
            return Err(VaultError::NotFound(format!("group:{group_id}")));
        };
        group.enabled = enabled;
        group.updated_at = now_rfc3339();
        let members = group.members.clone();
        self.save_manifest(&manifest)?;
        let mut updated = Vec::new();
        for id in members {
            if let Ok(mut meta) = self.load_meta(ArtifactKind::Skill, &id) {
                meta.enabled = enabled;
                meta.base_revision = meta.revision;
                meta.revision += 1;
                meta.updated_at = now_rfc3339();
                meta.updated_by_machine = machine_name.to_owned();
                updated.push(self.save_meta(meta, "")?);
            }
        }
        let verb = if enabled { "enable" } else { "disable" };
        self.commit_all(&format!("{verb} group {group_id}"))?;
        Ok(updated)
    }

    /// Switches delivery mode for every member skill in a group in one commit.
    ///
    /// # Errors
    /// Returns [`VaultError`] if group is missing or saving fails.
    pub fn apply_group_delivery(
        &self,
        group_id: &str,
        delivery: SkillDelivery,
        machine_name: &str,
    ) -> Result<Vec<ArtifactMeta>, VaultError> {
        let manifest = self.load_manifest()?;
        let Some(group) = manifest.groups.iter().find(|g| g.id == group_id) else {
            return Err(VaultError::NotFound(format!("group:{group_id}")));
        };
        let mut updated = Vec::new();
        for id in &group.members {
            if let Ok(mut meta) = self.load_meta(ArtifactKind::Skill, id) {
                meta.delivery = delivery;
                meta.base_revision = meta.revision;
                meta.revision += 1;
                meta.updated_at = now_rfc3339();
                meta.updated_by_machine = machine_name.to_owned();
                updated.push(self.save_meta(meta, "")?);
            }
        }
        self.commit_all(&format!("set group {group_id} delivery -> {delivery}"))?;
        Ok(updated)
    }

    /// Installs the compact mandatory bootstrap skill if absent.
    ///
    /// # Errors
    /// Returns [`VaultError`] if writing or committing fails.
    pub fn ensure_builtin_skill(&self) -> Result<ArtifactMeta, VaultError> {
        if let Ok(existing) = self.load_meta(ArtifactKind::Skill, BUILTIN_SKILL_NAME) {
            return Ok(existing);
        }
        let fm = parse_frontmatter(BUILTIN_SKILL_MD);
        let meta = ArtifactMeta {
            id: BUILTIN_SKILL_NAME.to_owned(),
            kind: ArtifactKind::Skill,
            name: BUILTIN_SKILL_NAME.to_owned(),
            description: fm.description.unwrap_or_default(),
            collection: "builtin".to_owned(),
            tags: vec!["builtin".to_owned(), "skill-meister".to_owned()],
            clients: None,
            os: None,
            delivery: SkillDelivery::Native,
            enabled: true,
            visibility: Visibility::Public,
            license: Some("MIT OR Apache-2.0".to_owned()),
            origin: Origin::Builtin,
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
            updated_by_machine: "builtin".to_owned(),
        };
        let files = BTreeMap::from([(
            "SKILL.md".to_owned(),
            (BUILTIN_SKILL_MD.as_bytes().to_vec(), false),
        )]);
        let saved = self.write_artifact_files(meta, &files, "bootstrap built-in skill-meister")?;
        Ok(saved)
    }

    /// Lists all artifacts currently stored in the Vault.
    ///
    /// # Errors
    /// Returns [`VaultError`] if reading metadata files fails.
    pub fn list_artifacts(&self) -> Result<Vec<ArtifactMeta>, VaultError> {
        let mut out = Vec::new();
        let base = self.root.join(ARTIFACTS_DIR);
        if !base.is_dir() {
            return Ok(out);
        }
        for kind in ArtifactKind::ALL {
            let kind_dir = base.join(kind.as_str());
            if !kind_dir.is_dir() {
                continue;
            }
            let Ok(entries) = fs::read_dir(&kind_dir) else {
                continue;
            };
            for entry in entries.flatten() {
                let meta_path = entry.path().join(META_FILE);
                if meta_path.is_file() {
                    let raw = fs::read_to_string(&meta_path)
                        .map_err(|e| VaultError::io(meta_path.display().to_string(), e))?;
                    let meta: ArtifactMeta = toml::from_str(&raw)?;
                    out.push(meta);
                }
            }
        }
        out.sort_by(|a, b| (a.kind, &a.id).cmp(&(b.kind, &b.id)));
        Ok(out)
    }

    /// Reads metadata for one artifact.
    ///
    /// # Errors
    /// Returns [`VaultError::NotFound`] if absent, or I/O/parse error.
    pub fn load_meta(&self, kind: ArtifactKind, id: &str) -> Result<ArtifactMeta, VaultError> {
        validate_id(id)?;
        let path = self.artifact_dir(kind, id).join(META_FILE);
        if !path.is_file() {
            return Err(VaultError::NotFound(format!("{kind}:{id}")));
        }
        let raw =
            fs::read_to_string(&path).map_err(|e| VaultError::io(path.display().to_string(), e))?;
        Ok(toml::from_str(&raw)?)
    }

    /// Saves metadata only (recomputing `content_hash` if empty) and commits to Git.
    ///
    /// # Errors
    /// Returns [`VaultError`] if writing or committing fails.
    pub fn save_meta(
        &self,
        mut meta: ArtifactMeta,
        commit_msg: &str,
    ) -> Result<ArtifactMeta, VaultError> {
        validate_id(&meta.id)?;
        let bundle = self.bundle_dir(meta.kind, &meta.id);
        if bundle.is_dir() && meta.content_hash.is_empty() {
            meta.content_hash = compute_bundle_hash(&bundle)?;
        }
        let meta_path = self.artifact_dir(meta.kind, &meta.id).join(META_FILE);
        write_atomic(&meta_path, toml::to_string_pretty(&meta)?.as_bytes())?;
        if !commit_msg.is_empty() {
            self.commit_all(commit_msg)?;
        }
        Ok(meta)
    }

    /// Replaces an artifact's bundle from a map of relative path → `(bytes, executable)`, updates hash, and commits.
    ///
    /// # Errors
    /// Returns [`VaultError`] on invalid relative path, I/O error, or Git failure.
    pub fn write_artifact_files(
        &self,
        mut meta: ArtifactMeta,
        files: &BTreeMap<String, (Vec<u8>, bool)>,
        commit_msg: &str,
    ) -> Result<ArtifactMeta, VaultError> {
        validate_id(&meta.id)?;
        let dir = self.artifact_dir(meta.kind, &meta.id);
        let bundle = dir.join(BUNDLE_DIR);
        if bundle.exists() {
            fs::remove_dir_all(&bundle)
                .map_err(|e| VaultError::io(bundle.display().to_string(), e))?;
        }
        fs::create_dir_all(&bundle).map_err(|e| VaultError::io(bundle.display().to_string(), e))?;
        for (rel, (bytes, executable)) in files {
            let clean = validate_rel_path(rel)?;
            if is_ignored_rel_path(&clean) {
                continue;
            }
            let target = bundle.join(&clean);
            if let Some(parent) = target.parent() {
                fs::create_dir_all(parent)
                    .map_err(|e| VaultError::io(parent.display().to_string(), e))?;
            }
            fs::write(&target, bytes)
                .map_err(|e| VaultError::io(target.display().to_string(), e))?;
            #[cfg(unix)]
            if *executable {
                use std::os::unix::fs::PermissionsExt;
                let _ = fs::set_permissions(&target, fs::Permissions::from_mode(0o755));
            }
            #[cfg(not(unix))]
            let _ = executable;
        }
        meta.content_hash = compute_bundle_hash(&bundle)?;
        let meta_path = dir.join(META_FILE);
        write_atomic(&meta_path, toml::to_string_pretty(&meta)?.as_bytes())?;
        if !commit_msg.is_empty() {
            self.commit_all(commit_msg)?;
        }
        Ok(meta)
    }

    /// Copies a source directory (or single file) into an artifact's bundle, ignoring transient junk.
    ///
    /// # Errors
    /// Returns [`VaultError`] on I/O or Git failure.
    pub fn write_artifact_from_source(
        &self,
        mut meta: ArtifactMeta,
        source: &Path,
        commit_msg: &str,
    ) -> Result<ArtifactMeta, VaultError> {
        validate_id(&meta.id)?;
        let dir = self.artifact_dir(meta.kind, &meta.id);
        let bundle = dir.join(BUNDLE_DIR);
        if bundle.exists() {
            fs::remove_dir_all(&bundle)
                .map_err(|e| VaultError::io(bundle.display().to_string(), e))?;
        }
        fs::create_dir_all(&bundle).map_err(|e| VaultError::io(bundle.display().to_string(), e))?;

        if source.is_file() {
            let fname = source
                .file_name()
                .ok_or_else(|| VaultError::InvalidPath(source.display().to_string()))?;
            let dst = bundle.join(fname);
            copy_file_with_mode(source, &dst)?;
        } else if source.is_dir() {
            copy_dir_clean(source, &bundle)?;
        } else {
            return Err(VaultError::NotFound(source.display().to_string()));
        }

        meta.content_hash = compute_bundle_hash(&bundle)?;
        let meta_path = dir.join(META_FILE);
        write_atomic(&meta_path, toml::to_string_pretty(&meta)?.as_bytes())?;
        if !commit_msg.is_empty() {
            self.commit_all(commit_msg)?;
        }
        Ok(meta)
    }

    /// Lists all relative file paths inside an artifact's bundle (sorted).
    ///
    /// # Errors
    /// Returns [`VaultError`] on invalid ID or I/O error.
    pub fn list_bundle_files(
        &self,
        kind: ArtifactKind,
        id: &str,
    ) -> Result<Vec<String>, VaultError> {
        validate_id(id)?;
        let bundle = self.bundle_dir(kind, id);
        if !bundle.is_dir() {
            return Err(VaultError::NotFound(format!("{kind}:{id}")));
        }
        let mut files = Vec::new();
        for entry in WalkDir::new(&bundle).sort_by_file_name() {
            let entry = entry.map_err(|e| VaultError::InvalidPath(e.to_string()))?;
            if entry.file_type().is_file() {
                let rel = entry
                    .path()
                    .strip_prefix(&bundle)
                    .map_err(|e| VaultError::InvalidPath(e.to_string()))?;
                let rel_str = rel.to_string_lossy().replace('\\', "/");
                if !is_ignored_rel_path(&rel_str) {
                    files.push(rel_str);
                }
            }
        }
        files.sort();
        Ok(files)
    }

    /// Reads one UTF-8 file from inside an artifact's bundle.
    ///
    /// # Errors
    /// Returns [`VaultError`] on path traversal, missing file, or non-UTF-8 content.
    pub fn read_bundle_file(
        &self,
        kind: ArtifactKind,
        id: &str,
        rel_path: &str,
    ) -> Result<String, VaultError> {
        validate_id(id)?;
        let clean = validate_rel_path(rel_path)?;
        let full = self.bundle_dir(kind, id).join(&clean);
        if !full.is_file() {
            return Err(VaultError::NotFound(format!("{kind}:{id}/{clean}")));
        }
        fs::read_to_string(&full).map_err(|e| VaultError::io(full.display().to_string(), e))
    }

    /// Writes or updates one file inside an artifact's bundle, refreshes frontmatter/hash/revision, and commits.
    ///
    /// # Errors
    /// Returns [`VaultError`] on invalid path, I/O error, or Git error.
    pub fn save_bundle_file(
        &self,
        kind: ArtifactKind,
        id: &str,
        rel_path: &str,
        content: &str,
        machine_name: &str,
    ) -> Result<ArtifactMeta, VaultError> {
        validate_id(id)?;
        let clean = validate_rel_path(rel_path)?;
        let mut meta = self.load_meta(kind, id)?;
        let bundle = self.bundle_dir(kind, id);
        let full = bundle.join(&clean);
        if let Some(parent) = full.parent() {
            fs::create_dir_all(parent)
                .map_err(|e| VaultError::io(parent.display().to_string(), e))?;
        }
        write_atomic(&full, content.as_bytes())?;
        if clean == "SKILL.md" {
            let fm = parse_frontmatter(content);
            if let Some(d) = fm.description {
                meta.description = d;
            }
            if let Some(l) = fm.license {
                meta.license = Some(l);
            }
        }
        let new_hash = compute_bundle_hash(&bundle)?;
        if new_hash != meta.content_hash {
            meta.base_revision = meta.revision;
            meta.revision += 1;
            meta.content_hash = new_hash;
            meta.updated_at = now_rfc3339();
            meta.updated_by_machine = machine_name.to_owned();
            flag_local_edit(&mut meta);
        }
        let meta_path = self.artifact_dir(kind, id).join(META_FILE);
        write_atomic(&meta_path, toml::to_string_pretty(&meta)?.as_bytes())?;
        self.commit_all(&format!("edit {kind}:{id}/{clean}"))?;
        Ok(meta)
    }

    /// Deletes one file inside an artifact's bundle and commits.
    ///
    /// # Errors
    /// Returns [`VaultError`] if deleting fails or path is invalid.
    pub fn delete_bundle_file(
        &self,
        kind: ArtifactKind,
        id: &str,
        rel_path: &str,
        machine_name: &str,
    ) -> Result<ArtifactMeta, VaultError> {
        validate_id(id)?;
        let clean = validate_rel_path(rel_path)?;
        if clean == "SKILL.md" && kind == ArtifactKind::Skill {
            return Err(VaultError::InvalidPath("cannot delete SKILL.md".to_owned()));
        }
        let mut meta = self.load_meta(kind, id)?;
        let full = self.bundle_dir(kind, id).join(&clean);
        if full.is_file() {
            fs::remove_file(&full).map_err(|e| VaultError::io(full.display().to_string(), e))?;
        }
        let bundle = self.bundle_dir(kind, id);
        meta.base_revision = meta.revision;
        meta.revision += 1;
        meta.content_hash = compute_bundle_hash(&bundle)?;
        meta.updated_at = now_rfc3339();
        meta.updated_by_machine = machine_name.to_owned();
        let meta_path = self.artifact_dir(kind, id).join(META_FILE);
        write_atomic(&meta_path, toml::to_string_pretty(&meta)?.as_bytes())?;
        self.commit_all(&format!("delete {kind}:{id}/{clean}"))?;
        Ok(meta)
    }

    /// Deletes an artifact from the Vault, records a tombstone, and commits.
    ///
    /// # Errors
    /// Returns [`VaultError`] on I/O or Git error.
    pub fn remove_artifact(
        &self,
        kind: ArtifactKind,
        id: &str,
        reason: &str,
    ) -> Result<(), VaultError> {
        validate_id(id)?;
        let meta = self.load_meta(kind, id).ok();
        let dir = self.artifact_dir(kind, id);
        if dir.exists() {
            fs::remove_dir_all(&dir).map_err(|e| VaultError::io(dir.display().to_string(), e))?;
        }
        self.add_tombstone(Tombstone {
            id: id.to_owned(),
            kind,
            destination: meta.and_then(|m| m.destination),
            retired_at: now_rfc3339(),
            reason: reason.to_owned(),
            legal_gate: false,
        })?;
        self.commit_all(&format!("retire {kind}:{id}"))?;
        Ok(())
    }

    /// Computes token estimates and preview text for an artifact.
    #[must_use]
    pub fn estimate_tokens(&self, meta: &ArtifactMeta) -> (TokenEstimate, String) {
        let bundle = self.bundle_dir(meta.kind, &meta.id);
        let (body, bytes) = read_bundle_text_summary(&bundle);
        let est = estimate_artifact_tokens(&meta.name, &meta.description, &body, bytes);
        (est, body)
    }

    /// Packs an artifact's bundle as base64-encoded tar.gz for sync or conflict snapshots.
    ///
    /// # Errors
    /// Returns [`VaultError`] on I/O failure.
    pub fn pack_artifact_b64(&self, kind: ArtifactKind, id: &str) -> Result<String, VaultError> {
        let bundle = self.bundle_dir(kind, id);
        let raw = pack_bundle_tar_gz(&bundle)?;
        Ok(BASE64.encode(raw))
    }

    /// Unpacks a base64 tar.gz bundle into an artifact directory and writes metadata.
    ///
    /// # Errors
    /// Returns [`VaultError`] if base64, tar, path validation, or commit fails.
    pub fn apply_packed_artifact(
        &self,
        meta: ArtifactMeta,
        payload_b64: &str,
        commit_msg: &str,
    ) -> Result<ArtifactMeta, VaultError> {
        validate_id(&meta.id)?;
        let raw = BASE64
            .decode(payload_b64)
            .map_err(|e| VaultError::InvalidPath(format!("invalid base64 payload: {e}")))?;
        let dir = self.artifact_dir(meta.kind, &meta.id);
        let bundle = dir.join(BUNDLE_DIR);
        unpack_bundle_tar_gz(&raw, &bundle)?;
        let mut stored = meta;
        stored.content_hash = compute_bundle_hash(&bundle)?;
        let meta_path = dir.join(META_FILE);
        write_atomic(&meta_path, toml::to_string_pretty(&stored)?.as_bytes())?;
        if !commit_msg.is_empty() {
            self.commit_all(commit_msg)?;
        }
        Ok(stored)
    }

    /// Returns internal Git commit history, optionally filtered to a single artifact path.
    ///
    /// # Errors
    /// Returns [`VaultError::Git`] if Git traversal fails.
    pub fn git_history(
        &self,
        filter: Option<(ArtifactKind, &str)>,
        limit: usize,
    ) -> Result<Vec<GitRevision>, VaultError> {
        let repo = self.ensure_git_repo()?;
        let Ok(head) = repo.head() else {
            return Ok(Vec::new());
        };
        let Some(oid) = head.target() else {
            return Ok(Vec::new());
        };
        let prefix = filter.map(|(k, id)| format!("{ARTIFACTS_DIR}/{}/{id}/", k.as_str()));
        let mut revwalk = repo.revwalk()?;
        revwalk.push(oid)?;
        revwalk.set_sorting(git2::Sort::TIME)?;

        let mut out = Vec::new();
        for item in revwalk {
            if out.len() >= limit {
                break;
            }
            let Ok(cid) = item else { continue };
            let Ok(commit) = repo.find_commit(cid) else {
                continue;
            };
            if let Some(ref pfx) = prefix
                && !commit_touches_prefix(&repo, &commit, pfx)
            {
                continue;
            }
            let sha = cid.to_string();
            out.push(GitRevision {
                short_commit: sha.chars().take(8).collect(),
                commit: sha,
                message: commit.summary().ok().flatten().unwrap_or("").to_owned(),
                author: commit
                    .author()
                    .name()
                    .ok()
                    .unwrap_or("skill-meister")
                    .to_owned(),
                timestamp: commit.time().seconds(),
            });
        }
        Ok(out)
    }

    /// Restores an artifact's bundle and metadata from a historical Vault Git commit.
    ///
    /// # Errors
    /// Returns [`VaultError`] if commit or artifact tree does not exist.
    pub fn rollback_artifact(
        &self,
        kind: ArtifactKind,
        id: &str,
        commit_sha: &str,
        machine_name: &str,
    ) -> Result<ArtifactMeta, VaultError> {
        validate_id(id)?;
        let repo = self.ensure_git_repo()?;
        let oid = Oid::from_str(commit_sha)?;
        let commit = repo.find_commit(oid)?;
        let tree = commit.tree()?;
        let rel_bundle = format!("{ARTIFACTS_DIR}/{}/{id}/{BUNDLE_DIR}", kind.as_str());
        let entry = tree
            .get_path(Path::new(&rel_bundle))
            .map_err(|_| VaultError::NotFound(format!("{rel_bundle} @ {commit_sha}")))?;
        let bundle_obj = entry.to_object(&repo)?;
        let bundle_tree = bundle_obj
            .as_tree()
            .ok_or_else(|| VaultError::InvalidPath("bundle entry is not a tree".to_owned()))?;

        let mut files = BTreeMap::new();
        collect_tree_files(&repo, bundle_tree, "", &mut files)?;

        let mut meta = self.load_meta(kind, id)?;
        meta.base_revision = meta.revision;
        meta.revision += 1;
        meta.updated_at = now_rfc3339();
        meta.updated_by_machine = machine_name.to_owned();
        let short: String = commit_sha.chars().take(8).collect();
        self.write_artifact_files(meta, &files, &format!("rollback {kind}:{id} to {short}"))
    }

    /// Computes a unified diff between two text strings.
    #[must_use]
    pub fn unified_diff(old_label: &str, new_label: &str, old: &str, new: &str) -> String {
        TextDiff::from_lines(old, new)
            .unified_diff()
            .header(old_label, new_label)
            .to_string()
    }

    /// Stages and commits any pending changes in the Vault Git repo.
    ///
    /// # Errors
    /// Returns [`VaultError::Git`] on failure.
    pub fn commit_all(&self, message: &str) -> Result<Option<String>, VaultError> {
        let repo = self.ensure_git_repo()?;
        let mut index = repo.index()?;
        index.add_all(["."].iter(), IndexAddOption::DEFAULT, None)?;
        index.update_all(["."].iter(), None)?;
        index.write()?;
        let tree_id = index.write_tree()?;
        let tree = repo.find_tree(tree_id)?;

        let sig = Signature::now("Skill Meister", "skill-meister@local")?;
        let parent = repo.head().ok().and_then(|h| h.peel_to_commit().ok());
        if let Some(ref p) = parent
            && p.tree_id() == tree_id
        {
            return Ok(None);
        }
        let oid = match parent {
            Some(ref p) => repo.commit(Some("HEAD"), &sig, &sig, message, &tree, &[p])?,
            None => repo.commit(Some("HEAD"), &sig, &sig, message, &tree, &[])?,
        };
        Ok(Some(oid.to_string()))
    }

    fn ensure_git_repo(&self) -> Result<Repository, VaultError> {
        let git_dir = self.root.join(".git");
        let repo = if git_dir.exists() {
            Repository::open(&self.root)?
        } else {
            let repo = Repository::init(&self.root)?;
            let gi = self.root.join(".gitignore");
            if !gi.exists() {
                let _ = fs::write(gi, "*.tmp\n.DS_Store\n__pycache__/\n*.pyc\n");
            }
            repo
        };
        Ok(repo)
    }
}

pub(crate) fn flag_local_edit(meta: &mut ArtifactMeta) {
    if let Origin::GitRepo {
        upstream_hash: Some(ref up),
        ref mut modified_locally,
        ..
    } = meta.origin
    {
        *modified_locally = meta.content_hash != *up;
    }
}

pub(crate) fn collect_tree_files(
    repo: &Repository,
    tree: &git2::Tree<'_>,
    prefix: &str,
    out: &mut BTreeMap<String, (Vec<u8>, bool)>,
) -> Result<(), VaultError> {
    for entry in tree {
        let Ok(name) = entry.name() else { continue };
        let rel = if prefix.is_empty() {
            name.to_owned()
        } else {
            format!("{prefix}/{name}")
        };
        match entry.kind() {
            Some(git2::ObjectType::Tree) => {
                let obj = entry.to_object(repo)?;
                if let Some(sub) = obj.as_tree() {
                    collect_tree_files(repo, sub, &rel, out)?;
                }
            }
            Some(git2::ObjectType::Blob) => {
                let obj = entry.to_object(repo)?;
                if let Some(blob) = obj.as_blob() {
                    let exec = entry.filemode() == 0o100_755;
                    out.insert(rel, (blob.content().to_vec(), exec));
                }
            }
            _ => {}
        }
    }
    Ok(())
}

fn commit_touches_prefix(repo: &Repository, commit: &Commit<'_>, prefix: &str) -> bool {
    let Ok(tree) = commit.tree() else {
        return false;
    };
    let parent_tree = commit.parent(0).ok().and_then(|p| p.tree().ok());
    let mut opts = git2::DiffOptions::new();
    opts.pathspec(prefix);
    let Ok(diff) = repo.diff_tree_to_tree(parent_tree.as_ref(), Some(&tree), Some(&mut opts))
    else {
        return false;
    };
    diff.deltas().len() > 0
}

/// Returns `true` for transient artifacts excluded from Vault imports and hashes.
#[must_use]
pub fn is_ignored_rel_path(rel: &str) -> bool {
    let normalized = rel.replace('\\', "/");
    normalized.split('/').any(|part| {
        matches!(part, "__pycache__" | ".git" | ".DS_Store" | "Thumbs.db")
            || part.ends_with(".pyc")
            || part.ends_with(".pyo")
    })
}

/// Computes a deterministic SHA-256 hex digest over sorted relative paths, executable bit, and bytes.
///
/// # Errors
/// Returns [`VaultError`] if walking or reading bundle files fails.
pub fn compute_bundle_hash(bundle: &Path) -> Result<String, VaultError> {
    bundle_digest(bundle, false)
}

pub(crate) fn bundle_digest(bundle: &Path, normalize: bool) -> Result<String, VaultError> {
    if !bundle.exists() {
        return Ok(String::new());
    }
    let mut entries = Vec::new();
    for entry in WalkDir::new(bundle).sort_by_file_name() {
        let entry = entry.map_err(|e| VaultError::InvalidPath(e.to_string()))?;
        if entry.file_type().is_file() {
            let rel = entry
                .path()
                .strip_prefix(bundle)
                .map_err(|e| VaultError::InvalidPath(e.to_string()))?;
            let rel_str = rel.to_string_lossy().replace('\\', "/");
            if is_ignored_rel_path(&rel_str) {
                continue;
            }
            entries.push((rel_str, entry.path().to_path_buf()));
        }
    }
    entries.sort_by(|a, b| a.0.cmp(&b.0));

    let mut hasher = Sha256::new();
    for (rel, path) in entries {
        let bytes = fs::read(&path).map_err(|e| VaultError::io(path.display().to_string(), e))?;
        let exec = is_executable(&path);
        hash_entry(&mut hasher, &rel, &bytes, exec, normalize);
    }
    Ok(hex::encode(hasher.finalize()))
}

pub(crate) fn hash_entry(
    hasher: &mut Sha256,
    rel: &str,
    bytes: &[u8],
    exec: bool,
    normalize: bool,
) {
    let normalized;
    let data = if normalize
        && !bytes.contains(&0)
        && let Ok(text) = std::str::from_utf8(bytes)
    {
        normalized = text.replace("\r\n", "\n");
        normalized.as_bytes()
    } else {
        bytes
    };
    hasher.update(rel.as_bytes());
    hasher.update([0u8, u8::from(exec), 0u8]);
    hasher.update((data.len() as u64).to_le_bytes());
    hasher.update(data);
    hasher.update([0xffu8]);
}

/// Reads the primary document body (`SKILL.md` or first `.md`/text file) and total bundle bytes.
#[must_use]
pub fn read_bundle_text_summary(bundle: &Path) -> (String, u64) {
    let mut total_bytes = 0u64;
    let mut primary = String::new();
    let skill_md = bundle.join("SKILL.md");
    if skill_md.is_file()
        && let Ok(text) = fs::read_to_string(&skill_md)
    {
        primary = text;
    }
    if bundle.is_dir() {
        for entry in WalkDir::new(bundle)
            .sort_by_file_name()
            .into_iter()
            .flatten()
        {
            if entry.file_type().is_file() {
                let rel = entry
                    .path()
                    .strip_prefix(bundle)
                    .map(|p| p.to_string_lossy().replace('\\', "/"))
                    .unwrap_or_default();
                if is_ignored_rel_path(&rel) {
                    continue;
                }
                if let Ok(meta) = entry.metadata() {
                    total_bytes += meta.len();
                }
                if primary.is_empty()
                    && entry.metadata().map(|m| m.len() < 128_000).unwrap_or(false)
                    && let Ok(text) = fs::read_to_string(entry.path())
                {
                    primary = text;
                }
            }
        }
    }
    (primary, total_bytes)
}

/// Serializes a bundle directory to gzip-compressed tar bytes.
///
/// # Errors
/// Returns [`VaultError`] on I/O failure.
pub fn pack_bundle_tar_gz(bundle: &Path) -> Result<Vec<u8>, VaultError> {
    let enc = GzEncoder::new(Vec::new(), Compression::default());
    let mut tar = Builder::new(enc);
    if bundle.is_dir() {
        let mut files = Vec::new();
        for entry in WalkDir::new(bundle).sort_by_file_name() {
            let entry = entry.map_err(|e| VaultError::InvalidPath(e.to_string()))?;
            if entry.file_type().is_file() {
                let rel = entry
                    .path()
                    .strip_prefix(bundle)
                    .map_err(|e| VaultError::InvalidPath(e.to_string()))?;
                let rel_str = rel.to_string_lossy().replace('\\', "/");
                if !is_ignored_rel_path(&rel_str) {
                    files.push((rel_str, entry.path().to_path_buf()));
                }
            }
        }
        files.sort_by(|a, b| a.0.cmp(&b.0));
        for (rel, path) in files {
            let data =
                fs::read(&path).map_err(|e| VaultError::io(path.display().to_string(), e))?;
            let mut header = Header::new_gnu();
            header.set_size(data.len() as u64);
            header.set_mode(if is_executable(&path) { 0o755 } else { 0o644 });
            header.set_cksum();
            tar.append_data(&mut header, rel, data.as_slice())
                .map_err(|e| VaultError::io(path.display().to_string(), e))?;
        }
    }
    let enc = tar
        .into_inner()
        .map_err(|e| VaultError::io(bundle.display().to_string(), e))?;
    enc.finish()
        .map_err(|e| VaultError::io(bundle.display().to_string(), e))
}

/// Safely unpacks a gzip-compressed tar archive into `target`, rejecting path traversal.
///
/// # Errors
/// Returns [`VaultError`] if archive entries escape `target` or I/O fails.
pub fn unpack_bundle_tar_gz(bytes: &[u8], target: &Path) -> Result<(), VaultError> {
    if target.exists() {
        fs::remove_dir_all(target).map_err(|e| VaultError::io(target.display().to_string(), e))?;
    }
    fs::create_dir_all(target).map_err(|e| VaultError::io(target.display().to_string(), e))?;
    let dec = GzDecoder::new(bytes);
    let mut archive = Archive::new(dec);
    let entries = archive
        .entries()
        .map_err(|e| VaultError::io("tar archive".to_owned(), e))?;
    for entry in entries {
        let mut entry = entry.map_err(|e| VaultError::io("tar entry".to_owned(), e))?;
        let raw_path = entry
            .path()
            .map_err(|e| VaultError::io("tar entry path".to_owned(), e))?
            .to_path_buf();
        let rel_str = validate_rel_path(&raw_path.to_string_lossy())?;
        if is_ignored_rel_path(&rel_str) {
            continue;
        }
        let dst = target.join(&rel_str);
        if let Some(parent) = dst.parent() {
            fs::create_dir_all(parent)
                .map_err(|e| VaultError::io(parent.display().to_string(), e))?;
        }
        let mode = entry.header().mode().unwrap_or(0o644);
        let mut buf = Vec::new();
        entry
            .read_to_end(&mut buf)
            .map_err(|e| VaultError::io(rel_str.clone(), e))?;
        fs::write(&dst, &buf).map_err(|e| VaultError::io(dst.display().to_string(), e))?;
        #[cfg(unix)]
        if mode & 0o111 != 0 {
            use std::os::unix::fs::PermissionsExt;
            let _ = fs::set_permissions(&dst, fs::Permissions::from_mode(0o755));
        }
        #[cfg(not(unix))]
        let _ = mode;
    }
    Ok(())
}

pub(crate) fn copy_dir_clean(src: &Path, dst: &Path) -> Result<(), VaultError> {
    for entry in WalkDir::new(src).sort_by_file_name() {
        let entry = entry.map_err(|e| VaultError::InvalidPath(e.to_string()))?;
        let rel = entry
            .path()
            .strip_prefix(src)
            .map_err(|e| VaultError::InvalidPath(e.to_string()))?;
        if rel.as_os_str().is_empty() {
            continue;
        }
        let rel_str = rel.to_string_lossy().replace('\\', "/");
        if is_ignored_rel_path(&rel_str) {
            continue;
        }
        let out = dst.join(rel);
        if entry.file_type().is_dir() {
            fs::create_dir_all(&out).map_err(|e| VaultError::io(out.display().to_string(), e))?;
        } else if entry.file_type().is_file() {
            if let Some(parent) = out.parent() {
                fs::create_dir_all(parent)
                    .map_err(|e| VaultError::io(parent.display().to_string(), e))?;
            }
            copy_file_with_mode(entry.path(), &out)?;
        }
    }
    Ok(())
}

fn copy_file_with_mode(src: &Path, dst: &Path) -> Result<(), VaultError> {
    fs::copy(src, dst).map_err(|e| VaultError::io(dst.display().to_string(), e))?;
    #[cfg(unix)]
    if is_executable(src) {
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::set_permissions(dst, fs::Permissions::from_mode(0o755));
    }
    Ok(())
}

#[cfg(unix)]
fn is_executable(path: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt;
    fs::metadata(path)
        .map(|m| m.permissions().mode() & 0o111 != 0)
        .unwrap_or(false)
}

#[cfg(not(unix))]
fn is_executable(path: &Path) -> bool {
    matches!(
        path.extension().and_then(|e| e.to_str()),
        Some("cmd" | "bat" | "exe" | "ps1")
    )
}

fn sort_dedup(items: &mut Vec<String>) {
    items.retain(|s| !s.trim().is_empty());
    for item in items.iter_mut() {
        *item = item.trim().to_owned();
    }
    items.sort();
    items.dedup();
}

fn dedup_preserve_order(items: &mut Vec<String>) {
    let mut seen = BTreeSet::new();
    let mut out = Vec::with_capacity(items.len());
    for item in items.drain(..) {
        let trimmed = item.trim();
        if !trimmed.is_empty() && seen.insert(trimmed.to_owned()) {
            out.push(trimmed.to_owned());
        }
    }
    *items = out;
}

fn slugify_simple(raw: &str) -> String {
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

#[derive(Debug, Default, Deserialize)]
struct ProjectOverride {
    #[serde(default)]
    id: Option<String>,
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    groups: Option<Vec<String>>,
    #[serde(default)]
    enable_skills: Option<Vec<String>>,
    #[serde(default)]
    disable_skills: Option<Vec<String>>,
    #[serde(default)]
    sensitive: Option<bool>,
}

fn glob_match(pattern: &str, text: &str) -> bool {
    let pat = pattern.trim().replace('\\', "/");
    let pat = pat.trim_end_matches('/');
    let txt = text.trim().replace('\\', "/");
    let txt = txt.trim_end_matches('/');
    glob_match_chars(
        &pat.chars().collect::<Vec<_>>(),
        &txt.chars().collect::<Vec<_>>(),
    )
}

fn glob_match_chars(pat: &[char], txt: &[char]) -> bool {
    let (mut pi, mut ti) = (0usize, 0usize);
    let (mut star_p, mut star_t) = (None, 0usize);
    let mut star_cross_slash = false;

    while ti < txt.len() {
        if pi + 1 < pat.len() && pat[pi] == '*' && pat[pi + 1] == '*' {
            pi += 2;
            if pi < pat.len() && pat[pi] == '/' {
                // Allow `**/` to match zero or more leading directory segments.
                let after = &pat[pi + 1..];
                if glob_match_chars(after, &txt[ti..]) {
                    return true;
                }
                star_p = Some(pi + 1);
                star_t = ti;
                star_cross_slash = true;
                pi += 1;
                continue;
            }
            star_p = Some(pi);
            star_t = ti;
            star_cross_slash = true;
            continue;
        }
        if pi < pat.len() && pat[pi] == '*' {
            star_p = Some(pi + 1);
            star_t = ti;
            star_cross_slash = false;
            pi += 1;
            continue;
        }
        if pi < pat.len() && (pat[pi] == '?' && txt[ti] != '/' || pat[pi] == txt[ti]) {
            pi += 1;
            ti += 1;
            continue;
        }
        if let Some(sp) = star_p
            && (star_cross_slash || txt[star_t] != '/')
        {
            star_t += 1;
            ti = star_t;
            pi = sp;
            continue;
        }
        return false;
    }

    while pi < pat.len() && pat[pi] == '*' {
        pi += 1;
    }
    pi == pat.len()
}

pub(crate) fn validate_id(id: &str) -> Result<(), VaultError> {
    if id.is_empty()
        || id.contains('/')
        || id.contains('\\')
        || id.contains("..")
        || id.starts_with('.')
    {
        return Err(VaultError::InvalidPath(format!(
            "invalid artifact id: {id}"
        )));
    }
    Ok(())
}

fn validate_rel_path(rel: &str) -> Result<String, VaultError> {
    let normalized = rel.trim().replace('\\', "/");
    if normalized.is_empty() || normalized.starts_with('/') {
        return Err(VaultError::InvalidPath(format!(
            "invalid relative path: {rel}"
        )));
    }
    let p = Path::new(&normalized);
    for comp in p.components() {
        match comp {
            Component::Normal(_) => {}
            _ => {
                return Err(VaultError::InvalidPath(format!(
                    "unsafe path component in: {rel}"
                )));
            }
        }
    }
    Ok(normalized)
}

pub(crate) fn write_atomic(path: &Path, bytes: &[u8]) -> Result<(), VaultError> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|e| VaultError::io(parent.display().to_string(), e))?;
    }
    let tmp = path.with_file_name(format!(
        ".{}.sm-tmp",
        path.file_name().and_then(|n| n.to_str()).unwrap_or("file")
    ));
    {
        let mut f = File::create(&tmp).map_err(|e| VaultError::io(tmp.display().to_string(), e))?;
        f.write_all(bytes)
            .map_err(|e| VaultError::io(tmp.display().to_string(), e))?;
        f.sync_all()
            .map_err(|e| VaultError::io(tmp.display().to_string(), e))?;
    }
    fs::rename(&tmp, path).map_err(|e| VaultError::io(path.display().to_string(), e))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::TempDir;

    #[test]
    fn vault_git_edit_diff_and_rollback() {
        let dir = TempDir::new().unwrap();
        let vault = Vault::open_or_init(dir.path().join("vault")).unwrap();
        let meta = ArtifactMeta {
            id: "demo-skill".to_owned(),
            kind: ArtifactKind::Skill,
            name: "demo-skill".to_owned(),
            description: "First version".to_owned(),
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
            revision: 1,
            base_revision: 0,
            updated_at: now_rfc3339(),
            updated_by_machine: "test".to_owned(),
        };
        let files = BTreeMap::from([(
            "SKILL.md".to_owned(),
            (
                b"---\nname: demo-skill\ndescription: v1\n---\n\n# V1\n".to_vec(),
                false,
            ),
        )]);
        vault
            .write_artifact_files(meta, &files, "create demo-skill")
            .unwrap();
        vault
            .save_bundle_file(
                ArtifactKind::Skill,
                "demo-skill",
                "SKILL.md",
                "---\nname: demo-skill\ndescription: v2\n---\n\n# V2\n",
                "test",
            )
            .unwrap();
        let hist = vault
            .git_history(Some((ArtifactKind::Skill, "demo-skill")), 10)
            .unwrap();
        assert!(hist.len() >= 2, "expected >=2 commits, got {}", hist.len());
        let oldest = &hist[hist.len() - 1].commit;
        vault
            .rollback_artifact(ArtifactKind::Skill, "demo-skill", oldest, "test")
            .unwrap();
        let body = vault
            .read_bundle_file(ArtifactKind::Skill, "demo-skill", "SKILL.md")
            .unwrap();
        assert!(body.contains("# V1"));
    }

    #[test]
    fn tar_unpack_rejects_traversal() {
        let dir = TempDir::new().unwrap();
        let data = b"evil";
        let mut header = Header::new_gnu();
        header.set_size(data.len() as u64);
        header.set_mode(0o644);
        // Write path directly into the raw 512-byte header to bypass Builder's own check.
        let path_bytes = b"../escape.txt";
        header.as_mut_bytes()[..path_bytes.len()].copy_from_slice(path_bytes);
        header.set_cksum();

        let mut tar_buf = Vec::new();
        tar_buf.extend_from_slice(header.as_bytes());
        tar_buf.extend_from_slice(data);
        tar_buf.resize(512 + 512 + 1024, 0);

        let mut enc = GzEncoder::new(Vec::new(), Compression::default());
        enc.write_all(&tar_buf).unwrap();
        let bytes = enc.finish().unwrap();
        assert!(unpack_bundle_tar_gz(&bytes, &dir.path().join("out")).is_err());
    }

    #[test]
    fn project_profile_crud_matching_and_override() {
        let dir = TempDir::new().unwrap();
        let vault = Vault::open_or_init(dir.path().join("vault")).unwrap();

        let make_skill = |id: &str, delivery: SkillDelivery| ArtifactMeta {
            id: id.to_owned(),
            kind: ArtifactKind::Skill,
            name: id.to_owned(),
            description: format!("{id} desc"),
            collection: "general".to_owned(),
            tags: Vec::new(),
            clients: None,
            os: None,
            delivery,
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
        for id in ["alpha", "beta", "gamma"] {
            let files = BTreeMap::from([(
                "SKILL.md".to_owned(),
                (
                    format!("---\nname: {id}\ndescription: {id}\n---\n").into_bytes(),
                    false,
                ),
            )]);
            vault
                .write_artifact_files(make_skill(id, SkillDelivery::OnDemand), &files, "add")
                .unwrap();
        }
        vault
            .upsert_group(
                SkillGroup {
                    id: "core".to_owned(),
                    name: "Core".to_owned(),
                    description: String::new(),
                    enabled: true,
                    members: vec!["alpha".to_owned(), "beta".to_owned()],
                    updated_at: now_rfc3339(),
                },
                "add core",
            )
            .unwrap();

        let proj_dir = dir.path().join("work/my-app");
        fs::create_dir_all(&proj_dir).unwrap();
        let profile = ProjectProfile {
            id: "my-app".to_owned(),
            name: "My App".to_owned(),
            description: "demo".to_owned(),
            path_patterns: vec!["**/work/my-app".to_owned()],
            project_hashes: Vec::new(),
            groups: vec!["core".to_owned()],
            enable_skills: vec!["gamma".to_owned()],
            disable_skills: vec!["beta".to_owned()],
            sensitive: false,
            enabled: true,
            deleted: false,
            updated_at: now_rfc3339(),
        };
        vault.upsert_project(profile, "add proj").unwrap();
        assert_eq!(vault.list_projects().unwrap().len(), 1);

        let matched = vault.match_project(&proj_dir).unwrap().unwrap();
        assert_eq!(matched.id, "my-app");
        let resolved: Vec<String> = vault
            .resolve_project_skills(&matched)
            .unwrap()
            .into_iter()
            .map(|m| m.id)
            .collect();
        assert_eq!(resolved, vec!["alpha".to_owned(), "gamma".to_owned()]);

        fs::write(
            proj_dir.join(".skill-meister.toml"),
            "sensitive = true\ndisable_skills = [\"alpha\", \"beta\"]\n",
        )
        .unwrap();
        let overridden = vault.match_project(&proj_dir).unwrap().unwrap();
        assert!(overridden.sensitive);
        let ov_resolved: Vec<String> = vault
            .resolve_project_skills(&overridden)
            .unwrap()
            .into_iter()
            .map(|m| m.id)
            .collect();
        assert_eq!(ov_resolved, vec!["gamma".to_owned()]);

        assert!(vault.delete_project("my-app", "del proj").unwrap());
        assert!(vault.list_projects().unwrap().is_empty());
        assert_eq!(
            vault.list_all_projects_including_deleted().unwrap().len(),
            1
        );
    }

    #[test]
    fn update_skill_description_and_pinned_global_ids() {
        let dir = TempDir::new().unwrap();
        let vault = Vault::open_or_init(dir.path().join("vault")).unwrap();
        vault.ensure_builtin_skill().unwrap();
        let meta = ArtifactMeta {
            id: "pinned-one".to_owned(),
            kind: ArtifactKind::Skill,
            name: "pinned-one".to_owned(),
            description: "Old desc".to_owned(),
            collection: "global".to_owned(),
            tags: Vec::new(),
            clients: None,
            os: None,
            delivery: SkillDelivery::Native,
            enabled: true,
            visibility: Visibility::Public,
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
                b"---\nname: pinned-one\ndescription: Old desc\ncustom_flag: keep\n---\n\n# Body\n"
                    .to_vec(),
                false,
            ),
        )]);
        vault.write_artifact_files(meta, &files, "init").unwrap();
        vault
            .upsert_group(
                SkillGroup {
                    id: "global-pack".to_owned(),
                    name: "Global Pack".to_owned(),
                    description: String::new(),
                    enabled: true,
                    members: vec!["pinned-one".to_owned()],
                    updated_at: now_rfc3339(),
                },
                "group",
            )
            .unwrap();
        let jc = JudgeConfig {
            fallback_models: vec![
                "z-first".to_owned(),
                " a-second ".to_owned(),
                "z-first".to_owned(),
                "m-third".to_owned(),
            ],
            pinned_global_groups: vec!["global-pack".to_owned()],
            ..JudgeConfig::default()
        };
        let saved_jc = vault.save_judge_config(jc, "pin global").unwrap();
        assert_eq!(
            saved_jc.fallback_models,
            vec![
                "z-first".to_owned(),
                "a-second".to_owned(),
                "m-third".to_owned()
            ]
        );

        let pinned = vault.pinned_global_skill_ids().unwrap();
        assert!(pinned.contains(BUILTIN_SKILL_NAME));
        assert!(pinned.contains("pinned-one"));

        let updated = vault
            .update_skill_description("pinned-one", "Concise desc", "test")
            .unwrap();
        assert_eq!(updated.description, "Concise desc");
        let text = vault
            .read_bundle_file(ArtifactKind::Skill, "pinned-one", "SKILL.md")
            .unwrap();
        assert!(text.contains("custom_flag: keep"));
        assert!(text.contains("description: \"Concise desc\""));
    }
}

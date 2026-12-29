//! Reconcile managed files before sync. The last common hash is machine-local:
//! an older checkout on another machine must never undo a remote edit.

use super::{Catalog, skill_meta};
use crate::vault::{bundle_digest, collect_tree_files, hash_entry};
use crate::vault::{copy_dir_clean, flag_local_edit, validate_id, write_atomic};
use crate::{Vault, VaultError, compute_bundle_hash, is_ignored_rel_path};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use sm_core::frontmatter::parse_frontmatter;
use sm_core::model::{ArtifactKind, ArtifactMeta, Origin, now_rfc3339};
use std::collections::BTreeMap;
use std::fs;
use std::path::{Component, Path};
use walkdir::WalkDir;

const SKILL: ArtifactKind = ArtifactKind::Skill;

/// Detect edits in managed bundles and optionally import changed catalog skills.
/// Returns changed metadata for the search index. Missing sources never retire skills.
///
/// # Errors
/// Returns an error if the Vault metadata cannot be read or committed.
pub fn refresh_skills(
    vault: &Vault,
    checkout: Option<&Path>,
    state: &Path,
    machine: &str,
) -> Result<Vec<ArtifactMeta>, VaultError> {
    let mut changed = Vec::new();
    for mut meta in vault
        .list_artifacts()?
        .into_iter()
        .filter(|m| m.kind == SKILL)
    {
        match refresh_one(vault, &mut meta, machine) {
            Ok(Some(updated)) => changed.push(updated),
            Ok(None) => (),
            Err(e) => eprintln!("skill {} deferred: {e}", meta.id),
        }
    }
    if let Some(repo) = checkout
        && let Err(e) = from_checkout(vault, repo, state, machine, &mut changed)
    {
        // A checkout may be unavailable or in the middle of a Git operation.
        eprintln!("OMP-Skills scan deferred: {e}");
    }
    if !changed.is_empty() {
        vault.commit_all(&format!("refresh {} edited skills", changed.len()))?;
    }
    Ok(changed)
}

fn refresh_one(
    vault: &Vault,
    meta: &mut ArtifactMeta,
    machine: &str,
) -> Result<Option<ArtifactMeta>, VaultError> {
    validate_id(&meta.id)?;
    let bundle = vault.bundle_dir(SKILL, &meta.id);
    let hash = compute_bundle_hash(&bundle)?;
    if hash == meta.content_hash {
        return Ok(None);
    }
    let md = read_skill(&bundle)?;
    let fm = parse_frontmatter(&md);
    if let Some(name) = fm.name {
        meta.name = name;
    }
    if let Some(description) = fm.description {
        meta.description = description;
    }
    if let Some(license) = fm.license {
        meta.license = Some(license);
    }
    if compute_bundle_hash(&bundle)? != hash
        || vault.load_meta(SKILL, &meta.id)?.revision != meta.revision
    {
        return Err(VaultError::Command("skill changed during scan".into()));
    }
    mark_pending(vault, meta)?;
    advance(meta, hash, machine);
    flag_local_edit(meta);

    vault.save_meta(meta.clone(), "").map(Some)
}

// A second offline save must not claim an unseen server revision as its parent.
fn pending_path(vault: &Vault, id: &str) -> Result<std::path::PathBuf, VaultError> {
    validate_id(id)?;
    Ok(vault.root().join(".git/pending-skills").join(id))
}

fn mark_pending(vault: &Vault, meta: &ArtifactMeta) -> Result<(), VaultError> {
    let file = pending_path(vault, &meta.id)?;
    if !file.exists() {
        write_atomic(
            &file,
            &serde_json::to_vec(&(meta.revision, &meta.content_hash))?,
        )?;
    }
    Ok(())
}

/// First unacknowledged automatic edit's parent, local to this machine.
///
/// # Errors
/// Returns an error for invalid IDs or unreadable sync state.
pub fn pending_parent(vault: &Vault, id: &str) -> Result<Option<(u64, String)>, VaultError> {
    let file = pending_path(vault, id)?;
    if !file.exists() {
        return Ok(None);
    }
    Ok(Some(serde_json::from_slice(&fs::read(&file).map_err(
        |e| VaultError::io(file.display().to_string(), e),
    )?)?))
}

/// Clear an automatic edit after server confirmation or explicit resolution.
///
/// # Errors
/// Returns an error if the pending marker cannot be removed.
pub fn acknowledge(vault: &Vault, id: &str) -> Result<(), VaultError> {
    let file = pending_path(vault, id)?;
    match fs::remove_file(&file) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(VaultError::io(file.display().to_string(), e)),
    }
}

fn read_skill(dir: &Path) -> Result<String, VaultError> {
    let path = dir.join("SKILL.md");
    if path.is_symlink() || !path.is_file() {
        return Err(VaultError::InvalidPath(path.display().to_string()));
    }
    let md =
        fs::read_to_string(&path).map_err(|e| VaultError::io(path.display().to_string(), e))?;
    if md.trim().is_empty() || (md.starts_with("---") && parse_frontmatter(&md).raw_yaml.is_empty())
    {
        return Err(VaultError::InvalidPath(path.display().to_string()));
    }
    Ok(md)
}

fn advance(meta: &mut ArtifactMeta, hash: String, machine: &str) {
    meta.base_revision = meta.revision;
    meta.revision += 1;
    meta.content_hash = hash;
    meta.updated_at = now_rfc3339();
    meta.updated_by_machine = machine.to_owned();
}

#[derive(Clone, PartialEq, Serialize, Deserialize)]
struct Base {
    source: String,
    vault: String,
    clients: Option<Vec<String>>,
}

fn imported_tree_matches(
    git: &git2::Repository,
    path: &Path,
    dest: &Path,
    origin: &Origin,
) -> Result<bool, VaultError> {
    let Origin::ImportedOmpSkills {
        source_commit: Some(sha),
    } = origin
    else {
        return Ok(false);
    };
    let commit = git.find_commit(git2::Oid::from_str(sha)?)?;
    let tree = git.find_tree(commit.tree()?.get_path(path)?.id())?;
    let mut files = BTreeMap::new();
    collect_tree_files(git, &tree, "", &mut files)?;
    let mut digest = Sha256::new();
    for (rel, (bytes, exec)) in files {
        if !is_ignored_rel_path(&rel) {
            hash_entry(&mut digest, &rel, &bytes, exec, true);
        }
    }
    Ok(hex::encode(digest.finalize()) == bundle_digest(dest, true)?)
}

fn from_checkout(
    vault: &Vault,
    repo: &Path,
    state: &Path,
    machine: &str,
    changed: &mut Vec<ArtifactMeta>,
) -> Result<(), VaultError> {
    let root = repo
        .canonicalize()
        .map_err(|e| VaultError::io(repo.display().to_string(), e))?;
    let git = git2::Repository::open(&root)?;
    let index = git.index()?;
    if index.has_conflicts() || git.state() != git2::RepositoryState::Clean {
        return Ok(());
    }
    let file = root.join("catalogo.json");
    let catalog: Catalog = serde_json::from_slice(
        &fs::read(&file).map_err(|e| VaultError::io(file.display().to_string(), e))?,
    )?;
    let mut bases: BTreeMap<String, Base> = match fs::read(state) {
        Ok(bytes) => serde_json::from_slice(&bytes)?,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => BTreeMap::new(),
        Err(e) => return Err(VaultError::io(state.display().to_string(), e)),
    };

    let manifest = vault.load_manifest()?;
    let origin = Origin::ImportedOmpSkills {
        source_commit: git
            .head()
            .ok()
            .and_then(|h| h.target())
            .map(|oid| oid.to_string()),
    };
    let mut dirty = false;
    for item in catalog.skills {
        let mut scan = || -> Result<Option<Base>, VaultError> {
            let id = &item.name;
            validate_id(id)?;
            if manifest
                .tombstones
                .iter()
                .any(|t| t.kind == SKILL && t.id == *id)
                || catalog.retired_skills.contains(id)
            {
                return Ok(None);
            }
            let path = Path::new(&item.path);
            let src = root.join(path);
            if !path.components().all(|c| matches!(c, Component::Normal(_)))
                || src.canonicalize().ok().as_ref() != Some(&src)
                || !src.join("SKILL.md").is_file()
            {
                return Ok(None);
            }
            let hash = compute_bundle_hash(&src)?;
            let base = bases.get(id);
            let dest = vault.bundle_dir(SKILL, id);
            let current = match vault.load_meta(SKILL, id) {
                Ok(meta) if matches!(meta.origin, Origin::ImportedOmpSkills { .. }) => {
                    let clients_changed = base.is_some_and(|b| b.clients != item.clients);
                    if base.is_some_and(|b| b.source == hash)
                        && !clients_changed
                        && hash != meta.content_hash
                    {
                        return Ok(None);
                    }
                    let same = hash == meta.content_hash
                        || bundle_digest(&src, true)? == bundle_digest(&dest, true)?;
                    if same && !clients_changed {
                        return Ok(Some(Base {
                            source: hash,
                            vault: meta.content_hash,
                            clients: item.clients.clone(),
                        }));
                    }
                    if !same
                        && !base.is_some_and(|b| b.vault == meta.content_hash)
                        && !(base.is_none()
                            && imported_tree_matches(&git, path, &dest, &meta.origin)
                                .unwrap_or(false))
                    {
                        eprintln!("OMP-Skills: divergent skill {id}, keeping both versions");
                        return Ok(None);
                    }
                    Some(meta)
                }
                Err(VaultError::NotFound(_)) if base.is_none() && !dest.exists() => None,
                Err(VaultError::NotFound(_)) | Ok(_) => return Ok(None),
                Err(e) => return Err(e),
            };
            if read_skill(&src).is_err() {
                return Ok(None);
            }
            // Only tracked files belong to the import. Do not upload scratch files.
            let mut clean = true;
            for entry in WalkDir::new(&src) {
                let entry = entry.map_err(|e| VaultError::InvalidPath(e.to_string()))?;
                let rel = entry
                    .path()
                    .strip_prefix(&root)
                    .map_err(|e| VaultError::InvalidPath(e.to_string()))?;
                if !entry.file_type().is_dir()
                    && !is_ignored_rel_path(&rel.to_string_lossy())
                    && (!entry.file_type().is_file() || index.get_path(rel, 0).is_none())
                {
                    clean = false;
                    break;
                }
            }
            if !clean {
                eprintln!("OMP-Skills: skipped {id} with untracked files or links");
                return Ok(None);
            }
            let imported = skill_meta(&item, &src, &origin, machine);
            let mut meta = if let Some(mut meta) = current {
                mark_pending(vault, &meta)?;
                meta.name = imported.name;
                meta.description = imported.description;
                meta.license = imported.license;
                meta.origin = imported.origin;
                if base.is_some_and(|b| b.clients != item.clients) {
                    meta.clients = imported.clients;
                }
                advance(&mut meta, hash.clone(), machine);
                meta
            } else {
                imported
            };
            meta.content_hash = hash.clone();
            if let Some(saved) = replace_bundle(vault, &src, &dest, meta)? {
                changed.push(saved);
                return Ok(Some(Base {
                    source: hash.clone(),
                    vault: hash,
                    clients: item.clients.clone(),
                }));
            }
            Ok(None)
        };
        match scan() {
            Ok(Some(base)) if bases.get(&item.name) != Some(&base) => {
                bases.insert(item.name, base);
                dirty = true;
            }
            Err(e) => eprintln!("OMP-Skills: {} deferred: {e}", item.name),
            _ => (),
        }
    }
    if dirty {
        write_atomic(state, &serde_json::to_vec(&bases)?)?;
    }
    Ok(())
}

// Stage outside the working tree. Keep the original available until metadata is durable.
fn replace_bundle(
    vault: &Vault,
    src: &Path,
    dest: &Path,
    meta: ArtifactMeta,
) -> Result<Option<ArtifactMeta>, VaultError> {
    let io = |e| VaultError::io(dest.display().to_string(), e);
    let stage = vault
        .root()
        .join(".git")
        .join(uuid::Uuid::new_v4().to_string());
    fs::create_dir(&stage).map_err(io)?;
    let next = stage.join("next");
    let old = stage.join("old");
    let result = (|| {
        copy_dir_clean(src, &next)?;
        if compute_bundle_hash(&next)? != meta.content_hash {
            return Ok(None);
        }
        if meta.base_revision != 0 {
            let live = vault.load_meta(SKILL, &meta.id)?;
            if live.revision != meta.base_revision
                || compute_bundle_hash(dest)? != live.content_hash
            {
                return Ok(None);
            }
            fs::rename(dest, &old).map_err(io)?;
        } else if dest.exists() {
            return Ok(None);
        }
        fs::create_dir_all(vault.artifact_dir(SKILL, &meta.id)).map_err(io)?;
        fs::rename(&next, dest).map_err(io)?;
        vault.save_meta(meta, "").map(Some)
    })();
    if result.is_err() && old.exists() {
        if dest.exists() {
            fs::rename(dest, &next).map_err(io)?;
        }
        fs::rename(&old, dest).map_err(io)?;
    }
    fs::remove_dir_all(&stage).map_err(io)?;
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    use sm_core::model::SkillDelivery;
    use tempfile::TempDir;

    #[test]
    fn tracked_edits_preserve_policy_and_never_replay_stale_checkout() {
        let temp = TempDir::new().unwrap();
        let repo = temp.path().join("repo");
        let git = git2::Repository::init(&repo).unwrap();
        let vault = Vault::open_or_init(temp.path().join("vault")).unwrap();
        let state = temp.path().join("bases.json");
        let scan = || refresh_skills(&vault, Some(&repo), &state, "test").unwrap();
        fs::write(repo.join("catalogo.json"),r#"{"skills":[{"name":"sample","path":"Skills Gerais/sample","component":"general","clients":["codex"]}]}"#).unwrap();
        let src = repo.join("Skills Gerais/sample");
        fs::create_dir_all(&src).unwrap();
        fs::write(src.join("SKILL.md"), "---\nname: sample\n---\nFirst").unwrap();
        fs::write(src.join("helper"), "one").unwrap();
        let mut index = git.index().unwrap();
        index
            .add_all(["."], git2::IndexAddOption::DEFAULT, None)
            .unwrap();
        index.write().unwrap();
        let mut meta = scan().pop().unwrap();
        let original = meta.content_hash.clone();
        assert_eq!(meta.revision, 1);
        meta.delivery = SkillDelivery::OnDemand;
        meta.enabled = false;
        vault.save_meta(meta, "delivery").unwrap();
        assert!(scan().is_empty());
        fs::write(src.join("helper"), "two").unwrap();
        fs::write(src.join("scratch"), "untracked").unwrap();
        assert!(scan().is_empty());
        fs::remove_file(src.join("scratch")).unwrap();
        let meta = scan().pop().unwrap();
        assert_eq!((meta.base_revision, meta.revision), (1, 2));
        assert!(!meta.enabled);
        assert_eq!(meta.delivery, SkillDelivery::OnDemand);
        assert_eq!(meta.clients.unwrap(), [sm_core::HarnessId::Codex]);
        let dest = vault.bundle_dir(SKILL, "sample");
        assert_eq!(fs::read_to_string(dest.join("helper")).unwrap(), "two");
        fs::write(
            dest.join("SKILL.md"),
            "---\nname: sample\ndescription: updated\n---\nDirect",
        )
        .unwrap();
        let local = scan().pop().unwrap();
        assert_eq!(local.description, "updated");
        assert_eq!(
            pending_parent(&vault, "sample").unwrap(),
            Some((1, original))
        );
        acknowledge(&vault, "sample").unwrap();
        assert!(pending_parent(&vault, "sample").unwrap().is_none());
        assert_eq!((local.base_revision, local.revision), (2, 3));
        assert!(scan().is_empty());
        fs::write(src.join("helper"), "divergent").unwrap();
        assert!(scan().is_empty());
        assert_eq!(fs::read_to_string(dest.join("helper")).unwrap(), "two");
        fs::write(dest.join("SKILL.md"), "").unwrap();
        assert!(
            refresh_skills(&vault, None, &state, "test")
                .unwrap()
                .is_empty()
        );
        assert_eq!(vault.load_meta(SKILL, "sample").unwrap().revision, 3);
    }
}

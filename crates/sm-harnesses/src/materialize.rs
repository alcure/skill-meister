//! Cross-platform materializer (symlinks / Windows junctions + hash copies) and drift scanner.

use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};

use jiff::Timestamp;
use serde::{Deserialize, Serialize};
use sm_core::model::{
    ArtifactKind, ArtifactMeta, DriftEntry, DriftKind, HarnessId, OsTarget, SkillDelivery,
};
use sm_vault::{Vault, compute_bundle_hash};
use walkdir::WalkDir;

use crate::HarnessError;
use crate::paths::{resolve_omp_agent_dir, skill_roots_for_harness};

const MANAGED_MARKER: &str = ".sm-managed.json";

/// Single planned filesystem operation produced by `build_apply_plan`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PlannedOp {
    /// Operation kind (`link`, `copy`, `archive`).
    pub op: String,
    /// Harness identifier or group label.
    pub client: String,
    /// Artifact ID.
    pub artifact_id: String,
    /// Source file or directory inside the Vault.
    pub source: Option<PathBuf>,
    /// Target path inside a harness root or user profile.
    pub target: PathBuf,
    /// True if this symlink should be relative (e.g., OMP plugin cache aliases).
    pub relative: bool,
}

/// Complete materialization plan before touching disk.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ApplyPlan {
    /// Planned operations.
    pub ops: Vec<PlannedOp>,
    /// Count of link/copy ops already up to date (skipped).
    pub already_current: usize,
}

/// Summary after executing an [`ApplyPlan`].
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ApplyReport {
    /// Operations applied (links/copies/archives).
    pub applied: usize,
    /// Items already up to date.
    pub already_current: usize,
    /// Backup directory created for replaced/archived targets.
    pub backup_dir: Option<PathBuf>,
}

/// Builds a safe, idempotent materialization plan comparing `vault` against `home`.
///
/// Never plans deletion of unmanaged user skills.
///
/// # Errors
/// Returns [`HarnessError`] if Vault metadata cannot be read.
pub fn build_apply_plan(
    vault: &Vault,
    home: &Path,
    harnesses: &[HarnessId],
    omp_agent_dir: Option<&Path>,
) -> Result<ApplyPlan, HarnessError> {
    plan_for(vault, home, harnesses, omp_agent_dir, false)
}

/// Repair managed skills only. Never take over an unrelated directory on a timer.
///
/// # Errors
/// Returns an error if the Vault cannot be read.
pub fn managed_skill_plan(
    vault: &Vault,
    home: &Path,
    harnesses: &[HarnessId],
) -> Result<ApplyPlan, HarnessError> {
    plan_for(vault, home, harnesses, None, true)
}

fn plan_for(
    vault: &Vault,
    home: &Path,
    harnesses: &[HarnessId],
    omp_agent_dir: Option<&Path>,
    skills_only: bool,
) -> Result<ApplyPlan, HarnessError> {
    let os = OsTarget::current();
    let artifacts = vault.list_artifacts()?;
    let manifest = vault.load_manifest()?;
    let agent_root = resolve_omp_agent_dir(home, omp_agent_dir);
    let harness_set: BTreeSet<HarnessId> = harnesses.iter().copied().collect();

    let mut plan = ApplyPlan::default();

    for meta in &artifacts {
        if skills_only
            && (meta.kind != ArtifactKind::Skill
                || manifest
                    .tombstones
                    .iter()
                    .any(|t| t.kind == meta.kind && t.id == meta.id))
        {
            continue;
        }
        if !meta.allows_os(os) {
            continue;
        }
        match meta.kind {
            ArtifactKind::Skill => {
                let bundle = vault.bundle_dir(ArtifactKind::Skill, &meta.id);
                if !bundle.join("SKILL.md").is_file() {
                    continue;
                }
                for h in &harness_set {
                    let allowed = meta.allows_harness(*h);
                    let roots = skill_roots_for_harness(home, *h, omp_agent_dir);
                    for root in roots {
                        let target = root.join(&meta.id);
                        if (target.exists() || target.is_symlink())
                            && !is_managed_or_legacy_omp(&target, vault.root())
                        {
                            continue;
                        }
                        if allowed && meta.enabled && meta.delivery == SkillDelivery::Native {
                            push_link_or_copy(
                                &mut plan,
                                h.as_str(),
                                &meta.id,
                                &bundle,
                                &target,
                                false,
                            );
                        } else if is_managed_or_legacy_omp(&target, vault.root()) {
                            plan.ops.push(PlannedOp {
                                op: "archive".to_owned(),
                                client: h.as_str().to_owned(),
                                artifact_id: meta.id.clone(),
                                source: None,
                                target,
                                relative: false,
                            });
                        }
                    }
                    if *h == HarnessId::Codex {
                        let legacy = home.join(".codex/skills").join(&meta.id);
                        if is_managed_or_legacy_omp(&legacy, vault.root()) {
                            plan.ops.push(PlannedOp {
                                op: "archive".to_owned(),
                                client: "codex-legacy".to_owned(),
                                artifact_id: meta.id.clone(),
                                source: None,
                                target: legacy,
                                relative: false,
                            });
                        }
                    }
                }
            }
            ArtifactKind::Extension
            | ArtifactKind::Hook
            | ArtifactKind::Agent
            | ArtifactKind::Rule
            | ArtifactKind::Config
            | ArtifactKind::ConditionalContext => {
                if !harness_set.contains(&HarnessId::Omp) || !meta.allows_harness(HarnessId::Omp) {
                    continue;
                }
                let Some(ref dest) = meta.destination else {
                    continue;
                };
                if dest.starts_with('/') || dest.contains("..") {
                    continue;
                }
                if let Some(src_file) = entry_bundle_file(vault, meta) {
                    let target = agent_root.join(dest);
                    if !meta.enabled {
                        if is_managed_or_legacy_omp(&target, vault.root()) {
                            plan.ops.push(PlannedOp {
                                op: "archive".to_owned(),
                                client: "omp-disabled".to_owned(),
                                artifact_id: meta.id.clone(),
                                source: None,
                                target,
                                relative: false,
                            });
                        }
                    } else if meta.kind == ArtifactKind::Extension
                        && target.file_name().and_then(|n| n.to_str()) == Some("legal-gate.ts")
                        && is_valid_omp_skills_link(&target)
                    {
                        plan.already_current += 1;
                    } else {
                        push_link_or_copy(&mut plan, "omp", &meta.id, &src_file, &target, false);
                    }
                }
            }
            ArtifactKind::Command => {
                let Some(ref dest) = meta.destination else {
                    continue;
                };
                if dest.starts_with('/') || dest.contains("..") {
                    continue;
                }
                let bundle = vault.bundle_dir(ArtifactKind::Command, &meta.id);
                let main_name = meta.omp_group.as_deref().unwrap_or(&meta.id);
                let src_key = if cfg!(target_os = "windows")
                    && let Some(ref ws) = meta.windows_source
                {
                    ws.as_str()
                } else {
                    main_name
                };
                let src_file = bundle.join(src_key);
                if src_file.is_file() {
                    let target = home.join(dest);
                    // Keep omp-skills-* CLI launchers pointing at the untouched OMP-Skills backup checkout.
                    if meta.id.starts_with("omp-skills-") && is_valid_omp_skills_link(&target) {
                        plan.already_current += 1;
                    } else if cfg!(target_os = "windows") {
                        push_copy(&mut plan, "commands", &meta.id, &src_file, &target);
                    } else {
                        push_link_or_copy(
                            &mut plan, "commands", &meta.id, &src_file, &target, false,
                        );
                    }
                }
                if cfg!(target_os = "windows")
                    && let Some(ref wl) = meta.windows_launcher
                {
                    let launcher = bundle.join(wl);
                    if launcher.is_file() {
                        let target = home.join(format!("{dest}.cmd"));
                        push_copy(&mut plan, "commands", &meta.id, &launcher, &target);
                    }
                }
            }
            ArtifactKind::File => {
                let Some(ref dest) = meta.destination else {
                    continue;
                };
                if dest.starts_with('/') || dest.contains("..") {
                    continue;
                }
                if let Some(src_file) = single_bundle_file(vault, meta) {
                    let target = home.join(dest);
                    push_link_or_copy(&mut plan, "user-files", &meta.id, &src_file, &target, false);
                }
            }
            ArtifactKind::Plugin => {
                if !harness_set.contains(&HarnessId::Omp) {
                    continue;
                }
                let bundle = vault.bundle_dir(ArtifactKind::Plugin, &meta.id);
                if !bundle.is_dir() {
                    continue;
                }
                let plugin_root = home.join(".omp/plugins");
                let targets = [
                    plugin_root.join("local").join(&meta.id),
                    plugin_root.join("node_modules").join(&meta.id),
                ];
                for t in targets {
                    push_link_or_copy(&mut plan, "plugins", &meta.id, &bundle, &t, true);
                }
            }
        }
    }

    // Archive retired tombstones only if they are managed or legacy OMP-Skills links.
    for tomb in &manifest.tombstones {
        match tomb.kind {
            ArtifactKind::Skill => {
                for h in &harness_set {
                    for root in skill_roots_for_harness(home, *h, omp_agent_dir) {
                        let target = root.join(&tomb.id);
                        if is_managed_or_legacy_omp(&target, vault.root()) {
                            plan.ops.push(PlannedOp {
                                op: "archive".to_owned(),
                                client: "retired".to_owned(),
                                artifact_id: tomb.id.clone(),
                                source: None,
                                target,
                                relative: false,
                            });
                        }
                    }
                }
            }
            _ => {
                if !skills_only
                    && harness_set.contains(&HarnessId::Omp)
                    && let Some(ref dest) = tomb.destination
                {
                    let target = agent_root.join(dest);
                    if is_managed_or_legacy_omp(&target, vault.root()) {
                        plan.ops.push(PlannedOp {
                            op: "archive".to_owned(),
                            client: "retired".to_owned(),
                            artifact_id: tomb.id.clone(),
                            source: None,
                            target,
                            relative: false,
                        });
                    }
                }
            }
        }
    }

    Ok(plan)
}

/// Applies a [`ApplyPlan`] atomically, creating `0o700` backups before replacing/archiving.
///
/// # Errors
/// Returns [`HarnessError`] if filesystem writes fail.
pub fn apply_plan(plan: &ApplyPlan, backups_root: &Path) -> Result<ApplyReport, HarnessError> {
    if plan.ops.is_empty() {
        return Ok(ApplyReport {
            applied: 0,
            already_current: plan.already_current,
            backup_dir: None,
        });
    }

    let stamp = Timestamp::now().as_second().to_string();
    let backup_dir = backups_root.join(format!("{stamp}-{}", std::process::id()));
    fs::create_dir_all(&backup_dir)
        .map_err(|e| HarnessError::io(backup_dir.display().to_string(), e))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::set_permissions(&backup_dir, fs::Permissions::from_mode(0o700));
    }

    let mut applied = 0usize;
    for (idx, op) in plan.ops.iter().enumerate() {
        let target = &op.target;
        let present = target.is_symlink() || target.exists();
        if present {
            let slot = backup_dir.join(idx.to_string());
            fs::create_dir_all(&slot)
                .map_err(|e| HarnessError::io(slot.display().to_string(), e))?;
            let fname = target
                .file_name()
                .unwrap_or_else(|| std::ffi::OsStr::new("item"));
            let backup_target = slot.join(fname);
            if fs::rename(target, &backup_target).is_err() {
                // Cross-device fallback: copy/remove only if it's a symlink or file/dir.
                if target.is_symlink() {
                    let _ = fs::remove_file(target);
                } else if target.is_dir() {
                    let _ = copy_dir_recursive(target, &backup_target);
                    let _ = fs::remove_dir_all(target);
                } else {
                    let _ = fs::copy(target, &backup_target);
                    let _ = fs::remove_file(target);
                }
            }
        }

        match op.op.as_str() {
            "archive" => {
                if present {
                    applied += 1;
                }
            }
            "link" => {
                if let Some(ref src) = op.source {
                    if let Some(parent) = target.parent() {
                        fs::create_dir_all(parent)
                            .map_err(|e| HarnessError::io(parent.display().to_string(), e))?;
                    }
                    create_link_or_copy(src, target, op.relative)?;
                    applied += 1;
                }
            }
            "copy" => {
                if let Some(ref src) = op.source {
                    if let Some(parent) = target.parent() {
                        fs::create_dir_all(parent)
                            .map_err(|e| HarnessError::io(parent.display().to_string(), e))?;
                    }
                    if src.is_dir() {
                        copy_dir_recursive(src, target)?;
                        let _ = write_managed_marker(target, src);
                    } else {
                        fs::copy(src, target)
                            .map_err(|e| HarnessError::io(target.display().to_string(), e))?;
                    }
                    applied += 1;
                }
            }
            _ => {}
        }
    }

    Ok(ApplyReport {
        applied,
        already_current: plan.already_current,
        backup_dir: Some(backup_dir),
    })
}

/// Scans harness skill roots for missing links, broken links, modifications, and untracked skills.
///
/// # Errors
/// Returns [`HarnessError`] if Vault metadata cannot be read.
pub fn scan_drift(
    vault: &Vault,
    home: &Path,
    harnesses: &[HarnessId],
    omp_agent_dir: Option<&Path>,
) -> Result<Vec<DriftEntry>, HarnessError> {
    let os = OsTarget::current();
    let artifacts = vault.list_artifacts()?;
    let skill_ids: BTreeSet<String> = artifacts
        .iter()
        .filter(|m| m.kind == ArtifactKind::Skill)
        .map(|m| m.id.clone())
        .collect();

    let mut drift = Vec::new();
    for h in harnesses {
        let roots = skill_roots_for_harness(home, *h, omp_agent_dir);
        for meta in artifacts.iter().filter(|m| {
            m.kind == ArtifactKind::Skill
                && m.delivery == SkillDelivery::Native
                && m.allows_harness(*h)
                && m.allows_os(os)
        }) {
            let expected = vault.bundle_dir(ArtifactKind::Skill, &meta.id);
            for root in &roots {
                let target = root.join(&meta.id);
                if target.is_symlink() {
                    match fs::canonicalize(&target) {
                        Ok(resolved) => {
                            if let Ok(exp) = fs::canonicalize(&expected)
                                && resolved != exp
                            {
                                drift.push(DriftEntry {
                                    harness: *h,
                                    name: meta.id.clone(),
                                    kind: ArtifactKind::Skill,
                                    drift_kind: DriftKind::Modified,
                                    target_path: target.display().to_string(),
                                    detail: format!("points to {}", resolved.display()),
                                });
                            }
                        }
                        Err(_) => {
                            drift.push(DriftEntry {
                                harness: *h,
                                name: meta.id.clone(),
                                kind: ArtifactKind::Skill,
                                drift_kind: DriftKind::BrokenLink,
                                target_path: target.display().to_string(),
                                detail: "broken symlink".to_owned(),
                            });
                        }
                    }
                } else if !target.exists() {
                    drift.push(DriftEntry {
                        harness: *h,
                        name: meta.id.clone(),
                        kind: ArtifactKind::Skill,
                        drift_kind: DriftKind::Missing,
                        target_path: target.display().to_string(),
                        detail: "not installed".to_owned(),
                    });
                } else if target.is_dir()
                    && let Ok(h_actual) = compute_bundle_hash(&target)
                    && !meta.content_hash.is_empty()
                    && h_actual != meta.content_hash
                {
                    drift.push(DriftEntry {
                        harness: *h,
                        name: meta.id.clone(),
                        kind: ArtifactKind::Skill,
                        drift_kind: DriftKind::Modified,
                        target_path: target.display().to_string(),
                        detail: "managed copy hash differs from vault".to_owned(),
                    });
                }
            }
        }

        // Detect untracked skills sitting directly inside each harness root.
        for root in &roots {
            let Ok(entries) = fs::read_dir(root) else {
                continue;
            };
            for entry in entries.flatten() {
                let path = entry.path();
                let name = entry.file_name().to_string_lossy().to_string();
                if name.starts_with('.') || skill_ids.contains(&name) {
                    continue;
                }
                if path.join("SKILL.md").is_file() {
                    drift.push(DriftEntry {
                        harness: *h,
                        name,
                        kind: ArtifactKind::Skill,
                        drift_kind: DriftKind::Untracked,
                        target_path: path.display().to_string(),
                        detail: "untracked skill directory".to_owned(),
                    });
                }
            }
        }
    }
    Ok(drift)
}

fn push_link_or_copy(
    plan: &mut ApplyPlan,
    client: &str,
    artifact_id: &str,
    src: &Path,
    target: &Path,
    relative: bool,
) {
    if target.is_symlink()
        && let (Ok(r), Ok(e)) = (fs::canonicalize(target), fs::canonicalize(src))
        && r == e
    {
        plan.already_current += 1;
        return;
    }
    if target.is_file()
        && !target.is_symlink()
        && src.is_file()
        && let (Ok(a), Ok(b)) = (fs::read(target), fs::read(src))
        && a == b
    {
        plan.already_current += 1;
        return;
    }
    plan.ops.push(PlannedOp {
        op: "link".to_owned(),
        client: client.to_owned(),
        artifact_id: artifact_id.to_owned(),
        source: Some(src.to_path_buf()),
        target: target.to_path_buf(),
        relative,
    });
}

fn push_copy(plan: &mut ApplyPlan, client: &str, artifact_id: &str, src: &Path, target: &Path) {
    if target.is_file()
        && !target.is_symlink()
        && let (Ok(a), Ok(b)) = (fs::read(target), fs::read(src))
        && a == b
    {
        plan.already_current += 1;
        return;
    }
    plan.ops.push(PlannedOp {
        op: "copy".to_owned(),
        client: client.to_owned(),
        artifact_id: artifact_id.to_owned(),
        source: Some(src.to_path_buf()),
        target: target.to_path_buf(),
        relative: false,
    });
}

fn entry_bundle_file(vault: &Vault, meta: &ArtifactMeta) -> Option<PathBuf> {
    let bundle = vault.bundle_dir(meta.kind, &meta.id);
    if let Some(ref entry) = meta.omp_group {
        let p = bundle.join(entry);
        if p.is_file() {
            return Some(p);
        }
    }
    single_bundle_file(vault, meta)
}

fn is_valid_omp_skills_link(target: &Path) -> bool {
    target.is_symlink()
        && fs::read_link(target)
            .ok()
            .is_some_and(|l| l.to_string_lossy().contains("OMP-Skills"))
        && target.exists()
}

fn single_bundle_file(vault: &Vault, meta: &ArtifactMeta) -> Option<PathBuf> {
    let files = vault.list_bundle_files(meta.kind, &meta.id).ok()?;
    let first = files.first()?;
    let full = vault.bundle_dir(meta.kind, &meta.id).join(first);
    full.is_file().then_some(full)
}

fn is_managed_or_legacy_omp(target: &Path, vault_root: &Path) -> bool {
    if target.join(MANAGED_MARKER).is_file() {
        return true;
    }
    if !target.is_symlink() {
        return false;
    }
    let Ok(link) = fs::read_link(target) else {
        return false;
    };
    let link_s = link.to_string_lossy();
    if link_s.contains("OMP-Skills") || link_s.contains("skill-meister") {
        return true;
    }
    if let Ok(resolved) = fs::canonicalize(target)
        && let Ok(vr) = fs::canonicalize(vault_root)
        && resolved.starts_with(vr)
    {
        return true;
    }
    false
}

#[cfg(unix)]
fn create_link_or_copy(src: &Path, target: &Path, relative: bool) -> Result<(), HarnessError> {
    let link_src = if relative
        && let (Some(tp), Ok(rs)) = (target.parent(), fs::canonicalize(src))
        && let Ok(rtp) = fs::canonicalize(tp)
    {
        pathdiff_relative(&rtp, &rs).unwrap_or_else(|| src.to_path_buf())
    } else {
        src.to_path_buf()
    };
    let tmp = target.with_file_name(format!(
        ".{}.sm-tmp-{}",
        target.file_name().and_then(|n| n.to_str()).unwrap_or("x"),
        std::process::id()
    ));
    let _ = fs::remove_file(&tmp);
    std::os::unix::fs::symlink(&link_src, &tmp)
        .map_err(|e| HarnessError::io(target.display().to_string(), e))?;
    fs::rename(&tmp, target).map_err(|e| HarnessError::io(target.display().to_string(), e))?;
    Ok(())
}

#[cfg(windows)]
fn create_link_or_copy(src: &Path, target: &Path, _relative: bool) -> Result<(), HarnessError> {
    if src.is_dir() {
        // Try directory junction first (requires no Developer Mode / Admin).
        let status = std::process::Command::new("cmd")
            .args(["/C", "mklink", "/J"])
            .arg(target)
            .arg(src)
            .status();
        if status.is_ok_and(|s| s.success()) {
            return Ok(());
        }
        // Fallback to managed hash-tracked copy.
        copy_dir_recursive(src, target)?;
        let _ = write_managed_marker(target, src);
        Ok(())
    } else {
        if std::os::windows::fs::symlink_file(src, target).is_ok() {
            return Ok(());
        }
        fs::copy(src, target).map_err(|e| HarnessError::io(target.display().to_string(), e))?;
        Ok(())
    }
}

#[cfg(unix)]
fn pathdiff_relative(from_dir: &Path, to_path: &Path) -> Option<PathBuf> {
    use std::path::Component;
    let from_c: Vec<Component<'_>> = from_dir.components().collect();
    let to_c: Vec<Component<'_>> = to_path.components().collect();
    let mut i = 0usize;
    while i < from_c.len() && i < to_c.len() && from_c[i] == to_c[i] {
        i += 1;
    }
    let mut rel = PathBuf::new();
    for _ in i..from_c.len() {
        rel.push("..");
    }
    for comp in &to_c[i..] {
        rel.push(comp.as_os_str());
    }
    Some(rel)
}

fn copy_dir_recursive(src: &Path, dst: &Path) -> Result<(), HarnessError> {
    for entry in WalkDir::new(src).sort_by_file_name() {
        let entry = entry
            .map_err(|e| HarnessError::io(src.display().to_string(), std::io::Error::other(e)))?;
        let rel = entry
            .path()
            .strip_prefix(src)
            .map_err(|e| HarnessError::io(src.display().to_string(), std::io::Error::other(e)))?;
        let out = dst.join(rel);
        if entry.file_type().is_dir() {
            fs::create_dir_all(&out).map_err(|e| HarnessError::io(out.display().to_string(), e))?;
        } else if entry.file_type().is_file() {
            if let Some(p) = out.parent() {
                fs::create_dir_all(p).map_err(|e| HarnessError::io(p.display().to_string(), e))?;
            }
            fs::copy(entry.path(), &out)
                .map_err(|e| HarnessError::io(out.display().to_string(), e))?;
        }
    }
    Ok(())
}

fn write_managed_marker(target: &Path, src: &Path) -> Result<(), HarnessError> {
    let hash = compute_bundle_hash(src).unwrap_or_default();
    let body = serde_json::json!({
        "managed_by": "skill-meister",
        "source_hash": hash,
    });
    fs::write(
        target.join(MANAGED_MARKER),
        serde_json::to_vec_pretty(&body)?,
    )
    .map_err(|e| HarnessError::io(target.display().to_string(), e))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use sm_core::model::{Origin, Visibility, now_rfc3339};
    use std::collections::BTreeMap;
    use tempfile::TempDir;

    #[test]
    fn materializes_native_archives_on_demand_and_detects_untracked() {
        let dir = TempDir::new().unwrap();
        let home = dir.path().join("home");
        let backups = dir.path().join("backups");
        fs::create_dir_all(home.join(".claude/skills")).unwrap();
        fs::create_dir_all(home.join(".gemini/config")).unwrap();
        let vault = Vault::open_or_init(dir.path().join("vault")).unwrap();

        let make_meta = |id: &str, delivery: SkillDelivery| ArtifactMeta {
            id: id.to_owned(),
            kind: ArtifactKind::Skill,
            name: id.to_owned(),
            description: "desc".to_owned(),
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
        let files = BTreeMap::from([(
            "SKILL.md".to_owned(),
            (b"---\nname: alpha\n---\n".to_vec(), false),
        )]);
        vault
            .write_artifact_files(make_meta("alpha", SkillDelivery::Native), &files, "init")
            .unwrap();

        let harnesses = [HarnessId::Claude, HarnessId::Antigravity];
        let unrelated = home.join(".claude/skills/alpha");
        fs::create_dir_all(&unrelated).unwrap();
        assert_eq!(
            managed_skill_plan(&vault, &home, &harnesses)
                .unwrap()
                .ops
                .len(),
            2
        );
        fs::remove_dir(unrelated).unwrap();
        let plan = build_apply_plan(&vault, &home, &harnesses, None).unwrap();
        assert_eq!(plan.ops.len(), 3, "claude + 2 antigravity roots");
        let rep = apply_plan(&plan, &backups).unwrap();
        assert_eq!(rep.applied, 3);
        assert!(home.join(".claude/skills/alpha/SKILL.md").is_file());
        assert!(home.join(".gemini/config/skills/alpha/SKILL.md").is_file());
        assert!(
            home.join(".gemini/antigravity-cli/skills/alpha/SKILL.md")
                .is_file()
        );

        let mut meta = vault.load_meta(ArtifactKind::Skill, "alpha").unwrap();
        meta.delivery = SkillDelivery::OnDemand;
        vault.save_meta(meta, "on demand").unwrap();
        let plan2 = build_apply_plan(&vault, &home, &harnesses, None).unwrap();
        assert!(plan2.ops.iter().all(|o| o.op == "archive"));
        apply_plan(&plan2, &backups).unwrap();
        assert!(!home.join(".claude/skills/alpha").exists());

        let untracked = home.join(".claude/skills/rogue");
        fs::create_dir_all(&untracked).unwrap();
        fs::write(untracked.join("SKILL.md"), "# rogue\n").unwrap();
        let drift = scan_drift(&vault, &home, &[HarnessId::Claude], None).unwrap();
        assert!(
            drift
                .iter()
                .any(|d| d.name == "rogue" && d.drift_kind == DriftKind::Untracked)
        );
    }
}

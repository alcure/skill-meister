//! Project-local skill materialization hidden via `.git/info/exclude`.

use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use sm_core::model::ProjectProfile;
use sm_vault::Vault;

use crate::HarnessError;

const EXCLUDE_BEGIN: &str = "# BEGIN skill-meister-project";
const EXCLUDE_END: &str = "# END skill-meister-project";
const MANAGED_MARKER: &str = ".sm-managed.json";

/// Summary returned after applying a [`ProjectProfile`] to a workspace directory.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ProjectApplyReport {
    /// Matched project profile ID.
    pub project_id: String,
    /// Number of project-local skill links created or verified.
    pub linked: usize,
    /// Number of stale Vault-managed links removed.
    pub cleaned: usize,
    /// Whether `.git/info/exclude` was updated.
    pub exclude_updated: bool,
    /// Project skill root directories touched.
    pub roots_touched: Vec<PathBuf>,
}

/// Returns the standard project-local skill roots scanned by coding-agent harnesses.
#[must_use]
pub fn project_skill_roots(project_dir: &Path) -> Vec<PathBuf> {
    [
        ".claude/skills",
        ".agents/skills",
        ".cursor/skills",
        ".omp/skills",
        ".gemini/skills",
        ".opencode/skills",
    ]
    .into_iter()
    .map(|rel| project_dir.join(rel))
    .collect()
}

/// Resolves the Git `info/exclude` path for both standard repositories and Git worktrees.
fn resolve_git_exclude_path(project_dir: &Path) -> Option<PathBuf> {
    let dot_git = project_dir.join(".git");
    let git_dir = if dot_git.is_dir() {
        dot_git
    } else if dot_git.is_file() {
        let raw = fs::read_to_string(&dot_git).ok()?;
        let rel_or_abs = raw
            .lines()
            .find_map(|l| l.trim().strip_prefix("gitdir:"))?
            .trim();
        let p = PathBuf::from(rel_or_abs);
        if p.is_absolute() {
            p
        } else {
            project_dir.join(p)
        }
    } else {
        return None;
    };

    let common_file = git_dir.join("commondir");
    let effective_dir = if common_file.is_file() {
        let raw = fs::read_to_string(&common_file).ok()?;
        let rel = raw.trim();
        if rel.is_empty() {
            git_dir
        } else {
            let p = PathBuf::from(rel);
            if p.is_absolute() { p } else { git_dir.join(p) }
        }
    } else {
        git_dir
    };

    Some(effective_dir.join("info").join("exclude"))
}

/// Idempotently writes or clears the managed `# BEGIN skill-meister-project` block in `.git/info/exclude`.
///
/// Never modifies user-authored exclude rules or committed `.gitignore` files.
///
/// # Errors
/// Returns [`HarnessError`] on I/O errors when updating `.git/info/exclude`.
pub fn ensure_git_info_exclude(
    project_dir: &Path,
    entries: &[String],
) -> Result<bool, HarnessError> {
    let Some(exclude_path) = resolve_git_exclude_path(project_dir) else {
        return Ok(false);
    };
    let existing = if exclude_path.is_file() {
        fs::read_to_string(&exclude_path)
            .map_err(|e| HarnessError::io(exclude_path.display().to_string(), e))?
    } else {
        String::new()
    };

    let stripped = strip_managed_block(&existing);
    let mut sorted: Vec<String> = entries.to_vec();
    sorted.sort();
    sorted.dedup();

    let updated = if sorted.is_empty() {
        stripped
    } else {
        let mut block = String::new();
        if !stripped.is_empty() && !stripped.ends_with('\n') {
            block.push('\n');
        }
        block.push_str(EXCLUDE_BEGIN);
        block.push('\n');
        for item in &sorted {
            block.push_str(item);
            block.push('\n');
        }
        block.push_str(EXCLUDE_END);
        block.push('\n');
        format!("{stripped}{block}")
    };

    if updated == existing {
        return Ok(false);
    }
    if let Some(parent) = exclude_path.parent() {
        fs::create_dir_all(parent)
            .map_err(|e| HarnessError::io(parent.display().to_string(), e))?;
    }
    fs::write(&exclude_path, updated)
        .map_err(|e| HarnessError::io(exclude_path.display().to_string(), e))?;
    Ok(true)
}

fn strip_managed_block(content: &str) -> String {
    let mut out = String::new();
    let mut inside = false;
    for line in content.split_inclusive('\n') {
        let trimmed = line.trim_end_matches(['\r', '\n']);
        if trimmed == EXCLUDE_BEGIN {
            inside = true;
            continue;
        }
        if trimmed == EXCLUDE_END {
            inside = false;
            continue;
        }
        if !inside {
            out.push_str(line);
        }
    }
    out
}

/// Materializes a [`ProjectProfile`] into project-local skill roots and hides managed entries via `.git/info/exclude`.
///
/// Unmanaged user-committed skills inside project roots are never overwritten or removed.
///
/// # Errors
/// Returns [`HarnessError`] on Vault or filesystem failure.
pub fn apply_project_profile(
    vault: &Vault,
    project_dir: &Path,
    profile: &ProjectProfile,
) -> Result<ProjectApplyReport, HarnessError> {
    let skills = vault.resolve_project_skills(profile)?;
    let desired: Vec<(String, PathBuf)> = skills
        .into_iter()
        .filter_map(|m| {
            let bundle = vault.bundle_dir(m.kind, &m.id);
            bundle.join("SKILL.md").is_file().then_some((m.id, bundle))
        })
        .collect();
    let desired_ids: BTreeSet<String> = desired.iter().map(|(id, _)| id.clone()).collect();

    let mut report = ProjectApplyReport {
        project_id: profile.id.clone(),
        ..Default::default()
    };
    let mut exclude_entries = Vec::new();
    let roots = project_skill_roots(project_dir);

    for root in roots {
        let mut root_changed = false;
        // Clean stale Vault-managed entries.
        if root.is_dir()
            && let Ok(entries) = fs::read_dir(&root)
        {
            for entry in entries.flatten() {
                let target = entry.path();
                let name = entry.file_name().to_string_lossy().to_string();
                if !desired_ids.contains(&name) && is_vault_managed(&target, vault.root()) {
                    remove_managed_entry(&target)?;
                    report.cleaned += 1;
                    root_changed = true;
                }
            }
        }

        if !desired.is_empty() {
            fs::create_dir_all(&root)
                .map_err(|e| HarnessError::io(root.display().to_string(), e))?;
            for (id, bundle) in &desired {
                let target = root.join(id);
                let exists = target.is_symlink() || target.exists();
                if exists && !is_vault_managed(&target, vault.root()) {
                    // Never clobber an unmanaged user skill committed in the repo.
                    continue;
                }
                if target.is_symlink()
                    && let (Ok(r), Ok(e)) = (fs::canonicalize(&target), fs::canonicalize(bundle))
                    && r == e
                {
                    // Already linked correctly.
                } else {
                    if exists {
                        remove_managed_entry(&target)?;
                    }
                    create_project_link(bundle, &target)?;
                }
                report.linked += 1;
                root_changed = true;
                if let Ok(rel) = target.strip_prefix(project_dir) {
                    exclude_entries.push(rel.to_string_lossy().replace('\\', "/"));
                }
            }
        }

        if root_changed {
            report.roots_touched.push(root);
        }
    }

    report.exclude_updated = ensure_git_info_exclude(project_dir, &exclude_entries)?;
    Ok(report)
}

/// Removes all Vault-managed project-local skill links and clears `.git/info/exclude`.
///
/// Unmanaged user skills committed to the repository are preserved untouched.
///
/// # Errors
/// Returns [`HarnessError`] on filesystem errors.
pub fn clean_project_profile(vault: &Vault, project_dir: &Path) -> Result<usize, HarnessError> {
    let mut removed = 0usize;
    for root in project_skill_roots(project_dir) {
        if !root.is_dir() {
            continue;
        }
        if let Ok(entries) = fs::read_dir(&root) {
            for entry in entries.flatten() {
                let target = entry.path();
                if is_vault_managed(&target, vault.root()) {
                    remove_managed_entry(&target)?;
                    removed += 1;
                }
            }
        }
        // Remove empty root and parent dir only when completely empty.
        if fs::read_dir(&root).is_ok_and(|mut it| it.next().is_none()) {
            let _ = fs::remove_dir(&root);
            if let Some(parent) = root.parent()
                && parent != project_dir
                && fs::read_dir(parent).is_ok_and(|mut it| it.next().is_none())
            {
                let _ = fs::remove_dir(parent);
            }
        }
    }
    let _ = ensure_git_info_exclude(project_dir, &[]);
    Ok(removed)
}

fn is_vault_managed(target: &Path, vault_root: &Path) -> bool {
    if target.join(MANAGED_MARKER).is_file() {
        return true;
    }
    if !target.is_symlink() {
        return false;
    }
    let Ok(link) = fs::read_link(target) else {
        return false;
    };
    if link.to_string_lossy().contains("skill-meister") {
        return true;
    }
    if let (Ok(res), Ok(vr)) = (fs::canonicalize(target), fs::canonicalize(vault_root))
        && res.starts_with(vr)
    {
        return true;
    }
    false
}

fn remove_managed_entry(target: &Path) -> Result<(), HarnessError> {
    if target.is_symlink() || target.is_file() {
        fs::remove_file(target).map_err(|e| HarnessError::io(target.display().to_string(), e))?;
    } else if target.is_dir() {
        fs::remove_dir_all(target)
            .map_err(|e| HarnessError::io(target.display().to_string(), e))?;
    }
    Ok(())
}

#[cfg(unix)]
fn create_project_link(src: &Path, target: &Path) -> Result<(), HarnessError> {
    let tmp = target.with_file_name(format!(
        ".{}.sm-tmp-{}",
        target.file_name().and_then(|n| n.to_str()).unwrap_or("x"),
        std::process::id()
    ));
    let _ = fs::remove_file(&tmp);
    std::os::unix::fs::symlink(src, &tmp)
        .map_err(|e| HarnessError::io(target.display().to_string(), e))?;
    fs::rename(&tmp, target).map_err(|e| HarnessError::io(target.display().to_string(), e))?;
    Ok(())
}

#[cfg(windows)]
fn create_project_link(src: &Path, target: &Path) -> Result<(), HarnessError> {
    let status = std::process::Command::new("cmd")
        .args(["/C", "mklink", "/J"])
        .arg(target)
        .arg(src)
        .status();
    if status.is_ok_and(|s| s.success()) {
        return Ok(());
    }
    fs::create_dir_all(target).map_err(|e| HarnessError::io(target.display().to_string(), e))?;
    for entry in walkdir::WalkDir::new(src).sort_by_file_name() {
        let entry = entry
            .map_err(|e| HarnessError::io(src.display().to_string(), std::io::Error::other(e)))?;
        let rel = entry
            .path()
            .strip_prefix(src)
            .map_err(|e| HarnessError::io(src.display().to_string(), std::io::Error::other(e)))?;
        let out = target.join(rel);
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
    let marker = serde_json::json!({ "managed_by": "skill-meister" });
    fs::write(
        target.join(MANAGED_MARKER),
        serde_json::to_vec_pretty(&marker)?,
    )
    .map_err(|e| HarnessError::io(target.display().to_string(), e))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use sm_core::model::{
        ArtifactKind, ArtifactMeta, Origin, SkillDelivery, Visibility, now_rfc3339,
    };
    use std::collections::BTreeMap;
    use std::process::Command;
    use tempfile::TempDir;

    #[test]
    fn project_apply_and_clean_preserves_git_status_and_user_skills() {
        let dir = TempDir::new().unwrap();
        let vault = Vault::open_or_init(dir.path().join("vault")).unwrap();
        let repo = dir.path().join("repo");
        fs::create_dir_all(&repo).unwrap();
        let init_status = Command::new("git")
            .args(["init", "-q"])
            .current_dir(&repo)
            .status()
            .unwrap();
        assert!(init_status.success());

        let meta = ArtifactMeta {
            id: "demo-domain".to_owned(),
            kind: ArtifactKind::Skill,
            name: "demo-domain".to_owned(),
            description: "domain helper".to_owned(),
            collection: "domain".to_owned(),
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
            (b"---\nname: demo-domain\n---\n".to_vec(), false),
        )]);
        vault.write_artifact_files(meta, &files, "init").unwrap();

        let user_skill = repo.join(".claude/skills/user-local");
        fs::create_dir_all(&user_skill).unwrap();
        fs::write(user_skill.join("SKILL.md"), "# User Local\n").unwrap();

        let profile = ProjectProfile {
            id: "repo".to_owned(),
            name: "Repo".to_owned(),
            description: String::new(),
            path_patterns: Vec::new(),
            project_hashes: Vec::new(),
            groups: Vec::new(),
            enable_skills: vec!["demo-domain".to_owned()],
            disable_skills: Vec::new(),
            sensitive: false,
            enabled: true,
            deleted: false,
            updated_at: now_rfc3339(),
        };
        let rep = apply_project_profile(&vault, &repo, &profile).unwrap();
        assert_eq!(rep.linked, 6);
        assert!(rep.exclude_updated);
        assert!(repo.join(".claude/skills/demo-domain/SKILL.md").is_file());

        let status = Command::new("git")
            .args(["status", "--porcelain"])
            .current_dir(&repo)
            .output()
            .unwrap();
        let porcelain = String::from_utf8_lossy(&status.stdout);
        assert!(
            !porcelain.contains("demo-domain"),
            "git status leaked managed link: {porcelain}"
        );

        let cleaned = clean_project_profile(&vault, &repo).unwrap();
        assert_eq!(cleaned, 6);
        assert!(!repo.join(".claude/skills/demo-domain").exists());
        assert!(user_skill.join("SKILL.md").is_file());

        // Worktree `.git` file pointing to external gitdir also resolves cleanly.
        let wt = dir.path().join("worktree");
        let wt_gitdir = dir.path().join("wt-gitdir");
        fs::create_dir_all(&wt).unwrap();
        fs::create_dir_all(wt_gitdir.join("info")).unwrap();
        fs::write(
            wt.join(".git"),
            format!("gitdir: {}\n", wt_gitdir.display()),
        )
        .unwrap();
        let changed =
            ensure_git_info_exclude(&wt, &[".claude/skills/demo-domain".to_owned()]).unwrap();
        assert!(changed);
        let excl = fs::read_to_string(wt_gitdir.join("info/exclude")).unwrap();
        assert!(excl.contains(".claude/skills/demo-domain"));
    }
}

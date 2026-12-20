//! External GitHub/Git repository importer, skill discovery, and upstream update checker.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use flate2::read::GzDecoder;
use reqwest::Client;
use serde::{Deserialize, Serialize};
use tar::Archive;
use walkdir::WalkDir;

use sm_core::frontmatter::parse_frontmatter;
use sm_core::model::{
    ArtifactKind, ArtifactMeta, HarnessId, Origin, SkillDelivery, Visibility, now_rfc3339,
};

use crate::{Vault, VaultError, compute_bundle_hash, is_ignored_rel_path};

/// Parsed external repository specification.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GitHubSpec {
    /// Canonical repository URL (e.g., `https://github.com/owner/repo`).
    pub url: String,
    /// GitHub `owner`, when the URL points to GitHub.
    pub owner: Option<String>,
    /// GitHub `repo`, when the URL points to GitHub.
    pub repo: Option<String>,
    /// Optional branch, tag, or commit ref.
    pub git_ref: Option<String>,
    /// Optional subdirectory inside the repository.
    pub subpath: Option<String>,
}

/// Discovered skill directory inside a fetched external repository.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DiscoveredSkill {
    /// Normalized slug.
    pub id: String,
    /// Frontmatter display name.
    pub name: String,
    /// Frontmatter description.
    pub description: String,
    /// Relative path inside the repo.
    pub subpath: String,
    /// Detected license string.
    pub license: Option<String>,
    /// Detected version from frontmatter `metadata.version`.
    pub version: Option<String>,
}

/// Result of checking upstream for an imported Git repository artifact.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UpstreamCheckResult {
    /// Artifact ID.
    pub id: String,
    /// Current commit SHA.
    pub current_commit: Option<String>,
    /// Latest commit SHA discovered upstream.
    pub latest_commit: Option<String>,
    /// True when a newer upstream commit exists.
    pub update_available: bool,
    /// True when the local copy diverged from the imported upstream hash.
    pub modified_locally: bool,
}

impl GitHubSpec {
    /// Parses `owner/repo`, `https://github.com/owner/repo[/tree/<ref>/<subpath>]`, or a generic Git URL.
    ///
    /// # Errors
    /// Returns [`VaultError::InvalidRepoUrl`] if empty or malformed.
    pub fn parse(input: &str) -> Result<Self, VaultError> {
        let raw = input.trim().trim_end_matches('/');
        if raw.is_empty() {
            return Err(VaultError::InvalidRepoUrl(
                "empty repository url".to_owned(),
            ));
        }
        // Shorthand `owner/repo`
        if !raw.contains("://") && !raw.starts_with("git@") {
            let parts: Vec<&str> = raw.split('/').filter(|s| !s.is_empty()).collect();
            if parts.len() == 2 {
                let owner = parts[0].to_owned();
                let repo = parts[1].trim_end_matches(".git").to_owned();
                return Ok(Self {
                    url: format!("https://github.com/{owner}/{repo}"),
                    owner: Some(owner),
                    repo: Some(repo),
                    git_ref: None,
                    subpath: None,
                });
            }
            return Err(VaultError::InvalidRepoUrl(raw.to_owned()));
        }

        if let Some(rest) = raw
            .strip_prefix("https://github.com/")
            .or_else(|| raw.strip_prefix("http://github.com/"))
        {
            let parts: Vec<&str> = rest.split('/').collect();
            if parts.len() < 2 {
                return Err(VaultError::InvalidRepoUrl(raw.to_owned()));
            }
            let owner = parts[0].to_owned();
            let repo = parts[1].trim_end_matches(".git").to_owned();
            let (git_ref, subpath) =
                if parts.len() >= 4 && (parts[2] == "tree" || parts[2] == "blob") {
                    let r = Some(parts[3].to_owned());
                    let sp = if parts.len() > 4 {
                        Some(parts[4..].join("/"))
                    } else {
                        None
                    };
                    (r, sp)
                } else {
                    (None, None)
                };
            return Ok(Self {
                url: format!("https://github.com/{owner}/{repo}"),
                owner: Some(owner),
                repo: Some(repo),
                git_ref,
                subpath,
            });
        }

        Ok(Self {
            url: raw.to_owned(),
            owner: None,
            repo: None,
            git_ref: None,
            subpath: None,
        })
    }
}

/// Downloads a repo to a temporary directory and lists all `SKILL.md` directories inside.
///
/// # Errors
/// Returns [`VaultError`] if downloading or parsing fails.
pub async fn discover_github_skills(
    spec: &GitHubSpec,
) -> Result<(Vec<DiscoveredSkill>, Option<String>), VaultError> {
    let tmp = std::env::temp_dir().join(format!("sm-discover-{}", uuid::Uuid::new_v4()));
    let result = async {
        let (root, commit_sha) = fetch_repo_to_dir(spec, &tmp).await?;
        let search_root = match spec.subpath {
            Some(ref sp) => root.join(sp),
            None => root.clone(),
        };
        let skills = scan_skills_in_dir(&root, &search_root)?;
        Ok((skills, commit_sha))
    }
    .await;
    let _ = fs::remove_dir_all(&tmp);
    result
}

/// Fetches a GitHub/Git repo and imports discovered skills into `vault`.
///
/// # Errors
/// Returns [`VaultError`] on network, archive, or Vault write errors.
pub async fn import_github_repo(
    vault: &Vault,
    spec: &GitHubSpec,
    collection: &str,
    visibility: Visibility,
    clients: Option<Vec<HarnessId>>,
    machine_name: &str,
    only_subpaths: Option<&[String]>,
) -> Result<Vec<ArtifactMeta>, VaultError> {
    let tmp = std::env::temp_dir().join(format!("sm-import-{}", uuid::Uuid::new_v4()));
    let result = async {
        let (root, commit_sha) = fetch_repo_to_dir(spec, &tmp).await?;
        let search_root = match spec.subpath {
            Some(ref sp) => root.join(sp),
            None => root.clone(),
        };
        let discovered = scan_skills_in_dir(&root, &search_root)?;
        let mut imported = Vec::new();
        for skill in discovered {
            if let Some(allow) = only_subpaths
                && !allow.is_empty()
                && !allow.contains(&skill.subpath)
                && !allow.contains(&skill.id)
            {
                continue;
            }
            let skill_dir = if skill.subpath.is_empty() {
                root.clone()
            } else {
                root.join(&skill.subpath)
            };
            let upstream_hash = compute_bundle_hash(&skill_dir)?;
            let origin = Origin::GitRepo {
                url: spec.url.clone(),
                subpath: if skill.subpath.is_empty() {
                    None
                } else {
                    Some(skill.subpath.clone())
                },
                git_ref: spec.git_ref.clone(),
                commit_sha: commit_sha.clone(),
                upstream_version: skill.version.clone(),
                license: skill.license.clone(),
                checked_at: Some(now_rfc3339()),
                latest_commit_sha: commit_sha.clone(),
                latest_version: skill.version.clone(),
                modified_locally: false,
                upstream_hash: Some(upstream_hash),
            };
            let existing = vault.load_meta(ArtifactKind::Skill, &skill.id).ok();
            let (revision, base_revision) = match existing {
                Some(ref prev) => (prev.revision + 1, prev.revision),
                None => (1, 0),
            };
            let meta = ArtifactMeta {
                id: skill.id.clone(),
                kind: ArtifactKind::Skill,
                name: skill.name,
                description: skill.description,
                collection: collection.to_owned(),
                tags: vec!["external".to_owned(), "github".to_owned()],
                clients: clients.clone(),
                os: None,
                delivery: SkillDelivery::Native,
                enabled: true,
                visibility,
                license: skill.license,
                origin,
                destination: None,
                gate_scope: None,
                legal_gate: false,
                windows_source: None,
                windows_launcher: None,
                installed_key: None,
                omp_group: None,
                content_hash: String::new(),
                revision,
                base_revision,
                updated_at: now_rfc3339(),
                updated_by_machine: machine_name.to_owned(),
            };
            let saved = vault.write_artifact_from_source(
                meta,
                &skill_dir,
                &format!("import github skill {}", skill.id),
            )?;
            imported.push(saved);
        }
        Ok(imported)
    }
    .await;
    let _ = fs::remove_dir_all(&tmp);
    result
}

/// Checks upstream commit SHA for one `GitRepo` artifact without overwriting local edits.
///
/// # Errors
/// Returns [`VaultError`] if upstream check or metadata update fails.
pub async fn check_upstream(
    vault: &Vault,
    meta: &ArtifactMeta,
) -> Result<UpstreamCheckResult, VaultError> {
    let Origin::GitRepo {
        ref url,
        ref git_ref,
        ref commit_sha,
        modified_locally,
        ..
    } = meta.origin
    else {
        return Ok(UpstreamCheckResult {
            id: meta.id.clone(),
            current_commit: None,
            latest_commit: None,
            update_available: false,
            modified_locally: false,
        });
    };

    let spec = GitHubSpec::parse(url)?;
    let latest_commit = fetch_latest_commit(&spec, git_ref.as_deref()).await?;
    let update_available = match (commit_sha.as_deref(), latest_commit.as_deref()) {
        (Some(cur), Some(lat)) => cur != lat,
        (None, Some(_)) => true,
        _ => false,
    };

    let mut updated = meta.clone();
    if let Origin::GitRepo {
        ref mut checked_at,
        ref mut latest_commit_sha,
        ..
    } = updated.origin
    {
        *checked_at = Some(now_rfc3339());
        if latest_commit.is_some() {
            *latest_commit_sha = latest_commit.clone();
        }
    }
    vault.save_meta(updated, "")?;

    Ok(UpstreamCheckResult {
        id: meta.id.clone(),
        current_commit: commit_sha.clone(),
        latest_commit,
        update_available,
        modified_locally,
    })
}

async fn fetch_latest_commit(
    spec: &GitHubSpec,
    git_ref: Option<&str>,
) -> Result<Option<String>, VaultError> {
    if let (Some(owner), Some(repo)) = (&spec.owner, &spec.repo) {
        let client = build_http_client()?;
        let ref_name = git_ref.unwrap_or("HEAD");
        let url = format!("https://api.github.com/repos/{owner}/{repo}/commits/{ref_name}");
        let resp = client.get(url).send().await?;
        if resp.status().is_success() {
            let val: serde_json::Value = resp.json().await?;
            if let Some(sha) = val.get("sha").and_then(|s| s.as_str()) {
                return Ok(Some(sha.to_owned()));
            }
        }
    }
    // Fallback to `git ls-remote` for non-GitHub URLs or unauthenticated rate limits.
    let target_ref = git_ref.unwrap_or("HEAD");
    let output = Command::new("git")
        .args(["ls-remote", &spec.url, target_ref])
        .output()
        .map_err(|e| VaultError::Command(format!("git ls-remote failed: {e}")))?;
    if !output.status.success() {
        return Ok(None);
    }
    let stdout = String::from_utf8_lossy(&output.stdout);
    Ok(stdout
        .lines()
        .next()
        .and_then(|line| line.split_whitespace().next())
        .map(str::to_owned))
}

async fn fetch_repo_to_dir(
    spec: &GitHubSpec,
    dest: &Path,
) -> Result<(PathBuf, Option<String>), VaultError> {
    fs::create_dir_all(dest).map_err(|e| VaultError::io(dest.display().to_string(), e))?;
    if let (Some(owner), Some(repo)) = (&spec.owner, &spec.repo) {
        let client = build_http_client()?;
        let commit_sha = fetch_latest_commit(spec, spec.git_ref.as_deref())
            .await
            .ok()
            .flatten();
        let ref_seg = spec
            .git_ref
            .as_deref()
            .or(commit_sha.as_deref())
            .unwrap_or("");
        let tar_url = if ref_seg.is_empty() {
            format!("https://api.github.com/repos/{owner}/{repo}/tarball")
        } else {
            format!("https://api.github.com/repos/{owner}/{repo}/tarball/{ref_seg}")
        };
        let resp = client.get(tar_url).send().await?;
        if resp.status().is_success() {
            let bytes = resp.bytes().await?;
            return unpack_tarball_top_dir(&bytes, dest, commit_sha);
        }
    }

    // Fallback to shallow `git clone --depth 1`.
    let clone_dir = dest.join("repo");
    let mut cmd = Command::new("git");
    cmd.args(["clone", "--depth", "1"]);
    if let Some(ref r) = spec.git_ref {
        cmd.args(["--branch", r]);
    }
    cmd.arg(&spec.url).arg(&clone_dir);
    let out = cmd
        .output()
        .map_err(|e| VaultError::Command(format!("git clone failed: {e}")))?;
    if !out.status.success() {
        return Err(VaultError::Command(
            String::from_utf8_lossy(&out.stderr).trim().to_owned(),
        ));
    }
    let sha = git2::Repository::open(&clone_dir).ok().and_then(|r| {
        r.head()
            .ok()
            .and_then(|h| h.target().map(|o| o.to_string()))
    });
    Ok((clone_dir, sha))
}

fn unpack_tarball_top_dir(
    bytes: &[u8],
    dest: &Path,
    commit_sha: Option<String>,
) -> Result<(PathBuf, Option<String>), VaultError> {
    let dec = GzDecoder::new(bytes);
    let mut archive = Archive::new(dec);
    archive
        .unpack(dest)
        .map_err(|e| VaultError::io(dest.display().to_string(), e))?;
    if let Some(top) = fs::read_dir(dest)
        .ok()
        .and_then(|mut it| it.next())
        .and_then(Result::ok)
        .map(|e| e.path())
        && top.is_dir()
    {
        return Ok((top, commit_sha));
    }
    Ok((dest.to_path_buf(), commit_sha))
}

fn build_http_client() -> Result<Client, VaultError> {
    let mut headers = reqwest::header::HeaderMap::new();
    headers.insert(
        reqwest::header::USER_AGENT,
        reqwest::header::HeaderValue::from_static("skill-meister/0.1"),
    );
    if let Ok(token) = std::env::var("GITHUB_TOKEN")
        && !token.trim().is_empty()
        && let Ok(val) = reqwest::header::HeaderValue::from_str(&format!("Bearer {}", token.trim()))
    {
        headers.insert(reqwest::header::AUTHORIZATION, val);
    }
    Ok(Client::builder().default_headers(headers).build()?)
}

fn scan_skills_in_dir(
    repo_root: &Path,
    search_root: &Path,
) -> Result<Vec<DiscoveredSkill>, VaultError> {
    let mut found = Vec::new();
    let mut seen_dirs = BTreeMap::new();
    for entry in WalkDir::new(search_root).max_depth(5).sort_by_file_name() {
        let Ok(entry) = entry else { continue };
        if !entry.file_type().is_file() || entry.file_name() != "SKILL.md" {
            continue;
        }
        let Some(skill_dir) = entry.path().parent() else {
            continue;
        };
        let rel = skill_dir
            .strip_prefix(repo_root)
            .map(|p| p.to_string_lossy().replace('\\', "/"))
            .unwrap_or_default();
        if is_ignored_rel_path(&rel) || seen_dirs.contains_key(&rel) {
            continue;
        }
        seen_dirs.insert(rel.clone(), true);
        let text = fs::read_to_string(entry.path()).unwrap_or_default();
        let fm = parse_frontmatter(&text);
        let fallback_name = skill_dir
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("skill");
        let name = fm.name.unwrap_or_else(|| fallback_name.to_owned());
        let id = normalize_slug(&name);
        let license = fm.license.or_else(|| {
            ["LICENSE", "LICENSE.txt", "LICENSE-MIT", "LICENSE-APACHE"]
                .iter()
                .find(|f| skill_dir.join(f).is_file() || repo_root.join(f).is_file())
                .map(|s| (*s).to_owned())
        });
        found.push(DiscoveredSkill {
            id,
            name,
            description: fm.description.unwrap_or_default(),
            subpath: rel,
            license,
            version: fm.metadata.get("version").cloned(),
        });
    }
    Ok(found)
}

fn normalize_slug(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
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
    out.trim_matches('-').to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_github_shorthand_and_tree_url() {
        let s1 = GitHubSpec::parse("owner/my-skills").unwrap();
        assert_eq!(s1.owner.as_deref(), Some("owner"));
        assert_eq!(s1.repo.as_deref(), Some("my-skills"));

        let s2 = GitHubSpec::parse("https://github.com/org/repo/tree/main/skills/foo").unwrap();
        assert_eq!(s2.git_ref.as_deref(), Some("main"));
        assert_eq!(s2.subpath.as_deref(), Some("skills/foo"));
    }
}

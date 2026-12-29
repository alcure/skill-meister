//! Importer for existing `OMP-Skills` checkouts into a private Skill Meister Vault.

use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

use serde::Deserialize;
use sm_core::frontmatter::parse_frontmatter;
use sm_core::model::{
    ArtifactKind, ArtifactMeta, HarnessId, Origin, SkillDelivery, Tombstone, Visibility,
    now_rfc3339,
};

use crate::{Vault, VaultError};

/// Summary returned after importing an `OMP-Skills` checkout.
#[derive(Debug, Clone, Default, serde::Serialize)]
pub struct OmpImportReport {
    /// Number of skills imported.
    pub skills: usize,
    /// Number of rules imported.
    pub rules: usize,
    /// Number of agents imported.
    pub agents: usize,
    /// Number of hooks imported.
    pub hooks: usize,
    /// Number of extensions imported.
    pub extensions: usize,
    /// Number of commands imported.
    pub commands: usize,
    /// Number of plugins imported.
    pub plugins: usize,
    /// Number of config files imported.
    pub config_files: usize,
    /// Number of conditional context entries imported.
    pub conditional_context: usize,
    /// Number of user files imported.
    pub user_files: usize,
    /// Number of tombstones imported.
    pub tombstones: usize,
    /// Whether `Configuracao/omp/roles.json` was copied privately.
    pub roles_imported: bool,
    /// Total artifacts written.
    pub total: usize,
}

#[derive(Debug, Deserialize)]
struct Catalog {
    #[serde(default)]
    legal_gate_components: Vec<String>,
    #[serde(default)]
    skills: Vec<SkillItem>,
    #[serde(default)]
    extensions: Vec<FileItem>,
    #[serde(default)]
    hooks: Vec<FileItem>,
    #[serde(default)]
    agents: Vec<FileItem>,
    #[serde(default)]
    rules: Vec<FileItem>,
    #[serde(default)]
    config_files: Vec<FileItem>,
    #[serde(default)]
    conditional_context: Vec<FileItem>,
    #[serde(default)]
    user_files: Vec<FileItem>,
    #[serde(default)]
    commands: Vec<CommandItem>,
    #[serde(default)]
    plugins: Vec<PluginItem>,
    #[serde(default)]
    retired_skills: Vec<String>,
    #[serde(default)]
    retired_files: Vec<RetiredFileItem>,
}

#[derive(Debug, Deserialize)]
struct SkillItem {
    name: String,
    path: String,
    component: String,
    #[serde(default)]
    clients: Option<Vec<String>>,
    #[serde(default)]
    gate_scope: Option<String>,
}

#[derive(Debug, Deserialize)]
struct FileItem {
    source: String,
    destination: String,
    component: String,
    #[serde(default)]
    legal_gate: bool,
    #[serde(default)]
    description: Option<String>,
}

#[derive(Debug, Deserialize)]
struct CommandItem {
    name: String,
    source: String,
    component: String,
    #[serde(default)]
    windows_source: Option<String>,
    #[serde(default)]
    windows_launcher: Option<String>,
}

#[derive(Debug, Deserialize)]
struct PluginItem {
    name: String,
    path: String,
    #[serde(rename = "installedKey")]
    installed_key: String,
}

#[derive(Debug, Deserialize)]
struct RetiredFileItem {
    destination: String,
    #[serde(default)]
    legal_gate: bool,
}

/// Imports an `OMP-Skills` checkout read-only into `vault` (never modifies `omp_repo`).
///
/// # Errors
/// Returns [`VaultError`] if `catalogo.json` is missing/invalid or Vault writes fail.
pub fn import_omp_skills(
    omp_repo: &Path,
    vault: &Vault,
    machine_name: &str,
) -> Result<OmpImportReport, VaultError> {
    let catalog_path = omp_repo.join("catalogo.json");
    let raw = fs::read_to_string(&catalog_path)
        .map_err(|e| VaultError::io(catalog_path.display().to_string(), e))?;
    let catalog: Catalog = serde_json::from_str(&raw)?;
    let source_commit = git2::Repository::open(omp_repo).ok().and_then(|r| {
        r.head()
            .ok()
            .and_then(|h| h.target().map(|o| o.to_string()))
    });

    let mut manifest = vault.load_manifest()?;
    manifest.legal_gate_components = catalog.legal_gate_components.clone();
    vault.save_manifest(&manifest)?;

    let mut report = OmpImportReport::default();
    let origin = Origin::ImportedOmpSkills {
        source_commit: source_commit.clone(),
    };

    for item in &catalog.skills {
        let src = omp_repo.join(&item.path);
        if !src.join("SKILL.md").is_file() {
            continue;
        }
        let meta = skill_meta(item, &src, &origin, machine_name);
        vault.write_artifact_from_source(meta, &src, "")?;
        report.skills += 1;
    }

    let import_file_group = |items: &[FileItem],
                             kind: ArtifactKind,
                             group: &str,
                             clients: Option<Vec<HarnessId>>,
                             count: &mut usize|
     -> Result<(), VaultError> {
        for item in items {
            let src = omp_repo.join(&item.source);
            if !src.is_file() {
                continue;
            }
            let id = slugify_destination(&item.destination);
            let entry_name = src
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or(&item.destination)
                .to_owned();
            let mut bundle_files = BTreeMap::new();
            let is_exec = matches!(kind, ArtifactKind::Hook | ArtifactKind::Extension);
            let main_bytes =
                fs::read(&src).map_err(|e| VaultError::io(src.display().to_string(), e))?;
            bundle_files.insert(entry_name.clone(), (main_bytes, false));
            // Preserve sibling helper modules imported by hooks/extensions (e.g., quota.ts, legal-gate-policy.ts).
            if is_exec
                && let Some(parent) = src.parent()
                && let Ok(entries) = fs::read_dir(parent)
            {
                for ent in entries.flatten() {
                    let p = ent.path();
                    if p == src || !p.is_file() {
                        continue;
                    }
                    let ext = p.extension().and_then(|e| e.to_str()).unwrap_or("");
                    if matches!(ext, "ts" | "js" | "mjs")
                        && let Some(fname) = p.file_name().and_then(|n| n.to_str())
                        && let Ok(bytes) = fs::read(&p)
                    {
                        bundle_files.insert(fname.to_owned(), (bytes, false));
                    }
                }
            }
            let meta = ArtifactMeta {
                id,
                kind,
                name: Path::new(&item.destination)
                    .file_name()
                    .and_then(|n| n.to_str())
                    .unwrap_or(&item.destination)
                    .to_owned(),
                description: item.description.clone().unwrap_or_default(),
                collection: item.component.clone(),
                tags: vec![item.component.clone()],
                clients: clients.clone(),
                os: None,
                delivery: SkillDelivery::Native,
                enabled: true,
                visibility: Visibility::Private,
                license: None,
                origin: origin.clone(),
                destination: Some(item.destination.clone()),
                gate_scope: None,
                legal_gate: item.legal_gate,
                windows_source: None,
                windows_launcher: None,
                installed_key: None,
                omp_group: Some(if is_exec {
                    entry_name
                } else {
                    group.to_owned()
                }),
                content_hash: String::new(),
                revision: 1,
                base_revision: 0,
                updated_at: now_rfc3339(),
                updated_by_machine: machine_name.to_owned(),
            };
            vault.write_artifact_files(meta, &bundle_files, "")?;
            *count += 1;
        }
        Ok(())
    };

    let omp_only = Some(vec![HarnessId::Omp]);
    import_file_group(
        &catalog.extensions,
        ArtifactKind::Extension,
        "extensions",
        omp_only.clone(),
        &mut report.extensions,
    )?;
    import_file_group(
        &catalog.hooks,
        ArtifactKind::Hook,
        "hooks",
        omp_only.clone(),
        &mut report.hooks,
    )?;
    import_file_group(
        &catalog.agents,
        ArtifactKind::Agent,
        "agents",
        omp_only.clone(),
        &mut report.agents,
    )?;
    import_file_group(
        &catalog.rules,
        ArtifactKind::Rule,
        "rules",
        omp_only.clone(),
        &mut report.rules,
    )?;
    import_file_group(
        &catalog.config_files,
        ArtifactKind::Config,
        "config_files",
        omp_only.clone(),
        &mut report.config_files,
    )?;
    import_file_group(
        &catalog.conditional_context,
        ArtifactKind::ConditionalContext,
        "conditional_context",
        omp_only.clone(),
        &mut report.conditional_context,
    )?;
    import_file_group(
        &catalog.user_files,
        ArtifactKind::File,
        "user_files",
        None,
        &mut report.user_files,
    )?;

    for item in &catalog.commands {
        let src = omp_repo.join(&item.source);
        if !src.is_file() {
            continue;
        }
        let mut files = BTreeMap::new();
        let main_bytes =
            fs::read(&src).map_err(|e| VaultError::io(src.display().to_string(), e))?;
        let main_name = src
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or(&item.name)
            .to_owned();
        files.insert(main_name.clone(), (main_bytes, true));
        // Preserve sibling helper scripts (e.g., OCR .py/.sh/.cmd helpers) so commands stay self-contained.
        if let Some(parent) = src.parent()
            && let Ok(entries) = fs::read_dir(parent)
        {
            for ent in entries.flatten() {
                let p = ent.path();
                if p == src || !p.is_file() {
                    continue;
                }
                let ext = p.extension().and_then(|e| e.to_str()).unwrap_or("");
                if matches!(ext, "py" | "sh" | "cmd")
                    && let Some(fname) = p.file_name().and_then(|n| n.to_str())
                    && !files.contains_key(fname)
                    && let Ok(bytes) = fs::read(&p)
                {
                    let exec = matches!(ext, "py" | "sh");
                    files.insert(fname.to_owned(), (bytes, exec));
                }
            }
        }

        let mut win_src_name = None;
        if let Some(ref ws) = item.windows_source {
            let p = omp_repo.join(ws);
            if p.is_file() {
                let name = p
                    .file_name()
                    .and_then(|n| n.to_str())
                    .unwrap_or("win.py")
                    .to_owned();
                files.insert(
                    name.clone(),
                    (
                        fs::read(&p).map_err(|e| VaultError::io(p.display().to_string(), e))?,
                        true,
                    ),
                );
                win_src_name = Some(name);
            }
        }
        let mut win_launcher_name = None;
        if let Some(ref wl) = item.windows_launcher {
            let p = omp_repo.join(wl);
            if p.is_file() {
                let name = p
                    .file_name()
                    .and_then(|n| n.to_str())
                    .unwrap_or("run.cmd")
                    .to_owned();
                files.insert(
                    name.clone(),
                    (
                        fs::read(&p).map_err(|e| VaultError::io(p.display().to_string(), e))?,
                        false,
                    ),
                );
                win_launcher_name = Some(name);
            }
        }
        let meta = ArtifactMeta {
            id: item.name.clone(),
            kind: ArtifactKind::Command,
            name: item.name.clone(),
            description: format!("Command {}", item.name),
            collection: item.component.clone(),
            tags: vec![item.component.clone(), "command".to_owned()],
            clients: None,
            os: None,
            delivery: SkillDelivery::Native,
            enabled: true,
            visibility: Visibility::Private,
            license: None,
            origin: origin.clone(),
            destination: Some(format!(".local/bin/{}", item.name)),
            gate_scope: None,
            legal_gate: false,
            windows_source: win_src_name,
            windows_launcher: win_launcher_name,
            installed_key: None,
            omp_group: Some(main_name),
            content_hash: String::new(),
            revision: 1,
            base_revision: 0,
            updated_at: now_rfc3339(),
            updated_by_machine: machine_name.to_owned(),
        };
        vault.write_artifact_files(meta, &files, "")?;
        report.commands += 1;
    }

    for item in &catalog.plugins {
        let src = omp_repo.join(&item.path);
        if !src.is_dir() {
            continue;
        }
        let meta = ArtifactMeta {
            id: item.name.clone(),
            kind: ArtifactKind::Plugin,
            name: item.name.clone(),
            description: format!("Plugin {}", item.installed_key),
            collection: "plugins".to_owned(),
            tags: vec!["plugin".to_owned()],
            clients: omp_only.clone(),
            os: None,
            delivery: SkillDelivery::Native,
            enabled: true,
            visibility: Visibility::Private,
            license: None,
            origin: origin.clone(),
            destination: None,
            gate_scope: None,
            legal_gate: false,
            windows_source: None,
            windows_launcher: None,
            installed_key: Some(item.installed_key.clone()),
            omp_group: Some("plugins".to_owned()),
            content_hash: String::new(),
            revision: 1,
            base_revision: 0,
            updated_at: now_rfc3339(),
            updated_by_machine: machine_name.to_owned(),
        };
        vault.write_artifact_from_source(meta, &src, "")?;
        report.plugins += 1;
    }

    let roles_src = omp_repo.join("Configuracao/omp/roles.json");
    if roles_src.is_file() {
        let dst = vault.omp_roles_path();
        if let Some(parent) = dst.parent() {
            fs::create_dir_all(parent)
                .map_err(|e| VaultError::io(parent.display().to_string(), e))?;
        }
        fs::copy(&roles_src, &dst).map_err(|e| VaultError::io(dst.display().to_string(), e))?;
        report.roles_imported = true;
    }

    for skill_name in &catalog.retired_skills {
        vault.add_tombstone(Tombstone {
            id: skill_name.clone(),
            kind: ArtifactKind::Skill,
            destination: None,
            retired_at: now_rfc3339(),
            reason: "imported retired_skill from OMP-Skills".to_owned(),
            legal_gate: false,
        })?;
        report.tombstones += 1;
    }
    for rf in &catalog.retired_files {
        vault.add_tombstone(Tombstone {
            id: slugify_destination(&rf.destination),
            kind: ArtifactKind::File,
            destination: Some(rf.destination.clone()),
            retired_at: now_rfc3339(),
            reason: "imported retired_file from OMP-Skills".to_owned(),
            legal_gate: rf.legal_gate,
        })?;
        report.tombstones += 1;
    }

    report.total = report.skills
        + report.rules
        + report.agents
        + report.hooks
        + report.extensions
        + report.commands
        + report.plugins
        + report.config_files
        + report.conditional_context
        + report.user_files;

    vault.commit_all(&format!(
        "import OMP-Skills ({} artifacts, {} tombstones)",
        report.total, report.tombstones
    ))?;

    Ok(report)
}

fn skill_meta(item: &SkillItem, src: &Path, origin: &Origin, machine_name: &str) -> ArtifactMeta {
    let skill_md = fs::read_to_string(src.join("SKILL.md")).unwrap_or_default();
    let fm = parse_frontmatter(&skill_md);
    let clients = item.clients.as_ref().map(|list| {
        list.iter()
            .filter_map(|c| c.parse::<HarnessId>().ok())
            .collect::<Vec<_>>()
    });
    let license = detect_license(src, fm.license.as_deref());
    let mut tags = vec![item.component.clone()];
    if fm.hide {
        tags.push("hidden".to_owned());
    }
    if let Some(ref gs) = item.gate_scope {
        tags.push(format!("gate:{gs}"));
    }
    ArtifactMeta {
        id: item.name.clone(),
        kind: ArtifactKind::Skill,
        name: fm.name.unwrap_or_else(|| item.name.clone()),
        description: fm.description.unwrap_or_default(),
        collection: item.component.clone(),
        tags,
        clients,
        os: None,
        delivery: SkillDelivery::Native,
        enabled: true,
        visibility: Visibility::Private,
        license,
        origin: origin.clone(),
        destination: None,
        gate_scope: item.gate_scope.clone(),
        legal_gate: item.component == "juridicas",
        windows_source: None,
        windows_launcher: None,
        installed_key: None,
        omp_group: None,
        content_hash: String::new(),
        revision: 1,
        base_revision: 0,
        updated_at: now_rfc3339(),
        updated_by_machine: machine_name.to_owned(),
    }
}

mod watch;
pub use watch::{acknowledge, pending_parent, refresh_skills};

fn slugify_destination(dest: &str) -> String {
    let mut out = String::with_capacity(dest.len());
    for ch in dest.chars() {
        if ch.is_ascii_alphanumeric() || ch == '-' || ch == '_' || ch == '.' {
            out.push(ch.to_ascii_lowercase());
        } else {
            out.push('-');
        }
    }
    out.trim_matches(['-', '.']).replace("..", "-")
}

fn detect_license(skill_dir: &Path, frontmatter_license: Option<&str>) -> Option<String> {
    if let Some(lic) = frontmatter_license
        && !lic.trim().is_empty()
    {
        return Some(lic.trim().to_owned());
    }
    for candidate in ["LICENSE", "LICENSE.txt", "LICENSE-MIT", "LICENSE-APACHE"] {
        let p = skill_dir.join(candidate);
        if p.is_file()
            && let Ok(text) = fs::read_to_string(&p)
        {
            if text.contains("Apache License") {
                return Some("Apache-2.0".to_owned());
            }
            if text.contains("MIT License") {
                return Some("MIT".to_owned());
            }
            if text.contains("All rights reserved") {
                return Some("Proprietary".to_owned());
            }
            return Some(candidate.to_owned());
        }
    }
    None
}

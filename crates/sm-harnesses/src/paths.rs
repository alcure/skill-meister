//! Canonical global paths and root discovery across all 10 supported harnesses.

use std::path::{Path, PathBuf};

use sm_core::HarnessId;

/// Returns all global skill roots read by a harness (Antigravity has two!).
#[must_use]
pub fn skill_roots_for_harness(
    home: &Path,
    harness: HarnessId,
    omp_agent_dir: Option<&Path>,
) -> Vec<PathBuf> {
    match harness {
        HarnessId::Omp => {
            let base = omp_agent_dir
                .map(Path::to_path_buf)
                .unwrap_or_else(|| home.join(".omp/agent"));
            vec![base.join("skills")]
        }
        HarnessId::Codex => vec![home.join(".agents/skills")],
        HarnessId::Claude => vec![home.join(".claude/skills")],
        HarnessId::Grok => vec![home.join(".grok/skills")],
        HarnessId::Cursor => vec![home.join(".cursor/skills")],
        HarnessId::Mcode => vec![home.join(".minimax/skills")],
        HarnessId::Hermes => vec![home.join(".hermes/skills")],
        HarnessId::Pi => vec![home.join(".pi/agent/skills")],
        HarnessId::Opencode => vec![home.join(".config/opencode/skills")],
        HarnessId::Antigravity => vec![
            home.join(".gemini/config/skills"),
            home.join(".gemini/antigravity-cli/skills"),
        ],
    }
}

/// Returns the OMP agent root directory.
#[must_use]
pub fn resolve_omp_agent_dir(home: &Path, override_dir: Option<&Path>) -> PathBuf {
    override_dir
        .map(Path::to_path_buf)
        .unwrap_or_else(|| home.join(".omp/agent"))
}

/// Detects which harnesses appear installed under `home`.
#[must_use]
pub fn detect_installed_harnesses(home: &Path) -> Vec<HarnessId> {
    let checks: &[(HarnessId, &[&str])] = &[
        (HarnessId::Omp, &[".omp"]),
        (HarnessId::Codex, &[".codex", ".agents"]),
        (HarnessId::Claude, &[".claude"]),
        (HarnessId::Grok, &[".grok"]),
        (HarnessId::Cursor, &[".cursor"]),
        (HarnessId::Mcode, &[".minimax"]),
        (HarnessId::Hermes, &[".hermes"]),
        (HarnessId::Pi, &[".pi"]),
        (HarnessId::Opencode, &[".config/opencode"]),
        (
            HarnessId::Antigravity,
            &[".gemini/config", ".gemini/antigravity-cli"],
        ),
    ];
    let mut found = Vec::new();
    for (id, markers) in checks {
        if markers.iter().any(|rel| home.join(rel).exists()) {
            found.push(*id);
        }
    }
    found
}

/// Returns `true` when `harness` also discovers skills from `~/.agents/skills` (Codex root).
#[must_use]
pub const fn overlaps_agents_root(harness: HarnessId) -> bool {
    matches!(harness, HarnessId::Cursor | HarnessId::Mcode)
}

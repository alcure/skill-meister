//! Canonical domain model for Skill Meister artifacts, provenance, sync, and telemetry.

use std::fmt;
use std::str::FromStr;

use jiff::Timestamp;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::CoreError;

/// Supported artifact types in the unified Skill Meister catalog.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ArtifactKind {
    /// Directory-bundle skill (`SKILL.md` plus optional scripts/references/assets).
    Skill,
    /// Rule markdown document.
    Rule,
    /// Subagent definition markdown document.
    Agent,
    /// Lifecycle or pre/post hook file.
    Hook,
    /// Harness extension file (e.g., TypeScript extension).
    Extension,
    /// Executable command script installed into `~/.local/bin`.
    Command,
    /// Harness plugin directory bundle.
    Plugin,
    /// Harness configuration file (e.g., `AGENTS.md`, `roles.json`).
    Config,
    /// Context file injected conditionally by an extension or gate.
    ConditionalContext,
    /// Arbitrary user file installed relative to home directory.
    File,
}

impl ArtifactKind {
    /// All artifact kinds in deterministic order.
    pub const ALL: &'static [Self] = &[
        Self::Skill,
        Self::Rule,
        Self::Agent,
        Self::Hook,
        Self::Extension,
        Self::Command,
        Self::Plugin,
        Self::Config,
        Self::ConditionalContext,
        Self::File,
    ];

    /// Canonical snake_case identifier used in paths, SQLite, URLs, and TOML.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Skill => "skill",
            Self::Rule => "rule",
            Self::Agent => "agent",
            Self::Hook => "hook",
            Self::Extension => "extension",
            Self::Command => "command",
            Self::Plugin => "plugin",
            Self::Config => "config",
            Self::ConditionalContext => "conditional_context",
            Self::File => "file",
        }
    }
}

impl fmt::Display for ArtifactKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for ArtifactKind {
    type Err = CoreError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s.trim().to_ascii_lowercase().as_str() {
            "skill" | "skills" => Ok(Self::Skill),
            "rule" | "rules" => Ok(Self::Rule),
            "agent" | "agents" => Ok(Self::Agent),
            "hook" | "hooks" => Ok(Self::Hook),
            "extension" | "extensions" => Ok(Self::Extension),
            "command" | "commands" => Ok(Self::Command),
            "plugin" | "plugins" => Ok(Self::Plugin),
            "config" | "config_file" | "config_files" => Ok(Self::Config),
            "conditional_context" | "conditional-context" => Ok(Self::ConditionalContext),
            "file" | "user_file" | "user_files" => Ok(Self::File),
            other => Err(CoreError::UnknownKind(other.to_owned())),
        }
    }
}

/// Supported coding-agent harnesses across Linux, macOS, and Windows.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HarnessId {
    /// Oh My Pi (`omp`).
    Omp,
    /// OpenAI Codex CLI (`~/.agents/skills`).
    Codex,
    /// Anthropic Claude Code (`~/.claude/skills`).
    Claude,
    /// xAI Grok Build CLI (`~/.grok/skills`).
    Grok,
    /// Cursor IDE / Agent CLI (`~/.cursor/skills`).
    Cursor,
    /// MiniMax Code (`~/.minimax/skills`).
    Mcode,
    /// Nous Hermes Agent (`~/.hermes/skills`).
    Hermes,
    /// Pi Coding Agent (`~/.pi/agent/skills`).
    Pi,
    /// OpenCode V1/V2 (`~/.config/opencode/skills`).
    Opencode,
    /// Google Antigravity App/IDE & CLI (`~/.gemini/config/skills` and `~/.gemini/antigravity-cli/skills`).
    Antigravity,
}

impl HarnessId {
    /// All 10 supported harnesses in canonical order.
    pub const ALL: &'static [Self] = &[
        Self::Omp,
        Self::Codex,
        Self::Claude,
        Self::Grok,
        Self::Cursor,
        Self::Mcode,
        Self::Hermes,
        Self::Pi,
        Self::Opencode,
        Self::Antigravity,
    ];

    /// Canonical lowercase identifier.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Omp => "omp",
            Self::Codex => "codex",
            Self::Claude => "claude",
            Self::Grok => "grok",
            Self::Cursor => "cursor",
            Self::Mcode => "mcode",
            Self::Hermes => "hermes",
            Self::Pi => "pi",
            Self::Opencode => "opencode",
            Self::Antigravity => "antigravity",
        }
    }

    /// Human-readable display label.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Omp => "Oh My Pi",
            Self::Codex => "Codex",
            Self::Claude => "Claude Code",
            Self::Grok => "Grok",
            Self::Cursor => "Cursor",
            Self::Mcode => "MiniMax Code",
            Self::Hermes => "Hermes",
            Self::Pi => "Pi",
            Self::Opencode => "OpenCode",
            Self::Antigravity => "Antigravity",
        }
    }
}

impl fmt::Display for HarnessId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for HarnessId {
    type Err = CoreError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s.trim().to_ascii_lowercase().as_str() {
            "omp" | "oh-my-pi" => Ok(Self::Omp),
            "codex" => Ok(Self::Codex),
            "claude" | "claude-code" => Ok(Self::Claude),
            "grok" => Ok(Self::Grok),
            "cursor" => Ok(Self::Cursor),
            "mcode" | "minimax" | "minimax-code" => Ok(Self::Mcode),
            "hermes" => Ok(Self::Hermes),
            "pi" => Ok(Self::Pi),
            "opencode" => Ok(Self::Opencode),
            "antigravity" | "antigravity-cli" | "gemini" | "agy" => Ok(Self::Antigravity),
            other => Err(CoreError::UnknownHarness(other.to_owned())),
        }
    }
}

/// Target operating system filter for artifacts.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OsTarget {
    /// Linux hosts.
    Linux,
    /// macOS hosts.
    Macos,
    /// Windows hosts.
    Windows,
}

impl OsTarget {
    /// Returns the operating system target for the current binary.
    #[must_use]
    pub const fn current() -> Self {
        if cfg!(target_os = "macos") {
            Self::Macos
        } else if cfg!(target_os = "windows") {
            Self::Windows
        } else {
            Self::Linux
        }
    }

    /// Canonical string identifier.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Linux => "linux",
            Self::Macos => "macos",
            Self::Windows => "windows",
        }
    }
}

impl fmt::Display for OsTarget {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for OsTarget {
    type Err = CoreError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s.trim().to_ascii_lowercase().as_str() {
            "linux" => Ok(Self::Linux),
            "macos" | "darwin" | "mac" => Ok(Self::Macos),
            "windows" | "win" => Ok(Self::Windows),
            other => Err(CoreError::UnknownOs(other.to_owned())),
        }
    }
}

/// Visibility and redistribution boundary for an artifact.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Visibility {
    /// Private to the owner's vault; never exported to public repos.
    #[default]
    Private,
    /// Shared within an internal team.
    Team,
    /// Safe for public open-source sharing.
    Public,
}

impl Visibility {
    /// Canonical string representation.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Private => "private",
            Self::Team => "team",
            Self::Public => "public",
        }
    }
}

impl fmt::Display for Visibility {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Delivery strategy for skills to control prompt-token overhead.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SkillDelivery {
    /// Linked/copied into harness skill roots so it appears in the active prompt catalog.
    #[default]
    Native,
    /// Kept in the Vault and served on demand via CLI or MCP (`skill_read`) with zero prompt overhead.
    OnDemand,
}

impl SkillDelivery {
    /// Canonical string representation.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Native => "native",
            Self::OnDemand => "on_demand",
        }
    }
}

impl fmt::Display for SkillDelivery {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Provenance tracking for an artifact.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
#[expect(
    clippy::large_enum_variant,
    reason = "kept flat for readable Vault TOML metadata; ArtifactMeta is stored in Vecs"
)]
pub enum Origin {
    /// Created locally by the user.
    #[default]
    Local,
    /// Embedded mandatory bootstrap skill distributed with Skill Meister.
    Builtin,
    /// Imported from an existing `OMP-Skills` repository checkout.
    ImportedOmpSkills {
        /// Optional source git commit hash at import time.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        source_commit: Option<String>,
    },
    /// Imported from an external Git repository (e.g., GitHub).
    GitRepo {
        /// Canonical repository URL.
        url: String,
        /// Subdirectory path inside the repository, if any.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        subpath: Option<String>,
        /// Branch, tag, or ref requested.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        git_ref: Option<String>,
        /// Commit SHA currently installed in the Vault.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        commit_sha: Option<String>,
        /// Upstream version string (tag or frontmatter metadata).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        upstream_version: Option<String>,
        /// Detected license identifier or filename.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        license: Option<String>,
        /// Timestamp of last upstream check (RFC 3339).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        checked_at: Option<String>,
        /// Latest commit SHA discovered upstream, if newer.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        latest_commit_sha: Option<String>,
        /// Latest version string discovered upstream, if any.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        latest_version: Option<String>,
        /// True when the local bundle diverged from the imported upstream hash.
        #[serde(default)]
        modified_locally: bool,
        /// Hash of the upstream bundle at import time to detect local modifications.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        upstream_hash: Option<String>,
    },
}

impl Origin {
    /// Short label for tables, UI badges, and filters.
    #[must_use]
    pub const fn kind_label(&self) -> &'static str {
        match self {
            Self::Local => "local",
            Self::Builtin => "builtin",
            Self::ImportedOmpSkills { .. } => "omp-skills",
            Self::GitRepo { .. } => "git",
        }
    }

    /// True if an upstream update appears available.
    #[must_use]
    pub fn has_update(&self) -> bool {
        match self {
            Self::GitRepo {
                commit_sha: Some(cur),
                latest_commit_sha: Some(latest),
                ..
            } => cur != latest,
            _ => false,
        }
    }
}

/// Complete metadata stored in `.sm-meta.toml` and indexed in SQLite for each artifact.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ArtifactMeta {
    /// Unique identifier within its `kind` (kebab-case or normalized slug).
    pub id: String,
    /// Kind of artifact.
    pub kind: ArtifactKind,
    /// Display name (typically frontmatter `name` or filename).
    pub name: String,
    /// Short description used in prompt catalogs and search.
    #[serde(default)]
    pub description: String,
    /// Logical collection / component (e.g., `gerais`, `juridicas`, `ocr`, `rust`).
    #[serde(default = "default_collection")]
    pub collection: String,
    /// Free-form tags.
    #[serde(default)]
    pub tags: Vec<String>,
    /// Optional harness allowlist (`None` means all harnesses).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub clients: Option<Vec<HarnessId>>,
    /// Optional OS allowlist (`None` means all OS targets).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub os: Option<Vec<OsTarget>>,
    /// Delivery mode controlling prompt-token overhead.
    #[serde(default)]
    pub delivery: SkillDelivery,
    /// Whether this artifact is active and materialized into harness roots.
    #[serde(default = "default_true")]
    pub enabled: bool,
    /// Visibility/redistribution classification.
    #[serde(default)]
    pub visibility: Visibility,
    /// Detected or declared license.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub license: Option<String>,
    /// Provenance metadata.
    #[serde(default)]
    pub origin: Origin,
    /// Relative destination path for non-skill artifacts (relative to agent dir or home).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub destination: Option<String>,
    /// Optional gate scope tag (e.g., `document`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gate_scope: Option<String>,
    /// Whether this artifact participates in an optional conditional gate bundle.
    #[serde(default)]
    pub legal_gate: bool,
    /// Optional Windows-specific source path inside the bundle.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub windows_source: Option<String>,
    /// Optional Windows `.cmd` launcher path inside the bundle.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub windows_launcher: Option<String>,
    /// Optional plugin installedKey (e.g., `feature-dev@claude-plugins-official`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub installed_key: Option<String>,
    /// Optional group hint for OMP-style artifacts (`extensions`, `hooks`, `agents`, etc.).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub omp_group: Option<String>,
    /// Deterministic SHA-256 hash over bundle contents and file modes.
    #[serde(default)]
    pub content_hash: String,
    /// Monotonic revision counter for fast-forward sync & conflict detection.
    #[serde(default)]
    pub revision: u64,
    /// Revision from which the current local edit descended.
    #[serde(default)]
    pub base_revision: u64,
    /// Last modification timestamp (RFC 3339 UTC).
    #[serde(default = "now_rfc3339")]
    pub updated_at: String,
    /// Machine name that produced the latest revision.
    #[serde(default)]
    pub updated_by_machine: String,
}

fn default_collection() -> String {
    "general".to_owned()
}

const fn default_true() -> bool {
    true
}

/// Logical user-defined group of skills that can be enabled, disabled, or switched together.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SkillGroup {
    /// Unique slug identifier.
    pub id: String,
    /// Human-readable group name.
    pub name: String,
    /// Short purpose description.
    #[serde(default)]
    pub description: String,
    /// Whether the group is currently enabled.
    #[serde(default = "default_true")]
    pub enabled: bool,
    /// Member skill IDs belonging to this group.
    #[serde(default)]
    pub members: Vec<String>,
    /// Last modification timestamp (RFC 3339 UTC).
    #[serde(default = "now_rfc3339")]
    pub updated_at: String,
}

/// Per-project skill activation profile synced across machines via the Vault.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProjectProfile {
    /// Unique slug identifier for this project profile.
    pub id: String,
    /// Human-readable project display name.
    pub name: String,
    /// Short description of the project stack or domain.
    #[serde(default)]
    pub description: String,
    /// Wildcard path patterns matched against working directories (e.g., `**/my-app`).
    #[serde(default)]
    pub path_patterns: Vec<String>,
    /// Privacy-preserving 16-hex-char project path hashes (`hash_project_path`).
    #[serde(default)]
    pub project_hashes: Vec<String>,
    /// Skill group IDs enabled natively inside this project.
    #[serde(default)]
    pub groups: Vec<String>,
    /// Additional individual skill IDs enabled natively inside this project.
    #[serde(default)]
    pub enable_skills: Vec<String>,
    /// Skill IDs excluded from project-local materialization.
    #[serde(default)]
    pub disable_skills: Vec<String>,
    /// Blocks external LLM prompt escalation for confidential or legal workspaces.
    #[serde(default)]
    pub sensitive: bool,
    /// Whether this profile is active for automatic matching.
    #[serde(default = "default_true")]
    pub enabled: bool,
    /// Soft-delete marker so deletions propagate cleanly during sync.
    #[serde(default)]
    pub deleted: bool,
    /// Last modification timestamp (RFC 3339 UTC).
    #[serde(default = "now_rfc3339")]
    pub updated_at: String,
}

/// Execution backend used by the Judge/Curator subsystem.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum JudgeBackend {
    /// Invoke a local coding-agent harness over ACP JSON-RPC stdio.
    #[default]
    Acp,
    /// Call an OpenAI-compatible HTTP endpoint (e.g., OpenRouter) using an owner-only key file.
    Http,
    /// Disable LLM Judge calls completely (keeps local FTS5 BM25 fast routing available).
    Disabled,
}

impl JudgeBackend {
    /// Canonical lowercase string identifier.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Acp => "acp",
            Self::Http => "http",
            Self::Disabled => "disabled",
        }
    }
}

impl fmt::Display for JudgeBackend {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for JudgeBackend {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s.trim().to_ascii_lowercase().as_str() {
            "acp" => Ok(Self::Acp),
            "http" | "api" | "openrouter" => Ok(Self::Http),
            "disabled" | "off" | "none" => Ok(Self::Disabled),
            other => Err(format!(
                "unsupported judge backend '{other}'; expected acp, http, or disabled"
            )),
        }
    }
}

/// Prompt-time routing mode executed inside `UserPromptSubmit` hooks.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PromptJudgeMode {
    /// Local SQLite FTS5 BM25 ranking only (<5 ms, 0 tokens, zero network).
    #[default]
    FastOnly,
    /// BM25 first, escalating ambiguous non-sensitive prompts to ACP/HTTP within a strict timeout.
    Hybrid,
    /// Disable prompt-time skill suggestions completely.
    Off,
}

impl PromptJudgeMode {
    /// Canonical lowercase string identifier.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::FastOnly => "fast_only",
            Self::Hybrid => "hybrid",
            Self::Off => "off",
        }
    }
}

impl fmt::Display for PromptJudgeMode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for PromptJudgeMode {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s.trim().to_ascii_lowercase().as_str() {
            "fast_only" | "fast-only" | "fast" | "bm25" => Ok(Self::FastOnly),
            "hybrid" => Ok(Self::Hybrid),
            "off" | "disabled" | "none" => Ok(Self::Off),
            other => Err(format!(
                "unsupported prompt judge mode '{other}'; expected fast_only, hybrid, or off"
            )),
        }
    }
}

/// Vault-synced configuration for the Curator and Prompt Judge.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct JudgeConfig {
    /// Backend selected for LLM curation and optional hybrid prompt escalation.
    #[serde(default)]
    pub backend: JudgeBackend,
    /// Harness command name or path used for the ACP backend.
    #[serde(default = "default_acp_harness")]
    pub acp_harness: String,
    /// Optional explicit CLI arguments passed when spawning the ACP harness.
    #[serde(default)]
    pub acp_args: Vec<String>,
    /// Base URL for OpenAI-compatible HTTP endpoints.
    #[serde(default = "default_http_base_url")]
    pub http_base_url: String,
    /// Primary model identifier (configured by user; empty by default).
    #[serde(default)]
    pub model: String,
    /// Ordered fallback model identifiers tried if the primary model fails.
    #[serde(default)]
    pub fallback_models: Vec<String>,
    /// Strategy used on `UserPromptSubmit`.
    #[serde(default)]
    pub prompt_mode: PromptJudgeMode,
    /// Maximum number of on-demand skills suggested per prompt.
    #[serde(default = "default_max_prompt_suggestions")]
    pub max_prompt_suggestions: usize,
    /// Timeout in milliseconds for optional hybrid prompt escalation.
    #[serde(default = "default_hybrid_timeout_ms")]
    pub hybrid_timeout_ms: u64,
    /// Allow proposing project profiles automatically from structural repo markers.
    #[serde(default = "default_true")]
    pub auto_detect_projects: bool,
    /// Allow Curator plans to propose concise `SKILL.md` frontmatter `description` rewrites.
    #[serde(default = "default_true")]
    pub allow_description_edits: bool,
    /// Skill group IDs protected as always-global and native.
    #[serde(default)]
    pub pinned_global_groups: Vec<String>,
    /// Individual skill IDs protected as always-global and native.
    #[serde(default)]
    pub pinned_global_skills: Vec<String>,
    /// Last modification timestamp (RFC 3339 UTC); empty until explicitly configured.
    #[serde(default)]
    pub updated_at: String,
}

impl Default for JudgeConfig {
    fn default() -> Self {
        Self {
            backend: JudgeBackend::Acp,
            acp_harness: default_acp_harness(),
            acp_args: Vec::new(),
            http_base_url: default_http_base_url(),
            model: String::new(),
            fallback_models: Vec::new(),
            prompt_mode: PromptJudgeMode::FastOnly,
            max_prompt_suggestions: default_max_prompt_suggestions(),
            hybrid_timeout_ms: default_hybrid_timeout_ms(),
            auto_detect_projects: true,
            allow_description_edits: true,
            pinned_global_groups: Vec::new(),
            pinned_global_skills: Vec::new(),
            updated_at: String::new(),
        }
    }
}

fn default_acp_harness() -> String {
    "omp".to_owned()
}

fn default_http_base_url() -> String {
    "https://openrouter.ai/api/v1".to_owned()
}

const fn default_max_prompt_suggestions() -> usize {
    3
}

const fn default_hybrid_timeout_ms() -> u64 {
    2500
}

/// Kind of change proposed inside a reviewable [`JudgePlan`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum JudgeActionKind {
    /// Switch a skill between `native` and `on_demand` delivery.
    SetDelivery,
    /// Enable or disable a skill globally.
    SetEnabled,
    /// Create a new logical skill group.
    CreateGroup,
    /// Update members or metadata of an existing skill group.
    UpdateGroup,
    /// Create or update a per-project profile.
    UpsertProject,
    /// Rewrite a skill's concise `description` frontmatter field.
    EditDescription,
}

impl JudgeActionKind {
    /// Canonical lowercase string identifier.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::SetDelivery => "set_delivery",
            Self::SetEnabled => "set_enabled",
            Self::CreateGroup => "create_group",
            Self::UpdateGroup => "update_group",
            Self::UpsertProject => "upsert_project",
            Self::EditDescription => "edit_description",
        }
    }
}

impl fmt::Display for JudgeActionKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Single reviewable action proposed by the Curator or project auto-detector.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct JudgePlanAction {
    /// Zero-based index inside the parent plan.
    pub index: usize,
    /// Action category.
    pub kind: JudgeActionKind,
    /// Target skill, group, or project ID.
    pub target_id: String,
    /// Concise human-readable description of the change.
    pub summary: String,
    /// Explanation of why this action is recommended.
    #[serde(default)]
    pub reason: String,
    /// Structured payload applied when accepted.
    pub payload: serde_json::Value,
    /// Whether this item is selected for application by default.
    #[serde(default = "default_true")]
    pub selected: bool,
    /// Whether this item has already been applied to the Vault.
    #[serde(default)]
    pub applied: bool,
}

/// Reviewable curation or project-detection plan produced by the Judge.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct JudgePlan {
    /// Unique plan UUID.
    pub id: String,
    /// Scope (`curate` or `project_auto`).
    pub scope: String,
    /// Lifecycle status (`pending_review`, `applied`, `partially_applied`, `dismissed`).
    pub status: String,
    /// Backend that generated the plan (`acp`, `http`, or `local_heuristic`).
    pub backend_used: String,
    /// Model identifier that generated the plan (empty for local heuristics).
    pub model_used: String,
    /// High-level summary of the plan.
    pub summary: String,
    /// Proposed actions.
    #[serde(default)]
    pub actions: Vec<JudgePlanAction>,
    /// Creation timestamp (RFC 3339 UTC).
    pub created_at: String,
    /// Application timestamp (RFC 3339 UTC), if applied.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub applied_at: Option<String>,
    /// Vault Git HEAD commit SHA captured before applying actions for rollback.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub git_commit_before: Option<String>,
}

/// Queued Judge job executed remotely by an online daemon with local ACP access.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct JudgeJob {
    /// Unique job UUID.
    pub id: String,
    /// Job category (`curate`, `project_auto`, or `discover_models`).
    pub job_type: String,
    /// Status (`pending`, `claimed`, `completed`, or `failed`).
    pub status: String,
    /// Optional JSON payload for job parameters.
    #[serde(default)]
    pub payload_json: String,
    /// Machine name that claimed the job.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub claimed_by: Option<String>,
    /// Resulting plan ID when the job produced a [`JudgePlan`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub result_plan_id: Option<String>,
    /// Error description if execution failed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    /// Creation timestamp (RFC 3339 UTC).
    pub created_at: String,
    /// Last status change timestamp (RFC 3339 UTC).
    pub updated_at: String,
}

/// Cached list of models discovered from an ACP harness or HTTP endpoint.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DiscoveredModels {
    /// Harness identifier or `"http"`.
    pub harness: String,
    /// Machine that performed discovery.
    pub machine_name: String,
    /// Discovered model identifiers.
    pub models: Vec<String>,
    /// Discovery timestamp (RFC 3339 UTC).
    pub updated_at: String,
}

/// Recommended lifecycle action surfaced by the cleanup advisor.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RecommendationAction {
    /// Move from native catalog to on-demand to save prompt tokens while keeping it searchable.
    SwitchOnDemand,
    /// Disable the skill across harnesses while keeping it safely in the Vault.
    Disable,
    /// Candidate for removal after being disabled and unused.
    ConsiderRemove,
}

impl RecommendationAction {
    /// Canonical string identifier.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::SwitchOnDemand => "switch_on_demand",
            Self::Disable => "disable",
            Self::ConsiderRemove => "consider_remove",
        }
    }
}

/// Explainable cleanup suggestion generated from real usage and outcome telemetry.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SkillRecommendation {
    /// Skill identifier.
    pub skill_id: String,
    /// Suggested action.
    pub action: RecommendationAction,
    /// Concise human explanation.
    pub reason: String,
    /// Total observed usage events.
    pub use_count: u64,
    /// Last observed usage timestamp, if any.
    pub last_use: Option<String>,
    /// Estimated prompt-catalog tokens per turn.
    pub catalog_tokens: u64,
    /// Prompt tokens reclaimed immediately if applied.
    pub reclaimable_tokens: u64,
    /// Collection name.
    pub collection: String,
}

/// Returns the current UTC timestamp formatted as RFC 3339 seconds.
#[must_use]
pub fn now_rfc3339() -> String {
    Timestamp::now().to_string()
}

impl ArtifactMeta {
    /// Composite key `<kind>:<id>`.
    #[must_use]
    pub fn composite_key(&self) -> String {
        format!("{}:{}", self.kind.as_str(), self.id)
    }

    /// True if the artifact targets the supplied harness.
    #[must_use]
    pub fn allows_harness(&self, harness: HarnessId) -> bool {
        match &self.clients {
            Some(list) => list.contains(&harness),
            None => true,
        }
    }

    /// True if the artifact targets the supplied operating system.
    #[must_use]
    pub fn allows_os(&self, os: OsTarget) -> bool {
        match &self.os {
            Some(list) => list.contains(&os),
            None => true,
        }
    }
}

/// Tombstone marking a retired artifact so sync and materializers archive it cleanly.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Tombstone {
    /// Artifact ID that was retired.
    pub id: String,
    /// Artifact kind.
    pub kind: ArtifactKind,
    /// Optional destination path (for retired non-skill files).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub destination: Option<String>,
    /// RFC 3339 UTC timestamp when retired.
    #[serde(default = "now_rfc3339")]
    pub retired_at: String,
    /// Human-readable reason.
    #[serde(default)]
    pub reason: String,
    /// Whether this retired artifact was part of a gate bundle.
    #[serde(default)]
    pub legal_gate: bool,
}

/// Origin of a recorded skill usage event.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum UsageSource {
    /// Captured passively by a 0-token harness hook or extension.
    Hook,
    /// Recovered read-only from historical local transcripts.
    TranscriptBackfill,
    /// Served on demand through the optional MCP `skill_read` tool.
    McpRead,
    /// Read directly via `skill-meister` CLI/TUI.
    Cli,
}

impl UsageSource {
    /// Canonical string representation.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Hook => "hook",
            Self::TranscriptBackfill => "transcript_backfill",
            Self::McpRead => "mcp_read",
            Self::Cli => "cli",
        }
    }
}

/// Metadata-only skill usage event (never stores prompts, documents, or raw paths by default).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UsageEvent {
    /// Deterministic idempotency key so retries/backfills never double-count.
    pub ingest_key: String,
    /// Event timestamp (RFC 3339 UTC).
    pub ts: String,
    /// Referenced skill/artifact ID.
    pub skill_id: String,
    /// Artifact kind (typically `skill`).
    #[serde(default = "default_skill_kind")]
    pub artifact_kind: ArtifactKind,
    /// Content hash observed when the skill was used, if known.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub skill_hash: Option<String>,
    /// Version observed when the skill was used, if known.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub skill_version: Option<String>,
    /// Harness that accessed the skill.
    pub harness: HarnessId,
    /// Unique machine UUID/identifier.
    pub machine_id: String,
    /// Friendly machine label (e.g., `omarchy`, `mac-mini`).
    pub machine_name: String,
    /// Truncated SHA-256 hash of project cwd (never raw path by default).
    pub project_hash: String,
    /// Optional user-approved alias for the project hash.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub project_alias: Option<String>,
    /// Capture mechanism.
    pub source: UsageSource,
    /// Optional truncated hash of session identifier.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub session_hash: Option<String>,
}

fn default_skill_kind() -> ArtifactKind {
    ArtifactKind::Skill
}

/// Outcome verdict matching `OMP-Skills/Scripts/telemetria.py`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OutcomeResult {
    /// Accepted on first pass or final check.
    Aceito,
    /// Required rework rounds.
    Retrabalho,
    /// Reverted after landing.
    Revertido,
    /// Abandoned before finishing.
    Abandonado,
    /// Blocked by external dependency or gate.
    Bloqueado,
}

impl OutcomeResult {
    /// Canonical string matching `telemetria.py`.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Aceito => "aceito",
            Self::Retrabalho => "retrabalho",
            Self::Revertido => "revertido",
            Self::Abandonado => "abandonado",
            Self::Bloqueado => "bloqueado",
        }
    }
}

impl FromStr for OutcomeResult {
    type Err = CoreError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s.trim().to_ascii_lowercase().as_str() {
            "aceito" | "accepted" => Ok(Self::Aceito),
            "retrabalho" | "rework" => Ok(Self::Retrabalho),
            "revertido" | "reverted" => Ok(Self::Revertido),
            "abandonado" | "abandoned" => Ok(Self::Abandonado),
            "bloqueado" | "blocked" => Ok(Self::Bloqueado),
            other => Err(CoreError::UnknownOutcome(other.to_owned())),
        }
    }
}

/// Outcome telemetry record (metadata-only, compatible with `telemetria.py`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OutcomeRecord {
    /// Deterministic idempotency key.
    pub ingest_key: String,
    /// Timestamp (RFC 3339 UTC).
    pub ts: String,
    /// Skill identifier.
    pub skill: String,
    /// Harness identifier string (allows legacy/custom values from old JSONL).
    pub harness: String,
    /// Outcome verdict.
    pub resultado: OutcomeResult,
    /// Number of rounds executed, if recorded.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rodadas: Option<i64>,
    /// Verification command/assertion summary (truncated to 200 chars).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub checagem: Option<String>,
    /// Duration in seconds, if recorded.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub duracao_s: Option<i64>,
    /// Executor model family label (e.g., `claude`, `gpt`, `gemini`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub modelo_familia: Option<String>,
    /// Hash of task description (never raw prompt text).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tarefa_hash: Option<String>,
    /// Byte length of task description.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tarefa_bytes: Option<i64>,
    /// Machine label.
    #[serde(default)]
    pub machine_name: String,
}

/// Verdict closing a tracked experiment.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ExperimentVerdict {
    /// Experiment killed at or before deadline.
    Matou,
    /// Experiment kept.
    Manteve,
    /// Experiment deadline extended.
    Estendeu,
}

impl ExperimentVerdict {
    /// Canonical string matching `telemetria.py`.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Matou => "matou",
            Self::Manteve => "manteve",
            Self::Estendeu => "estendeu",
        }
    }
}

impl FromStr for ExperimentVerdict {
    type Err = CoreError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s.trim().to_ascii_lowercase().as_str() {
            "matou" | "killed" => Ok(Self::Matou),
            "manteve" | "kept" => Ok(Self::Manteve),
            "estendeu" | "extended" => Ok(Self::Estendeu),
            other => Err(CoreError::UnknownVerdict(other.to_owned())),
        }
    }
}

/// Experiment declaration or verdict record (parity with `telemetria.py`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExperimentRecord {
    /// Deterministic idempotency key.
    pub ingest_key: String,
    /// Timestamp (RFC 3339 UTC).
    pub ts: String,
    /// Experiment identifier.
    pub id: String,
    /// Metric being tracked (present on declaration).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub metrica: Option<String>,
    /// Success threshold (present on declaration).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub limiar: Option<String>,
    /// Deadline date `YYYY-MM-DD` (present on declaration).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub prazo: Option<String>,
    /// Verdict (present on closure).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub veredito: Option<ExperimentVerdict>,
    /// Verdict date `YYYY-MM-DD`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub data_veredito: Option<String>,
}

/// Kind of sync conflict stored in the conflict queue.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ConflictKind {
    /// Both local and remote edited the same artifact from the same base revision.
    SyncDivergence,
    /// An untracked or locally modified artifact was discovered inside a harness root.
    HarnessDrift,
}

/// Stored sync conflict or drift item awaiting explicit human resolution.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ConflictRecord {
    /// Unique conflict ID.
    pub id: String,
    /// Conflict category.
    pub conflict_kind: ConflictKind,
    /// Artifact ID.
    pub artifact_id: String,
    /// Artifact kind.
    pub artifact_kind: ArtifactKind,
    /// Local content hash (or harness path hash).
    pub local_hash: String,
    /// Remote content hash (empty for untracked drift).
    pub remote_hash: String,
    /// Unified diff snippet for inspection.
    pub diff_text: String,
    /// Optional local bundle payload (tar.gz base64) captured at conflict time.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub local_payload_b64: Option<String>,
    /// Optional remote bundle payload (tar.gz base64) captured at conflict time.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub remote_payload_b64: Option<String>,
    /// Optional source path (for drift items).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_path: Option<String>,
    /// Optional harness where drift occurred.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub harness: Option<HarnessId>,
    /// Creation timestamp (RFC 3339).
    pub created_at: String,
    /// Status (`open`, `resolved_local`, `resolved_remote`, `imported`, `dismissed`).
    pub status: String,
}

/// Category of harness drift detected during `doctor` / `scan_drift`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DriftKind {
    /// Expected managed artifact is missing from harness root.
    Missing,
    /// Managed symlink is broken.
    BrokenLink,
    /// Managed symlink or copy points elsewhere or has modified bytes.
    Modified,
    /// Unmanaged directory/skill was found inside a harness root.
    Untracked,
}

/// Drift finding for a single harness target.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DriftEntry {
    /// Harness identifier.
    pub harness: HarnessId,
    /// Artifact slug/name.
    pub name: String,
    /// Artifact kind.
    pub kind: ArtifactKind,
    /// Drift classification.
    pub drift_kind: DriftKind,
    /// Target filesystem path on this machine.
    pub target_path: String,
    /// Brief human-readable detail.
    pub detail: String,
}

/// Connected client machine status tracked by the server.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MachineInfo {
    /// Persistent machine UUID.
    pub machine_id: String,
    /// Friendly label (e.g., `omarchy`, `mac-mini`).
    pub machine_name: String,
    /// Operating system target.
    pub os: OsTarget,
    /// Harnesses detected on this machine.
    #[serde(default)]
    pub harnesses: Vec<HarnessId>,
    /// Latest catalog revision reported by this machine.
    #[serde(default)]
    pub catalog_revision: u64,
    /// Last heartbeat/sync timestamp (RFC 3339).
    pub last_seen_at: String,
    /// Binary version string.
    #[serde(default)]
    pub version: String,
}

/// Validates a slug (`a-z`, `0-9`, `-`, `_`, `.` not leading/trailing, no path traversal).
#[must_use]
pub fn is_valid_slug(slug: &str) -> bool {
    if slug.is_empty() || slug.len() > 128 || slug.starts_with('.') || slug.contains("..") {
        return false;
    }
    slug.bytes()
        .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || matches!(b, b'-' | b'_' | b'.'))
}

/// Computes a lowercase hex SHA-256 hash truncated to `hex_len` characters.
#[must_use]
pub fn short_sha256(input: &str, hex_len: usize) -> String {
    let digest = Sha256::digest(input.as_bytes());
    let encoded = hex::encode(digest);
    encoded.chars().take(hex_len).collect()
}

/// Hashes a project working directory path into a privacy-preserving 16-hex-char identifier.
#[must_use]
pub fn hash_project_path(cwd: &str) -> String {
    let normalized = cwd.trim().replace('\\', "/");
    let trimmed = normalized.trim_end_matches('/');
    short_sha256(trimmed, 16)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn harness_aliases_parse() {
        assert_eq!("minimax".parse::<HarnessId>().unwrap(), HarnessId::Mcode);
        assert_eq!("agy".parse::<HarnessId>().unwrap(), HarnessId::Antigravity);
        assert_eq!(
            "claude-code".parse::<HarnessId>().unwrap(),
            HarnessId::Claude
        );
        assert_eq!("omp".parse::<HarnessId>().unwrap(), HarnessId::Omp);
    }

    #[test]
    fn slug_validation_rejects_traversal() {
        assert!(is_valid_slug("rust-best-practices"));
        assert!(is_valid_slug("agents.md"));
        assert!(!is_valid_slug("../etc"));
        assert!(!is_valid_slug(".hidden"));
        assert!(!is_valid_slug("Upper"));
        assert!(!is_valid_slug(""));
    }

    #[test]
    fn project_hash_normalizes_slashes_and_never_leaks_path() {
        let a = hash_project_path("/home/user/secret-client-case/");
        let b = hash_project_path("/home/user/secret-client-case");
        assert_eq!(a, b);
        assert_eq!(a.len(), 16);
        assert!(!a.contains("secret"));
    }
}

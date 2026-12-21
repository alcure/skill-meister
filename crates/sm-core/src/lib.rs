//! Core domain types, frontmatter parser, token estimator, config, and i18n for Skill Meister.

pub mod builtin;
pub mod config;
pub mod error;
pub mod frontmatter;
pub mod i18n;
pub mod model;
pub mod tokens;

pub use config::{AppConfig, PrivacyConfig, ServerConfig, SyncConfig};
pub use error::CoreError;
pub use i18n::{I18n, Lang};
pub use model::{
    ArtifactKind, ArtifactMeta, ConflictKind, ConflictRecord, DiscoveredModels, DriftEntry,
    DriftKind, ExperimentRecord, ExperimentVerdict, HarnessId, JudgeActionKind, JudgeBackend,
    JudgeConfig, JudgeJob, JudgePlan, JudgePlanAction, MachineInfo, Origin, OsTarget,
    OutcomeRecord, OutcomeResult, ProjectProfile, PromptJudgeMode, RecommendationAction,
    SkillDelivery, SkillGroup, SkillRecommendation, Tombstone, UsageEvent, UsageSource, Visibility,
    hash_project_path, is_valid_slug, short_sha256,
};
pub use tokens::TokenEstimate;

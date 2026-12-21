//! Derived SQLite index, FTS5 search, telemetry rollups, conflicts, machines, and token auth.

pub mod error;
pub mod store;

pub use error::StoreError;
pub use store::{
    ApiTokenInfo, ArtifactFilter, ArtifactRow, DashboardStats, ExperimentSummary, HarnessBudgetRow,
    OutcomeSkillSummary, OutcomeSummary, PromptMatch, SkillUsageSummary, Store, UsageByHarnessRow,
};

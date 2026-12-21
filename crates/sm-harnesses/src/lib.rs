//! 10-harness adapters, cross-OS materializer, drift scanner, 0-token hooks, spool, and transcript backfill.

pub mod backfill;
pub mod error;
pub mod hooks;
pub mod materialize;
pub mod paths;
pub mod project;
pub mod spool;

pub use backfill::{BackfillReport, backfill_transcripts, import_legacy_telemetria};
pub use error::HarnessError;
pub use hooks::{
    HookInstallEntry, format_prompt_hook_output, install_hooks, parse_hook_payload,
    record_hook_event_to_spool,
};
pub use materialize::{
    ApplyPlan, ApplyReport, PlannedOp, apply_plan, build_apply_plan, scan_drift,
};
pub use paths::{detect_installed_harnesses, skill_roots_for_harness};
pub use project::{
    ProjectApplyReport, apply_project_profile, clean_project_profile, ensure_git_info_exclude,
    project_skill_roots,
};
pub use spool::{read_spool_batch, remove_spool_files, write_spool_event};

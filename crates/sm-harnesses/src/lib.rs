//! 10-harness adapters, cross-OS materializer, drift scanner, 0-token hooks, spool, and transcript backfill.

pub mod backfill;
pub mod error;
pub mod hooks;
pub mod materialize;
pub mod paths;
pub mod spool;

pub use backfill::{BackfillReport, backfill_transcripts, import_legacy_telemetria};
pub use error::HarnessError;
pub use hooks::{HookInstallEntry, install_hooks, parse_hook_payload, record_hook_event_to_spool};
pub use materialize::{
    ApplyPlan, ApplyReport, PlannedOp, apply_plan, build_apply_plan, scan_drift,
};
pub use paths::{detect_installed_harnesses, skill_roots_for_harness};
pub use spool::{read_spool_batch, remove_spool_files, write_spool_event};

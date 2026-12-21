//! Bidirectional Vault sync protocol, conflict engine, spool drainer, and OS service installer.

pub mod client;
pub mod error;
pub mod protocol;
pub mod service;

pub use client::{
    RemoteStatusBundle, SyncClient, drain_spool_to_local, resolve_conflict, sync_vault_with_server,
};
pub use error::SyncError;
pub use protocol::{
    ArtifactKey, EventsBatchRequest, ManifestEntry, OutcomesBatchRequest, PullRequest,
    PullResponse, PushBundle, PushRequest, PushResponse, SyncManifest, SyncReport,
    apply_server_push, build_manifest,
};
pub use service::{
    ServiceAction, ServiceStatus, install_service, service_status, uninstall_service,
};

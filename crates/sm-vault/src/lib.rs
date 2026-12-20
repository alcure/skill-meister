//! Private Vault storage, internal Git history, tar.gz bundling, OMP-Skills import, and GitHub upstream sync.

pub mod error;
pub mod github;
pub mod omp_import;
pub mod vault;

pub use error::VaultError;
pub use github::{
    DiscoveredSkill, GitHubSpec, UpstreamCheckResult, check_upstream, discover_github_skills,
    import_github_repo,
};
pub use omp_import::{OmpImportReport, import_omp_skills};
pub use vault::{
    GitRevision, Vault, VaultManifest, compute_bundle_hash, is_ignored_rel_path,
    pack_bundle_tar_gz, read_bundle_text_summary, unpack_bundle_tar_gz,
};

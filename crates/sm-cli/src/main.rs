//! Single-binary CLI entrypoint for Skill Meister by Alcure.

use std::io::{self, BufRead, Read, Write};
use std::path::PathBuf;
use std::process::Command;
use std::sync::Arc;
use std::time::Duration;

use anyhow::{Context, Result};
use clap::{CommandFactory, Parser, Subcommand};
use clap_complete::Shell;
use sm_core::config::{AppConfig, default_config_path};
use sm_core::i18n::{I18n, Lang};
use sm_core::model::{
    ArtifactKind, ExperimentRecord, ExperimentVerdict, HarnessId, Origin, OutcomeRecord,
    OutcomeResult, SkillDelivery, Visibility, now_rfc3339, short_sha256,
};
use sm_harnesses::{
    apply_plan, backfill_transcripts, build_apply_plan, detect_installed_harnesses,
    import_legacy_telemetria, install_hooks, record_hook_event_to_spool, scan_drift,
};
use sm_mcp::{McpServer, install_mcp_config};
use sm_store::{ArtifactFilter, Store};
use sm_sync::{
    SyncClient, drain_spool_to_local, install_service, resolve_conflict, service_status,
    sync_vault_with_server, uninstall_service,
};
use sm_vault::{GitHubSpec, Vault, check_upstream, import_github_repo, import_omp_skills};
use sm_web::{AppState, build_router};
use tracing::info;

#[derive(Debug, Parser)]
#[command(
    name = "skill-meister",
    version,
    about = "Skill Meister by Alcure — cross-harness skill catalog, sync, and 0-token usage monitor"
)]
struct Cli {
    /// Override config TOML path.
    #[arg(long, global = true)]
    config: Option<PathBuf>,
    /// Override UI/CLI language (`en` or `pt-BR`).
    #[arg(long, global = true)]
    lang: Option<Lang>,
    /// Emit machine-readable JSON where supported.
    #[arg(long, global = true)]
    json: bool,
    #[command(subcommand)]
    cmd: Cmd,
}

#[derive(Debug, Subcommand)]
enum Cmd {
    /// Initialize local config, private Vault, SQLite index, and built-in bootstrap skill.
    Init {
        /// Optional remote server URL (e.g., https://host.ts.net:8445).
        #[arg(long)]
        server_url: Option<String>,
        /// Optional friendly machine name.
        #[arg(long)]
        machine_name: Option<String>,
    },
    /// Run the embedded HTTP server (Web UI + Sync API + Telemetry + optional /mcp).
    Serve {
        /// Listen address (default from config, 127.0.0.1:49400).
        #[arg(long)]
        bind: Option<String>,
        /// Enable Streamable HTTP /mcp endpoint (Bearer-protected).
        #[arg(long)]
        enable_mcp: bool,
    },
    /// Run the local background daemon (spool drain + sync + Vault watch + drift audit).
    Daemon,
    /// Drain spooled usage events and run one bidirectional sync cycle with the remote server.
    Sync {
        /// Also re-apply managed harness links after pulling updates.
        #[arg(long)]
        apply: bool,
    },
    /// Materialize Vault artifacts into detected harness roots (dry-run by default unless --apply).
    Apply {
        /// Preview planned operations without touching disk.
        #[arg(long)]
        dry_run: bool,
        /// Optional comma-separated harness subset.
        #[arg(long)]
        harnesses: Option<String>,
        /// Optional OMP agent directory override.
        #[arg(long)]
        agent_dir: Option<PathBuf>,
    },
    /// Audit harness roots, drift, Vault health, spool backlog, and service status.
    Doctor,
    /// Import artifacts from OMP-Skills or an external GitHub repository.
    Import {
        #[command(subcommand)]
        source: ImportSource,
    },
    /// Search and list artifacts in the Vault.
    List {
        /// Full-text search query.
        #[arg(long, short)]
        query: Option<String>,
        /// Filter by artifact kind.
        #[arg(long)]
        kind: Option<ArtifactKind>,
        /// Filter by delivery mode (`native` or `on_demand`).
        #[arg(long)]
        delivery: Option<String>,
    },
    /// Print a skill's SKILL.md (or bundled file) for on-demand loading.
    Read {
        /// Artifact slug.
        id: String,
        /// Artifact kind.
        #[arg(long, default_value = "skill")]
        kind: ArtifactKind,
        /// Relative file path inside the bundle.
        #[arg(long, default_value = "SKILL.md")]
        file: String,
    },
    /// Open an artifact file in $EDITOR, commit to Vault Git, and reindex.
    Edit {
        /// Artifact slug.
        id: String,
        /// Artifact kind.
        #[arg(long, default_value = "skill")]
        kind: ArtifactKind,
        /// Relative file path inside the bundle.
        #[arg(long, default_value = "SKILL.md")]
        file: String,
    },
    /// Switch a skill between `native` and `on_demand` delivery to save prompt tokens.
    SetDelivery {
        /// Skill slug.
        id: String,
        /// Target mode (`native` or `on_demand`).
        mode: String,
    },
    /// Enable an artifact across target harnesses.
    Enable {
        /// Artifact slug.
        id: String,
        /// Artifact kind.
        #[arg(long, default_value = "skill")]
        kind: ArtifactKind,
    },
    /// Disable an artifact across harnesses while keeping it safely in the Vault.
    Disable {
        /// Artifact slug.
        id: String,
        /// Artifact kind.
        #[arg(long, default_value = "skill")]
        kind: ArtifactKind,
    },
    /// Retire and remove an artifact from the Vault (records a tombstone).
    Remove {
        /// Artifact slug.
        id: String,
        /// Artifact kind.
        #[arg(long, default_value = "skill")]
        kind: ArtifactKind,
        /// Optional reason recorded in the tombstone.
        #[arg(long, default_value = "removed via cli")]
        reason: String,
    },
    /// Show cleanup recommendations based on usage and outcome telemetry.
    Advisor {
        /// Idle threshold in days.
        #[arg(long, default_value_t = 30)]
        cold_days: u64,
        /// Automatically move all never-used native skills to on-demand.
        #[arg(long)]
        apply_on_demand: bool,
    },
    /// Manage logical skill groups (create, list, enable/disable, add/remove members).
    Group {
        #[command(subcommand)]
        action: GroupCmd,
    },
    /// Check GitHub/Git upstream commits for all imported external skills.
    CheckUpdates,
    /// Display usage stats, cold skills, and per-harness token budgets.
    Usage {
        /// Idle threshold in days for cold-skill detection.
        #[arg(long, default_value_t = 30)]
        cold_days: u64,
    },
    /// Record an outcome telemetry row (metadata only, parity with telemetria.py).
    Outcome {
        #[arg(long)]
        skill: String,
        #[arg(long)]
        harness: String,
        #[arg(long)]
        result: OutcomeResult,
        #[arg(long)]
        rounds: Option<i64>,
        #[arg(long)]
        check: Option<String>,
        #[arg(long)]
        duration_s: Option<i64>,
        #[arg(long)]
        model_family: Option<String>,
    },
    /// Declare or close an experiment with a deadline.
    Experiment {
        #[arg(long)]
        id: String,
        #[arg(long)]
        metric: Option<String>,
        #[arg(long)]
        threshold: Option<String>,
        #[arg(long)]
        deadline: Option<String>,
        #[arg(long)]
        verdict: Option<ExperimentVerdict>,
        #[arg(long)]
        date: Option<String>,
    },
    /// Scan local session transcripts read-only and import legacy telemetria.py JSONL.
    Backfill {
        /// Delete prior transcript_backfill events (locally and on server) before re-scanning cleanly.
        #[arg(long)]
        reset: bool,
    },
    /// List or resolve sync conflicts and drift entries.
    Conflicts {
        #[command(subcommand)]
        action: ConflictCmd,
    },
    /// Manage 0-token passive hooks across detected harnesses.
    Hooks {
        #[command(subcommand)]
        action: HooksCmd,
    },
    /// Internal hot-path hook receiver (reads JSON stdin, writes 0600 spool, zero network).
    Hook {
        #[arg(long)]
        harness: HarnessId,
        #[arg(long)]
        event: String,
    },
    /// Manage revocable API bearer tokens.
    Token {
        #[command(subcommand)]
        action: TokenCmd,
    },
    /// Run opt-in stdio MCP server or install MCP entries into harness configs.
    Mcp {
        #[command(subcommand)]
        action: Option<McpCmd>,
    },
    /// Local stdio bridge forwarding JSON-RPC calls to the remote VPS `/mcp` using local 0600 token.
    McpBridge,
    /// Open the interactive Ratatui terminal UI.
    Tui,
    /// Install, inspect, or remove the OS background daemon service.
    Service {
        #[command(subcommand)]
        action: ServiceCmd,
    },
    /// List connected machines recorded on the server/store.
    Machines,
    /// Emit a compact live status snapshot for bar widgets, menu bars, and trays.
    Status {
        /// Skip querying the remote VPS and read only local Vault + SQLite.
        #[arg(long)]
        local_only: bool,
    },
    /// Open the Skill Meister Web UI (remote VPS when configured, or local server).
    Open {
        /// Relative route path starting with `/` (e.g. `/`, `/advisor`, `/groups`).
        #[arg(long, default_value = "/")]
        path: String,
        /// Prefer Omarchy webapp window launcher when available on Linux.
        #[arg(long)]
        webapp: bool,
        /// Force opening the local embedded HTTP server URL instead of remote sync URL.
        #[arg(long)]
        local: bool,
    },
    /// Generate shell completions.
    Completions { shell: Shell },
}

#[derive(Debug, Subcommand)]
enum ImportSource {
    /// Copy an OMP-Skills repository checkout read-only into the private Vault.
    OmpSkills { path: PathBuf },
    /// Import skill(s) from a GitHub `owner/repo` or URL.
    Github {
        url: String,
        #[arg(long, default_value = "external")]
        collection: String,
        #[arg(long, default_value = "private")]
        visibility: String,
    },
}

#[derive(Debug, Subcommand)]
enum GroupCmd {
    /// List all skill groups.
    List,
    /// Create or update a skill group.
    Create {
        /// Slug ID.
        id: String,
        /// Display name.
        #[arg(long)]
        name: Option<String>,
        /// Short description.
        #[arg(long, default_value = "")]
        description: String,
        /// Comma-separated initial skill IDs.
        #[arg(long, default_value = "")]
        members: String,
    },
    /// Delete a group (member skills stay intact in the Vault).
    Delete { id: String },
    /// Enable all member skills in a group.
    Enable { id: String },
    /// Disable all member skills in a group.
    Disable { id: String },
    /// Add a skill to a group.
    Add { group: String, skill: String },
    /// Remove a skill from a group.
    Remove { group: String, skill: String },
}

#[derive(Debug, Subcommand)]
enum ConflictCmd {
    /// List open conflicts.
    List,
    /// Resolve one conflict (`keep_local`, `accept_remote`, `import`, `dismiss`).
    Resolve {
        id: String,
        #[arg(long)]
        resolution: String,
    },
}

#[derive(Debug, Subcommand)]
enum HooksCmd {
    /// Install non-destructive hooks across detected harnesses.
    Install {
        #[arg(long)]
        dry_run: bool,
    },
}

#[derive(Debug, Subcommand)]
enum TokenCmd {
    /// Mint a new token (`client` or `admin`).
    Create {
        label: String,
        #[arg(long, default_value = "client")]
        role: String,
    },
    /// List tokens (metadata only, never plaintext).
    List,
    /// Revoke a token by ID or label.
    Revoke { id_or_label: String },
}

#[derive(Debug, Subcommand)]
enum McpCmd {
    /// Install opt-in MCP server config into a harness.
    Install {
        #[arg(long)]
        harness: HarnessId,
        #[arg(long)]
        bridge: bool,
        #[arg(long)]
        dry_run: bool,
    },
}

#[derive(Debug, Subcommand)]
enum ServiceCmd {
    Install,
    Status,
    Uninstall,
}

#[tokio::main]
async fn main() -> Result<()> {
    #[expect(
        deprecated,
        reason = "ring provider avoids requiring aws-lc C/CMake toolchain across platforms"
    )]
    let _ = rustls::crypto::ring::default_provider().install_default();
    let cli = Cli::parse();

    // Hot-path hook runs silently without tracing overhead or network I/O.
    if let Cmd::Hook { harness, event } = cli.cmd {
        let cfg_path = cli.config.unwrap_or_else(default_config_path);
        let cfg = AppConfig::load(&cfg_path).unwrap_or_default();
        let mut raw = String::new();
        let _ = io::stdin().read_to_string(&mut raw);
        let _ = record_hook_event_to_spool(
            &cfg.spool_dir(),
            harness,
            &event,
            &raw,
            &cfg.machine_id,
            &cfg.machine_name,
        );
        return Ok(());
    }

    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("warn")),
        )
        .with_writer(io::stderr)
        .init();

    let cfg_path = cli.config.unwrap_or_else(default_config_path);
    let mut cfg = AppConfig::load(&cfg_path)?;
    let lang = Lang::resolve(cli.lang, cfg.language);
    let i18n = I18n::new(lang);
    let home = dirs::home_dir().unwrap_or_else(|| PathBuf::from("."));

    match cli.cmd {
        Cmd::Init {
            server_url,
            machine_name,
        } => {
            if let Some(u) = server_url {
                cfg.sync.server_url = Some(u);
            }
            if let Some(n) = machine_name {
                cfg.machine_name = n;
            }
            cfg.save(&cfg_path)?;
            let vault = Vault::open_or_init(cfg.effective_vault_dir())?;
            vault.ensure_builtin_skill()?;
            let store = Store::open(&cfg.db_path())?;
            let count = store.rebuild_from_vault(&vault)?;
            if cli.json {
                println!(
                    "{}",
                    serde_json::json!({
                        "config": cfg_path,
                        "vault": cfg.effective_vault_dir(),
                        "db": cfg.db_path(),
                        "artifacts": count
                    })
                );
            } else {
                println!(
                    "Initialized Skill Meister at {}",
                    cfg.effective_vault_dir().display()
                );
                println!("Config: {}", cfg_path.display());
                println!("Indexed artifacts: {count}");
            }
        }
        Cmd::Serve { bind, enable_mcp } => {
            let bind_addr = bind.unwrap_or_else(|| cfg.server.bind.clone());
            let mcp_on = enable_mcp || cfg.server.enable_mcp;
            let vault = Vault::open_or_init(cfg.effective_vault_dir())?;
            vault.ensure_builtin_skill()?;
            let store = Store::open(&cfg.db_path())?;
            store.rebuild_from_vault(&vault)?;
            let mcp = Arc::new(McpServer::new(
                vault.clone(),
                store.clone(),
                cfg.machine_id.clone(),
                cfg.machine_name.clone(),
            ));
            let state = AppState {
                vault,
                store,
                machine_name: cfg.machine_name.clone(),
                machine_id: cfg.machine_id.clone(),
                home_dir: home,
                cold_days: cfg.privacy.cold_days,
                enable_mcp: mcp_on,
                default_lang: lang,
                mcp,
            };
            let app = build_router(state);
            let listener = tokio::net::TcpListener::bind(&bind_addr)
                .await
                .with_context(|| format!("binding {bind_addr}"))?;
            eprintln!("Skill Meister server listening on http://{bind_addr} (mcp={mcp_on})");
            axum::serve(listener, app).await?;
        }
        Cmd::Daemon => {
            let vault = Vault::open_or_init(cfg.effective_vault_dir())?;
            let store = Store::open(&cfg.db_path())?;
            store.rebuild_from_vault(&vault)?;
            let drain_dur = Duration::from_secs(cfg.sync.drain_interval_secs.max(5));
            let sync_dur = Duration::from_secs(cfg.sync.sync_interval_secs.max(15));
            let mut drain_tick = tokio::time::interval(drain_dur);
            let mut sync_tick = tokio::time::interval(sync_dur);
            info!(
                "Skill Meister daemon started (machine={})",
                cfg.machine_name
            );
            loop {
                tokio::select! {
                    _ = drain_tick.tick() => {
                        let client = SyncClient::from_config(&cfg).ok().flatten();
                        let _ = drain_spool_to_local(&cfg.spool_dir(), &store, client.as_ref()).await;
                    }
                    _ = sync_tick.tick() => {
                        if let Ok(Some(client)) = SyncClient::from_config(&cfg) {
                            match sync_vault_with_server(&vault, &store, &client, &cfg, &home).await {
                                Ok(rep) if rep.pulled > 0 => {
                                    let harnesses = detect_installed_harnesses(&home);
                                    if let Ok(plan) = build_apply_plan(&vault, &home, &harnesses, None) {
                                        let _ = apply_plan(&plan, &cfg.backups_dir());
                                    }
                                }
                                Ok(_) => {}
                                Err(e) => tracing::warn!("sync failed: {e}"),
                            }
                        }
                    }
                    _ = tokio::signal::ctrl_c() => {
                        info!("daemon shutting down");
                        break;
                    }
                }
            }
        }
        Cmd::Sync { apply } => {
            let vault = Vault::open_or_init(cfg.effective_vault_dir())?;
            let store = Store::open(&cfg.db_path())?;
            let Some(client) = SyncClient::from_config(&cfg)? else {
                let drained = drain_spool_to_local(&cfg.spool_dir(), &store, None).await?;
                println!(
                    "Standalone mode (no remote server configured). Drained {drained} spool events locally."
                );
                return Ok(());
            };
            let report = sync_vault_with_server(&vault, &store, &client, &cfg, &home).await?;
            if apply && report.pulled > 0 {
                let harnesses = detect_installed_harnesses(&home);
                let plan = build_apply_plan(&vault, &home, &harnesses, None)?;
                let _ = apply_plan(&plan, &cfg.backups_dir())?;
            }
            if cli.json {
                println!("{}", serde_json::to_string_pretty(&report)?);
            } else {
                println!(
                    "Sync complete: pushed={} pulled={} conflicts={} tombstones={} events_drained={}",
                    report.pushed,
                    report.pulled,
                    report.conflicts,
                    report.tombstones,
                    report.events_drained
                );
            }
        }
        Cmd::Apply {
            dry_run,
            harnesses,
            agent_dir,
        } => {
            let vault = Vault::open_or_init(cfg.effective_vault_dir())?;
            let selected: Vec<HarnessId> = match harnesses {
                Some(list) => list
                    .split(',')
                    .filter_map(|s| s.parse::<HarnessId>().ok())
                    .collect(),
                None => detect_installed_harnesses(&home),
            };
            let plan = build_apply_plan(&vault, &home, &selected, agent_dir.as_deref())?;
            if dry_run {
                println!("{}", serde_json::to_string_pretty(&plan)?);
            } else {
                let rep = apply_plan(&plan, &cfg.backups_dir())?;
                if cli.json {
                    println!("{}", serde_json::to_string_pretty(&rep)?);
                } else {
                    println!(
                        "Applied {} ops ({} already current). Backup: {}",
                        rep.applied,
                        rep.already_current,
                        rep.backup_dir
                            .map(|p| p.display().to_string())
                            .unwrap_or_else(|| "none".to_owned())
                    );
                }
            }
        }
        Cmd::Doctor => {
            let vault = Vault::open_or_init(cfg.effective_vault_dir())?;
            let store = Store::open(&cfg.db_path())?;
            let harnesses = detect_installed_harnesses(&home);
            let drift = scan_drift(&vault, &home, &harnesses, None)?;
            let svc = service_status(&home)?;
            let stats = store.dashboard_stats(cfg.privacy.cold_days)?;
            let payload = serde_json::json!({
                "machine": cfg.machine_name,
                "vault": cfg.effective_vault_dir(),
                "harnesses": harnesses,
                "stats": stats,
                "drift_count": drift.len(),
                "drift": drift,
                "service": svc,
            });
            println!("{}", serde_json::to_string_pretty(&payload)?);
        }
        Cmd::Import { source } => {
            let vault = Vault::open_or_init(cfg.effective_vault_dir())?;
            vault.ensure_builtin_skill()?;
            let store = Store::open(&cfg.db_path())?;
            match source {
                ImportSource::OmpSkills { path } => {
                    let rep = import_omp_skills(&path, &vault, &cfg.machine_name)?;
                    store.rebuild_from_vault(&vault)?;
                    let (o, e) = import_legacy_telemetria(&home, &store, &cfg.machine_name)?;
                    if cli.json {
                        println!(
                            "{}",
                            serde_json::json!({"import": rep, "legacy_outcomes": o, "legacy_experiments": e})
                        );
                    } else {
                        println!(
                            "Imported OMP-Skills privately: {} total ({} skills, {} rules, {} agents, {} commands, {} plugins, {} tombstones). Legacy telemetry: {} outcomes, {} experiments.",
                            rep.total,
                            rep.skills,
                            rep.rules,
                            rep.agents,
                            rep.commands,
                            rep.plugins,
                            rep.tombstones,
                            o,
                            e
                        );
                    }
                }
                ImportSource::Github {
                    url,
                    collection,
                    visibility,
                } => {
                    let spec = GitHubSpec::parse(&url)?;
                    let vis = match visibility.as_str() {
                        "public" => Visibility::Public,
                        "team" => Visibility::Team,
                        _ => Visibility::Private,
                    };
                    let list = import_github_repo(
                        &vault,
                        &spec,
                        &collection,
                        vis,
                        None,
                        &cfg.machine_name,
                        None,
                    )
                    .await?;
                    for m in &list {
                        store.upsert_artifact_from_vault(&vault, m)?;
                    }
                    println!("Imported {} skill(s) from {}", list.len(), spec.url);
                }
            }
        }
        Cmd::List {
            query,
            kind,
            delivery,
        } => {
            let store = Store::open(&cfg.db_path())?;
            let rows = store.list_artifacts(
                &ArtifactFilter {
                    query,
                    kind,
                    delivery: delivery.as_deref().and_then(|s| match s {
                        "native" => Some(SkillDelivery::Native),
                        "on_demand" => Some(SkillDelivery::OnDemand),
                        _ => None,
                    }),
                    ..Default::default()
                },
                cfg.privacy.cold_days,
            )?;
            if cli.json {
                println!("{}", serde_json::to_string_pretty(&rows)?);
            } else {
                for r in rows {
                    println!(
                        "{:12} {:32} {:10} {:5} tok  uses={:<4} {}",
                        r.meta.kind.as_str(),
                        r.meta.id,
                        r.meta.delivery.as_str(),
                        r.catalog_tokens,
                        r.use_count,
                        r.meta.collection
                    );
                }
            }
        }
        Cmd::Read { id, kind, file } => {
            let vault = Vault::open_or_init(cfg.effective_vault_dir())?;
            let content = vault.read_bundle_file(kind, &id, &file)?;
            print!("{content}");
        }
        Cmd::Edit { id, kind, file } => {
            let vault = Vault::open_or_init(cfg.effective_vault_dir())?;
            let store = Store::open(&cfg.db_path())?;
            let path = vault.bundle_dir(kind, &id).join(&file);
            let editor = std::env::var("EDITOR").unwrap_or_else(|_| "vi".to_owned());
            Command::new(editor).arg(&path).status()?;
            let content = std::fs::read_to_string(&path)?;
            let meta = vault.save_bundle_file(kind, &id, &file, &content, &cfg.machine_name)?;
            store.upsert_artifact_from_vault(&vault, &meta)?;
            println!("Saved {}:{} (rev {})", meta.kind, meta.id, meta.revision);
        }
        Cmd::SetDelivery { id, mode } => {
            let vault = Vault::open_or_init(cfg.effective_vault_dir())?;
            let store = Store::open(&cfg.db_path())?;
            let delivery = if mode == "on_demand" {
                SkillDelivery::OnDemand
            } else {
                SkillDelivery::Native
            };
            let saved = vault.set_artifact_delivery(
                ArtifactKind::Skill,
                &id,
                delivery,
                &cfg.machine_name,
            )?;
            store.upsert_artifact_from_vault(&vault, &saved)?;
            println!("Updated {id} delivery -> {}", saved.delivery);
        }
        Cmd::Enable { id, kind } => {
            let vault = Vault::open_or_init(cfg.effective_vault_dir())?;
            let store = Store::open(&cfg.db_path())?;
            let saved = vault.set_artifact_enabled(kind, &id, true, &cfg.machine_name)?;
            store.upsert_artifact_from_vault(&vault, &saved)?;
            println!(
                "Enabled {kind}:{id} (run `skill-meister apply` or `sync --apply` to materialize)."
            );
        }
        Cmd::Disable { id, kind } => {
            let vault = Vault::open_or_init(cfg.effective_vault_dir())?;
            let store = Store::open(&cfg.db_path())?;
            let saved = vault.set_artifact_enabled(kind, &id, false, &cfg.machine_name)?;
            store.upsert_artifact_from_vault(&vault, &saved)?;
            println!(
                "Disabled {kind}:{id} (run `skill-meister apply` to archive active links safely)."
            );
        }
        Cmd::Remove { id, kind, reason } => {
            let vault = Vault::open_or_init(cfg.effective_vault_dir())?;
            let store = Store::open(&cfg.db_path())?;
            vault.remove_artifact(kind, &id, &reason)?;
            store.rebuild_from_vault(&vault)?;
            println!("Removed {kind}:{id} and recorded tombstone.");
        }
        Cmd::Advisor {
            cold_days,
            apply_on_demand,
        } => {
            let vault = Vault::open_or_init(cfg.effective_vault_dir())?;
            let store = Store::open(&cfg.db_path())?;
            let recs = store.recommendations(cold_days)?;
            if apply_on_demand {
                let mut moved = 0usize;
                for r in &recs {
                    if r.action == sm_core::RecommendationAction::SwitchOnDemand && r.use_count == 0
                    {
                        let saved = vault.set_artifact_delivery(
                            ArtifactKind::Skill,
                            &r.skill_id,
                            SkillDelivery::OnDemand,
                            &cfg.machine_name,
                        )?;
                        store.upsert_artifact_from_vault(&vault, &saved)?;
                        moved += 1;
                    }
                }
                println!("Moved {moved} never-used skill(s) to on_demand.");
            } else if cli.json {
                println!("{}", serde_json::to_string_pretty(&recs)?);
            } else {
                for r in recs {
                    println!(
                        "{:16} {:30} uses={:<4} reclaim={:>4} tok  {}",
                        r.action.as_str(),
                        r.skill_id,
                        r.use_count,
                        r.reclaimable_tokens,
                        r.reason
                    );
                }
            }
        }
        Cmd::Group { action } => {
            let vault = Vault::open_or_init(cfg.effective_vault_dir())?;
            let store = Store::open(&cfg.db_path())?;
            match action {
                GroupCmd::List => {
                    println!("{}", serde_json::to_string_pretty(&vault.list_groups()?)?);
                }
                GroupCmd::Create {
                    id,
                    name,
                    description,
                    members,
                } => {
                    let list: Vec<String> = members
                        .split(',')
                        .map(|s| s.trim().to_owned())
                        .filter(|s| !s.is_empty())
                        .collect();
                    let grp = vault.upsert_group(
                        sm_core::SkillGroup {
                            id: id.clone(),
                            name: name.unwrap_or_else(|| id.clone()),
                            description,
                            enabled: true,
                            members: list,
                            updated_at: now_rfc3339(),
                        },
                        &format!("upsert group {id}"),
                    )?;
                    println!("{}", serde_json::to_string_pretty(&grp)?);
                }
                GroupCmd::Delete { id } => {
                    vault.delete_group(&id, &format!("delete group {id}"))?;
                    println!("Deleted group {id}.");
                }
                GroupCmd::Enable { id } => {
                    let list = vault.apply_group_enabled(&id, true, &cfg.machine_name)?;
                    store.rebuild_from_vault(&vault)?;
                    println!("Enabled group {id} ({} skill(s)).", list.len());
                }
                GroupCmd::Disable { id } => {
                    let list = vault.apply_group_enabled(&id, false, &cfg.machine_name)?;
                    store.rebuild_from_vault(&vault)?;
                    println!("Disabled group {id} ({} skill(s)).", list.len());
                }
                GroupCmd::Add { group, skill } => {
                    let mut groups = vault.list_groups()?;
                    let Some(mut g) = groups.drain(..).find(|g| g.id == group) else {
                        anyhow::bail!("group not found: {group}");
                    };
                    g.members.push(skill);
                    let saved = vault.upsert_group(g, &format!("add member to group {group}"))?;
                    println!("{}", serde_json::to_string_pretty(&saved)?);
                }
                GroupCmd::Remove { group, skill } => {
                    let mut groups = vault.list_groups()?;
                    let Some(mut g) = groups.drain(..).find(|g| g.id == group) else {
                        anyhow::bail!("group not found: {group}");
                    };
                    g.members.retain(|m| m != &skill);
                    let saved =
                        vault.upsert_group(g, &format!("remove member from group {group}"))?;
                    println!("{}", serde_json::to_string_pretty(&saved)?);
                }
            }
        }
        Cmd::CheckUpdates => {
            let vault = Vault::open_or_init(cfg.effective_vault_dir())?;
            let store = Store::open(&cfg.db_path())?;
            let mut results = Vec::new();
            for meta in vault.list_artifacts()? {
                if matches!(meta.origin, Origin::GitRepo { .. }) {
                    results.push(check_upstream(&vault, &meta).await?);
                }
            }
            store.rebuild_from_vault(&vault)?;
            println!("{}", serde_json::to_string_pretty(&results)?);
        }
        Cmd::Usage { cold_days } => {
            let store = Store::open(&cfg.db_path())?;
            let stats = store.dashboard_stats(cold_days)?;
            let top = store.usage_summary()?;
            let budgets = store.harness_token_budgets()?;
            if cli.json {
                println!(
                    "{}",
                    serde_json::json!({"stats": stats, "top": top, "budgets": budgets})
                );
            } else if stats.total_skills == 0 {
                println!("{}", i18n.t("cli-no-data"));
            } else {
                println!(
                    "Skills: {} total ({} native, {} on_demand, {} cold) | Prompt budget: ~{} tok | Saved: ~{} tok | Events: {}",
                    stats.total_skills,
                    stats.native_skills,
                    stats.on_demand_skills,
                    stats.cold_skills,
                    stats.active_catalog_tokens,
                    stats.saved_catalog_tokens,
                    stats.total_usage_events
                );
                for s in top.iter().take(20) {
                    println!(
                        "  {:32} uses={:<4} last={}  harnesses={}",
                        s.skill_id,
                        s.use_count,
                        s.last_use.chars().take(19).collect::<String>(),
                        s.harnesses.join(",")
                    );
                }
            }
        }
        Cmd::Outcome {
            skill,
            harness,
            result,
            rounds,
            check,
            duration_s,
            model_family,
        } => {
            let store = Store::open(&cfg.db_path())?;
            let rec = OutcomeRecord {
                ingest_key: short_sha256(&format!("cli-oc:{skill}:{}", uuid::Uuid::new_v4()), 32),
                ts: now_rfc3339(),
                skill,
                harness,
                resultado: result,
                rodadas: rounds,
                checagem: check.map(|s| s.chars().take(200).collect()),
                duracao_s: duration_s,
                modelo_familia: model_family,
                tarefa_hash: None,
                tarefa_bytes: None,
                machine_name: cfg.machine_name.clone(),
            };
            store.record_outcome_batch(&[rec])?;
            println!("Outcome recorded.");
        }
        Cmd::Experiment {
            id,
            metric,
            threshold,
            deadline,
            verdict,
            date,
        } => {
            let store = Store::open(&cfg.db_path())?;
            let rec = ExperimentRecord {
                ingest_key: short_sha256(&format!("cli-exp:{id}:{}", uuid::Uuid::new_v4()), 32),
                ts: now_rfc3339(),
                id,
                metrica: metric,
                limiar: threshold,
                prazo: deadline,
                veredito: verdict,
                data_veredito: date,
            };
            store.record_experiment_batch(&[rec])?;
            println!("Experiment recorded.");
        }
        Cmd::Backfill { reset } => {
            let store = Store::open(&cfg.db_path())?;
            let mut cleared = 0usize;
            if reset {
                cleared = store.clear_backfill_events(None)?;
                if let Ok(Some(client)) = SyncClient::from_config(&cfg) {
                    let _ = client.reset_remote_backfill(Some(&cfg.machine_id)).await;
                }
            }
            let rep = backfill_transcripts(&home, &store, &cfg.machine_id, &cfg.machine_name)?;
            let (o, e) = import_legacy_telemetria(&home, &store, &cfg.machine_name)?;
            if let Ok(Some(client)) = SyncClient::from_config(&cfg) {
                let events = store.recent_usage_events(50_000)?;
                for chunk in events.chunks(500) {
                    let _ = client
                        .send_events(&sm_sync::EventsBatchRequest {
                            events: chunk.to_vec(),
                        })
                        .await;
                }
                let outcomes = store.recent_outcomes(2000).unwrap_or_default();
                let experiments = store.all_experiments().unwrap_or_default();
                if !outcomes.is_empty() || !experiments.is_empty() {
                    let _ = client
                        .send_outcomes(&sm_sync::OutcomesBatchRequest {
                            outcomes,
                            experiments,
                        })
                        .await;
                }
            }
            println!(
                "Backfill complete: cleared={cleared}, scanned {} file(s), inserted {} usage event(s), {} legacy outcome(s), {} experiment(s).",
                rep.files_scanned, rep.events_inserted, o, e
            );
        }
        Cmd::Conflicts { action } => {
            let vault = Vault::open_or_init(cfg.effective_vault_dir())?;
            let store = Store::open(&cfg.db_path())?;
            match action {
                ConflictCmd::List => {
                    println!(
                        "{}",
                        serde_json::to_string_pretty(&store.list_conflicts(true)?)?
                    );
                }
                ConflictCmd::Resolve { id, resolution } => {
                    resolve_conflict(&vault, &store, &id, &resolution, &cfg.machine_name)?;
                    println!("Resolved {id} via {resolution}");
                }
            }
        }
        Cmd::Hooks { action } => match action {
            HooksCmd::Install { dry_run } => {
                let bin = std::env::current_exe()?;
                let entries = install_hooks(&home, &bin, dry_run)?;
                println!("{}", serde_json::to_string_pretty(&entries)?);
            }
        },
        Cmd::Hook { .. } => unreachable!("handled early"),
        Cmd::Token { action } => {
            let store = Store::open(&cfg.db_path())?;
            match action {
                TokenCmd::Create { label, role } => {
                    let (info, plain) = store.create_token(&label, &role)?;
                    if cli.json {
                        println!("{}", serde_json::json!({"info": info, "token": plain}));
                    } else {
                        println!("{plain}");
                    }
                }
                TokenCmd::List => {
                    println!("{}", serde_json::to_string_pretty(&store.list_tokens()?)?);
                }
                TokenCmd::Revoke { id_or_label } => {
                    let n = store.revoke_token(&id_or_label)?;
                    println!("Revoked {n} token(s).");
                }
            }
        }
        Cmd::Mcp { action } => match action {
            Some(McpCmd::Install {
                harness,
                bridge,
                dry_run,
            }) => {
                let bin = std::env::current_exe()?;
                let (path, status) = install_mcp_config(&home, harness, &bin, bridge, dry_run)
                    .map_err(|e| anyhow::anyhow!(e))?;
                println!("{}: {} ({status})", harness.as_str(), path.display());
            }
            None => {
                let vault = Vault::open_or_init(cfg.effective_vault_dir())?;
                let store = Store::open(&cfg.db_path())?;
                let mcp = McpServer::new(
                    vault,
                    store,
                    cfg.machine_id.clone(),
                    cfg.machine_name.clone(),
                );
                let stdin = io::stdin();
                let mut stdout = io::stdout();
                for line in stdin.lock().lines() {
                    let line = line?;
                    if line.trim().is_empty() {
                        continue;
                    }
                    if let Ok(msg) = serde_json::from_str::<serde_json::Value>(&line)
                        && let Some(resp) = mcp.handle_message(&msg, &home).await
                    {
                        writeln!(stdout, "{}", serde_json::to_string(&resp)?)?;
                        stdout.flush()?;
                    }
                }
            }
        },
        Cmd::McpBridge => {
            let Some(client) = SyncClient::from_config(&cfg)? else {
                anyhow::bail!("mcp-bridge requires sync.server_url and auth-token");
            };
            let stdin = io::stdin();
            let mut stdout = io::stdout();
            for line in stdin.lock().lines() {
                let line = line?;
                if line.trim().is_empty() {
                    continue;
                }
                if let Ok(msg) = serde_json::from_str::<serde_json::Value>(&line)
                    && let Ok(resp) = client.mcp_call(&msg).await
                {
                    writeln!(stdout, "{}", serde_json::to_string(&resp)?)?;
                    stdout.flush()?;
                }
            }
        }
        Cmd::Tui => {
            let vault = Vault::open_or_init(cfg.effective_vault_dir())?;
            let store = Store::open(&cfg.db_path())?;
            sm_tui::run_tui(&vault, &store, &cfg, &home, lang)?;
        }
        Cmd::Service { action } => match action {
            ServiceCmd::Install => {
                let bin = std::env::current_exe()?;
                let st = install_service(&home, &bin)?;
                println!("{}", serde_json::to_string_pretty(&st)?);
            }
            ServiceCmd::Status => {
                let st = service_status(&home)?;
                println!("{}", serde_json::to_string_pretty(&st)?);
            }
            ServiceCmd::Uninstall => {
                uninstall_service(&home)?;
                println!("Service uninstalled.");
            }
        },
        Cmd::Machines => {
            let store = Store::open(&cfg.db_path())?;
            println!("{}", serde_json::to_string_pretty(&store.list_machines()?)?);
        }
        Cmd::Status { local_only } => {
            let payload = build_status_payload(&cfg, lang, local_only).await?;
            if cli.json {
                println!("{}", serde_json::to_string(&payload)?);
            } else {
                let st = &payload["stats"];
                let mode = if payload["remote_ok"].as_bool() == Some(true) {
                    "remote"
                } else {
                    "local"
                };
                println!(
                    "Skill Meister ({mode}): {}/{} active skills | ~{} tok (~{} saved) | {} events | {} groups",
                    st["native_skills"].as_u64().unwrap_or(0),
                    st["total_skills"].as_u64().unwrap_or(0),
                    st["active_catalog_tokens"].as_u64().unwrap_or(0),
                    st["saved_catalog_tokens"].as_u64().unwrap_or(0),
                    st["total_usage_events"].as_u64().unwrap_or(0),
                    payload["groups"].as_array().map_or(0, Vec::len),
                );
            }
        }
        Cmd::Open {
            path,
            webapp,
            local,
        } => {
            let url = resolve_open_url(&cfg, &path, local)?;
            launch_url(&url, webapp)?;
        }
        Cmd::Completions { shell } => {
            let mut cmd = Cli::command();
            clap_complete::generate(shell, &mut cmd, "skill-meister", &mut io::stdout());
        }
    }

    Ok(())
}

async fn build_status_payload(
    cfg: &AppConfig,
    lang: Lang,
    local_only: bool,
) -> Result<serde_json::Value> {
    let web_url = cfg
        .sync
        .server_url
        .as_deref()
        .map(|s| s.trim().trim_end_matches('/').to_owned())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "http://127.0.0.1:49400".to_owned());

    if !local_only
        && let Ok(Some(client)) = SyncClient::from_config(cfg)
        && let Ok(bundle) = client.fetch_remote_status().await
    {
        let top_skills: Vec<serde_json::Value> = bundle
            .usage
            .get("skills")
            .and_then(|v| v.as_array())
            .map(|a| a.iter().take(6).cloned().collect())
            .unwrap_or_default();
        let adv_arr = bundle.advisor.as_array().cloned().unwrap_or_default();
        let top_recs: Vec<serde_json::Value> = adv_arr.iter().take(5).cloned().collect();
        let groups: Vec<serde_json::Value> = bundle
            .groups
            .as_array()
            .map(|arr| {
                arr.iter()
                    .map(|g| {
                        serde_json::json!({
                            "id": g.get("id").and_then(|v| v.as_str()).unwrap_or(""),
                            "name": g.get("name").and_then(|v| v.as_str()).unwrap_or(""),
                            "count": g.get("members").and_then(|v| v.as_array()).map_or(0, Vec::len),
                            "enabled": g.get("enabled").and_then(|v| v.as_bool()).unwrap_or(true),
                        })
                    })
                    .collect()
            })
            .unwrap_or_default();
        return Ok(serde_json::json!({
            "machine": cfg.machine_name,
            "web_url": web_url,
            "lang": lang.code(),
            "remote_ok": true,
            "stats": bundle.usage.get("stats").cloned().unwrap_or_default(),
            "top_skills": top_skills,
            "top_recommendations": top_recs,
            "advisor_count": adv_arr.len(),
            "groups": groups,
            "machines": bundle.machines,
        }));
    }

    let vault = Vault::open_or_init(cfg.effective_vault_dir())?;
    let store = Store::open(&cfg.db_path())?;
    let stats = store.dashboard_stats(30)?;
    let top_skills = store.usage_summary()?;
    let recs = store.recommendations(30)?;
    let groups: Vec<serde_json::Value> = vault
        .list_groups()?
        .into_iter()
        .map(|g| {
            serde_json::json!({
                "id": g.id,
                "name": g.name,
                "count": g.members.len(),
                "enabled": g.enabled,
            })
        })
        .collect();
    let machines = store.list_machines()?;
    Ok(serde_json::json!({
        "machine": cfg.machine_name,
        "web_url": web_url,
        "lang": lang.code(),
        "remote_ok": false,
        "stats": stats,
        "top_skills": top_skills.into_iter().take(6).collect::<Vec<_>>(),
        "top_recommendations": recs.iter().take(5).cloned().collect::<Vec<_>>(),
        "advisor_count": recs.len(),
        "groups": groups,
        "machines": machines,
    }))
}

fn resolve_open_url(cfg: &AppConfig, raw_path: &str, force_local: bool) -> Result<String> {
    let path = if raw_path.is_empty() { "/" } else { raw_path };
    if !path.starts_with('/') || path.starts_with("//") || path.contains("://") {
        anyhow::bail!("invalid relative path: {path}");
    }
    let base = if force_local {
        format!("http://{}", cfg.server.bind)
    } else {
        cfg.sync
            .server_url
            .as_deref()
            .map(|s| s.trim().trim_end_matches('/').to_owned())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| format!("http://{}", cfg.server.bind))
    };
    Ok(format!("{base}{path}"))
}

fn launch_url(url: &str, webapp: bool) -> Result<()> {
    #[cfg(target_os = "linux")]
    {
        if webapp && std::path::Path::new("/usr/bin/omarchy-launch-webapp").is_file() {
            Command::new("/usr/bin/omarchy-launch-webapp")
                .arg(url)
                .spawn()
                .with_context(|| format!("launching webapp {url}"))?;
            return Ok(());
        }
        Command::new("xdg-open")
            .arg(url)
            .spawn()
            .with_context(|| format!("opening {url} via xdg-open"))?;
        Ok(())
    }
    #[cfg(target_os = "macos")]
    {
        let _ = webapp;
        Command::new("open")
            .arg(url)
            .spawn()
            .with_context(|| format!("opening {url} via open"))?;
        Ok(())
    }
    #[cfg(target_os = "windows")]
    {
        let _ = webapp;
        Command::new("cmd")
            .args(["/C", "start", "", url])
            .spawn()
            .with_context(|| format!("opening {url}"))?;
        Ok(())
    }
}

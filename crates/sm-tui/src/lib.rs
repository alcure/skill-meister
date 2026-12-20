//! User-friendly Ratatui TUI with brief reports, built-in editor, groups, advisor, and hotkeys.

pub mod editor;

use std::io;
use std::time::Duration;

use crossterm::event::{self, Event, KeyCode, KeyEventKind};
use crossterm::execute;
use crossterm::terminal::{
    EnterAlternateScreen, LeaveAlternateScreen, disable_raw_mode, enable_raw_mode,
};
use ratatui::backend::CrosstermBackend;
use ratatui::layout::{Constraint, Direction, Layout, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{
    Block, Borders, Cell, Clear, Paragraph, Row, Table, TableState, Tabs, Wrap,
};
use ratatui::{Frame, Terminal};
use sm_core::config::AppConfig;
use sm_core::i18n::{I18n, Lang};
use sm_core::model::{ArtifactKind, RecommendationAction, SkillDelivery, SkillGroup, now_rfc3339};
use sm_harnesses::{apply_plan, build_apply_plan, detect_installed_harnesses};
use sm_store::{ArtifactFilter, ArtifactRow, Store};
use sm_sync::{SyncClient, resolve_conflict, sync_vault_with_server};
use sm_vault::Vault;

use crate::editor::{BuiltinEditor, EditorAction, run_external_editor};

const ACCENT: Color = Color::Rgb(110, 207, 160);
const WARN: Color = Color::Rgb(233, 185, 73);
const BAD: Color = Color::Rgb(239, 93, 93);

#[derive(Clone, Copy, PartialEq, Eq)]
enum SkillFilter {
    All,
    Active,
    OnDemand,
    Disabled,
    Cold,
}

impl SkillFilter {
    fn next(self) -> Self {
        match self {
            Self::All => Self::Active,
            Self::Active => Self::OnDemand,
            Self::OnDemand => Self::Disabled,
            Self::Disabled => Self::Cold,
            Self::Cold => Self::All,
        }
    }

    fn label(self, lang: Lang) -> &'static str {
        match (self, lang) {
            (Self::All, Lang::En) => "All",
            (Self::Active, Lang::En) => "Active",
            (Self::OnDemand, Lang::En) => "On-Demand",
            (Self::Disabled, Lang::En) => "Disabled",
            (Self::Cold, Lang::En) => "Idle",
            (Self::All, Lang::PtBr) => "Todas",
            (Self::Active, Lang::PtBr) => "Ativas",
            (Self::OnDemand, Lang::PtBr) => "Sob demanda",
            (Self::Disabled, Lang::PtBr) => "Desativadas",
            (Self::Cold, Lang::PtBr) => "Ociosas",
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum SortMode {
    Uses,
    Tokens,
    Name,
    Status,
}

impl SortMode {
    fn next(self) -> Self {
        match self {
            Self::Uses => Self::Tokens,
            Self::Tokens => Self::Name,
            Self::Name => Self::Status,
            Self::Status => Self::Uses,
        }
    }

    fn label(self, lang: Lang) -> &'static str {
        match (self, lang) {
            (Self::Uses, Lang::En) => "Uses",
            (Self::Tokens, Lang::En) => "Tokens",
            (Self::Name, Lang::En) => "Name",
            (Self::Status, Lang::En) => "Status",
            (Self::Uses, Lang::PtBr) => "Usos",
            (Self::Tokens, Lang::PtBr) => "Tokens",
            (Self::Name, Lang::PtBr) => "Nome",
            (Self::Status, Lang::PtBr) => "Status",
        }
    }
}

enum Modal {
    None,
    Help,
    Search,
    NewGroup(String),
    ConfirmRemove { kind: ArtifactKind, id: String },
    ConfirmDeleteGroup(String),
    AssignGroup { skill_id: String, idx: usize },
}

/// Launches the interactive TUI over `vault`, `store`, `cfg`, and `home`.
///
/// # Errors
/// Returns an I/O error if terminal setup or rendering fails.
pub fn run_tui(
    vault: &Vault,
    store: &Store,
    cfg: &AppConfig,
    home: &std::path::Path,
    initial_lang: Lang,
) -> io::Result<()> {
    enable_raw_mode()?;
    let mut stdout = io::stdout();
    execute!(stdout, EnterAlternateScreen)?;
    let backend = CrosstermBackend::new(stdout);
    let mut terminal = Terminal::new(backend)?;

    let res = tui_loop(&mut terminal, vault, store, cfg, home, initial_lang);

    let _ = disable_raw_mode();
    let _ = execute!(terminal.backend_mut(), LeaveAlternateScreen);
    let _ = terminal.show_cursor();
    res
}

fn tui_loop(
    terminal: &mut Terminal<CrosstermBackend<io::Stdout>>,
    vault: &Vault,
    store: &Store,
    cfg: &AppConfig,
    home: &std::path::Path,
    initial_lang: Lang,
) -> io::Result<()> {
    let cold_days = cfg.privacy.cold_days;
    let machine_name = &cfg.machine_name;
    let mut tab = 0usize;
    let mut lang = initial_lang;
    let mut sel_skill = 0usize;
    let mut sel_adv = 0usize;
    let mut sel_grp = 0usize;
    let mut sel_conf = 0usize;
    let mut filter_text = String::new();
    let mut status_filter = SkillFilter::All;
    let mut sort_mode = SortMode::Uses;
    let mut modal = Modal::None;
    let mut editor: Option<BuiltinEditor> = None;
    let mut status_msg = String::new();

    loop {
        if let Some(ref mut ed) = editor {
            terminal.draw(|f| ed.render(f, lang))?;
            if event::poll(Duration::from_millis(200))?
                && let Event::Key(key) = event::read()?
                && key.kind == KeyEventKind::Press
            {
                match ed.handle_key(key, vault, store, machine_name, lang) {
                    EditorAction::Continue => {}
                    EditorAction::OpenExternal(path) => {
                        let _ = disable_raw_mode();
                        let _ = execute!(terminal.backend_mut(), LeaveAlternateScreen);
                        run_external_editor(&path);
                        let _ = enable_raw_mode();
                        let _ = execute!(terminal.backend_mut(), EnterAlternateScreen);
                        let _ = terminal.clear();
                        ed.reload_from_vault(vault, store, machine_name);
                    }
                    EditorAction::Close(msg) => {
                        if let Some(m) = msg {
                            status_msg = m;
                        }
                        editor = None;
                    }
                }
            }
            continue;
        }

        let i18n = I18n::new(lang);
        let stats = store.dashboard_stats(cold_days).unwrap_or_default();
        let budgets = store.harness_token_budgets().unwrap_or_default();
        let by_harness = store.usage_by_harness().unwrap_or_default();
        let recs = store.recommendations(cold_days).unwrap_or_default();
        let groups = vault.list_groups().unwrap_or_default();
        let conflicts = store.list_conflicts(true).unwrap_or_default();
        let machines = store.list_machines().unwrap_or_default();

        let mut rows = store
            .list_artifacts(
                &ArtifactFilter {
                    query: (!filter_text.trim().is_empty()).then(|| filter_text.trim().to_owned()),
                    kind: Some(ArtifactKind::Skill),
                    ..Default::default()
                },
                cold_days,
            )
            .unwrap_or_default();
        rows.retain(|r| match status_filter {
            SkillFilter::All => true,
            SkillFilter::Active => r.meta.enabled && r.meta.delivery == SkillDelivery::Native,
            SkillFilter::OnDemand => r.meta.enabled && r.meta.delivery == SkillDelivery::OnDemand,
            SkillFilter::Disabled => !r.meta.enabled,
            SkillFilter::Cold => r.meta.enabled && r.is_cold,
        });
        match sort_mode {
            SortMode::Uses => rows.sort_by(|a, b| {
                b.use_count
                    .cmp(&a.use_count)
                    .then(a.meta.id.cmp(&b.meta.id))
            }),
            SortMode::Tokens => rows.sort_by(|a, b| {
                b.catalog_tokens
                    .cmp(&a.catalog_tokens)
                    .then(a.meta.id.cmp(&b.meta.id))
            }),
            SortMode::Name => rows.sort_by(|a, b| a.meta.id.cmp(&b.meta.id)),
            SortMode::Status => rows.sort_by(|a, b| {
                status_rank(a)
                    .cmp(&status_rank(b))
                    .then(a.meta.id.cmp(&b.meta.id))
            }),
        }

        sel_skill = clamp_sel(sel_skill, rows.len());
        sel_adv = clamp_sel(sel_adv, recs.len());
        sel_grp = clamp_sel(sel_grp, groups.len());
        sel_conf = clamp_sel(sel_conf, conflicts.len());

        terminal.draw(|f| {
            draw_shell(
                f,
                &i18n,
                lang,
                tab,
                &stats,
                &budgets,
                &by_harness,
                &rows,
                &recs,
                &groups,
                &conflicts,
                &machines,
                sel_skill,
                sel_adv,
                sel_grp,
                sel_conf,
                &filter_text,
                status_filter,
                sort_mode,
                &status_msg,
                &modal,
            );
        })?;

        if event::poll(Duration::from_millis(200))?
            && let Event::Key(key) = event::read()?
        {
            if key.kind != KeyEventKind::Press {
                continue;
            }
            // Handle active modals first.
            match &mut modal {
                Modal::Search => {
                    match key.code {
                        KeyCode::Esc | KeyCode::Enter => modal = Modal::None,
                        KeyCode::Backspace => {
                            filter_text.pop();
                        }
                        KeyCode::Char(c) => filter_text.push(c),
                        _ => {}
                    }
                    continue;
                }
                Modal::Help => {
                    if matches!(
                        key.code,
                        KeyCode::Esc
                            | KeyCode::Char('?')
                            | KeyCode::Char('q')
                            | KeyCode::Enter
                            | KeyCode::F(1)
                    ) {
                        modal = Modal::None;
                    }
                    continue;
                }
                Modal::NewGroup(buf) => {
                    match key.code {
                        KeyCode::Esc => modal = Modal::None,
                        KeyCode::Enter => {
                            let name = buf.trim().to_owned();
                            let id = slugify(&name);
                            if !id.is_empty() {
                                let grp = SkillGroup {
                                    id: id.clone(),
                                    name,
                                    description: String::new(),
                                    enabled: true,
                                    members: Vec::new(),
                                    updated_at: now_rfc3339(),
                                };
                                match vault.upsert_group(grp, &format!("create group {id}")) {
                                    Ok(_) => status_msg = format!("Created group {id}"),
                                    Err(e) => status_msg = format!("Group error: {e}"),
                                }
                            }
                            modal = Modal::None;
                        }
                        KeyCode::Backspace => {
                            buf.pop();
                        }
                        KeyCode::Char(c) => buf.push(c),
                        _ => {}
                    }
                    continue;
                }
                Modal::ConfirmRemove { kind, id } => {
                    match key.code {
                        KeyCode::Char('y')
                        | KeyCode::Char('Y')
                        | KeyCode::Char('s')
                        | KeyCode::Char('S') => {
                            let k = *kind;
                            let target_id = id.clone();
                            match vault.remove_artifact(k, &target_id, "removed via tui") {
                                Ok(()) => {
                                    let _ = store.rebuild_from_vault(vault);
                                    status_msg = format!("Removed {k}:{target_id}");
                                }
                                Err(e) => status_msg = format!("Remove error: {e}"),
                            }
                            modal = Modal::None;
                        }
                        KeyCode::Esc | KeyCode::Char('n') | KeyCode::Char('N') => {
                            modal = Modal::None
                        }
                        _ => {}
                    }
                    continue;
                }
                Modal::ConfirmDeleteGroup(gid) => {
                    match key.code {
                        KeyCode::Char('y')
                        | KeyCode::Char('Y')
                        | KeyCode::Char('s')
                        | KeyCode::Char('S') => {
                            let target = gid.clone();
                            let _ = vault.delete_group(&target, &format!("delete group {target}"));
                            status_msg = format!("Deleted group {target}");
                            modal = Modal::None;
                        }
                        KeyCode::Esc | KeyCode::Char('n') | KeyCode::Char('N') => {
                            modal = Modal::None
                        }
                        _ => {}
                    }
                    continue;
                }
                Modal::AssignGroup { skill_id, idx } => {
                    match key.code {
                        KeyCode::Esc | KeyCode::Char('q') => modal = Modal::None,
                        KeyCode::Down | KeyCode::Char('j') if !groups.is_empty() => {
                            *idx = (*idx + 1).min(groups.len() - 1);
                        }
                        KeyCode::Up | KeyCode::Char('k') => {
                            *idx = idx.saturating_sub(1);
                        }
                        KeyCode::Enter | KeyCode::Char(' ') => {
                            if let Some(g) = groups.get(*idx).cloned() {
                                let mut updated = g;
                                if updated.members.contains(skill_id) {
                                    updated.members.retain(|m| m != skill_id);
                                    status_msg = format!("Removed {skill_id} from {}", updated.id);
                                } else {
                                    updated.members.push(skill_id.clone());
                                    status_msg = format!("Added {skill_id} to {}", updated.id);
                                }
                                let _ = vault.upsert_group(updated, "update group membership");
                            }
                            modal = Modal::None;
                        }
                        _ => {}
                    }
                    continue;
                }
                Modal::None => {}
            }

            // Global hotkeys.
            match key.code {
                KeyCode::Char('q') => return Ok(()),
                KeyCode::Char('?') | KeyCode::F(1) => {
                    modal = Modal::Help;
                    continue;
                }
                KeyCode::Char('l') if tab != 4 => {
                    lang = match lang {
                        Lang::En => Lang::PtBr,
                        Lang::PtBr => Lang::En,
                    };
                    continue;
                }
                KeyCode::Tab | KeyCode::Right => {
                    tab = (tab + 1) % 6;
                    continue;
                }
                KeyCode::BackTab | KeyCode::Left => {
                    tab = (tab + 5) % 6;
                    continue;
                }
                KeyCode::Char('1') => {
                    tab = 0;
                    continue;
                }
                KeyCode::Char('2') => {
                    tab = 1;
                    continue;
                }
                KeyCode::Char('3') => {
                    tab = 2;
                    continue;
                }
                KeyCode::Char('4') => {
                    tab = 3;
                    continue;
                }
                KeyCode::Char('5') => {
                    tab = 4;
                    continue;
                }
                KeyCode::Char('6') => {
                    tab = 5;
                    continue;
                }
                KeyCode::Char('s') => {
                    status_msg = run_sync_blocking(vault, store, cfg, home);
                    continue;
                }
                KeyCode::Char('a') => {
                    let harnesses = detect_installed_harnesses(home);
                    match build_apply_plan(vault, home, &harnesses, None)
                        .and_then(|p| apply_plan(&p, &cfg.backups_dir()))
                    {
                        Ok(rep) => {
                            status_msg = format!(
                                "Applied {} ops ({} current)",
                                rep.applied, rep.already_current
                            )
                        }
                        Err(e) => status_msg = format!("Apply error: {e}"),
                    }
                    continue;
                }
                _ => {}
            }

            // Tab-specific actions.
            match tab {
                1 => match key.code {
                    KeyCode::Char('j') | KeyCode::Down => {
                        sel_skill = (sel_skill + 1).min(rows.len().saturating_sub(1))
                    }
                    KeyCode::Char('k') | KeyCode::Up => sel_skill = sel_skill.saturating_sub(1),
                    KeyCode::Char('/') => modal = Modal::Search,
                    KeyCode::Char('f') => status_filter = status_filter.next(),
                    KeyCode::Char('o') => sort_mode = sort_mode.next(),
                    KeyCode::Char(' ') => {
                        if let Some(row) = rows.get(sel_skill) {
                            let next = !row.meta.enabled;
                            if let Ok(saved) = vault.set_artifact_enabled(
                                row.meta.kind,
                                &row.meta.id,
                                next,
                                machine_name,
                            ) {
                                let _ = store.upsert_artifact_from_vault(vault, &saved);
                                status_msg = format!(
                                    "{} -> {}",
                                    saved.id,
                                    if next { "enabled" } else { "disabled" }
                                );
                            }
                        }
                    }
                    KeyCode::Char('d') => {
                        if let Some(row) = rows.get(sel_skill) {
                            let next = if row.meta.delivery == SkillDelivery::Native {
                                SkillDelivery::OnDemand
                            } else {
                                SkillDelivery::Native
                            };
                            if let Ok(saved) = vault.set_artifact_delivery(
                                row.meta.kind,
                                &row.meta.id,
                                next,
                                machine_name,
                            ) {
                                let _ = store.upsert_artifact_from_vault(vault, &saved);
                                status_msg = format!("{} -> {}", saved.id, saved.delivery);
                            }
                        }
                    }
                    KeyCode::Enter | KeyCode::Char('e') => {
                        if let Some(row) = rows.get(sel_skill) {
                            editor = Some(BuiltinEditor::open(vault, row, lang));
                        }
                    }
                    KeyCode::Char('E') => {
                        if let Some(row) = rows.get(sel_skill) {
                            let fp = vault
                                .bundle_dir(row.meta.kind, &row.meta.id)
                                .join("SKILL.md");
                            let _ = disable_raw_mode();
                            let _ = execute!(terminal.backend_mut(), LeaveAlternateScreen);
                            run_external_editor(&fp);
                            let _ = enable_raw_mode();
                            let _ = execute!(terminal.backend_mut(), EnterAlternateScreen);
                            let _ = terminal.clear();
                            if let Ok(content) = std::fs::read_to_string(&fp)
                                && let Ok(saved) = vault.save_bundle_file(
                                    row.meta.kind,
                                    &row.meta.id,
                                    "SKILL.md",
                                    &content,
                                    machine_name,
                                )
                            {
                                let _ = store.upsert_artifact_from_vault(vault, &saved);
                                status_msg = format!("Saved {} via $EDITOR", saved.id);
                            }
                        }
                    }
                    KeyCode::Char('g') => {
                        if let Some(row) = rows.get(sel_skill) {
                            if groups.is_empty() {
                                status_msg =
                                    "Create a group first in tab [4] Groups (n).".to_owned();
                            } else {
                                modal = Modal::AssignGroup {
                                    skill_id: row.meta.id.clone(),
                                    idx: 0,
                                };
                            }
                        }
                    }
                    KeyCode::Char('x') => {
                        if let Some(row) = rows.get(sel_skill) {
                            modal = Modal::ConfirmRemove {
                                kind: row.meta.kind,
                                id: row.meta.id.clone(),
                            };
                        }
                    }
                    _ => {}
                },
                2 => match key.code {
                    KeyCode::Char('j') | KeyCode::Down => {
                        sel_adv = (sel_adv + 1).min(recs.len().saturating_sub(1))
                    }
                    KeyCode::Char('k') | KeyCode::Up => sel_adv = sel_adv.saturating_sub(1),
                    KeyCode::Char('d') => {
                        if let Some(r) = recs.get(sel_adv)
                            && let Ok(saved) = vault.set_artifact_delivery(
                                ArtifactKind::Skill,
                                &r.skill_id,
                                SkillDelivery::OnDemand,
                                machine_name,
                            )
                        {
                            let _ = store.upsert_artifact_from_vault(vault, &saved);
                            status_msg = format!(
                                "{} -> on_demand (saved ~{} tok)",
                                saved.id, r.catalog_tokens
                            );
                        }
                    }
                    KeyCode::Char(' ') => {
                        if let Some(r) = recs.get(sel_adv)
                            && let Ok(saved) = vault.set_artifact_enabled(
                                ArtifactKind::Skill,
                                &r.skill_id,
                                false,
                                machine_name,
                            )
                        {
                            let _ = store.upsert_artifact_from_vault(vault, &saved);
                            status_msg = format!("{} -> disabled", saved.id);
                        }
                    }
                    KeyCode::Char('B') => {
                        let mut moved = 0usize;
                        for r in &recs {
                            if r.action == RecommendationAction::SwitchOnDemand
                                && r.use_count == 0
                                && let Ok(saved) = vault.set_artifact_delivery(
                                    ArtifactKind::Skill,
                                    &r.skill_id,
                                    SkillDelivery::OnDemand,
                                    machine_name,
                                )
                            {
                                let _ = store.upsert_artifact_from_vault(vault, &saved);
                                moved += 1;
                            }
                        }
                        status_msg = format!("Bulk moved {moved} never-used skill(s) to on_demand");
                    }
                    KeyCode::Char('x') => {
                        if let Some(r) = recs.get(sel_adv) {
                            modal = Modal::ConfirmRemove {
                                kind: ArtifactKind::Skill,
                                id: r.skill_id.clone(),
                            };
                        }
                    }
                    _ => {}
                },
                3 => match key.code {
                    KeyCode::Char('j') | KeyCode::Down => {
                        sel_grp = (sel_grp + 1).min(groups.len().saturating_sub(1))
                    }
                    KeyCode::Char('k') | KeyCode::Up => sel_grp = sel_grp.saturating_sub(1),
                    KeyCode::Char('n') => modal = Modal::NewGroup(String::new()),
                    KeyCode::Char(' ') => {
                        if let Some(g) = groups.get(sel_grp) {
                            let next = !g.enabled;
                            let _ = vault.apply_group_enabled(&g.id, next, machine_name);
                            let _ = store.rebuild_from_vault(vault);
                            status_msg = format!(
                                "Group {} -> {}",
                                g.id,
                                if next { "enabled" } else { "disabled" }
                            );
                        }
                    }
                    KeyCode::Char('d') => {
                        if let Some(g) = groups.get(sel_grp) {
                            let _ = vault.apply_group_delivery(
                                &g.id,
                                SkillDelivery::OnDemand,
                                machine_name,
                            );
                            let _ = store.rebuild_from_vault(vault);
                            status_msg = format!("Group {} members -> on_demand", g.id);
                        }
                    }
                    KeyCode::Char('x') => {
                        if let Some(g) = groups.get(sel_grp) {
                            modal = Modal::ConfirmDeleteGroup(g.id.clone());
                        }
                    }
                    _ => {}
                },
                4 => match key.code {
                    KeyCode::Char('j') | KeyCode::Down => {
                        sel_conf = (sel_conf + 1).min(conflicts.len().saturating_sub(1))
                    }
                    KeyCode::Char('k') | KeyCode::Up => sel_conf = sel_conf.saturating_sub(1),
                    KeyCode::Char('K') => {
                        if let Some(c) = conflicts.get(sel_conf) {
                            let _ =
                                resolve_conflict(vault, store, &c.id, "keep_local", machine_name);
                            status_msg = format!("Kept local for {}", c.artifact_id);
                        }
                    }
                    KeyCode::Char('r') => {
                        if let Some(c) = conflicts.get(sel_conf) {
                            let _ = resolve_conflict(
                                vault,
                                store,
                                &c.id,
                                "accept_remote",
                                machine_name,
                            );
                            status_msg = format!("Accepted remote for {}", c.artifact_id);
                        }
                    }
                    KeyCode::Char('x') => {
                        if let Some(c) = conflicts.get(sel_conf) {
                            let _ = resolve_conflict(vault, store, &c.id, "dismiss", machine_name);
                            status_msg = format!("Dismissed {}", c.artifact_id);
                        }
                    }
                    _ => {}
                },
                _ => {}
            }
        }
    }
}

fn run_sync_blocking(
    vault: &Vault,
    store: &Store,
    cfg: &AppConfig,
    home: &std::path::Path,
) -> String {
    let vault = vault.clone();
    let store = store.clone();
    let cfg = cfg.clone();
    let home = home.to_path_buf();
    let handle = std::thread::spawn(move || {
        let Ok(rt) = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
        else {
            return "Failed to start sync runtime".to_owned();
        };
        rt.block_on(async move {
            match SyncClient::from_config(&cfg) {
                Ok(Some(client)) => {
                    match sync_vault_with_server(&vault, &store, &client, &cfg, &home).await {
                        Ok(rep) => format!(
                            "Synced: +{} pushed, -{} pulled, {} conflicts, {} events",
                            rep.pushed, rep.pulled, rep.conflicts, rep.events_drained
                        ),
                        Err(e) => format!("Sync failed: {e}"),
                    }
                }
                Ok(None) => "Standalone mode (no VPS configured)".to_owned(),
                Err(e) => format!("Sync config error: {e}"),
            }
        })
    });
    handle
        .join()
        .unwrap_or_else(|_| "Sync thread panicked".to_owned())
}

#[allow(clippy::too_many_arguments)]
fn draw_shell(
    f: &mut Frame<'_>,
    i18n: &I18n,
    lang: Lang,
    tab: usize,
    stats: &sm_store::DashboardStats,
    budgets: &[sm_store::HarnessBudgetRow],
    by_harness: &[sm_store::UsageByHarnessRow],
    rows: &[ArtifactRow],
    recs: &[sm_core::SkillRecommendation],
    groups: &[SkillGroup],
    conflicts: &[sm_core::ConflictRecord],
    machines: &[sm_core::MachineInfo],
    sel_skill: usize,
    sel_adv: usize,
    sel_grp: usize,
    sel_conf: usize,
    filter_text: &str,
    status_filter: SkillFilter,
    sort_mode: SortMode,
    status_msg: &str,
    modal: &Modal,
) {
    let chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(3),
            Constraint::Length(2),
            Constraint::Min(10),
            Constraint::Length(2),
        ])
        .split(f.area());

    let titles = [
        format!("1 {}", i18n.t("nav-dashboard")),
        format!("2 Skills ({})", rows.len()),
        format!("3 {} ({})", i18n.t("nav-advisor"), recs.len()),
        format!("4 {} ({})", i18n.t("nav-groups"), groups.len()),
        format!("5 {} ({})", i18n.t("nav-conflicts"), conflicts.len()),
        format!("6 {} ({})", i18n.t("nav-machines"), machines.len()),
    ];
    let tabs = Tabs::new(
        titles
            .iter()
            .map(|t| Line::from(t.as_str()))
            .collect::<Vec<_>>(),
    )
    .block(
        Block::default()
            .borders(Borders::ALL)
            .title(format!(" {} ", i18n.t("app-name"))),
    )
    .select(tab)
    .highlight_style(Style::default().fg(ACCENT).add_modifier(Modifier::BOLD));
    f.render_widget(tabs, chunks[0]);

    // Brief executive report strip visible on every tab.
    let strip = Line::from(vec![
        Span::styled(" Skills ", Style::default().fg(Color::DarkGray)),
        Span::styled(
            format!("{}● ", stats.native_skills),
            Style::default().fg(ACCENT),
        ),
        Span::styled(
            format!("{}◐ ", stats.on_demand_skills),
            Style::default().fg(Color::Cyan),
        ),
        Span::styled(
            format!("{}○ ", stats.disabled_skills),
            Style::default().fg(Color::DarkGray),
        ),
        Span::styled(
            format!("({} idle)  ", stats.cold_skills),
            Style::default().fg(WARN),
        ),
        Span::styled(
            format!("Budget ~{} tok ", stats.active_catalog_tokens),
            Style::default().fg(Color::White),
        ),
        Span::styled(
            format!("(~{} reclaimable)  ", stats.reclaimable_tokens),
            Style::default().fg(WARN),
        ),
        Span::styled(
            format!(
                "Events {}  Machines {}  Conflicts {}",
                stats.total_usage_events, stats.total_machines, stats.open_conflicts
            ),
            Style::default().fg(Color::Gray),
        ),
    ]);
    f.render_widget(
        Paragraph::new(strip).block(Block::default().borders(Borders::BOTTOM)),
        chunks[1],
    );

    match tab {
        0 => draw_report(f, chunks[2], i18n, stats, budgets, by_harness, recs),
        1 => draw_skills_split(
            f,
            chunks[2],
            lang,
            rows,
            groups,
            recs,
            sel_skill,
            filter_text,
            status_filter,
            sort_mode,
        ),
        2 => draw_advisor(f, chunks[2], i18n, recs, sel_adv),
        3 => draw_groups(f, chunks[2], i18n, groups, sel_grp),
        4 => draw_conflicts(f, chunks[2], i18n, conflicts, sel_conf),
        _ => draw_machines(f, chunks[2], i18n, machines),
    }

    let tab_keys = match (tab, lang) {
        (1, Lang::En) => {
            "Enter/e Edit  E $EDITOR  Space Enable/Off  d Delivery  g Group  / Find  f Filter  o Sort  x Remove"
        }
        (1, Lang::PtBr) => {
            "Enter/e Editar  E $EDITOR  Espaço Ativar/Off  d Entrega  g Grupo  / Buscar  f Filtro  o Ordenar  x Remover"
        }
        (2, Lang::En) => "d On-Demand  Space Disable  B Bulk unused->On-Demand  x Remove",
        (2, Lang::PtBr) => {
            "d Sob demanda  Espaço Desativar  B Lote não usadas->Sob demanda  x Remover"
        }
        (3, Lang::En) => "n New group  Space Enable/Off group  d Group->On-Demand  x Delete group",
        (3, Lang::PtBr) => {
            "n Novo grupo  Espaço Ativar/Off grupo  d Grupo->Sob demanda  x Excluir grupo"
        }
        (4, Lang::En) => "K Keep local  r Accept remote  x Dismiss",
        (4, Lang::PtBr) => "K Manter local  r Aceitar remoto  x Ignorar",
        (_, Lang::En) => "1-6/Tab Switch view  s Sync  a Apply  l EN/PT-BR  ? Help  q Quit",
        (_, Lang::PtBr) => "1-6/Tab Abas  s Sincronizar  a Aplicar  l EN/PT-BR  ? Ajuda  q Sair",
    };
    let footer = vec![
        Line::from(Span::styled(
            tab_keys,
            Style::default().fg(Color::Black).bg(Color::Gray),
        )),
        Line::from(Span::styled(
            if status_msg.is_empty() {
                "Ready. Press ? for full shortcuts & editor guide."
            } else {
                status_msg
            },
            Style::default().fg(ACCENT),
        )),
    ];
    f.render_widget(Paragraph::new(footer), chunks[3]);

    draw_modal(f, lang, modal, groups);
}

fn draw_report(
    f: &mut Frame<'_>,
    area: Rect,
    i18n: &I18n,
    stats: &sm_store::DashboardStats,
    budgets: &[sm_store::HarnessBudgetRow],
    by_harness: &[sm_store::UsageByHarnessRow],
    recs: &[sm_core::SkillRecommendation],
) {
    let cols = Layout::default()
        .direction(Direction::Horizontal)
        .constraints([Constraint::Percentage(55), Constraint::Percentage(45)])
        .split(area);

    let max_tok = budgets
        .iter()
        .map(|b| b.active_catalog_tokens)
        .max()
        .unwrap_or(1)
        .max(1);
    let mut left = vec![
        Line::from(Span::styled(
            i18n.t("section-harness-budget"),
            Style::default().fg(ACCENT).add_modifier(Modifier::BOLD),
        )),
        Line::from(""),
    ];
    for b in budgets {
        let width = ((b.active_catalog_tokens * 20) / max_tok) as usize;
        let bar = format!(
            "{}{}",
            "█".repeat(width),
            "░".repeat(20usize.saturating_sub(width))
        );
        left.push(Line::from(format!(
            " {:11} [{}] {:5} tok ({}● {}◐ {}○)",
            b.harness.as_str(),
            bar,
            b.active_catalog_tokens,
            b.native_skills,
            b.on_demand_skills,
            b.disabled_skills
        )));
    }
    left.push(Line::from(""));
    left.push(Line::from(format!(
        " Saved by on-demand/disabled: ~{} tok  |  Reclaimable now: ~{} tok",
        stats.saved_catalog_tokens, stats.reclaimable_tokens
    )));
    f.render_widget(
        Paragraph::new(left).block(
            Block::default()
                .borders(Borders::ALL)
                .title(i18n.t("nav-dashboard")),
        ),
        cols[0],
    );

    let mut right = vec![Line::from(Span::styled(
        i18n.t("section-usage-by-harness"),
        Style::default().fg(ACCENT).add_modifier(Modifier::BOLD),
    ))];
    for u in by_harness.iter().take(6) {
        right.push(Line::from(format!(
            "  {:12} {:5} events  ({} skills)",
            u.harness, u.event_count, u.distinct_skills
        )));
    }
    right.push(Line::from(""));
    right.push(Line::from(Span::styled(
        i18n.t("section-advisor"),
        Style::default().fg(WARN).add_modifier(Modifier::BOLD),
    )));
    if recs.is_empty() {
        right.push(Line::from("  All skills look well balanced."));
    } else {
        for r in recs.iter().take(6) {
            right.push(Line::from(format!(
                "  {} -> {} (~{} tok)",
                r.skill_id,
                r.action.as_str(),
                r.reclaimable_tokens
            )));
        }
    }
    f.render_widget(
        Paragraph::new(right).block(Block::default().borders(Borders::ALL).title("Brief report")),
        cols[1],
    );
}

#[allow(clippy::too_many_arguments)]
fn draw_skills_split(
    f: &mut Frame<'_>,
    area: Rect,
    lang: Lang,
    rows: &[ArtifactRow],
    groups: &[SkillGroup],
    recs: &[sm_core::SkillRecommendation],
    selected: usize,
    filter_text: &str,
    status_filter: SkillFilter,
    sort_mode: SortMode,
) {
    let cols = Layout::default()
        .direction(Direction::Horizontal)
        .constraints([Constraint::Percentage(62), Constraint::Percentage(38)])
        .split(area);

    let header = Row::new(["", "Skill", "Group/Col", "Tok", "Uses", "Last"])
        .style(Style::default().fg(WARN).add_modifier(Modifier::BOLD));
    let body: Vec<Row<'_>> = rows
        .iter()
        .map(|r| {
            let (sym, col) = if !r.meta.enabled {
                ("○", Color::DarkGray)
            } else if r.meta.delivery == SkillDelivery::OnDemand {
                ("◐", Color::Cyan)
            } else {
                ("●", ACCENT)
            };
            Row::new([
                Cell::from(sym).style(Style::default().fg(col)),
                Cell::from(r.meta.id.clone()),
                Cell::from(r.meta.collection.clone()),
                Cell::from(r.catalog_tokens.to_string()),
                Cell::from(r.use_count.to_string()),
                Cell::from(
                    r.last_use
                        .as_deref()
                        .map(|s| s.chars().take(10).collect::<String>())
                        .unwrap_or_else(|| "-".to_owned()),
                ),
            ])
        })
        .collect();
    let title = format!(
        " Skills [{} | sort:{} | /{}] ",
        status_filter.label(lang),
        sort_mode.label(lang),
        filter_text
    );
    let table = Table::new(
        body,
        [
            Constraint::Length(2),
            Constraint::Percentage(42),
            Constraint::Percentage(20),
            Constraint::Length(6),
            Constraint::Length(6),
            Constraint::Length(12),
        ],
    )
    .header(header)
    .block(Block::default().borders(Borders::ALL).title(title))
    .row_highlight_style(
        Style::default()
            .bg(Color::Rgb(42, 54, 49))
            .add_modifier(Modifier::BOLD),
    );
    let mut state = TableState::default().with_selected((!rows.is_empty()).then_some(selected));
    f.render_stateful_widget(table, cols[0], &mut state);

    // Live Brief Report Inspector.
    let detail = if let Some(row) = rows.get(selected) {
        let member_groups: Vec<&str> = groups
            .iter()
            .filter(|g| g.members.contains(&row.meta.id))
            .map(|g| g.name.as_str())
            .collect();
        let advice = recs
            .iter()
            .find(|rc| rc.skill_id == row.meta.id)
            .map(|rc| format!("{} — {}", rc.action.as_str(), rc.reason))
            .unwrap_or_else(|| "Healthy / active".to_owned());
        vec![
            Line::from(Span::styled(
                row.meta.id.clone(),
                Style::default().fg(ACCENT).add_modifier(Modifier::BOLD),
            )),
            Line::from(row.meta.description.clone()),
            Line::from(""),
            Line::from(format!(
                "Enabled: {}  |  Delivery: {}",
                row.meta.enabled, row.meta.delivery
            )),
            Line::from(format!(
                "Collection: {}  |  Groups: {}",
                row.meta.collection,
                if member_groups.is_empty() {
                    "-".to_owned()
                } else {
                    member_groups.join(", ")
                }
            )),
            Line::from(format!(
                "Origin: {}  |  License: {}",
                row.meta.origin.kind_label(),
                row.meta.license.as_deref().unwrap_or("-")
            )),
            Line::from(format!(
                "Tokens: ~{} prompt / ~{} body",
                row.catalog_tokens, row.body_tokens
            )),
            Line::from(format!(
                "Uses: {}  |  Harnesses: {}",
                row.use_count,
                if row.harnesses_used.is_empty() {
                    "-".to_owned()
                } else {
                    row.harnesses_used.join(", ")
                }
            )),
            Line::from(format!(
                "First: {}",
                row.first_use
                    .as_deref()
                    .map(|s| s.chars().take(19).collect::<String>())
                    .unwrap_or_else(|| "-".to_owned())
            )),
            Line::from(format!(
                "Last:  {}",
                row.last_use
                    .as_deref()
                    .map(|s| s.chars().take(19).collect::<String>())
                    .unwrap_or_else(|| "-".to_owned())
            )),
            Line::from(""),
            Line::from(Span::styled(
                format!("Advisor: {advice}"),
                Style::default().fg(WARN),
            )),
        ]
    } else {
        vec![Line::from("No skill selected.")]
    };
    f.render_widget(
        Paragraph::new(detail)
            .wrap(Wrap { trim: true })
            .block(Block::default().borders(Borders::ALL).title(" Inspector ")),
        cols[1],
    );
}

fn draw_advisor(
    f: &mut Frame<'_>,
    area: Rect,
    i18n: &I18n,
    recs: &[sm_core::SkillRecommendation],
    selected: usize,
) {
    let header = Row::new(["Action", "Skill", "Uses", "Reclaim", "Reason"])
        .style(Style::default().fg(WARN).add_modifier(Modifier::BOLD));
    let body: Vec<Row<'_>> = recs
        .iter()
        .map(|r| {
            let color = match r.action {
                RecommendationAction::SwitchOnDemand => Color::Cyan,
                RecommendationAction::Disable => WARN,
                RecommendationAction::ConsiderRemove => BAD,
            };
            Row::new([
                Cell::from(r.action.as_str().to_owned()).style(Style::default().fg(color)),
                Cell::from(r.skill_id.clone()),
                Cell::from(r.use_count.to_string()),
                Cell::from(format!("{} tok", r.reclaimable_tokens)),
                Cell::from(r.reason.clone()),
            ])
        })
        .collect();
    let table = Table::new(
        body,
        [
            Constraint::Length(17),
            Constraint::Percentage(26),
            Constraint::Length(6),
            Constraint::Length(10),
            Constraint::Percentage(45),
        ],
    )
    .header(header)
    .block(
        Block::default()
            .borders(Borders::ALL)
            .title(format!(" {} ", i18n.t("section-advisor"))),
    )
    .row_highlight_style(Style::default().bg(Color::Rgb(42, 54, 49)));
    let mut state = TableState::default().with_selected((!recs.is_empty()).then_some(selected));
    f.render_stateful_widget(table, area, &mut state);
}

fn draw_groups(f: &mut Frame<'_>, area: Rect, i18n: &I18n, groups: &[SkillGroup], selected: usize) {
    let cols = Layout::default()
        .direction(Direction::Horizontal)
        .constraints([Constraint::Percentage(45), Constraint::Percentage(55)])
        .split(area);
    let body: Vec<Row<'_>> = groups
        .iter()
        .map(|g| {
            Row::new([
                Cell::from(if g.enabled { "●" } else { "○" })
                    .style(Style::default().fg(if g.enabled { ACCENT } else { Color::DarkGray })),
                Cell::from(g.name.clone()),
                Cell::from(format!("{} skills", g.members.len())),
            ])
        })
        .collect();
    let table = Table::new(
        body,
        [
            Constraint::Length(2),
            Constraint::Percentage(65),
            Constraint::Length(12),
        ],
    )
    .block(
        Block::default()
            .borders(Borders::ALL)
            .title(format!(" {} (n new) ", i18n.t("section-groups"))),
    )
    .row_highlight_style(Style::default().bg(Color::Rgb(42, 54, 49)));
    let mut state = TableState::default().with_selected((!groups.is_empty()).then_some(selected));
    f.render_stateful_widget(table, cols[0], &mut state);

    let right = if let Some(g) = groups.get(selected) {
        let mut lines = vec![
            Line::from(Span::styled(
                format!("{} ({})", g.name, g.id),
                Style::default().fg(ACCENT).add_modifier(Modifier::BOLD),
            )),
            Line::from(format!(
                "Status: {}",
                if g.enabled { "enabled" } else { "disabled" }
            )),
            Line::from(""),
            Line::from("Members:"),
        ];
        if g.members.is_empty() {
            lines.push(Line::from("  (empty; assign skills with 'g' on tab 2)"));
        } else {
            for m in &g.members {
                lines.push(Line::from(format!("  - {m}")));
            }
        }
        lines
    } else {
        vec![Line::from("No groups yet. Press 'n' to create one.")]
    };
    f.render_widget(
        Paragraph::new(right).block(
            Block::default()
                .borders(Borders::ALL)
                .title(" Group members "),
        ),
        cols[1],
    );
}

fn draw_conflicts(
    f: &mut Frame<'_>,
    area: Rect,
    i18n: &I18n,
    conflicts: &[sm_core::ConflictRecord],
    selected: usize,
) {
    let lines: Vec<Line<'_>> = if conflicts.is_empty() {
        vec![Line::from(i18n.t("label-empty-conflicts"))]
    } else {
        conflicts
            .iter()
            .enumerate()
            .map(|(i, c)| {
                let style = if i == selected {
                    Style::default().bg(Color::Rgb(42, 54, 49))
                } else {
                    Style::default()
                };
                Line::from(Span::styled(
                    format!(
                        "[{}] {}:{} | {}",
                        c.status, c.artifact_kind, c.artifact_id, c.diff_text
                    ),
                    style,
                ))
            })
            .collect()
    };
    f.render_widget(
        Paragraph::new(lines).wrap(Wrap { trim: false }).block(
            Block::default()
                .borders(Borders::ALL)
                .title(i18n.t("nav-conflicts")),
        ),
        area,
    );
}

fn draw_machines(f: &mut Frame<'_>, area: Rect, i18n: &I18n, machines: &[sm_core::MachineInfo]) {
    let header = Row::new(["Machine", "OS", "Rev", "Harnesses", "Last Seen", "Version"])
        .style(Style::default().fg(WARN).add_modifier(Modifier::BOLD));
    let body: Vec<Row<'_>> = machines
        .iter()
        .map(|m| {
            let hs: Vec<&str> = m.harnesses.iter().map(|h| h.as_str()).collect();
            Row::new([
                Cell::from(m.machine_name.clone()),
                Cell::from(m.os.as_str().to_owned()),
                Cell::from(format!("rev {}", m.catalog_revision)),
                Cell::from(hs.join(", ")),
                Cell::from(m.last_seen_at.chars().take(19).collect::<String>()),
                Cell::from(m.version.clone()),
            ])
        })
        .collect();
    let table = Table::new(
        body,
        [
            Constraint::Length(16),
            Constraint::Length(8),
            Constraint::Length(7),
            Constraint::Percentage(35),
            Constraint::Length(20),
            Constraint::Length(8),
        ],
    )
    .header(header)
    .block(
        Block::default()
            .borders(Borders::ALL)
            .title(i18n.t("nav-machines")),
    );
    f.render_widget(table, area);
}

fn draw_modal(f: &mut Frame<'_>, lang: Lang, modal: &Modal, groups: &[SkillGroup]) {
    match modal {
        Modal::None => {}
        Modal::Help => {
            let r = centered_rect(72, 18, f.area());
            f.render_widget(Clear, r);
            let txt = match lang {
                Lang::En => {
                    "Navigation: 1-6 / Tab switch tabs   j/k move   s Sync   a Apply   l EN/PT-BR   q Quit\n\nSkills tab:\n  Enter / e   Open built-in editor (non-modal, common shortcuts)\n  E           Open external $EDITOR\n  Space       Enable / Disable skill (keeps Vault copy)\n  d           Toggle Native / On-Demand (reclaim prompt tokens)\n  g           Assign skill to a group\n  /           Search   f Status filter   o Sort   x Remove\n\nBuilt-in editor:\n  Ctrl+S Save   Ctrl+F Find   Ctrl+Z Undo   Ctrl+Y Redo\n  Ctrl+K Cut line   Ctrl+D Duplicate line   Ctrl+B Next file\n  Ctrl+E External $EDITOR   Ctrl+Q / Esc Close"
                }
                Lang::PtBr => {
                    "Navegação: 1-6 / Tab abas   j/k mover   s Sincronizar   a Aplicar   l EN/PT-BR   q Sair\n\nAba Skills:\n  Enter / e   Abrir editor embutido (atalhos comuns)\n  E           Abrir $EDITOR externo\n  Espaço      Ativar / Desativar skill (mantém no vault)\n  d           Alternar Nativa / Sob demanda (economizar tokens)\n  g           Atribuir skill a um grupo\n  /           Buscar   f Filtro status   o Ordenar   x Remover\n\nEditor embutido:\n  Ctrl+S Salvar   Ctrl+F Buscar   Ctrl+Z Desfazer   Ctrl+Y Refazer\n  Ctrl+K Cortar linha   Ctrl+D Duplicar linha   Ctrl+B Próximo arquivo\n  Ctrl+E $EDITOR externo   Ctrl+Q / Esc Sair"
                }
            };
            f.render_widget(
                Paragraph::new(txt)
                    .block(Block::default().borders(Borders::ALL).title(" Help (?) ")),
                r,
            );
        }
        Modal::Search => {
            let r = centered_rect(50, 5, f.area());
            f.render_widget(Clear, r);
            f.render_widget(
                Paragraph::new("Type query and press Enter (Esc closes).")
                    .block(Block::default().borders(Borders::ALL).title(" Search (/) ")),
                r,
            );
        }
        Modal::NewGroup(buf) => {
            let r = centered_rect(50, 5, f.area());
            f.render_widget(Clear, r);
            f.render_widget(
                Paragraph::new(format!("Name: {buf}_")).block(
                    Block::default()
                        .borders(Borders::ALL)
                        .title(" New group (Enter create, Esc cancel) "),
                ),
                r,
            );
        }
        Modal::ConfirmRemove { kind, id } => {
            let r = centered_rect(54, 6, f.area());
            f.render_widget(Clear, r);
            f.render_widget(
                Paragraph::new(format!("Remove {kind}:{id} from Vault and record tombstone?\n\n  [Y] Confirm   [N/Esc] Cancel"))
                    .block(Block::default().borders(Borders::ALL).title(" Confirm remove ").style(Style::default().fg(BAD))),
                r,
            );
        }
        Modal::ConfirmDeleteGroup(gid) => {
            let r = centered_rect(54, 6, f.area());
            f.render_widget(Clear, r);
            f.render_widget(
                Paragraph::new(format!("Delete group '{gid}'? Member skills stay safe.\n\n  [Y] Confirm   [N/Esc] Cancel"))
                    .block(Block::default().borders(Borders::ALL).title(" Delete group ").style(Style::default().fg(WARN))),
                r,
            );
        }
        Modal::AssignGroup { skill_id, idx } => {
            let r = centered_rect(52, (groups.len() as u16 + 4).clamp(6, 16), f.area());
            f.render_widget(Clear, r);
            let lines: Vec<Line<'_>> = groups
                .iter()
                .enumerate()
                .map(|(i, g)| {
                    let has = g.members.contains(skill_id);
                    let marker = if has { "[x]" } else { "[ ]" };
                    let st = if i == *idx {
                        Style::default().bg(Color::Rgb(42, 54, 49)).fg(ACCENT)
                    } else {
                        Style::default()
                    };
                    Line::from(Span::styled(format!(" {marker} {} ({})", g.name, g.id), st))
                })
                .collect();
            f.render_widget(
                Paragraph::new(lines).block(
                    Block::default()
                        .borders(Borders::ALL)
                        .title(format!(" Assign {skill_id} ")),
                ),
                r,
            );
        }
    }
}

fn status_rank(r: &ArtifactRow) -> u8 {
    if !r.meta.enabled {
        2
    } else if r.meta.delivery == SkillDelivery::OnDemand {
        1
    } else {
        0
    }
}

fn clamp_sel(sel: usize, len: usize) -> usize {
    if len == 0 { 0 } else { sel.min(len - 1) }
}

fn slugify(raw: &str) -> String {
    let mut out = String::new();
    let mut dash = false;
    for c in raw.trim().chars() {
        if c.is_ascii_alphanumeric() {
            out.push(c.to_ascii_lowercase());
            dash = false;
        } else if !dash && !out.is_empty() {
            out.push('-');
            dash = true;
        }
    }
    out.trim_matches('-').to_owned()
}

fn centered_rect(width: u16, height: u16, area: Rect) -> Rect {
    let x = area.x + area.width.saturating_sub(width) / 2;
    let y = area.y + area.height.saturating_sub(height) / 2;
    Rect::new(x, y, width.min(area.width), height.min(area.height))
}

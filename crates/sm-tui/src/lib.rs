//! Lightweight Ratatui terminal UI for Skill Meister (local and SSH-friendly).

use std::io;
use std::process::Command;
use std::time::Duration;

use crossterm::event::{self, Event, KeyCode, KeyEventKind};
use crossterm::execute;
use crossterm::terminal::{
    EnterAlternateScreen, LeaveAlternateScreen, disable_raw_mode, enable_raw_mode,
};
use ratatui::backend::CrosstermBackend;
use ratatui::layout::{Constraint, Direction, Layout};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Borders, Cell, Paragraph, Row, Table, TableState, Tabs};
use ratatui::{Frame, Terminal};
use sm_core::i18n::{I18n, Lang};
use sm_core::model::{ArtifactKind, SkillDelivery, now_rfc3339};
use sm_store::{ArtifactFilter, Store};
use sm_vault::Vault;

/// Launches the interactive TUI over the given Vault and Store.
///
/// # Errors
/// Returns an I/O error if terminal setup or rendering fails.
pub fn run_tui(
    vault: &Vault,
    store: &Store,
    cold_days: u64,
    machine_name: &str,
    initial_lang: Lang,
) -> io::Result<()> {
    enable_raw_mode()?;
    let mut stdout = io::stdout();
    execute!(stdout, EnterAlternateScreen)?;
    let backend = CrosstermBackend::new(stdout);
    let mut terminal = Terminal::new(backend)?;

    let res = tui_loop(
        &mut terminal,
        vault,
        store,
        cold_days,
        machine_name,
        initial_lang,
    );

    let _ = disable_raw_mode();
    let _ = execute!(terminal.backend_mut(), LeaveAlternateScreen);
    let _ = terminal.show_cursor();
    res
}

fn tui_loop(
    terminal: &mut Terminal<CrosstermBackend<io::Stdout>>,
    vault: &Vault,
    store: &Store,
    cold_days: u64,
    machine_name: &str,
    initial_lang: Lang,
) -> io::Result<()> {
    let mut tab = 0usize;
    let mut lang = initial_lang;
    let mut selected = 0usize;
    let mut filter_text = String::new();
    let mut searching = false;
    let mut status_msg = String::new();

    loop {
        let i18n = I18n::new(lang);
        let stats = store.dashboard_stats(cold_days).unwrap_or_default();
        let budgets = store.harness_token_budgets().unwrap_or_default();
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
        rows.sort_by(|a, b| {
            b.use_count
                .cmp(&a.use_count)
                .then(a.meta.id.cmp(&b.meta.id))
        });
        if selected >= rows.len() && !rows.is_empty() {
            selected = rows.len() - 1;
        }

        terminal.draw(|f| {
            draw_ui(
                f,
                &i18n,
                tab,
                &stats,
                &budgets,
                &rows,
                &conflicts,
                &machines,
                selected,
                &filter_text,
                searching,
                &status_msg,
            );
        })?;

        if event::poll(Duration::from_millis(200))?
            && let Event::Key(key) = event::read()?
        {
            if key.kind != KeyEventKind::Press {
                continue;
            }
            if searching {
                match key.code {
                    KeyCode::Esc | KeyCode::Enter => searching = false,
                    KeyCode::Backspace => {
                        filter_text.pop();
                    }
                    KeyCode::Char(c) => filter_text.push(c),
                    _ => {}
                }
                continue;
            }
            match key.code {
                KeyCode::Char('q') => return Ok(()),
                KeyCode::Tab | KeyCode::Right => tab = (tab + 1) % 4,
                KeyCode::BackTab | KeyCode::Left => tab = (tab + 3) % 4,
                KeyCode::Char('1') => tab = 0,
                KeyCode::Char('2') => tab = 1,
                KeyCode::Char('3') => tab = 2,
                KeyCode::Char('4') => tab = 3,
                KeyCode::Char('j') | KeyCode::Down => {
                    if !rows.is_empty() {
                        selected = (selected + 1).min(rows.len() - 1);
                    }
                }
                KeyCode::Char('k') | KeyCode::Up => {
                    selected = selected.saturating_sub(1);
                }
                KeyCode::Char('/') => {
                    tab = 1;
                    searching = true;
                }
                KeyCode::Char('l') => {
                    lang = match lang {
                        Lang::En => Lang::PtBr,
                        Lang::PtBr => Lang::En,
                    };
                }
                KeyCode::Char('d') if tab == 1 => {
                    if let Some(row) = rows.get(selected)
                        && let Ok(mut meta) = vault.load_meta(row.meta.kind, &row.meta.id)
                    {
                        meta.delivery = if meta.delivery == SkillDelivery::Native {
                            SkillDelivery::OnDemand
                        } else {
                            SkillDelivery::Native
                        };
                        meta.base_revision = meta.revision;
                        meta.revision += 1;
                        meta.updated_at = now_rfc3339();
                        meta.updated_by_machine = machine_name.to_owned();
                        if let Ok(saved) =
                            vault.save_meta(meta, &format!("tui toggle delivery {}", row.meta.id))
                        {
                            let _ = store.upsert_artifact_from_vault(vault, &saved);
                            status_msg = format!("{} -> {}", saved.id, saved.delivery);
                        }
                    }
                }
                KeyCode::Char('e') if tab == 1 => {
                    if let Some(row) = rows.get(selected) {
                        let file_path = vault
                            .bundle_dir(row.meta.kind, &row.meta.id)
                            .join("SKILL.md");
                        let editor = std::env::var("EDITOR").unwrap_or_else(|_| "vi".to_owned());
                        let _ = disable_raw_mode();
                        let _ = execute!(terminal.backend_mut(), LeaveAlternateScreen);
                        let _ = Command::new(editor).arg(&file_path).status();
                        let _ = enable_raw_mode();
                        let _ = execute!(terminal.backend_mut(), EnterAlternateScreen);
                        let _ = terminal.clear();
                        if let Ok(content) = std::fs::read_to_string(&file_path)
                            && let Ok(saved) = vault.save_bundle_file(
                                row.meta.kind,
                                &row.meta.id,
                                "SKILL.md",
                                &content,
                                machine_name,
                            )
                        {
                            let _ = store.upsert_artifact_from_vault(vault, &saved);
                            status_msg = format!("Saved {}", saved.id);
                        }
                    }
                }
                _ => {}
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_ui(
    f: &mut Frame<'_>,
    i18n: &I18n,
    tab: usize,
    stats: &sm_store::DashboardStats,
    budgets: &[sm_store::HarnessBudgetRow],
    rows: &[sm_store::ArtifactRow],
    conflicts: &[sm_core::ConflictRecord],
    machines: &[sm_core::MachineInfo],
    selected: usize,
    filter_text: &str,
    searching: bool,
    status_msg: &str,
) {
    let chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(3),
            Constraint::Min(10),
            Constraint::Length(2),
        ])
        .split(f.area());

    let titles = [
        i18n.t("nav-dashboard"),
        format!("Skills ({})", rows.len()),
        format!("{} ({})", i18n.t("nav-conflicts"), conflicts.len()),
        format!("{} ({})", i18n.t("nav-machines"), machines.len()),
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
            .title(i18n.t("app-name")),
    )
    .select(tab)
    .highlight_style(
        Style::default()
            .fg(Color::Cyan)
            .add_modifier(Modifier::BOLD),
    );
    f.render_widget(tabs, chunks[0]);

    match tab {
        0 => {
            let mut lines = vec![
                Line::from(vec![
                    Span::styled(
                        format!("{}: {}  ", i18n.t("kpi-total-skills"), stats.total_skills),
                        Style::default().fg(Color::White),
                    ),
                    Span::styled(
                        format!("{}: {}  ", i18n.t("kpi-active-native"), stats.native_skills),
                        Style::default().fg(Color::Green),
                    ),
                    Span::styled(
                        format!("{}: {}  ", i18n.t("kpi-on-demand"), stats.on_demand_skills),
                        Style::default().fg(Color::Cyan),
                    ),
                    Span::styled(
                        format!("{}: {}  ", i18n.t("kpi-cold-skills"), stats.cold_skills),
                        Style::default().fg(Color::Yellow),
                    ),
                ]),
                Line::from(format!(
                    "{}: ~{} tok  |  {}: ~{} tok  |  Events: {}",
                    i18n.t("kpi-catalog-tokens"),
                    stats.active_catalog_tokens,
                    i18n.t("kpi-tokens-saved"),
                    stats.saved_catalog_tokens,
                    stats.total_usage_events,
                )),
                Line::from(""),
                Line::from(Span::styled(
                    i18n.t("section-harness-budget"),
                    Style::default().add_modifier(Modifier::BOLD),
                )),
            ];
            for b in budgets {
                lines.push(Line::from(format!(
                    "  {:12} native={:3}  on_demand={:3}  active={:5} tok  saved={:5} tok",
                    b.harness.as_str(),
                    b.native_skills,
                    b.on_demand_skills,
                    b.active_catalog_tokens,
                    b.saved_catalog_tokens
                )));
            }
            let p = Paragraph::new(lines).block(
                Block::default()
                    .borders(Borders::ALL)
                    .title(i18n.t("nav-dashboard")),
            );
            f.render_widget(p, chunks[1]);
        }
        1 => {
            let header = Row::new(["Skill", "Collection", "Delivery", "Tok", "Uses", "Last Use"])
                .style(
                    Style::default()
                        .fg(Color::Yellow)
                        .add_modifier(Modifier::BOLD),
                );
            let body: Vec<Row<'_>> = rows
                .iter()
                .map(|r| {
                    Row::new([
                        Cell::from(r.meta.id.clone()),
                        Cell::from(r.meta.collection.clone()),
                        Cell::from(r.meta.delivery.as_str().to_owned()),
                        Cell::from(r.catalog_tokens.to_string()),
                        Cell::from(r.use_count.to_string()),
                        Cell::from(
                            r.last_use
                                .as_deref()
                                .map(|s| s.chars().take(16).collect::<String>())
                                .unwrap_or_else(|| "-".to_owned()),
                        ),
                    ])
                })
                .collect();
            let title = if searching || !filter_text.is_empty() {
                format!("Skills [/{filter_text}]")
            } else {
                "Skills (j/k move, / filter, d toggle delivery, e $EDITOR)".to_owned()
            };
            let table = Table::new(
                body,
                [
                    Constraint::Percentage(32),
                    Constraint::Percentage(15),
                    Constraint::Percentage(12),
                    Constraint::Percentage(8),
                    Constraint::Percentage(8),
                    Constraint::Percentage(25),
                ],
            )
            .header(header)
            .block(Block::default().borders(Borders::ALL).title(title))
            .row_highlight_style(Style::default().bg(Color::DarkGray));
            let mut state =
                TableState::default().with_selected((!rows.is_empty()).then_some(selected));
            f.render_stateful_widget(table, chunks[1], &mut state);
        }
        2 => {
            let lines: Vec<Line<'_>> = if conflicts.is_empty() {
                vec![Line::from(i18n.t("label-empty-conflicts"))]
            } else {
                conflicts
                    .iter()
                    .map(|c| {
                        Line::from(format!(
                            "[{}] {}:{} — {}",
                            c.status, c.artifact_kind, c.artifact_id, c.diff_text
                        ))
                    })
                    .collect()
            };
            f.render_widget(
                Paragraph::new(lines).block(
                    Block::default()
                        .borders(Borders::ALL)
                        .title(i18n.t("nav-conflicts")),
                ),
                chunks[1],
            );
        }
        _ => {
            let lines: Vec<Line<'_>> = if machines.is_empty() {
                vec![Line::from("No connected machines yet.")]
            } else {
                machines
                    .iter()
                    .map(|m| {
                        Line::from(format!(
                            "{:16} {:8} rev {:4}  last={}  {}",
                            m.machine_name,
                            m.os.as_str(),
                            m.catalog_revision,
                            m.last_seen_at.chars().take(19).collect::<String>(),
                            m.version
                        ))
                    })
                    .collect()
            };
            f.render_widget(
                Paragraph::new(lines).block(
                    Block::default()
                        .borders(Borders::ALL)
                        .title(i18n.t("nav-machines")),
                ),
                chunks[1],
            );
        }
    }

    let help = if status_msg.is_empty() {
        "Tab/1-4 views  |  / search  |  d delivery  |  e $EDITOR  |  l EN/PT-BR  |  q quit"
            .to_owned()
    } else {
        format!("{status_msg}   |   q quit")
    };
    f.render_widget(
        Paragraph::new(help).style(Style::default().fg(Color::DarkGray)),
        chunks[2],
    );
}

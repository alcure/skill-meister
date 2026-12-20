//! Common-editor-style non-modal built-in text editor with hotkeys and brief skill report.

use std::process::Command;

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ratatui::Frame;
use ratatui::layout::{Constraint, Direction, Layout, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Borders, Clear, Paragraph};
use sm_core::i18n::Lang;
use sm_core::model::{ArtifactKind, SkillDelivery};
use sm_core::tokens::estimate_text_tokens;
use sm_store::{ArtifactRow, Store};
use sm_vault::Vault;

const MAX_UNDO: usize = 100;

/// Outcome returned after handling a key event inside the built-in editor.
pub enum EditorAction {
    /// Keep editing.
    Continue,
    /// Hand off the file on disk to external `$EDITOR`, then reload.
    OpenExternal(std::path::PathBuf),
    /// Close the editor and return to the parent TUI tab.
    Close(Option<String>),
}

/// Interactive non-modal text buffer mirroring common desktop/terminal editors.
pub struct BuiltinEditor {
    /// Artifact kind.
    pub kind: ArtifactKind,
    /// Artifact slug.
    pub id: String,
    /// Bundle file list.
    pub files: Vec<String>,
    /// Active relative file path.
    pub active_file: String,
    /// Lines of text.
    lines: Vec<String>,
    /// Cursor row index.
    row: usize,
    /// Cursor char column index.
    col: usize,
    /// Top visible row index.
    scroll_row: usize,
    /// True when unsaved changes exist.
    pub dirty: bool,
    undo_stack: Vec<(Vec<String>, usize, usize)>,
    redo_stack: Vec<(Vec<String>, usize, usize)>,
    find_mode: bool,
    find_query: String,
    confirm_close: bool,
    /// Brief skill telemetry snapshot displayed below hotkeys.
    report_line: String,
    /// Ephemeral feedback message.
    status: String,
    /// Last saved revision number, if saved.
    pub saved_any: bool,
}

impl BuiltinEditor {
    /// Creates an editor loaded with `active_file` inside the artifact bundle.
    #[must_use]
    pub fn open(vault: &Vault, row: &ArtifactRow, lang: Lang) -> Self {
        let files = vault
            .list_bundle_files(row.meta.kind, &row.meta.id)
            .unwrap_or_else(|_| vec!["SKILL.md".to_owned()]);
        let active_file = files
            .iter()
            .find(|f| *f == "SKILL.md")
            .cloned()
            .or_else(|| files.first().cloned())
            .unwrap_or_else(|| "SKILL.md".to_owned());
        let content = vault
            .read_bundle_file(row.meta.kind, &row.meta.id, &active_file)
            .unwrap_or_default();
        let report_line = build_brief_report(row, lang);
        Self::from_text(
            row.meta.kind,
            &row.meta.id,
            files,
            active_file,
            &content,
            report_line,
        )
    }

    /// Creates an editor directly from in-memory text (used in unit tests).
    #[must_use]
    pub fn from_text(
        kind: ArtifactKind,
        id: &str,
        files: Vec<String>,
        active_file: String,
        text: &str,
        report_line: String,
    ) -> Self {
        let mut lines: Vec<String> = text.lines().map(str::to_owned).collect();
        if text.ends_with('\n') {
            lines.push(String::new());
        }
        if lines.is_empty() {
            lines.push(String::new());
        }
        Self {
            kind,
            id: id.to_owned(),
            files,
            active_file,
            lines,
            row: 0,
            col: 0,
            scroll_row: 0,
            dirty: false,
            undo_stack: Vec::new(),
            redo_stack: Vec::new(),
            find_mode: false,
            find_query: String::new(),
            confirm_close: false,
            report_line,
            status: String::new(),
            saved_any: false,
        }
    }

    /// Serializes the buffer back to a UTF-8 string.
    #[must_use]
    pub fn content(&self) -> String {
        self.lines.join("\n")
    }

    /// Reloads the active file from disk after external `$EDITOR` returns.
    pub fn reload_from_vault(&mut self, vault: &Vault, store: &Store, machine_name: &str) {
        let path = vault
            .bundle_dir(self.kind, &self.id)
            .join(&self.active_file);
        if let Ok(text) = std::fs::read_to_string(&path)
            && let Ok(saved) =
                vault.save_bundle_file(self.kind, &self.id, &self.active_file, &text, machine_name)
        {
            let _ = store.upsert_artifact_from_vault(vault, &saved);
            self.load_text(&text);
            self.dirty = false;
            self.saved_any = true;
            self.status = format!("Reloaded {} (rev {})", self.active_file, saved.revision);
        }
    }

    fn load_text(&mut self, text: &str) {
        self.lines = text.lines().map(str::to_owned).collect();
        if text.ends_with('\n') {
            self.lines.push(String::new());
        }
        if self.lines.is_empty() {
            self.lines.push(String::new());
        }
        self.row = self.row.min(self.lines.len().saturating_sub(1));
        self.col = self.col.min(char_len(&self.lines[self.row]));
        self.undo_stack.clear();
        self.redo_stack.clear();
    }

    /// Handles a key event using standard non-modal shortcuts (`Ctrl+S`, `Ctrl+F`, `Ctrl+Z`, etc.).
    pub fn handle_key(
        &mut self,
        key: KeyEvent,
        vault: &Vault,
        store: &Store,
        machine_name: &str,
        lang: Lang,
    ) -> EditorAction {
        if self.confirm_close {
            match key.code {
                KeyCode::Char('y')
                | KeyCode::Char('Y')
                | KeyCode::Char('s')
                | KeyCode::Char('S') => {
                    self.save(vault, store, machine_name, lang);
                    return EditorAction::Close(Some(self.status.clone()));
                }
                KeyCode::Char('n')
                | KeyCode::Char('N')
                | KeyCode::Char('d')
                | KeyCode::Char('D') => {
                    return EditorAction::Close(Some(match lang {
                        Lang::En => format!("Discarded changes in {}", self.active_file),
                        Lang::PtBr => format!("Alterações descartadas em {}", self.active_file),
                    }));
                }
                KeyCode::Esc | KeyCode::Char('c') | KeyCode::Char('C') => {
                    self.confirm_close = false;
                    return EditorAction::Continue;
                }
                _ => return EditorAction::Continue,
            }
        }

        if self.find_mode {
            match key.code {
                KeyCode::Esc => {
                    self.find_mode = false;
                }
                KeyCode::Enter => {
                    self.find_next(lang);
                }
                KeyCode::Backspace => {
                    self.find_query.pop();
                }
                KeyCode::Char(c) if !key.modifiers.contains(KeyModifiers::CONTROL) => {
                    self.find_query.push(c);
                }
                _ => {}
            }
            return EditorAction::Continue;
        }

        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        match (ctrl, key.code) {
            (true, KeyCode::Char('s') | KeyCode::Char('S')) => {
                self.save(vault, store, machine_name, lang);
            }
            (true, KeyCode::Char('q') | KeyCode::Char('Q')) | (false, KeyCode::Esc) => {
                if self.dirty {
                    self.confirm_close = true;
                } else {
                    return EditorAction::Close(None);
                }
            }
            (true, KeyCode::Char('f') | KeyCode::Char('F')) => {
                self.find_mode = true;
            }
            (true, KeyCode::Char('z') | KeyCode::Char('Z')) => {
                self.undo();
            }
            (true, KeyCode::Char('y') | KeyCode::Char('Y')) => {
                self.redo();
            }
            (true, KeyCode::Char('k') | KeyCode::Char('K')) => {
                self.cut_line();
            }
            (true, KeyCode::Char('d') | KeyCode::Char('D')) => {
                self.duplicate_line();
            }
            (true, KeyCode::Char('b') | KeyCode::Char('B')) => {
                if self.files.len() > 1 && !self.dirty {
                    let cur = self
                        .files
                        .iter()
                        .position(|f| f == &self.active_file)
                        .unwrap_or(0);
                    let next = &self.files[(cur + 1) % self.files.len()];
                    if let Ok(text) = vault.read_bundle_file(self.kind, &self.id, next) {
                        self.active_file = next.clone();
                        self.row = 0;
                        self.col = 0;
                        self.scroll_row = 0;
                        self.load_text(&text);
                        self.status = format!("File: {}", self.active_file);
                    }
                } else if self.dirty {
                    self.status = match lang {
                        Lang::En => "Save (Ctrl+S) before switching bundle files".to_owned(),
                        Lang::PtBr => "Salve (Ctrl+S) antes de trocar de arquivo".to_owned(),
                    };
                }
            }
            (true, KeyCode::Char('e') | KeyCode::Char('E')) => {
                let path = vault
                    .bundle_dir(self.kind, &self.id)
                    .join(&self.active_file);
                return EditorAction::OpenExternal(path);
            }
            (true, KeyCode::Left) => self.move_word_left(),
            (true, KeyCode::Right) => self.move_word_right(),
            (false, KeyCode::Left) => self.move_left(),
            (false, KeyCode::Right) => self.move_right(),
            (false, KeyCode::Up) => self.move_up(),
            (false, KeyCode::Down) => self.move_down(),
            (false, KeyCode::Home) => self.col = 0,
            (false, KeyCode::End) => self.col = char_len(&self.lines[self.row]),
            (false, KeyCode::PageUp) => {
                self.row = self.row.saturating_sub(15);
                self.col = self.col.min(char_len(&self.lines[self.row]));
            }
            (false, KeyCode::PageDown) => {
                self.row = (self.row + 15).min(self.lines.len().saturating_sub(1));
                self.col = self.col.min(char_len(&self.lines[self.row]));
            }
            (false, KeyCode::Enter) => self.insert_newline(),
            (false, KeyCode::Backspace) => self.backspace(),
            (false, KeyCode::Delete) => self.delete_char(),
            (false, KeyCode::Tab) => {
                self.push_undo();
                self.insert_str_raw("  ");
            }
            (false, KeyCode::Char(c)) => {
                self.push_undo();
                self.insert_char_raw(c);
            }
            _ => {}
        }
        EditorAction::Continue
    }

    /// Saves buffer to Vault, commits Git, and updates SQLite index.
    pub fn save(&mut self, vault: &Vault, store: &Store, machine_name: &str, lang: Lang) {
        let text = self.content();
        match vault.save_bundle_file(self.kind, &self.id, &self.active_file, &text, machine_name) {
            Ok(meta) => {
                let _ = store.upsert_artifact_from_vault(vault, &meta);
                self.dirty = false;
                self.saved_any = true;
                self.status = match lang {
                    Lang::En => format!("Saved {} (rev {})", self.active_file, meta.revision),
                    Lang::PtBr => format!("Salvo {} (rev {})", self.active_file, meta.revision),
                };
            }
            Err(e) => {
                self.status = format!("Save error: {e}");
            }
        }
    }

    fn push_undo(&mut self) {
        if self.undo_stack.len() >= MAX_UNDO {
            self.undo_stack.remove(0);
        }
        self.undo_stack
            .push((self.lines.clone(), self.row, self.col));
        self.redo_stack.clear();
    }

    /// Undoes the last buffer edit.
    pub fn undo(&mut self) {
        if let Some((lines, row, col)) = self.undo_stack.pop() {
            self.redo_stack
                .push((self.lines.clone(), self.row, self.col));
            self.lines = lines;
            self.row = row.min(self.lines.len().saturating_sub(1));
            self.col = col.min(char_len(&self.lines[self.row]));
            self.dirty = true;
        }
    }

    /// Redoes the last undone edit.
    pub fn redo(&mut self) {
        if let Some((lines, row, col)) = self.redo_stack.pop() {
            self.undo_stack
                .push((self.lines.clone(), self.row, self.col));
            self.lines = lines;
            self.row = row.min(self.lines.len().saturating_sub(1));
            self.col = col.min(char_len(&self.lines[self.row]));
            self.dirty = true;
        }
    }

    /// Inserts a single character at the cursor.
    pub fn insert_char(&mut self, c: char) {
        self.push_undo();
        self.insert_char_raw(c);
    }

    fn insert_char_raw(&mut self, c: char) {
        let byte_idx = char_to_byte(&self.lines[self.row], self.col);
        self.lines[self.row].insert(byte_idx, c);
        self.col += 1;
        self.dirty = true;
    }

    fn insert_str_raw(&mut self, s: &str) {
        let byte_idx = char_to_byte(&self.lines[self.row], self.col);
        self.lines[self.row].insert_str(byte_idx, s);
        self.col += s.chars().count();
        self.dirty = true;
    }

    /// Splits current line at cursor and preserves leading indentation.
    pub fn insert_newline(&mut self) {
        self.push_undo();
        let line = &self.lines[self.row];
        let indent: String = line
            .chars()
            .take_while(|c| *c == ' ' || *c == '\t')
            .collect();
        let byte_idx = char_to_byte(line, self.col);
        let tail = line[byte_idx..].to_owned();
        self.lines[self.row].truncate(byte_idx);
        let new_line = format!("{indent}{tail}");
        let new_col = indent.chars().count();
        self.row += 1;
        self.lines.insert(self.row, new_line);
        self.col = new_col;
        self.dirty = true;
    }

    /// Deletes the character before the cursor, merging with the previous line at column 0.
    pub fn backspace(&mut self) {
        if self.col == 0 && self.row == 0 {
            return;
        }
        self.push_undo();
        if self.col > 0 {
            let line = &mut self.lines[self.row];
            let start = char_to_byte(line, self.col - 1);
            let end = char_to_byte(line, self.col);
            line.replace_range(start..end, "");
            self.col -= 1;
        } else {
            let cur = self.lines.remove(self.row);
            self.row -= 1;
            self.col = char_len(&self.lines[self.row]);
            self.lines[self.row].push_str(&cur);
        }
        self.dirty = true;
    }

    /// Deletes the character under the cursor, merging the next line at end-of-line.
    pub fn delete_char(&mut self) {
        let len = char_len(&self.lines[self.row]);
        if self.col >= len && self.row + 1 >= self.lines.len() {
            return;
        }
        self.push_undo();
        if self.col < len {
            let line = &mut self.lines[self.row];
            let start = char_to_byte(line, self.col);
            let end = char_to_byte(line, self.col + 1);
            line.replace_range(start..end, "");
        } else {
            let next = self.lines.remove(self.row + 1);
            self.lines[self.row].push_str(&next);
        }
        self.dirty = true;
    }

    /// Removes the current line (keeps at least one empty line).
    pub fn cut_line(&mut self) {
        self.push_undo();
        if self.lines.len() == 1 {
            self.lines[0].clear();
            self.col = 0;
        } else {
            self.lines.remove(self.row);
            if self.row >= self.lines.len() {
                self.row = self.lines.len() - 1;
            }
            self.col = self.col.min(char_len(&self.lines[self.row]));
        }
        self.dirty = true;
    }

    /// Duplicates the current line immediately below.
    pub fn duplicate_line(&mut self) {
        self.push_undo();
        let copy = self.lines[self.row].clone();
        self.lines.insert(self.row + 1, copy);
        self.row += 1;
        self.dirty = true;
    }

    /// Finds the next occurrence of `find_query` wrapping around the document.
    pub fn find_next(&mut self, lang: Lang) -> bool {
        let q = self.find_query.to_lowercase();
        if q.is_empty() {
            return false;
        }
        let total = self.lines.len();
        for offset in 0..total {
            let r = (self.row + offset) % total;
            let hay = self.lines[r].to_lowercase();
            let start_char = if offset == 0 { self.col + 1 } else { 0 };
            let start_byte = char_to_byte(&hay, start_char.min(char_len(&hay)));
            if let Some(pos) = hay[start_byte..].find(&q) {
                self.row = r;
                self.col = hay[..start_byte + pos].chars().count();
                self.status = format!("Match at Ln {}", r + 1);
                return true;
            }
        }
        self.status = match lang {
            Lang::En => format!("Not found: {}", self.find_query),
            Lang::PtBr => format!("Não encontrado: {}", self.find_query),
        };
        false
    }

    fn move_left(&mut self) {
        if self.col > 0 {
            self.col -= 1;
        } else if self.row > 0 {
            self.row -= 1;
            self.col = char_len(&self.lines[self.row]);
        }
    }

    fn move_right(&mut self) {
        let len = char_len(&self.lines[self.row]);
        if self.col < len {
            self.col += 1;
        } else if self.row + 1 < self.lines.len() {
            self.row += 1;
            self.col = 0;
        }
    }

    fn move_up(&mut self) {
        if self.row > 0 {
            self.row -= 1;
            self.col = self.col.min(char_len(&self.lines[self.row]));
        }
    }

    fn move_down(&mut self) {
        if self.row + 1 < self.lines.len() {
            self.row += 1;
            self.col = self.col.min(char_len(&self.lines[self.row]));
        }
    }

    fn move_word_left(&mut self) {
        while self.col > 0 {
            self.col -= 1;
            if self.lines[self.row]
                .chars()
                .nth(self.col)
                .is_some_and(|c| c.is_whitespace())
            {
                break;
            }
        }
    }

    fn move_word_right(&mut self) {
        let len = char_len(&self.lines[self.row]);
        while self.col < len {
            self.col += 1;
            if self.lines[self.row]
                .chars()
                .nth(self.col)
                .is_some_and(|c| c.is_whitespace())
            {
                break;
            }
        }
    }

    /// Renders the built-in editor with header, line numbers, find bar, hotkeys, and brief report.
    pub fn render(&mut self, f: &mut Frame<'_>, lang: Lang) {
        let chunks = Layout::default()
            .direction(Direction::Vertical)
            .constraints([
                Constraint::Length(3),
                Constraint::Min(6),
                Constraint::Length(if self.find_mode { 2 } else { 1 }),
                Constraint::Length(2),
            ])
            .split(f.area());

        let visible_rows = chunks[1].height.saturating_sub(2) as usize;
        if self.row < self.scroll_row {
            self.scroll_row = self.row;
        } else if visible_rows > 0 && self.row >= self.scroll_row + visible_rows {
            self.scroll_row = self.row - visible_rows + 1;
        }

        let dirty_mark = if self.dirty { " [Modified*]" } else { "" };
        let body_tok = estimate_text_tokens(&self.content());
        let header_text = format!(
            " Editing {}:{} / {}{}   |   Ln {}/{} Col {}   |   ~{} tok ",
            self.kind,
            self.id,
            self.active_file,
            dirty_mark,
            self.row + 1,
            self.lines.len(),
            self.col + 1,
            body_tok
        );
        f.render_widget(
            Paragraph::new(header_text)
                .style(
                    Style::default()
                        .fg(Color::Black)
                        .bg(Color::Rgb(110, 207, 160))
                        .add_modifier(Modifier::BOLD),
                )
                .block(
                    Block::default()
                        .borders(Borders::ALL)
                        .title("Skill Meister Editor"),
                ),
            chunks[0],
        );

        // Text area with line numbers gutter.
        let mut rendered_lines = Vec::with_capacity(visible_rows);
        let q_lower = self.find_query.to_lowercase();
        for idx in self.scroll_row..(self.scroll_row + visible_rows).min(self.lines.len()) {
            let num = format!("{:>4} │ ", idx + 1);
            let is_cur = idx == self.row;
            let text = &self.lines[idx];
            let has_match = !q_lower.is_empty() && text.to_lowercase().contains(&q_lower);
            let line_style = if is_cur {
                Style::default().bg(Color::Rgb(34, 43, 40))
            } else if has_match {
                Style::default().bg(Color::Rgb(62, 56, 30))
            } else {
                Style::default()
            };
            rendered_lines.push(Line::from(vec![
                Span::styled(
                    num,
                    Style::default().fg(if is_cur {
                        Color::Rgb(110, 207, 160)
                    } else {
                        Color::DarkGray
                    }),
                ),
                Span::styled(text.clone(), line_style.fg(Color::White)),
            ]));
        }
        let body = Paragraph::new(rendered_lines)
            .block(Block::default().borders(Borders::LEFT | Borders::RIGHT | Borders::BOTTOM));
        f.render_widget(body, chunks[1]);

        // Place terminal cursor visibly inside the buffer area.
        let cur_y = chunks[1].y + (self.row.saturating_sub(self.scroll_row)) as u16;
        let cur_x = (chunks[1].x + 8 + self.col as u16)
            .min(chunks[1].x + chunks[1].width.saturating_sub(2));
        if cur_y < chunks[1].y + chunks[1].height.saturating_sub(1) {
            f.set_cursor_position((cur_x, cur_y));
        }

        // Status / Find bar.
        if self.find_mode {
            let find_line = format!("Find: {}_   (Enter next, Esc close)", self.find_query);
            f.render_widget(
                Paragraph::new(vec![
                    Line::from(Span::styled(find_line, Style::default().fg(Color::Yellow))),
                    Line::from(Span::styled(
                        self.status.as_str(),
                        Style::default().fg(Color::Cyan),
                    )),
                ]),
                chunks[2],
            );
        } else {
            f.render_widget(
                Paragraph::new(self.status.as_str()).style(Style::default().fg(Color::Cyan)),
                chunks[2],
            );
        }

        // Two-row footer: always-visible hotkeys + brief skill report.
        let hotkeys = match lang {
            Lang::En => {
                "^S Save  ^F Find  ^Z Undo  ^Y Redo  ^K Cut  ^D Dup  ^B File  ^E $EDITOR  ^Q/Esc Close"
            }
            Lang::PtBr => {
                "^S Salvar  ^F Buscar  ^Z Desfazer  ^Y Refazer  ^K Cortar  ^D Duplicar  ^B Arquivo  ^E $EDITOR  ^Q/Esc Sair"
            }
        };
        let footer = vec![
            Line::from(Span::styled(
                hotkeys,
                Style::default()
                    .fg(Color::Black)
                    .bg(Color::Gray)
                    .add_modifier(Modifier::BOLD),
            )),
            Line::from(Span::styled(
                self.report_line.as_str(),
                Style::default().fg(Color::Rgb(152, 214, 184)),
            )),
        ];
        f.render_widget(Paragraph::new(footer), chunks[3]);

        if self.confirm_close {
            let popup = centered_rect(54, 7, f.area());
            f.render_widget(Clear, popup);
            let msg = match lang {
                Lang::En => "Unsaved changes!\n\n  [Y] Save & close   [N] Discard   [C] Cancel",
                Lang::PtBr => {
                    "Alterações não salvas!\n\n  [S/Y] Salvar e sair   [N] Descartar   [C] Cancelar"
                }
            };
            f.render_widget(
                Paragraph::new(msg).block(
                    Block::default()
                        .borders(Borders::ALL)
                        .title("Confirm close")
                        .style(Style::default().fg(Color::Yellow)),
                ),
                popup,
            );
        }
    }
}

/// Launches the external `$EDITOR` cleanly for a file path.
pub fn run_external_editor(path: &std::path::Path) {
    let editor = std::env::var("EDITOR").unwrap_or_else(|_| "vi".to_owned());
    let _ = Command::new(editor).arg(path).status();
}

fn build_brief_report(row: &ArtifactRow, lang: Lang) -> String {
    let status = if !row.meta.enabled {
        match lang {
            Lang::En => "disabled",
            Lang::PtBr => "desativada",
        }
    } else if row.meta.delivery == SkillDelivery::OnDemand {
        match lang {
            Lang::En => "on-demand",
            Lang::PtBr => "sob demanda",
        }
    } else {
        match lang {
            Lang::En => "active",
            Lang::PtBr => "ativa",
        }
    };
    let last = row
        .last_use
        .as_deref()
        .map(|s| s.chars().take(10).collect::<String>())
        .unwrap_or_else(|| "never".to_owned());
    let harnesses = if row.harnesses_used.is_empty() {
        "-".to_owned()
    } else {
        row.harnesses_used.join(",")
    };
    format!(
        " {} | {} | ~{} cat / ~{} body tok | {} uses | last: {} | {} ",
        row.meta.id, status, row.catalog_tokens, row.body_tokens, row.use_count, last, harnesses
    )
}

fn char_len(s: &str) -> usize {
    s.chars().count()
}

fn char_to_byte(s: &str, char_idx: usize) -> usize {
    s.char_indices().nth(char_idx).map_or(s.len(), |(b, _)| b)
}

fn centered_rect(width: u16, height: u16, area: Rect) -> Rect {
    let x = area.x + area.width.saturating_sub(width) / 2;
    let y = area.y + area.height.saturating_sub(height) / 2;
    Rect::new(x, y, width.min(area.width), height.min(area.height))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn editor_typing_newline_undo_redo_find_and_line_ops() {
        let mut ed = BuiltinEditor::from_text(
            ArtifactKind::Skill,
            "demo",
            vec!["SKILL.md".to_owned()],
            "SKILL.md".to_owned(),
            "  alpha",
            "report".to_owned(),
        );
        ed.col = 7;
        ed.insert_newline();
        ed.insert_char('b');
        assert_eq!(ed.content(), "  alpha\n  b");
        assert!(ed.dirty);

        ed.duplicate_line();
        assert_eq!(ed.lines.len(), 3);
        ed.cut_line();
        assert_eq!(ed.lines.len(), 2);

        ed.undo();
        assert_eq!(ed.lines.len(), 3);
        ed.redo();
        assert_eq!(ed.lines.len(), 2);

        ed.row = 0;
        ed.col = 0;
        ed.find_query = "alpha".to_owned();
        assert!(ed.find_next(Lang::En));
        assert_eq!((ed.row, ed.col), (0, 2));
    }
}

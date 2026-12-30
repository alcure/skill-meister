//! Shared rendering, navigation and Markdown for the embedded web interface.

mod access;
mod catalog;
mod editor;
mod organization;
mod overview;

pub(crate) use access::delivery_page;
pub use access::{conflicts_page, login_page, machines_page};
pub use catalog::{advisor_page, catalog_page, import_page};
pub use editor::editor_page;
pub use organization::{groups_page, judge_page, projects_page, telemetry_page};
pub use overview::dashboard_page;

use pulldown_cmark::{Event, Options, Parser, html};
use sm_core::i18n::{I18n, Lang};
use sm_core::model::{
    ArtifactKind, ConflictRecord, DiscoveredModels, HarnessId, JudgeBackend, JudgeConfig, JudgeJob,
    JudgePlan, MachineInfo, ProjectProfile, PromptJudgeMode, RecommendationAction, SkillDelivery,
    SkillGroup, SkillRecommendation,
};
use sm_store::{
    ApiTokenInfo, ArtifactRow, DashboardStats, HarnessBudgetRow, OutcomeSummary, SkillUsageSummary,
    UsageByHarnessRow,
};

const BRAND_ICON_IMG: &str = r#"<img src="/static/icon.png" alt="" width="32" height="32">"#;

pub(crate) const fn tr<'a>(lang: Lang, en: &'a str, pt: &'a str) -> &'a str {
    match lang {
        Lang::En => en,
        Lang::PtBr => pt,
    }
}

fn tr_reason(lang: Lang, r: &SkillRecommendation) -> String {
    let reason = r.reason.as_str();
    if reason.starts_with("High rework or revert rate") {
        let pct = reason
            .split_once('(')
            .and_then(|(_, s)| s.split_once('%'))
            .map(|(n, _)| n)
            .unwrap_or("?");
        return match lang {
            Lang::En => format!("{pct}% reworked or reverted in 90 days."),
            Lang::PtBr => format!("{pct}% de retrabalho ou reversão em 90 dias."),
        };
    }
    if reason.starts_with("Idle for") {
        let days = reason.split_whitespace().find(|s| s.parse::<u64>().is_ok());
        return match (days, lang) {
            (Some(n), Lang::PtBr) => format!("Sem uso há mais de {n} dias."),
            (Some(n), Lang::En) => format!("Unused for over {n} days."),
            (None, _) => tr(lang, "No recent use.", "Sem uso recente.").to_owned(),
        };
    }
    if reason.starts_with("Disabled") {
        tr(
            lang,
            "Disabled and never used.",
            "Desativada e sem registro de uso.",
        )
    } else if reason.starts_with("On-demand") {
        tr(
            lang,
            "Available on demand but never used.",
            "Sob demanda e sem registro de uso.",
        )
    } else if reason.starts_with("Never used") {
        tr(lang, "No recorded use.", "Nenhum uso registrado.")
    } else {
        reason
    }
    .to_owned()
}

// Existing redirects carry English messages. Translate known feedback while escaping free text.
fn notice(i: &I18n, message: Option<&str>) -> String {
    let Some(message) = message.filter(|m| !m.is_empty()) else {
        return String::new();
    };
    let label = if i.lang() == Lang::PtBr {
        match message {
            "Group saved" => "Grupo salvo.",
            "Invalid group name" => {
                "Use pelo menos uma letra de A a Z ou um número no nome do grupo."
            }
            "Group save failed" => "Não foi possível confirmar a gravação do grupo.",
            "Group updated" => "Grupo atualizado.",
            "Group delivery updated" => "Entrega do grupo atualizada.",
            "Group deleted" => "Grupo excluído.",
            "Project saved" => "Perfil salvo.",
            "Invalid project identifier" => {
                "Use pelo menos uma letra de A a Z ou um número no identificador do projeto."
            }
            "Project save failed" => "Não foi possível confirmar a gravação do projeto.",
            "Creation failed. Check the identifier and try again." => {
                "Falha ao criar o item. Confira o identificador e tente novamente."
            }
            "Project deleted" => "Perfil excluído.",
            "Judge config saved" => "Configuração salva.",
            "API key saved (0600)" => "Chave de API salva.",
            "API key rejected" => "Chave de API rejeitada.",
            "Judge backend is disabled" => "O juiz está desativado.",
            "Curate plan created" => "Plano de curadoria criado.",
            "HTTP curate failed" => "Falha na curadoria via HTTP.",
            "Queued curate job for online ACP daemon" => "Curadoria enviada à fila do ACP.",
            "Models refreshed" => "Modelos atualizados.",
            "HTTP model discovery failed" => "Falha ao consultar modelos via HTTP.",
            "Queued model discovery for online ACP daemon" => {
                "Consulta de modelos enviada à fila do ACP."
            }
            "Plan actions applied" => "Ações aplicadas.",
            "Plan dismissed" => "Plano descartado.",
            "Rolled back vault to pre-plan commit" => "O cofre voltou à versão anterior ao plano.",
            "Rollback unavailable" => "Reversão indisponível.",
            _ => message,
        }
    } else {
        message
    };
    let warn = [
        "failed",
        "Invalid",
        "rejected",
        "unavailable",
        "disabled",
        "inválida",
        "Falha",
    ]
    .iter()
    .any(|s| message.contains(s));
    let class = if warn { "notice notice-warn" } else { "notice" };
    format!(r#"<div class="{class}" role="status">{}</div>"#, esc(label))
}

/// Escapes untrusted strings for safe HTML interpolation.
#[must_use]
pub fn esc(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for ch in s.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            _ => out.push(ch),
        }
    }
    out
}

/// Renders Markdown content to HTML (stripping frontmatter header first).
#[must_use]
pub fn render_markdown(md: &str) -> String {
    let mut opts = Options::empty();
    opts.insert(Options::ENABLE_TABLES);
    opts.insert(Options::ENABLE_STRIKETHROUGH);
    opts.insert(Options::ENABLE_TASKLISTS);
    let body = if let Some(after) = md.strip_prefix("---\n") {
        if let Some(end) = after.find("\n---\n") {
            &after[end + 5..]
        } else {
            md
        }
    } else {
        md
    };
    // Mark top-level source blocks without changing the rendered layout.
    // Offsets are UTF-8 byte positions, including the omitted frontmatter.
    let mut depth = 0usize;
    let mut line = 0usize;
    let mut previous = 0;
    let parser = Parser::new_ext(body, opts)
        .into_offset_iter()
        .flat_map(|(event, range)| {
            let marker = if depth == 0 && matches!(event, Event::Start(_) | Event::Rule) {
                let offset = md.len() - body.len() + range.start;
                line += md.as_bytes()[previous..offset]
                    .iter()
                    .filter(|&&b| b == b'\n')
                    .count();
                previous = offset;
                Some(Event::Html(
                    format!(r#"<span hidden data-sm-line="{line}"></span>"#).into(),
                ))
            } else {
                None
            };
            match event {
                Event::Start(_) => depth += 1,
                Event::End(_) => depth = depth.saturating_sub(1),
                _ => {}
            }
            marker.into_iter().chain(std::iter::once(event))
        });
    let mut html_out = String::new();
    html::push_html(&mut html_out, parser);
    html_out
}

/// Encode a single path segment or query value, including literal '+' and '#'.
pub(crate) fn url_part(value: &str) -> String {
    use percent_encoding::{AsciiSet, NON_ALPHANUMERIC, utf8_percent_encode};
    const RESERVED: &AsciiSet = &NON_ALPHANUMERIC
        .remove(b'-')
        .remove(b'_')
        .remove(b'.')
        .remove(b'~');
    utf8_percent_encode(value, RESERVED).to_string()
}

fn icon(name: &str) -> String {
    let path = match name {
        "menu" => "M3 6h18M3 12h18M3 18h18",
        "more" => "M5 12h.1M12 12h.1M19 12h.1",
        "chevron-down" => "m6 9 6 6 6-6",
        "chevron-left" => "m15 6-6 6 6 6",
        "chevron-right" => "m9 6 6 6-6 6",
        "arrow-right" => "M4 12h16m-6-6 6 6-6 6",
        "arrow-left" => "M20 12H4m6-6-6 6 6 6",
        "search" => "M17.5 10.5a7 7 0 1 1-14 0 7 7 0 1 1 14 0ZM16 16l5 5",
        "plus" => "M12 4v16M4 12h16",
        "close" => "M6 6l12 12M6 18 18 6",
        "moon" => "M20.8 13.5A9 9 0 0 1 10.5 3.2 9 9 0 1 0 20.8 13.5Z",
        "sun" => {
            "M16 12a4 4 0 1 1-8 0 4 4 0 1 1 8 0ZM12 2v2m0 16v2M2 12h2m16 0h2M5 5l1.4 1.4M17.6 17.6 19 19M19 5l-1.4 1.4M6.4 17.6 5 19"
        }
        "logout" => "M10 4H5a2 2 0 0 0-2 2v12a2 2 0 0 0 2 2h5m6-13 5 5-5 5M9 12h12",
        "refresh" => "M20 5v5h-5M4 19v-5h5M4 10a8 8 0 0 1 13-4l3 4M20 14a8 8 0 0 1-13 4l-3-4",
        "alert" => {
            "M10.3 4.5a2 2 0 0 1 3.4 0l8 13.5a2 2 0 0 1-1.7 3H4a2 2 0 0 1-1.7-3ZM12 9v5m0 3h.01"
        }
        "file" => {
            "M14 3H6a1 1 0 0 0-1 1v16a1 1 0 0 0 1 1h12a1 1 0 0 0 1-1V8ZM14 3v5h5M9 12h6m-6 4h5"
        }
        "history" => "M3 4v6h6M3 10a9 9 0 1 1 2 8M12 7v5l3 2",
        "save" => {
            "M4 3h12l5 5v12a1 1 0 0 1-1 1H4a1 1 0 0 1-1-1V4a1 1 0 0 1 1-1ZM8 3v6h7V3M7 21v-8h10v8"
        }
        "settings" => {
            "M3 6h3m4 0h11M3 12h11m4 0h3M3 18h5m4 0h9M10 6a2 2 0 1 1-4 0 2 2 0 1 1 4 0ZM18 12a2 2 0 1 1-4 0 2 2 0 1 1 4 0ZM12 18a2 2 0 1 1-4 0 2 2 0 1 1 4 0Z"
        }
        _ => return String::new(),
    };
    let stroke = if name == "more" { "3.3" } else { "1.7" };
    format!(
        r#"<svg class="icon icon-{name}" viewBox="0 0 24 24" width="18" height="18" fill="none" stroke="currentColor" stroke-width="{stroke}" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="{path}"/></svg>"#
    )
}

fn action_menu(label: &str, actions: &str) -> String {
    let label = esc(label);
    format!(
        r#"<details class="menu action-menu"><summary class="icon-btn" aria-label="{label}" title="{label}">{}</summary><div class="menu-list">{actions}</div></details>"#,
        icon("more")
    )
}

fn search_box(name: &str, query: &str, label: &str) -> String {
    let label = esc(label);
    format!(
        r#"<div class="search-box">{}<input type="search" name="{name}" value="{}" aria-label="{label}" placeholder="{label}"></div>"#,
        icon("search"),
        esc(query)
    )
}

pub(crate) fn preferences(lang: Lang) -> String {
    let (other_code, other_name, language) = match lang {
        Lang::En => ("pt-BR", "PT-BR", "Português do Brasil"),
        Lang::PtBr => ("en", "EN", "English"),
    };
    let theme = tr(lang, "Toggle theme", "Alternar tema");
    format!(
        r#"<button id="sm-theme-toggle" class="icon-btn" type="button" aria-label="{theme}" title="{theme}">{}{}<span>{theme}</span></button>
          <a class="language" href="/lang/{other_code}" lang="{other_code}" hreflang="{other_code}" title="{language}" aria-label="{language}">{other_name}</a>"#,
        icon("moon"),
        icon("sun")
    )
}

/// Shared navigation. Every destination remains a real link, including on small screens.
#[must_use]
pub fn layout(i18n: &I18n, active: &str, title: &str, body: &str) -> String {
    let lang = i18n.lang();
    let nav_link = |key: &str| {
        let label = if key == "sync-log" {
            tr(lang, "Sync log", "Histórico de sincronização").to_owned()
        } else {
            i18n.t(&format!("nav-{key}"))
        };
        let href = if key == "dashboard" { "" } else { key };
        let current = if key == active {
            r#" aria-current="page""#
        } else {
            ""
        };
        format!(r#"<a href="/{href}"{current}>{}</a>"#, esc(&label))
    };
    let section = |label, items: &[&str]| {
        let current = if items.contains(&active) {
            " active"
        } else {
            ""
        };
        let links = items.iter().map(|key| nav_link(key)).collect::<String>();
        format!(
            r#"<details class="menu nav-section{current}"><summary>{label}{}</summary><div class="menu-list">{links}</div></details>"#,
            icon("chevron-down")
        )
    };
    let primary = ["dashboard", "catalog", "advisor"].map(nav_link).join("");
    let manage = section(
        tr(lang, "Manage", "Organizar"),
        &["groups", "projects", "import", "judge"],
    );
    let system = section(
        tr(lang, "System", "Sistema"),
        &["machines", "sync-log", "conflicts", "telemetry"],
    );
    let brand = esc(&i18n.t("app-name"));
    let back = tr(lang, "Back", "Voltar");
    let forward = tr(lang, "Forward", "Avançar");
    let preferences = preferences(lang);
    let logout = esc(&i18n.t("nav-logout"));
    format!(
        r##"<!doctype html>
<html lang="{}">
<head>
  <meta charset="utf-8">
  <meta name="viewport" content="width=device-width,initial-scale=1">
  <title>{} | {brand}</title>
  <link rel="icon" type="image/png" href="/static/icon.png">
  <link rel="apple-touch-icon" href="/static/icon.png">
  <link rel="stylesheet" href="/static/style.css">
</head>
<body data-page="{active}">
  <a href="#main" class="skip-link">{}</a>
  <header class="topbar">
    <div class="topbar-inner">
      <a class="brand" href="/">{BRAND_ICON_IMG}<span>{brand}</span></a>
      <div class="history-nav" role="group" aria-label="{}">
        <button type="button" class="icon-btn" data-history-back aria-label="{back}" title="{back}">{}</button>
        <button type="button" class="icon-btn" data-history-forward aria-label="{forward}" title="{forward}">{}</button>
      </div>
      <button class="icon-btn nav-toggle" type="button" aria-label="Menu" aria-controls="sm-nav" aria-expanded="false">{}{}</button>
      <div id="sm-nav">
        <nav class="nav" aria-label="{}">{primary}{manage}{system}</nav>
        <div class="nav-tools">
          {preferences}
          <form method="post" action="/logout"><button class="icon-btn" type="submit" aria-label="{logout}" title="{logout}">{}<span>{logout}</span></button></form>
        </div>
      </div>
    </div>
  </header>
  <main id="main" class="container" tabindex="-1">{body}</main>
  <script src="/static/editor.js"></script>
</body>
</html>"##,
        lang.code(),
        esc(title),
        tr(lang, "Skip to content", "Ir para o conteúdo"),
        tr(lang, "Page history", "Histórico de navegação"),
        icon("chevron-left"),
        icon("chevron-right"),
        icon("menu"),
        icon("close"),
        tr(lang, "Main navigation", "Navegação principal"),
        icon("logout")
    )
}

fn short_ts(ts: &str) -> String {
    ts.chars().take(16).collect::<String>().replace('T', " ")
}

fn local_date(lang: Lang, value: &str) -> String {
    use jiff::Timestamp;
    let Ok(ts) = value.parse::<Timestamp>() else {
        return esc(value);
    };
    let date = match lang {
        Lang::PtBr => ts.strftime("%d/%m/%Y"),
        Lang::En => ts.strftime("%b %-d, %Y"),
    };
    format!(
        r#"<time data-local datetime="{}" title="{} UTC">{date} <span>{}</span></time>"#,
        esc(value),
        esc(&short_ts(value)),
        ts.strftime("%H:%M")
    )
}

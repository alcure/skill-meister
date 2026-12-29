//! Server-side HTML views designed with gallery-stone/emerald tokens, zero clutter, and full DX.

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
use sm_vault::GitRevision;

const BRAND_ICON_IMG: &str = r#"<img src="/static/icon.png" alt="" width="24" height="24" style="border-radius:6px;display:block">"#;

pub(crate) const fn tr<'a>(lang: Lang, en: &'a str, pt: &'a str) -> &'a str {
    match lang {
        Lang::En => en,
        Lang::PtBr => pt,
    }
}

fn tr_reason(lang: Lang, r: &SkillRecommendation) -> String {
    if lang == Lang::En {
        return r.reason.clone();
    }
    if r.reason.starts_with("High rework or revert rate") {
        let pct = r
            .reason
            .split('(')
            .nth(1)
            .and_then(|s| s.split('%').next())
            .unwrap_or("0");
        format!("Alta taxa de retrabalho ou revert ({pct}% nos últimos 90 dias).")
    } else if r.reason.starts_with("Never used yet.") {
        "Nunca usada ainda. Mova para sob demanda para liberar tokens do prompt.".to_owned()
    } else if r.reason.starts_with("Idle for") {
        let days = r.reason.split_whitespace().nth(2).unwrap_or("30");
        format!("Ociosa há {days} dias. Mova para sob demanda para economizar tokens.")
    } else if r.reason.starts_with("Disabled") {
        "Desativada e ociosa. Avalie remover se não for mais necessária.".to_owned()
    } else {
        r.reason.clone()
    }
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

/// Wraps page content in the shared single-line navigation layout.
#[must_use]
pub fn layout(i18n: &I18n, active: &str, title: &str, body: &str) -> String {
    let lang = i18n.lang();
    let other_lang = match lang {
        Lang::En => ("pt-BR", "PT-BR"),
        Lang::PtBr => ("en", "EN"),
    };
    let nav = [
        ("/", "dashboard", i18n.t("nav-dashboard")),
        ("/catalog", "catalog", i18n.t("nav-catalog")),
        ("/advisor", "advisor", i18n.t("nav-advisor")),
        ("/groups", "groups", i18n.t("nav-groups")),
        ("/projects", "projects", i18n.t("nav-projects")),
        ("/judge", "judge", i18n.t("nav-judge")),
        ("/import", "import", i18n.t("nav-import")),
        ("/conflicts", "conflicts", i18n.t("nav-conflicts")),
        (
            "/sync-log",
            "sync-log",
            tr(lang, "Sync log", "Histórico de sincronização").to_string(),
        ),
        ("/machines", "machines", i18n.t("nav-machines")),
        ("/telemetry", "telemetry", i18n.t("nav-telemetry")),
    ]
    .iter()
    .map(|(href, key, lbl)| {
        let cls = if *key == active {
            " class=\"active\""
        } else {
            ""
        };
        format!("<a href=\"{href}\"{cls}>{}</a>", esc(lbl))
    })
    .collect::<Vec<_>>()
    .join("");

    format!(
        r#"<!doctype html>
<html lang="{}">
<head>
  <meta charset="utf-8">
  <meta name="viewport" content="width=device-width,initial-scale=1">
  <title>{} | {}</title>
  <link rel="icon" type="image/png" href="/static/icon.png">
  <link rel="apple-touch-icon" href="/static/icon.png">
  <link rel="stylesheet" href="/static/style.css">
</head>
<body>
  <header class="topbar">
    <div class="topbar-inner">
      <div class="brand-group">
        <a class="brand" href="/">{BRAND_ICON_IMG}<span>{}</span></a>
        <div class="history-nav" role="group" aria-label="{}">
          <button type="button" class="hist-btn" data-history-back aria-label="{}" title="{}"><svg width="15" height="15" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M10 3L5 8l5 5"/></svg></button>
          <button type="button" class="hist-btn" data-history-forward aria-label="{}" title="{}"><svg width="15" height="15" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M6 3l5 5-5 5"/></svg></button>
        </div>
      </div>
      <nav class="nav" aria-label="Primary">{nav}</nav>
      <div class="nav-tools">
        <button id="sm-theme-toggle" class="btn btn-ghost btn-sm" type="button" title="{}">{}</button>
        <a class="btn btn-ghost btn-sm" href="/lang/{}">{}</a>
        <form class="inline-form" method="post" action="/logout"><button class="btn btn-ghost btn-sm" type="submit">{}</button></form>
      </div>
    </div>
  </header>
  <main class="container">{body}</main>
  <script src="/static/editor.js"></script>
</body>
</html>"#,
        lang.code(),
        esc(title),
        esc(&i18n.t("app-name")),
        esc(&i18n.t("app-name")),
        tr(lang, "Page history", "Histórico de navegação"),
        tr(lang, "Back", "Voltar"),
        tr(lang, "Back", "Voltar"),
        tr(lang, "Forward", "Avançar"),
        tr(lang, "Forward", "Avançar"),
        tr(lang, "Toggle theme", "Alternar tema"),
        tr(lang, "Theme", "Tema"),
        other_lang.0,
        other_lang.1,
        esc(&i18n.t("nav-logout")),
    )
}

/// Login screen prompting for an API token.
#[must_use]
pub fn login_page(i18n: &I18n, error: Option<&str>) -> String {
    let err_html = error
        .map(|e| format!("<div class=\"notice notice-warn\">{}</div>", esc(e)))
        .unwrap_or_default();
    format!(
        r#"<!doctype html>
<html lang="{}">
<head>
  <meta charset="utf-8">
  <meta name="viewport" content="width=device-width,initial-scale=1">
  <title>{} | {}</title>
  <link rel="icon" type="image/png" href="/static/icon.png">
  <link rel="apple-touch-icon" href="/static/icon.png">
  <link rel="stylesheet" href="/static/style.css">
</head>
<body>
  <main class="login-shell">
    <div class="panel">
      <div class="brand mb-12">{BRAND_ICON_IMG}<span>{}</span></div>
      <h1>{}</h1>
      <p class="muted mt-16">{}</p>
      {err_html}
      <form method="post" action="/login">
        <label class="field-label" for="token">{}</label>
        <input id="token" name="token" type="password" autocomplete="current-password" required autofocus class="mb-12">
        <label class="check-inline mb-12"><input type="checkbox" name="remember" value="true" checked> {}</label>
        <div><button class="btn btn-primary" type="submit">{}</button></div>
      </form>
      <p class="mt-16"><a href="/recover">{}</a></p>
    </div>
  </main>
  <script src="/static/editor.js"></script>
</body>
</html>"#,
        i18n.lang().code(),
        esc(&i18n.t("label-login-title")),
        esc(&i18n.t("app-name")),
        esc(&i18n.t("app-name")),
        esc(&i18n.t("label-login-title")),
        esc(&i18n.t("label-login-hint")),
        esc(&i18n.t("label-token")),
        tr(
            i18n.lang(),
            "Keep me signed in on this device (1 year)",
            "Manter conectado neste dispositivo (1 ano)"
        ),
        esc(&i18n.t("label-sign-in")),
        tr(
            i18n.lang(),
            "Recover admin token",
            "Recuperar token de administrador"
        ),
    )
}

/// Direct operational overview dashboard.
#[must_use]
#[allow(clippy::too_many_arguments)]
pub fn dashboard_page(
    i18n: &I18n,
    stats: &DashboardStats,
    budgets: &[HarnessBudgetRow],
    recs: &[SkillRecommendation],
    top: &[SkillUsageSummary],
    by_harness: &[UsageByHarnessRow],
    machines: &[MachineInfo],
) -> String {
    let alert = if stats.open_conflicts > 0 || stats.updates_available > 0 {
        format!(
            "<div class=\"notice notice-warn\"><span>{}: <strong>{}</strong> · {}: <strong>{}</strong></span><a href=\"/conflicts\">{}</a></div>",
            esc(&i18n.t("kpi-open-conflicts")),
            stats.open_conflicts,
            esc(&i18n.t("kpi-updates-available")),
            stats.updates_available,
            esc(&i18n.t("nav-conflicts")),
        )
    } else {
        String::new()
    };

    let kpis = [
        (i18n.t("kpi-total-skills"), stats.total_skills.to_string()),
        (i18n.t("kpi-active-native"), stats.native_skills.to_string()),
        (i18n.t("kpi-on-demand"), stats.on_demand_skills.to_string()),
        (i18n.t("kpi-disabled"), stats.disabled_skills.to_string()),
        (i18n.t("kpi-catalog-tokens"), format!("~{}", stats.active_catalog_tokens)),
        (i18n.t("kpi-reclaimable"), format!("~{}", stats.reclaimable_tokens)),
    ]
    .iter()
    .map(|(k, v)| {
        format!(
            "<div class=\"kpi-cell\"><div class=\"kpi-label\">{}</div><div class=\"kpi-value\">{}</div></div>",
            esc(k),
            esc(v)
        )
    })
    .collect::<Vec<_>>()
    .join("");

    let lang = i18n.lang();
    let max_tok = budgets
        .iter()
        .map(|b| b.active_catalog_tokens)
        .max()
        .unwrap_or(1)
        .max(1);
    let budget_rows = budgets
        .iter()
        .map(|b| {
            let pct = (b.active_catalog_tokens * 100 / max_tok).min(100);
            format!(
                "<div class=\"bar-row\"><span class=\"bar-name\">{}</span><div class=\"bar-track\"><div class=\"bar-fill\" style=\"width:{pct}%\"></div></div><span class=\"bar-num\">{} tok, {} {}</span></div>",
                esc(b.harness.label()),
                b.active_catalog_tokens,
                b.native_skills,
                tr(lang, "active", "ativas"),
            )
        })
        .collect::<Vec<_>>()
        .join("");

    let rec_rows = recs
        .iter()
        .take(5)
        .map(|r| {
            let action_btn = match r.action {
                RecommendationAction::SwitchOnDemand => format!(
                    "<form class=\"inline-form\" method=\"post\" action=\"/artifact/skill/{}/delivery\"><input type=\"hidden\" name=\"delivery\" value=\"on_demand\"><button class=\"btn btn-sm\" type=\"submit\">{}</button></form>",
                    esc(&r.skill_id),
                    esc(&i18n.t("btn-switch-on-demand"))
                ),
                _ => format!(
                    "<form class=\"inline-form\" method=\"post\" action=\"/artifact/skill/{}/toggle\"><input type=\"hidden\" name=\"enabled\" value=\"false\"><button class=\"btn btn-sm\" type=\"submit\">{}</button></form>",
                    esc(&r.skill_id),
                    esc(&i18n.t("btn-disable"))
                ),
            };
            format!(
                "<div class=\"rec-row\"><div class=\"rec-main\"><a href=\"/artifact/skill/{}\"><strong>{}</strong></a><div class=\"rec-reason\">{}</div></div><div class=\"rec-side\"><span class=\"rec-tok\">~{} tok</span>{action_btn}</div></div>",
                esc(&r.skill_id),
                esc(&r.skill_id),
                esc(&tr_reason(lang, r)),
                r.reclaimable_tokens,
            )
        })
        .collect::<Vec<_>>()
        .join("");

    let top_rows = top
        .iter()
        .take(8)
        .map(|s| {
            format!(
                "<tr><td><a href=\"/artifact/skill/{}\">{}</a></td><td>{}</td><td class=\"muted\">{}</td><td>{}</td></tr>",
                esc(&s.skill_id),
                esc(&s.skill_id),
                s.use_count,
                esc(&short_ts(&s.last_use)),
                esc(&s.harnesses.join(", ")),
            )
        })
        .collect::<Vec<_>>()
        .join("");

    let harness_rows = by_harness
        .iter()
        .map(|r| {
            format!(
                "<tr><td>{}</td><td>{}</td><td>{}</td></tr>",
                esc(&r.harness),
                r.event_count,
                r.distinct_skills
            )
        })
        .collect::<Vec<_>>()
        .join("");

    let machine_rows = machines
        .iter()
        .map(|m| {
            format!(
                "<tr><td>{}</td><td>{}</td><td>rev {}</td><td class=\"muted\">{}</td></tr>",
                esc(&m.machine_name),
                esc(m.os.as_str()),
                m.catalog_revision,
                esc(&short_ts(&m.last_seen_at)),
            )
        })
        .collect::<Vec<_>>()
        .join("");

    let body = format!(
        r#"<div class="page-head">
  <div>
    <h1>{}</h1>
    <p>{} {} {} {}</p>
  </div>
  <a class="btn btn-primary" href="/advisor">{}</a>
</div>
{alert}
<section class="kpi-strip">{kpis}</section>
<section class="split-grid">
  <div class="panel">
    <h2>{}</h2>
    {budget_rows}
  </div>
  <div class="panel">
    <h2>{}</h2>
    <div class="rec-list">{}</div>
    <div class="panel-foot"><a href="/advisor">{}</a></div>
  </div>
</section>
<section class="split-grid">
  <div class="panel-flat">
    <h2>{}</h2>
    <div class="table-wrap">
      <table>
        <thead><tr><th>Skill</th><th>{}</th><th>{}</th><th>{}</th></tr></thead>
        <tbody>{}</tbody>
      </table>
    </div>
  </div>
  <div class="panel-flat">
    <h2>{}</h2>
    <div class="table-wrap mb-16">
      <table>
        <thead><tr><th>{}</th><th>{}</th><th>Skills</th></tr></thead>
        <tbody>{}</tbody>
      </table>
    </div>
    <h2>{}</h2>
    <div class="table-wrap">
      <table>
        <thead><tr><th>{}</th><th>{}</th><th>{}</th><th>{}</th></tr></thead>
        <tbody>{}</tbody>
      </table>
    </div>
  </div>
</section>"#,
        esc(&i18n.t("nav-dashboard")),
        stats.total_usage_events,
        tr(lang, "events across", "eventos em"),
        stats.total_machines,
        tr(lang, "connected machines", "máquinas conectadas"),
        esc(&i18n.t("nav-advisor")),
        esc(&i18n.t("section-harness-budget")),
        esc(&i18n.t("section-advisor")),
        if rec_rows.is_empty() {
            format!(
                "<p class=\"muted\">{}</p>",
                tr(
                    lang,
                    "All active skills look healthy.",
                    "Todas as skills ativas estão saudáveis."
                )
            )
        } else {
            rec_rows
        },
        tr(lang, "Open full advisor", "Abrir consultor completo"),
        esc(&i18n.t("section-top-skills")),
        esc(&i18n.t("label-uses")),
        esc(&i18n.t("label-last-use")),
        esc(&i18n.t("label-clients")),
        if top_rows.is_empty() {
            format!(
                "<tr><td colspan=\"4\" class=\"muted\">{}</td></tr>",
                tr(
                    lang,
                    "No usage recorded yet.",
                    "Nenhum uso registrado ainda."
                )
            )
        } else {
            top_rows
        },
        esc(&i18n.t("section-usage-by-harness")),
        esc(&i18n.t("label-clients")),
        esc(&i18n.t("label-uses")),
        if harness_rows.is_empty() {
            format!(
                "<tr><td colspan=\"3\" class=\"muted\">{}</td></tr>",
                esc(&i18n.t("label-none"))
            )
        } else {
            harness_rows
        },
        esc(&i18n.t("section-recent-machines")),
        tr(lang, "Machine", "Máquina"),
        tr(lang, "OS", "SO"),
        tr(lang, "Revision", "Revisão"),
        tr(lang, "Last seen", "Último acesso"),
        if machine_rows.is_empty() {
            format!(
                "<tr><td colspan=\"4\" class=\"muted\">{}</td></tr>",
                esc(&i18n.t("label-none"))
            )
        } else {
            machine_rows
        },
    );
    layout(i18n, "dashboard", &i18n.t("nav-dashboard"), &body)
}

/// Catalog workbench with segmented status tabs, filters, bulk actions, and inline enable/disable.
#[must_use]
#[allow(clippy::too_many_arguments)]
pub fn catalog_page(
    i18n: &I18n,
    rows: &[ArtifactRow],
    groups: &[SkillGroup],
    query: &str,
    kind_filter: &str,
    status_filter: &str,
    group_filter: &str,
) -> String {
    let lang = i18n.lang();
    let status_tabs = [
        ("", tr(lang, "All", "Todas")),
        ("active", tr(lang, "Active", "Ativas")),
        ("on_demand", tr(lang, "On-demand", "Sob demanda")),
        ("disabled", tr(lang, "Disabled", "Desativadas")),
        ("cold", tr(lang, "Idle", "Ociosas")),
    ]
    .iter()
    .map(|(val, lbl)| {
        let cls = if *val == status_filter { " class=\"active\"" } else { "" };
        format!("<a href=\"/catalog?status={val}&kind={kind_filter}&group={group_filter}&q={}\"{cls}>{lbl}</a>", esc(query))
    })
    .collect::<Vec<_>>()
    .join("");

    let kind_opts = std::iter::once("")
        .chain(ArtifactKind::ALL.iter().map(|k| k.as_str()))
        .map(|k| {
            let sel = if k == kind_filter { " selected" } else { "" };
            let lbl = if k.is_empty() {
                tr(lang, "All kinds", "Todos os tipos")
            } else {
                k
            };
            format!("<option value=\"{k}\"{sel}>{lbl}</option>")
        })
        .collect::<Vec<_>>()
        .join("");

    let group_opts = std::iter::once(("", tr(lang, "All groups", "Todos os grupos").to_owned()))
        .chain(groups.iter().map(|g| (g.id.as_str(), g.name.clone())))
        .map(|(id, name)| {
            let sel = if id == group_filter { " selected" } else { "" };
            format!("<option value=\"{}\"{sel}>{}</option>", esc(id), esc(&name))
        })
        .collect::<Vec<_>>()
        .join("");

    let group_assign_opts = groups
        .iter()
        .map(|g| format!("<option value=\"{}\">{}</option>", esc(&g.id), esc(&g.name)))
        .collect::<Vec<_>>()
        .join("");

    let table_rows = rows
        .iter()
        .map(|r| {
            let (state_sort, state_html) = if !r.meta.enabled {
                (
                    "3",
                    format!(
                        "<span class=\"state-dot state-disabled\">{}</span>",
                        tr(lang, "Disabled", "Desativada")
                    ),
                )
            } else if r.meta.delivery == SkillDelivery::OnDemand {
                (
                    "2",
                    format!(
                        "<span class=\"state-dot state-ondemand\">{}</span>",
                        tr(lang, "On-demand", "Sob demanda")
                    ),
                )
            } else {
                (
                    "1",
                    format!(
                        "<span class=\"state-dot state-active\">{}</span>",
                        tr(lang, "Active", "Ativa")
                    ),
                )
            };
            let toggle_btn = if r.meta.enabled {
                format!(
                    "<form class=\"inline-form\" method=\"post\" action=\"/artifact/{}/{}/toggle\"><input type=\"hidden\" name=\"enabled\" value=\"false\"><button class=\"btn btn-sm\" type=\"submit\">{}</button></form>",
                    r.meta.kind.as_str(),
                    esc(&r.meta.id),
                    esc(&i18n.t("btn-disable"))
                )
            } else {
                format!(
                    "<form class=\"inline-form\" method=\"post\" action=\"/artifact/{}/{}/toggle\"><input type=\"hidden\" name=\"enabled\" value=\"true\"><button class=\"btn btn-sm\" type=\"submit\">{}</button></form>",
                    r.meta.kind.as_str(),
                    esc(&r.meta.id),
                    esc(&i18n.t("btn-enable"))
                )
            };
            let deliv_next = if r.meta.delivery == SkillDelivery::Native { "on_demand" } else { "native" };
            let deliv_lbl = if r.meta.delivery == SkillDelivery::Native {
                i18n.t("btn-switch-on-demand")
            } else {
                i18n.t("btn-switch-native")
            };
            let deliv_btn = if r.meta.kind == ArtifactKind::Skill {
                format!(
                    "<form class=\"inline-form\" method=\"post\" action=\"/artifact/skill/{}/delivery\"><input type=\"hidden\" name=\"delivery\" value=\"{deliv_next}\"><button class=\"btn btn-ghost btn-sm\" type=\"submit\">{}</button></form>",
                    esc(&r.meta.id),
                    esc(&deliv_lbl)
                )
            } else {
                String::new()
            };
            format!(
                "<tr><td><input class=\"sm-row-check\" type=\"checkbox\" form=\"sm-bulk-form\" name=\"ids\" value=\"{}:{}\"></td><td><a href=\"/artifact/{}/{}\"><strong>{}</strong></a><div class=\"desc-clip\">{}</div></td><td data-sort-value=\"{state_sort}\">{state_html}</td><td>{}</td><td>{}</td><td>{}</td><td><div class=\"row-actions\">{toggle_btn}{deliv_btn}</div></td></tr>",
                r.meta.kind.as_str(),
                esc(&r.meta.id),
                r.meta.kind.as_str(),
                esc(&r.meta.id),
                esc(&r.meta.id),
                esc(&r.meta.description),
                esc(&r.meta.collection),
                r.catalog_tokens,
                r.use_count,
            )
        })
        .collect::<Vec<_>>()
        .join("");

    let body = format!(
        r#"<div class="page-head">
  <div>
    <h1>{} ({})</h1>
    <p>{}</p>
  </div>
  <form class="inline-form" method="post" action="/catalog/check-updates">
    <button class="btn" type="submit">{}</button>
  </form>
</div>
<div class="controls-row">
  <div class="segmented" role="tablist">{status_tabs}</div>
</div>
<form class="controls-row" method="get" action="/catalog">
  <input type="hidden" name="status" value="{}">
  <input type="search" name="q" value="{}" placeholder="{}">
  <select name="kind">{kind_opts}</select>
  <select name="group">{group_opts}</select>
  <button class="btn btn-primary" type="submit">{}</button>
</form>
<form id="sm-bulk-form" class="bulk-bar" method="post" action="/catalog/bulk">
  <span>{}</span>
  <select name="action" style="width:auto">
    <option value="on_demand">{}</option>
    <option value="native">{}</option>
    <option value="disable">{}</option>
    <option value="enable">{}</option>
    <option value="add_group">{}</option>
  </select>
  <select name="group_id" style="width:auto"><option value="">{}</option>{group_assign_opts}</select>
  <button class="btn btn-sm" type="submit">{}</button>
</form>
<div class="table-wrap">
  <table>
    <thead><tr><th data-nosort style="width:36px"><input id="sm-select-all" type="checkbox" aria-label="{}"></th><th>{}</th><th>{}</th><th>{}</th><th>{}</th><th>{}</th><th data-nosort>{}</th></tr></thead>
    <tbody>{}</tbody>
  </table>
</div>"#,
        esc(&i18n.t("nav-catalog")),
        rows.len(),
        tr(
            lang,
            "Filter, switch delivery mode, enable or disable, or edit artifacts across every harness.",
            "Filtre, alterne o modo de entrega, ative, desative ou edite artefatos em todos os harnesses."
        ),
        esc(&i18n.t("btn-check-updates")),
        esc(status_filter),
        esc(query),
        esc(&i18n.t("label-search")),
        tr(lang, "Filter", "Filtrar"),
        tr(lang, "Selected items:", "Itens selecionados:"),
        tr(lang, "Move to on-demand", "Mover para sob demanda"),
        tr(lang, "Move to native", "Mover para nativa"),
        esc(&i18n.t("btn-disable")),
        esc(&i18n.t("btn-enable")),
        tr(lang, "Add to group", "Adicionar ao grupo"),
        tr(lang, "Pick group", "Escolher grupo"),
        tr(lang, "Apply bulk", "Aplicar em lote"),
        tr(lang, "Select all", "Selecionar todos"),
        tr(lang, "Artifact", "Artefato"),
        esc(&i18n.t("label-status")),
        esc(&i18n.t("label-collection")),
        esc(&i18n.t("label-tokens")),
        esc(&i18n.t("label-uses")),
        tr(lang, "Actions", "Ações"),
        if table_rows.is_empty() {
            format!(
                "<tr><td colspan=\"7\" class=\"muted\">{}</td></tr>",
                tr(
                    lang,
                    "No matching artifacts.",
                    "Nenhum artefato encontrado."
                )
            )
        } else {
            table_rows
        },
    );
    layout(i18n, "catalog", &i18n.t("nav-catalog"), &body)
}

/// Smart cleanup advisor page showing recommendations to reclaim tokens or remove unused skills.
#[must_use]
pub fn advisor_page(
    i18n: &I18n,
    recs: &[SkillRecommendation],
    stats: &DashboardStats,
    notice: Option<&str>,
) -> String {
    let lang = i18n.lang();
    let notice_html = notice
        .map(|n| format!("<div class=\"notice\">{}</div>", esc(n)))
        .unwrap_or_default();

    let rows = recs
        .iter()
        .map(|r| {
            let (state_cls, action_lbl) = match r.action {
                RecommendationAction::SwitchOnDemand => (
                    "state-ondemand",
                    tr(lang, "Move to on-demand", "Mover para sob demanda"),
                ),
                RecommendationAction::Disable => {
                    ("state-warn", tr(lang, "Disable", "Desativar"))
                }
                RecommendationAction::ConsiderRemove => (
                    "state-danger",
                    tr(lang, "Consider removing", "Avaliar remoção"),
                ),
            };
            format!(
                "<tr><td><span class=\"state-dot {state_cls}\">{action_lbl}</span></td><td><a href=\"/artifact/skill/{}\"><strong>{}</strong></a><div class=\"desc-wrap\">{}</div></td><td>{}</td><td>{}</td><td style=\"white-space:nowrap\">~{} tok</td><td><div class=\"row-actions\"><form class=\"inline-form\" method=\"post\" action=\"/artifact/skill/{}/delivery\"><input type=\"hidden\" name=\"delivery\" value=\"on_demand\"><button class=\"btn btn-sm\" type=\"submit\">{}</button></form><form class=\"inline-form\" method=\"post\" action=\"/artifact/skill/{}/toggle\"><input type=\"hidden\" name=\"enabled\" value=\"false\"><button class=\"btn btn-sm\" type=\"submit\">{}</button></form><form class=\"inline-form\" method=\"post\" action=\"/artifact/skill/{}/remove\"><button class=\"btn btn-danger btn-sm\" type=\"submit\" data-confirm=\"{} '{}'?\" >{}</button></form></div></td></tr>",
                esc(&r.skill_id),
                esc(&r.skill_id),
                esc(&tr_reason(lang, r)),
                esc(&r.collection),
                r.use_count,
                r.reclaimable_tokens,
                esc(&r.skill_id),
                esc(&i18n.t("btn-switch-on-demand")),
                esc(&r.skill_id),
                esc(&i18n.t("btn-disable")),
                esc(&r.skill_id),
                tr(lang, "Remove skill from vault and record tombstone:", "Remover skill do vault e registrar tombstone:"),
                esc(&r.skill_id),
                esc(&i18n.t("btn-remove")),
            )
        })
        .collect::<Vec<_>>()
        .join("");

    let body = format!(
        r#"<div class="page-head">
  <div>
    <h1>{}</h1>
    <p>~{} {}</p>
  </div>
  <form class="inline-form" method="post" action="/advisor/apply-unused">
    <button class="btn btn-primary" type="submit">{}</button>
  </form>
</div>
{notice_html}
<div class="table-wrap">
  <table>
    <thead><tr><th>{}</th><th>{}</th><th>{}</th><th>{}</th><th>{}</th><th data-nosort>{}</th></tr></thead>
    <tbody>{}</tbody>
  </table>
</div>"#,
        esc(&i18n.t("section-advisor")),
        stats.reclaimable_tokens,
        tr(
            lang,
            "prompt tokens can be reclaimed from idle or unused skills without losing access to them.",
            "tokens do prompt podem ser liberados de skills ociosas ou sem uso sem perder acesso a elas."
        ),
        esc(&i18n.t("btn-apply-safe-cleanup")),
        tr(lang, "Suggestion", "Sugestão"),
        tr(lang, "Skill and reason", "Skill e motivo"),
        esc(&i18n.t("label-collection")),
        esc(&i18n.t("label-uses")),
        tr(lang, "Reclaim", "Economia"),
        tr(lang, "Actions", "Ações"),
        if rows.is_empty() {
            format!(
                "<tr><td colspan=\"6\" class=\"muted\">{}</td></tr>",
                tr(
                    lang,
                    "No cleanup actions needed right now.",
                    "Nenhuma ação de limpeza necessária no momento."
                )
            )
        } else {
            rows
        },
    );
    layout(i18n, "advisor", &i18n.t("nav-advisor"), &body)
}

/// Skill groups manager page.
#[must_use]
pub fn groups_page(
    i18n: &I18n,
    groups: &[SkillGroup],
    collections: &[String],
    notice: Option<&str>,
) -> String {
    let lang = i18n.lang();
    let notice_html = notice
        .map(|n| format!("<div class=\"notice\">{}</div>", esc(n)))
        .unwrap_or_default();

    let col_opts = collections
        .iter()
        .map(|c| format!("<option value=\"{}\">{}</option>", esc(c), esc(c)))
        .collect::<Vec<_>>()
        .join("");

    let rows = groups
        .iter()
        .map(|g| {
            let state = if g.enabled {
                format!(
                    "<span class=\"state-dot state-active\">{}</span>",
                    tr(lang, "Enabled", "Ativo")
                )
            } else {
                format!(
                    "<span class=\"state-dot state-disabled\">{}</span>",
                    tr(lang, "Disabled", "Desativado")
                )
            };
            let members_preview = if g.members.is_empty() {
                tr(lang, "Empty", "Vazio").to_owned()
            } else {
                let head: Vec<&str> = g.members.iter().take(6).map(String::as_str).collect();
                if g.members.len() > 6 {
                    format!("{} (+{})", head.join(", "), g.members.len() - 6)
                } else {
                    head.join(", ")
                }
            };
            format!(
                "<tr><td><strong>{}</strong><div class=\"desc-clip\">{}</div></td><td>{state}</td><td>{}</td><td><div class=\"desc-clip\">{}</div></td><td><div class=\"row-actions\"><form class=\"inline-form\" method=\"post\" action=\"/groups/{}/toggle\"><input type=\"hidden\" name=\"enabled\" value=\"{}\"><button class=\"btn btn-sm\" type=\"submit\">{}</button></form><form class=\"inline-form\" method=\"post\" action=\"/groups/{}/delivery\"><input type=\"hidden\" name=\"delivery\" value=\"on_demand\"><button class=\"btn btn-sm\" type=\"submit\">{}</button></form><form class=\"inline-form\" method=\"post\" action=\"/groups/{}/delete\"><button class=\"btn btn-danger btn-sm\" type=\"submit\" data-confirm=\"{} '{}'?\" >{}</button></form></div></td></tr>",
                esc(&g.name),
                esc(&g.description),
                g.members.len(),
                esc(&members_preview),
                esc(&g.id),
                if g.enabled { "false" } else { "true" },
                if g.enabled { esc(&i18n.t("btn-disable")) } else { esc(&i18n.t("btn-enable")) },
                esc(&g.id),
                esc(&i18n.t("btn-switch-on-demand")),
                esc(&g.id),
                tr(lang, "Delete group (member skills stay in vault):", "Excluir grupo (as skills continuam no vault):"),
                esc(&g.name),
                esc(&i18n.t("btn-delete-group")),
            )
        })
        .collect::<Vec<_>>()
        .join("");

    let body = format!(
        r#"<div class="page-head">
  <div>
    <h1>{}</h1>
    <p>{}</p>
  </div>
</div>
{notice_html}
<section class="split-grid">
  <div class="panel">
    <h2>{}</h2>
    <form method="post" action="/groups/create">
      <div class="meta-fields">
        <div><label class="field-label">{}</label><input type="text" name="name" required placeholder="{}"></div>
        <div><label class="field-label">{}</label><select name="from_collection"><option value="">{}</option>{col_opts}</select></div>
      </div>
      <label class="field-label">{}</label>
      <input type="text" name="description" placeholder="{}" class="mb-12">
      <button class="btn btn-primary" type="submit">{}</button>
    </form>
  </div>
  <div class="panel">
    <h2>{}</h2>
    <p class="muted">{}</p>
  </div>
</section>
<div class="table-wrap">
  <table>
    <thead><tr><th>{}</th><th>{}</th><th>Skills</th><th>{}</th><th data-nosort>{}</th></tr></thead>
    <tbody>{}</tbody>
  </table>
</div>"#,
        esc(&i18n.t("section-groups")),
        tr(
            lang,
            "Organize skills into switchable groups to enable, disable, or move them to on-demand together.",
            "Organize skills em grupos para ativar, desativar ou mover para sob demanda em conjunto."
        ),
        esc(&i18n.t("btn-create-group")),
        tr(lang, "Group name", "Nome do grupo"),
        tr(lang, "Rust backend", "Backend Rust"),
        tr(lang, "Seed from collection", "Preencher da coleção"),
        tr(lang, "Empty group", "Grupo vazio"),
        tr(lang, "Description", "Descrição"),
        tr(lang, "Optional purpose", "Finalidade opcional"),
        esc(&i18n.t("btn-create-group")),
        tr(lang, "Tip", "Dica"),
        tr(
            lang,
            "You can also assign any skill to groups directly inside the editor or in bulk from the Catalog workbench. After toggling a group, run <code>skill-meister apply</code> or wait for automatic sync on your machines.",
            "Você também pode atribuir skills a grupos dentro do editor ou em lote pelo Catálogo. Após alternar um grupo, execute <code>skill-meister apply</code> ou aguarde a sincronização automática."
        ),
        tr(lang, "Group", "Grupo"),
        esc(&i18n.t("label-status")),
        tr(lang, "Members", "Membros"),
        tr(lang, "Actions", "Ações"),
        if rows.is_empty() {
            format!(
                "<tr><td colspan=\"5\" class=\"muted\">{}</td></tr>",
                tr(lang, "No groups created yet.", "Nenhum grupo criado ainda.")
            )
        } else {
            rows
        },
    );
    layout(i18n, "groups", &i18n.t("nav-groups"), &body)
}

/// Practical full-featured artifact editor with hotkey hints, find bar, line gutter, and brief report.
#[must_use]
#[allow(clippy::too_many_arguments)]
pub fn editor_page(
    i18n: &I18n,
    row: &ArtifactRow,
    groups: &[SkillGroup],
    files: &[String],
    active_file: &str,
    content: &str,
    history: &[GitRevision],
    notice: Option<&str>,
) -> String {
    let notice_html = notice
        .map(|n| format!("<div class=\"notice\">{}</div>", esc(n)))
        .unwrap_or_default();

    let file_links = files
        .iter()
        .map(|f| {
            let cls = if f == active_file {
                " class=\"active\""
            } else {
                ""
            };
            format!(
                "<a href=\"/artifact/{}/{}?file={}\"{cls}>{}</a>",
                row.meta.kind.as_str(),
                esc(&row.meta.id),
                esc(f),
                esc(f),
            )
        })
        .collect::<Vec<_>>()
        .join("");

    let harness_checks = HarnessId::ALL
        .iter()
        .map(|h| {
            let checked = if row.meta.allows_harness(*h) { " checked" } else { "" };
            format!(
                "<label><input type=\"checkbox\" name=\"clients\" value=\"{}\"{checked}> {}</label>",
                h.as_str(),
                esc(h.as_str())
            )
        })
        .collect::<Vec<_>>()
        .join("");

    let group_checks = groups
        .iter()
        .map(|g| {
            let checked = if g.members.contains(&row.meta.id) {
                " checked"
            } else {
                ""
            };
            format!(
                "<label><input type=\"checkbox\" name=\"groups\" value=\"{}\"{checked}> {}</label>",
                esc(&g.id),
                esc(&g.name)
            )
        })
        .collect::<Vec<_>>()
        .join("");

    let hist_rows = history
        .iter()
        .map(|g| {
            format!(
                "<tr><td><code>{}</code></td><td>{}</td><td class=\"muted\">{}</td><td><form class=\"inline-form\" method=\"post\" action=\"/artifact/{}/{}/rollback\"><input type=\"hidden\" name=\"commit\" value=\"{}\"><button class=\"btn btn-sm\" type=\"submit\">{}</button></form></td></tr>",
                esc(&g.short_commit),
                esc(&g.message),
                esc(&g.author),
                row.meta.kind.as_str(),
                esc(&row.meta.id),
                esc(&g.commit),
                esc(&i18n.t("btn-rollback")),
            )
        })
        .collect::<Vec<_>>()
        .join("");

    let lang = i18n.lang();
    let state_html = if !row.meta.enabled {
        format!(
            "<span class=\"state-dot state-disabled\">{}</span>",
            tr(lang, "Disabled", "Desativada")
        )
    } else if row.meta.delivery == SkillDelivery::OnDemand {
        format!(
            "<span class=\"state-dot state-ondemand\">{}</span>",
            tr(lang, "On-demand", "Sob demanda")
        )
    } else {
        format!(
            "<span class=\"state-dot state-active\">{}</span>",
            tr(lang, "Active", "Ativa")
        )
    };

    let body = format!(
        r#"<div class="page-head">
  <div>
    <h1>{}</h1>
    <p>{state_html} · ~{} prompt tok · ~{} {} · {} {} · {} {} · rev {}</p>
  </div>
  <div class="row-actions">
    <form class="inline-form" method="post" action="/artifact/{}/{}/toggle">
      <input type="hidden" name="enabled" value="{}">
      <button class="btn" type="submit">{}</button>
    </form>
    <form class="inline-form" method="post" action="/artifact/{}/{}/remove">
      <button class="btn btn-danger" type="submit" data-confirm="{} '{}:{}'?">{}</button>
    </form>
  </div>
</div>
{notice_html}
<details class="panel mb-16">
  <summary>{}</summary>
  <form method="post" action="/artifact/{}/{}/meta" class="mt-16">
    <div class="meta-fields">
      <div><label class="field-label">{}</label><input type="text" name="collection" value="{}"></div>
      <div><label class="field-label">{}</label>
        <select name="delivery">
          <option value="native"{}>{}</option>
          <option value="on_demand"{}>{}</option>
        </select>
      </div>
      <div><label class="field-label">{}</label>
        <select name="visibility">
          <option value="private"{}>{}</option>
          <option value="team"{}>{}</option>
          <option value="public"{}>{}</option>
        </select>
      </div>
      <div><label class="field-label">{}</label><input type="text" name="license" value="{}"></div>
    </div>
    <label class="field-label">{}</label>
    <div class="checks mb-12">{harness_checks}</div>
    {}
    <button class="btn btn-primary btn-sm" type="submit">{} {}</button>
  </form>
</details>

<div class="hotkey-bar">
  <span><kbd>Ctrl+S</kbd> {}</span>
  <span><kbd>Ctrl+F</kbd> {}</span>
  <span><kbd>Ctrl+Z</kbd> {}</span>
  <span><kbd>Tab</kbd> {}</span>
  <span><kbd>Ctrl+P</kbd> {}</span>
  <span id="sm-editor-stats" style="margin-left:auto"></span>
</div>

<div class="editor-layout">
  <aside class="panel">
    <h3>{}</h3>
    <div class="file-nav">{file_links}</div>
    <form class="mt-16" method="post" action="/artifact/{}/{}/new-file">
      <input type="text" name="file" placeholder="references/note.md" required class="mb-12">
      <button class="btn btn-sm" type="submit">{}</button>
    </form>
  </aside>
  <section class="panel">
    <form id="sm-editor-form" method="post" action="/artifact/{}/{}/save">
      <input type="hidden" name="file" value="{}">
      <div class="editor-toolbar">
        <strong><code>{}</code></strong>
        <div class="row-actions">
          <small id="sm-preview-status" class="muted" role="status"></small>
          <button id="sm-btn-preview" class="btn btn-sm" type="button">{}</button>
          <button class="btn btn-primary btn-sm" type="submit">{}</button>
        </div>
      </div>
      <div id="sm-find-bar" class="find-bar">
        <input id="sm-find-input" type="text" placeholder="{}">
        <button id="sm-find-next" class="btn btn-sm" type="button">{}</button>
        <button id="sm-find-close" class="btn btn-ghost btn-sm" type="button">{}</button>
      </div>
      <div class="split-editor">
        <div class="code-frame">
          <pre id="sm-gutter" class="line-gutter">1</pre>
          <textarea id="sm-editor" class="code" name="content" spellcheck="false" wrap="off">{}</textarea>
        </div>
        <div id="sm-preview" class="preview-box" tabindex="0"></div>
      </div>
    </form>
  </section>
</div>

<div class="panel-flat mt-24">
  <h2>{}</h2>
  <div class="table-wrap">
    <table>
      <thead><tr><th>Commit</th><th>{}</th><th>{}</th><th data-nosort>{}</th></tr></thead>
      <tbody>{}</tbody>
    </table>
  </div>
</div>"#,
        esc(&row.meta.id),
        row.catalog_tokens,
        row.body_tokens,
        tr(lang, "body tok", "tok no corpo"),
        row.use_count,
        tr(lang, "uses", "usos"),
        tr(lang, "last seen", "último uso"),
        esc(row
            .last_use
            .as_deref()
            .map(|s| s.chars().take(10).collect::<String>())
            .unwrap_or_else(|| tr(lang, "never", "nunca").to_owned())
            .as_str()),
        row.meta.revision,
        row.meta.kind.as_str(),
        esc(&row.meta.id),
        if row.meta.enabled { "false" } else { "true" },
        if row.meta.enabled {
            esc(&i18n.t("btn-disable"))
        } else {
            esc(&i18n.t("btn-enable"))
        },
        row.meta.kind.as_str(),
        esc(&row.meta.id),
        tr(
            lang,
            "Remove from vault and record tombstone:",
            "Remover do vault e registrar tombstone:"
        ),
        row.meta.kind.as_str(),
        esc(&row.meta.id),
        esc(&i18n.t("btn-remove")),
        tr(
            lang,
            "Metadata, groups, harnesses, and visibility",
            "Metadados, grupos, harnesses e visibilidade"
        ),
        row.meta.kind.as_str(),
        esc(&row.meta.id),
        esc(&i18n.t("label-collection")),
        esc(&row.meta.collection),
        esc(&i18n.t("label-delivery")),
        if row.meta.delivery == SkillDelivery::Native {
            " selected"
        } else {
            ""
        },
        tr(lang, "native", "nativa"),
        if row.meta.delivery == SkillDelivery::OnDemand {
            " selected"
        } else {
            ""
        },
        tr(lang, "on_demand", "sob demanda"),
        esc(&i18n.t("label-visibility")),
        if row.meta.visibility == sm_core::Visibility::Private {
            " selected"
        } else {
            ""
        },
        tr(lang, "private", "privada"),
        if row.meta.visibility == sm_core::Visibility::Team {
            " selected"
        } else {
            ""
        },
        tr(lang, "team", "equipe"),
        if row.meta.visibility == sm_core::Visibility::Public {
            " selected"
        } else {
            ""
        },
        tr(lang, "public", "pública"),
        esc(&i18n.t("label-license")),
        esc(row.meta.license.as_deref().unwrap_or("")),
        esc(&i18n.t("label-clients")),
        if group_checks.is_empty() {
            String::new()
        } else {
            format!(
                "<label class=\"field-label\">{}</label><div class=\"checks mb-12\">{group_checks}</div>",
                esc(&i18n.t("nav-groups"))
            )
        },
        esc(&i18n.t("btn-save")),
        tr(lang, "metadata", "metadados"),
        tr(lang, "Save", "Salvar"),
        tr(lang, "Find", "Buscar"),
        tr(lang, "Undo", "Desfazer"),
        tr(lang, "Indent 2 spaces", "Recuar 2 espaços"),
        tr(lang, "Refresh preview", "Atualizar prévia"),
        tr(lang, "Bundle files", "Arquivos do pacote"),
        row.meta.kind.as_str(),
        esc(&row.meta.id),
        tr(lang, "Add file", "Adicionar arquivo"),
        row.meta.kind.as_str(),
        esc(&row.meta.id),
        esc(active_file),
        esc(active_file),
        tr(lang, "Preview", "Prévia"),
        esc(&i18n.t("btn-save")),
        tr(lang, "Find in file...", "Buscar no arquivo..."),
        tr(lang, "Next", "Próximo"),
        tr(lang, "Close", "Fechar"),
        esc(content),
        tr(lang, "Git revision history", "Histórico de revisões Git"),
        tr(lang, "Message", "Mensagem"),
        tr(lang, "Author", "Autor"),
        tr(lang, "Action", "Ação"),
        if hist_rows.is_empty() {
            format!(
                "<tr><td colspan=\"4\" class=\"muted\">{}</td></tr>",
                tr(lang, "No revisions yet.", "Nenhuma revisão ainda.")
            )
        } else {
            hist_rows
        },
    );
    layout(i18n, "catalog", &row.meta.id, &body)
}

/// Per-project skill activation profiles view.
#[must_use]
pub fn projects_page(
    i18n: &I18n,
    projects: &[ProjectProfile],
    groups: &[SkillGroup],
    notice: Option<&str>,
) -> String {
    let lang = i18n.lang();
    let notice_html = notice
        .map(|n| format!("<div class=\"notice\">{}</div>", esc(n)))
        .unwrap_or_default();

    let group_checks = groups
        .iter()
        .map(|g| {
            format!(
                "<label><input type=\"checkbox\" name=\"groups\" value=\"{}\"> {} ({})</label>",
                esc(&g.id),
                esc(&g.name),
                g.members.len()
            )
        })
        .collect::<Vec<_>>()
        .join("");

    let rows = if projects.is_empty() {
        format!(
            "<tr><td colspan=\"6\" class=\"muted\">{}</td></tr>",
            tr(
                lang,
                "No project profiles configured yet. Add one below or run skill-meister project auto inside a repository.",
                "Nenhum perfil de projeto configurado ainda. Crie um abaixo ou execute skill-meister project auto dentro de um repositório."
            )
        )
    } else {
        projects
            .iter()
            .map(|p| {
                let badge = if p.sensitive {
                    format!(
                        " <span class=\"badge badge-sensitive\">{}</span>",
                        esc(&i18n.t("label-sensitive"))
                    )
                } else {
                    String::new()
                };
                let groups_txt = if p.groups.is_empty() {
                    "-".to_owned()
                } else {
                    p.groups.join(", ")
                };
                let patterns_txt = if p.path_patterns.is_empty() {
                    format!("{} hash(es)", p.project_hashes.len())
                } else {
                    p.path_patterns.join(", ")
                };
                let extras = format!(
                    "+{} / -{}",
                    p.enable_skills.len(),
                    p.disable_skills.len()
                );
                format!(
                    "<tr><td><strong>{}</strong>{badge}<div class=\"muted\">{}</div></td><td><code>{}</code></td><td>{}</td><td>{}</td><td class=\"muted\">{}</td><td><form class=\"inline-form\" method=\"post\" action=\"/projects/{}/delete\"><button class=\"btn btn-danger btn-sm\" type=\"submit\">{}</button></form></td></tr>",
                    esc(&p.name),
                    esc(&p.id),
                    esc(&patterns_txt),
                    esc(&groups_txt),
                    esc(&extras),
                    esc(&short_ts(&p.updated_at)),
                    esc(&p.id),
                    esc(&i18n.t("btn-delete-project")),
                )
            })
            .collect::<Vec<_>>()
            .join("")
    };

    let body = format!(
        r#"<div class="page-head">
  <div>
    <h1>{}</h1>
    <p>{}</p>
  </div>
</div>
{notice_html}
<div class="table-wrap mb-16">
  <table>
    <thead><tr><th>{}</th><th>{}</th><th>{}</th><th>{}</th><th>{}</th><th data-nosort>{}</th></tr></thead>
    <tbody>{rows}</tbody>
  </table>
</div>
<div class="panel">
  <h2>{}</h2>
  <form method="post" action="/projects/save">
    <div class="field-grid">
      <div><label class="field-label">{}</label><input type="text" name="id" required placeholder="my-rust-app"></div>
      <div><label class="field-label">{}</label><input type="text" name="name" required placeholder="My Rust App"></div>
      <div><label class="field-label">{}</label><input type="text" name="path_patterns" placeholder="**/my-rust-app"></div>
    </div>
    <label class="field-label">{}</label>
    <input type="text" name="description" class="mb-12" placeholder="{}">
    <div class="field-grid">
      <div><label class="field-label">{}</label><input type="text" name="enable_skills" placeholder="skill-a, skill-b"></div>
      <div><label class="field-label">{}</label><input type="text" name="disable_skills" placeholder="skill-c"></div>
    </div>
    <div class="mb-12">
      <div class="field-label">{}</div>
      <div class="checks">{}</div>
    </div>
    <div class="mb-12">
      <label class="check-inline"><input type="checkbox" name="sensitive" value="true"> {}</label>
    </div>
    <button class="btn btn-primary" type="submit">{}</button>
  </form>
</div>"#,
        esc(&i18n.t("section-projects")),
        tr(
            lang,
            "Activate domain skills per repository without modifying git status. Entries are hidden via .git/info/exclude.",
            "Ative skills por repositório sem sujar o git status. Os links locais ficam ocultos via .git/info/exclude."
        ),
        tr(lang, "Project", "Projeto"),
        tr(lang, "Patterns / hashes", "Padrões / hashes"),
        esc(&i18n.t("nav-groups")),
        tr(lang, "Overrides", "Ajustes"),
        tr(lang, "Updated", "Atualizado"),
        tr(lang, "Action", "Ação"),
        tr(
            lang,
            "Create or update project profile",
            "Criar ou atualizar perfil de projeto"
        ),
        tr(lang, "Slug ID", "ID (slug)"),
        tr(lang, "Display name", "Nome"),
        tr(
            lang,
            "Path patterns (comma-separated)",
            "Padrões de pasta (vírgula)"
        ),
        tr(lang, "Description", "Descrição"),
        tr(
            lang,
            "Short stack or domain summary",
            "Resumo curto da stack ou domínio"
        ),
        tr(
            lang,
            "Extra skills to enable (comma-separated)",
            "Skills extras para ativar (vírgula)"
        ),
        tr(
            lang,
            "Skills to exclude (comma-separated)",
            "Skills para excluir (vírgula)"
        ),
        esc(&i18n.t("nav-groups")),
        if group_checks.is_empty() {
            format!(
                "<span class=\"muted\">{}</span>",
                esc(&i18n.t("label-none"))
            )
        } else {
            group_checks
        },
        tr(
            lang,
            "Sensitive workspace (block external LLM prompt escalation)",
            "Workspace sensível (bloquear envio externo de prompt para LLM)"
        ),
        esc(&i18n.t("btn-save-project")),
    );
    layout(i18n, "projects", &i18n.t("nav-projects"), &body)
}

/// Hybrid ACP/HTTP Judge configuration, daemon job queue, and reviewable plans view.
#[must_use]
#[allow(clippy::too_many_arguments)]
pub fn judge_page(
    i18n: &I18n,
    cfg: &JudgeConfig,
    has_key: bool,
    groups: &[SkillGroup],
    discovered_models: &[DiscoveredModels],
    jobs: &[JudgeJob],
    plans: &[JudgePlan],
    notice: Option<&str>,
) -> String {
    let lang = i18n.lang();
    let notice_html = notice
        .map(|n| format!("<div class=\"notice\">{}</div>", esc(n)))
        .unwrap_or_default();

    let mut all_models = Vec::new();
    for entry in discovered_models {
        for m in &entry.models {
            if !all_models.iter().any(|x| x == m) {
                all_models.push(m.clone());
            }
        }
    }
    let datalist_opts = all_models
        .iter()
        .map(|m| format!("<option value=\"{}\"></option>", esc(m)))
        .collect::<Vec<_>>()
        .join("");

    let sel = |cond: bool| if cond { " selected" } else { "" };
    let chk = |cond: bool| if cond { " checked" } else { "" };

    let pinned_group_checks = groups
        .iter()
        .map(|g| {
            let checked = cfg.pinned_global_groups.iter().any(|p| p == &g.id);
            format!(
                "<label><input type=\"checkbox\" name=\"pinned_global_groups\" value=\"{}\"{}> {} ({})</label>",
                esc(&g.id),
                chk(checked),
                esc(&g.name),
                g.members.len()
            )
        })
        .collect::<Vec<_>>()
        .join("");

    let key_badge = if has_key {
        format!(
            "<span class=\"badge badge-pinned\">{}</span>",
            esc(&i18n.t("label-configured"))
        )
    } else {
        format!(
            "<span class=\"badge\">{}</span>",
            esc(&i18n.t("label-not-set"))
        )
    };

    let jobs_html = if jobs.is_empty() {
        format!(
            "<div class=\"panel muted\">{}</div>",
            tr(
                lang,
                "No judge jobs queued yet.",
                "Nenhuma tarefa do juiz na fila ainda."
            )
        )
    } else {
        let rows = jobs
            .iter()
            .take(8)
            .map(|j| {
                let st_cls = match j.status.as_str() {
                    "completed" => "state-active",
                    "failed" => "state-danger",
                    "claimed" => "state-ondemand",
                    _ => "state-warn",
                };
                let by = j.claimed_by.as_deref().unwrap_or("-");
                let err = j
                    .error
                    .as_deref()
                    .map(|e| format!(" <span class=\"muted\">({})</span>", esc(e)))
                    .unwrap_or_default();
                format!(
                    "<div class=\"job-row\"><div><span class=\"state-dot {st_cls}\">{}</span> <strong>{}</strong>{err}</div><div class=\"muted\">{} · {}</div></div>",
                    esc(&j.status),
                    esc(&j.job_type),
                    esc(by),
                    esc(&short_ts(&j.updated_at)),
                )
            })
            .collect::<Vec<_>>()
            .join("");
        format!("<div class=\"job-strip\">{rows}</div>")
    };

    let plans_html = if plans.is_empty() {
        format!(
            "<div class=\"panel muted\">{}</div>",
            tr(
                lang,
                "No reviewable plans yet. Click Run curate now to analyze your catalog.",
                "Nenhum plano para revisão ainda. Clique em Curar agora para analisar seu catálogo."
            )
        )
    } else {
        plans
            .iter()
            .map(|p| {
                let st_cls = match p.status.as_str() {
                    "applied" => "badge-pinned",
                    "dismissed" => "badge-danger",
                    _ => "badge",
                };
                let action_rows = p
                    .actions
                    .iter()
                    .map(|a| {
                        let applied_tag = if a.applied {
                            format!(
                                " <span class=\"badge badge-pinned\">{}</span>",
                                tr(lang, "Applied", "Aplicado")
                            )
                        } else {
                            String::new()
                        };
                        let box_html = if a.applied || p.status == "dismissed" {
                            "<input type=\"checkbox\" disabled>".to_owned()
                        } else {
                            format!(
                                "<input type=\"checkbox\" name=\"action_idx\" value=\"{}\"{}>",
                                a.index,
                                chk(a.selected)
                            )
                        };
                        format!(
                            "<div class=\"plan-action-row\">{box_html}<div><div class=\"plan-action-meta\"><span class=\"badge\">{}</span><strong>{}</strong><code>{}</code>{applied_tag}</div><div class=\"muted\">{}</div></div></div>",
                            esc(a.kind.as_str()),
                            esc(&a.summary),
                            esc(&a.target_id),
                            esc(&a.reason),
                        )
                    })
                    .collect::<Vec<_>>()
                    .join("");
                let apply_btn = if p.status == "pending_review" || p.status == "partially_applied" {
                    format!(
                        "<button class=\"btn btn-primary btn-sm\" type=\"submit\" form=\"plan-apply-{}\">{}</button>",
                        esc(&p.id),
                        esc(&i18n.t("btn-apply-selected"))
                    )
                } else {
                    String::new()
                };
                let dismiss_btn = if p.status == "pending_review" {
                    format!(
                        "<form class=\"inline-form\" method=\"post\" action=\"/judge/plans/{}/dismiss\"><button class=\"btn btn-danger btn-sm\" type=\"submit\">{}</button></form>",
                        esc(&p.id),
                        esc(&i18n.t("btn-dismiss"))
                    )
                } else {
                    String::new()
                };
                let rollback_btn = if p.applied_at.is_some() && p.git_commit_before.is_some() {
                    format!(
                        "<form class=\"inline-form\" method=\"post\" action=\"/judge/plans/{}/rollback\"><button class=\"btn btn-sm\" type=\"submit\">{}</button></form>",
                        esc(&p.id),
                        esc(&i18n.t("btn-rollback"))
                    )
                } else {
                    String::new()
                };
                format!(
                    r#"<div class="plan-card">
  <div class="plan-head">
    <div>
      <h3>{}</h3>
      <div class="muted">{} · {} · {} · {}</div>
    </div>
    <span class="badge {st_cls}">{}</span>
  </div>
  <form id="plan-apply-{}" method="post" action="/judge/plans/{}/apply">
    {action_rows}
  </form>
  <div class="plan-foot">{apply_btn}{dismiss_btn}{rollback_btn}</div>
</div>"#,
                    esc(&p.summary),
                    esc(&p.scope),
                    esc(&p.backend_used),
                    esc(if p.model_used.is_empty() {
                        "local"
                    } else {
                        &p.model_used
                    }),
                    esc(&short_ts(&p.created_at)),
                    esc(&p.status),
                    esc(&p.id),
                    esc(&p.id),
                )
            })
            .collect::<Vec<_>>()
            .join("")
    };

    let model_cache_summary = if discovered_models.is_empty() {
        tr(
            lang,
            "No cached model list yet. Click Refresh models to discover from ACP or HTTP.",
            "Nenhuma lista de modelos em cache ainda. Clique em Atualizar modelos para descobrir via ACP ou HTTP.",
        )
        .to_owned()
    } else {
        discovered_models
            .iter()
            .map(|d| {
                format!(
                    "{} ({}): {} {}",
                    d.harness,
                    d.machine_name,
                    d.models.len(),
                    tr(lang, "models", "modelos")
                )
            })
            .collect::<Vec<_>>()
            .join(" | ")
    };

    let body = format!(
        r#"<div class="page-head">
  <div>
    <h1>{}</h1>
    <p>{}</p>
  </div>
  <div class="row-actions">
    <form class="inline-form" method="post" action="/judge/run/models"><button class="btn" type="submit">{}</button></form>
    <form class="inline-form" method="post" action="/judge/run/curate"><button class="btn btn-primary" type="submit">{}</button></form>
  </div>
</div>
{notice_html}
<datalist id="sm-judge-models">{datalist_opts}</datalist>
<section class="split-grid">
  <div class="panel">
    <h2>{}</h2>
    <form method="post" action="/judge/config">
      <div class="field-grid">
        <div>
          <label class="field-label">{}</label>
          <select name="backend">
            <option value="acp"{}>{}</option>
            <option value="http"{}>{}</option>
            <option value="disabled"{}>{}</option>
          </select>
        </div>
        <div>
          <label class="field-label">{}</label>
          <input type="text" name="acp_harness" value="{}" placeholder="omp">
        </div>
        <div>
          <label class="field-label">{}</label>
          <input type="text" name="acp_args" value="{}" placeholder="--mode=acp, --no-tools">
        </div>
      </div>
      <div class="field-grid">
        <div>
          <label class="field-label">{}</label>
          <input type="text" name="http_base_url" value="{}">
        </div>
        <div>
          <label class="field-label">{}</label>
          <input type="text" name="model" list="sm-judge-models" value="{}" placeholder="provider/model-id">
        </div>
      </div>
      <label class="field-label">{}</label>
      <input type="text" name="fallback_models" value="{}" class="mb-12" placeholder="fallback-1, fallback-2">
      <div class="field-grid">
        <div>
          <label class="field-label">{}</label>
          <select name="prompt_mode">
            <option value="fast_only"{}>{}</option>
            <option value="hybrid"{}>{}</option>
            <option value="off"{}>{}</option>
          </select>
        </div>
        <div>
          <label class="field-label">{}</label>
          <input type="text" name="max_prompt_suggestions" value="{}">
        </div>
        <div>
          <label class="field-label">{}</label>
          <input type="text" name="hybrid_timeout_ms" value="{}">
        </div>
      </div>
      <div class="mb-12">
        <div class="field-label">{}</div>
        <div class="checks">{}</div>
      </div>
      <label class="field-label">{}</label>
      <input type="text" name="pinned_global_skills" value="{}" class="mb-12" placeholder="skill-1, skill-2">
      <div class="checks mb-12">
        <label><input type="checkbox" name="auto_detect_projects" value="true"{}> {}</label>
        <label><input type="checkbox" name="allow_description_edits" value="true"{}> {}</label>
      </div>
      <p class="muted">{}</p>
      <button class="btn btn-primary" type="submit">{}</button>
    </form>
  </div>
  <div>
    <div class="panel mb-16">
      <div class="editor-toolbar">
        <h2>{}</h2>
        {key_badge}
      </div>
      <p class="muted">{}</p>
      <form method="post" action="/judge/api-key">
        <label class="field-label">{}</label>
        <input type="password" name="api_key" autocomplete="off" class="mb-12" placeholder="sk-...">
        <button class="btn" type="submit">{}</button>
      </form>
    </div>
    <h2 class="mt-24">{}</h2>
    {jobs_html}
  </div>
</section>
<h2 class="mt-24">{}</h2>
{plans_html}"#,
        esc(&i18n.t("nav-judge")),
        tr(
            lang,
            "Configure ACP or HTTP curation, pin global groups, and review proposed skill optimizations before applying.",
            "Configure curadoria via ACP ou HTTP, fixe grupos globais e revise cada otimização proposta antes de aplicar."
        ),
        esc(&i18n.t("btn-discover-models")),
        esc(&i18n.t("btn-run-curate")),
        esc(&i18n.t("section-judge-config")),
        tr(lang, "Backend", "Backend"),
        sel(cfg.backend == JudgeBackend::Acp),
        tr(lang, "ACP (local harness)", "ACP (harness local)"),
        sel(cfg.backend == JudgeBackend::Http),
        tr(
            lang,
            "HTTP (OpenAI-compatible API)",
            "HTTP (API compatível OpenAI)"
        ),
        sel(cfg.backend == JudgeBackend::Disabled),
        tr(lang, "Disabled", "Desativado"),
        tr(lang, "ACP harness", "Harness ACP"),
        esc(&cfg.acp_harness),
        tr(lang, "ACP args (optional CSV)", "Args ACP (CSV opcional)"),
        esc(&cfg.acp_args.join(", ")),
        tr(lang, "HTTP base URL", "URL base HTTP"),
        esc(&cfg.http_base_url),
        tr(lang, "Primary model", "Modelo principal"),
        esc(&cfg.model),
        tr(
            lang,
            "Fallback models (comma-separated)",
            "Modelos de fallback (vírgula)"
        ),
        esc(&cfg.fallback_models.join(", ")),
        tr(lang, "Prompt router mode", "Modo no prompt"),
        sel(cfg.prompt_mode == PromptJudgeMode::FastOnly),
        tr(
            lang,
            "Fast only (BM25, 0 tokens)",
            "Somente rápido (BM25, 0 tokens)"
        ),
        sel(cfg.prompt_mode == PromptJudgeMode::Hybrid),
        tr(lang, "Hybrid (BM25 + LLM)", "Híbrido (BM25 + LLM)"),
        sel(cfg.prompt_mode == PromptJudgeMode::Off),
        tr(lang, "Off", "Desligado"),
        tr(lang, "Max suggestions", "Máx. sugestões"),
        cfg.max_prompt_suggestions,
        tr(lang, "Hybrid timeout (ms)", "Timeout híbrido (ms)"),
        cfg.hybrid_timeout_ms,
        tr(
            lang,
            "Pinned global groups (never demoted)",
            "Grupos globais fixos (protegidos)"
        ),
        if pinned_group_checks.is_empty() {
            format!(
                "<span class=\"muted\">{}</span>",
                esc(&i18n.t("label-none"))
            )
        } else {
            pinned_group_checks
        },
        tr(
            lang,
            "Pinned global skills (comma-separated)",
            "Skills globais fixas (vírgula)"
        ),
        esc(&cfg.pinned_global_skills.join(", ")),
        chk(cfg.auto_detect_projects),
        tr(
            lang,
            "Auto-detect new project stacks",
            "Detectar stack de projetos"
        ),
        chk(cfg.allow_description_edits),
        tr(
            lang,
            "Allow description edits",
            "Permitir ajuste de descrição"
        ),
        esc(&model_cache_summary),
        esc(&i18n.t("btn-save-config")),
        tr(lang, "HTTP API key", "Chave API HTTP"),
        tr(
            lang,
            "Stored locally with 0600 permissions. Never displayed back in the UI.",
            "Salva localmente com permissão 0600. Nunca é exibida novamente na interface."
        ),
        tr(lang, "New API key", "Nova chave API"),
        esc(&i18n.t("btn-save-key")),
        esc(&i18n.t("section-judge-jobs")),
        esc(&i18n.t("section-judge-plans")),
    );
    layout(i18n, "judge", &i18n.t("nav-judge"), &body)
}

/// Import from GitHub & create new artifact page.
#[must_use]
pub fn import_page(i18n: &I18n, notice: Option<&str>) -> String {
    let lang = i18n.lang();
    let notice_html = notice
        .map(|n| format!("<div class=\"notice\">{}</div>", esc(n)))
        .unwrap_or_default();
    let body = format!(
        r#"<div class="page-head">
  <div>
    <h1>{}</h1>
    <p>{}</p>
  </div>
</div>
{notice_html}
<section class="split-grid">
  <div class="panel">
    <h2>{}</h2>
    <p class="muted">{}</p>
    <form method="post" action="/import/github">
      <label class="field-label">{}</label>
      <input type="text" name="url" required placeholder="owner/repo" class="mb-12">
      <label class="field-label">{}</label>
      <input type="text" name="collection" value="external" class="mb-12">
      <button class="btn btn-primary" type="submit">{}</button>
    </form>
  </div>
  <div class="panel">
    <h2>{}</h2>
    <form method="post" action="/import/new">
      <label class="field-label">{}</label>
      <input type="text" name="id" required placeholder="my-new-skill" class="mb-12">
      <div class="meta-fields">
        <div><label class="field-label">{}</label>
          <select name="kind"><option value="skill">skill</option><option value="rule">rule</option><option value="agent">agent</option></select>
        </div>
        <div><label class="field-label">{}</label><input type="text" name="collection" value="general"></div>
      </div>
      <label class="field-label">{}</label>
      <input type="text" name="description" required class="mb-12">
      <button class="btn btn-primary" type="submit">{}</button>
    </form>
  </div>
</section>"#,
        esc(&i18n.t("nav-import")),
        tr(
            lang,
            "Import external repositories with version tracking or create a fresh artifact directly in the vault.",
            "Importe repositórios externos com controle de versão ou crie um novo artefato diretamente no vault."
        ),
        esc(&i18n.t("btn-import-github")),
        tr(
            lang,
            "Accepts <code>owner/repo</code> or full GitHub URLs including subpaths.",
            "Aceita <code>owner/repo</code> ou URLs completas do GitHub incluindo subpastas."
        ),
        tr(
            lang,
            "GitHub URL or repository",
            "URL ou repositório do GitHub"
        ),
        esc(&i18n.t("label-collection")),
        esc(&i18n.t("btn-import-github")),
        esc(&i18n.t("btn-create-artifact")),
        tr(lang, "Slug identifier", "Identificador (slug)"),
        tr(lang, "Kind", "Tipo"),
        esc(&i18n.t("label-collection")),
        tr(lang, "Description", "Descrição"),
        esc(&i18n.t("btn-create-artifact")),
    );
    layout(i18n, "import", &i18n.t("nav-import"), &body)
}

/// Conflicts & drift resolution view.
#[must_use]
pub fn conflicts_page(i18n: &I18n, conflicts: &[ConflictRecord]) -> String {
    let cards = if conflicts.is_empty() {
        format!(
            "<div class=\"panel muted\">{}</div>",
            esc(&i18n.t("label-empty-conflicts"))
        )
    } else {
        conflicts
            .iter()
            .map(|c| {
                format!(
                    r#"<div class="panel mb-16">
  <div class="editor-toolbar">
    <strong>{}:{}</strong>
    <div class="row-actions">
      <form class="inline-form" method="post" action="/conflicts/{}/resolve"><input type="hidden" name="resolution" value="keep_local"><button class="btn btn-sm" type="submit">{}</button></form>
      <form class="inline-form" method="post" action="/conflicts/{}/resolve"><input type="hidden" name="resolution" value="accept_remote"><button class="btn btn-sm" type="submit">{}</button></form>
      <form class="inline-form" method="post" action="/conflicts/{}/resolve"><input type="hidden" name="resolution" value="dismiss"><button class="btn btn-danger btn-sm" type="submit">{}</button></form>
    </div>
  </div>
  <div class="diff-box">{}</div>
</div>"#,
                    esc(c.artifact_kind.as_str()),
                    esc(&c.artifact_id),
                    esc(&c.id),
                    esc(&i18n.t("btn-keep-local")),
                    esc(&c.id),
                    esc(&i18n.t("btn-accept-remote")),
                    esc(&c.id),
                    esc(&i18n.t("btn-dismiss")),
                    esc(&c.diff_text),
                )
            })
            .collect::<Vec<_>>()
            .join("")
    };
    let lang = i18n.lang();
    let body = format!(
        "<div class=\"page-head\"><div><h1>{}</h1><p>{}</p></div></div>{cards}",
        esc(&i18n.t("nav-conflicts")),
        tr(
            lang,
            "Review concurrent edits or local harness drift before applying changes.",
            "Revise edições concorrentes ou divergências locais nos harnesses antes de aplicar alterações."
        )
    );
    layout(i18n, "conflicts", &i18n.t("nav-conflicts"), &body)
}

/// Machines & revocable API tokens view.
#[must_use]
pub fn machines_page(
    i18n: &I18n,
    machines: &[MachineInfo],
    tokens: &[ApiTokenInfo],
    newly_minted: Option<&str>,
) -> String {
    let lang = i18n.lang();
    let minted_banner = newly_minted
        .map(|t| {
            format!(
                "<div class=\"notice\"><span>{}: <code id=\"sm-new-token\">{}</code></span><button class=\"btn btn-sm\" type=\"button\" data-copy-target=\"sm-new-token\">{}</button></div>",
                tr(lang, "New token (shown once)", "Novo token (exibido apenas uma vez)"),
                esc(t),
                tr(lang, "Copy", "Copiar"),
            )
        })
        .unwrap_or_default();

    let m_rows = machines
        .iter()
        .map(|m| {
            let hs: Vec<&str> = m.harnesses.iter().map(|h| h.as_str()).collect();
            format!(
                "<tr><td><strong>{}</strong></td><td>{}</td><td>rev {}</td><td>{}</td><td class=\"muted\">{}</td><td>{}</td></tr>",
                esc(&m.machine_name),
                esc(m.os.as_str()),
                m.catalog_revision,
                esc(&hs.join(", ")),
                esc(&short_ts(&m.last_seen_at)),
                esc(&m.version),
            )
        })
        .collect::<Vec<_>>()
        .join("");

    let t_rows = tokens
        .iter()
        .map(|t| {
            let status = if t.revoked_at.is_some() {
                format!(
                    "<span class=\"state-dot state-disabled\">{}</span>",
                    tr(lang, "Revoked", "Revogado")
                )
            } else {
                format!(
                    "<span class=\"state-dot state-active\">{}</span>",
                    tr(lang, "Active", "Ativo")
                )
            };
            let action = if t.revoked_at.is_none() {
                format!(
                    "<form class=\"inline-form\" method=\"post\" action=\"/machines/tokens/{}/revoke\"><button class=\"btn btn-danger btn-sm\" type=\"submit\">{}</button></form>",
                    esc(&t.id),
                    esc(&i18n.t("btn-revoke"))
                )
            } else {
                "".to_owned()
            };
            format!(
                "<tr><td>{}</td><td>{}</td><td>{status}</td><td class=\"muted\">{}</td><td>{action}</td></tr>",
                esc(&t.label),
                esc(&t.role),
                esc(t
                    .last_used_at
                    .as_deref()
                    .map(short_ts_str)
                    .unwrap_or(tr(lang, "never", "nunca"))),
            )
        })
        .collect::<Vec<_>>()
        .join("");

    let body = format!(
        r#"<div class="page-head">
  <div>
    <h1>{}</h1>
    <p>{}</p>
  </div>
</div>
<p class="mb-12"><a class="btn" href="/machines/recovery">{}</a></p>
{minted_banner}
<div class="table-wrap mb-16">
  <table>
    <thead><tr><th>{}</th><th>{}</th><th>{}</th><th>Harnesses</th><th>{}</th><th>{}</th></tr></thead>
    <tbody>{}</tbody>
  </table>
</div>
<div class="panel">
  <h2>{}</h2>
  <form class="controls-row" method="post" action="/machines/tokens">
    <input type="text" name="label" placeholder="windows-workstation" required>
    <select name="role"><option value="client">client</option><option value="admin">admin</option></select>
    <button class="btn btn-primary" type="submit">{}</button>
  </form>
  <div class="table-wrap">
    <table>
      <thead><tr><th>{}</th><th>{}</th><th>{}</th><th>{}</th><th data-nosort>{}</th></tr></thead>
      <tbody>{t_rows}</tbody>
    </table>
  </div>
  <h3 class="mt-24">{}</h3>
  <div class="snippet">skill-meister init --server-url https://YOUR-HOST:8445 --machine-name &lt;name&gt;<br>skill-meister sync --apply &amp;&amp; skill-meister hooks install &amp;&amp; skill-meister service install</div>
</div>"#,
        esc(&i18n.t("nav-machines")),
        tr(
            lang,
            "Monitor synced machines and issue revocable per-device tokens.",
            "Monitore máquinas sincronizadas e emita tokens revogáveis por dispositivo."
        ),
        tr(lang, "Token recovery", "Recuperação de token"),
        tr(lang, "Machine", "Máquina"),
        tr(lang, "OS", "SO"),
        tr(lang, "Revision", "Revisão"),
        tr(lang, "Last seen", "Último acesso"),
        tr(lang, "Version", "Versão"),
        if m_rows.is_empty() {
            format!(
                "<tr><td colspan=\"6\" class=\"muted\">{}</td></tr>",
                tr(
                    lang,
                    "No machines connected yet.",
                    "Nenhuma máquina conectada ainda."
                )
            )
        } else {
            m_rows
        },
        tr(lang, "API tokens", "Tokens de API"),
        esc(&i18n.t("btn-create-token")),
        tr(lang, "Label", "Rótulo"),
        tr(lang, "Role", "Perfil"),
        esc(&i18n.t("label-status")),
        tr(lang, "Last used", "Último uso"),
        tr(lang, "Action", "Ação"),
        tr(lang, "Quick onboarding", "Instalação rápida"),
    );
    layout(i18n, "machines", &i18n.t("nav-machines"), &body)
}

/// Outcomes & experiments telemetry view.
#[must_use]
pub fn telemetry_page(i18n: &I18n, summary: &OutcomeSummary) -> String {
    let killed = summary
        .experimentos
        .fracao_mortos_no_prazo
        .map(|f| format!("{:.0}%", f * 100.0))
        .unwrap_or_else(|| "n/a".to_owned());
    let rows = summary
        .skills
        .iter()
        .map(|s| {
            let avg = s.rodadas_media.map(|v| format!("{v:.2}")).unwrap_or_else(|| "n/a".to_owned());
            format!(
                "<tr><td>{}</td><td>{}</td><td>{}</td><td>{}</td><td>{}</td><td>{:.1}%</td><td>{}</td></tr>",
                esc(&s.skill),
                s.total,
                s.aceito,
                s.retrabalho,
                s.revertido,
                s.taxa_retrabalho * 100.0,
                avg,
            )
        })
        .collect::<Vec<_>>()
        .join("");

    let lang = i18n.lang();
    let body = format!(
        r#"<div class="page-head">
  <div>
    <h1>{}</h1>
    <p>{}</p>
  </div>
</div>
<section class="kpi-strip">
  <div class="kpi-cell"><div class="kpi-label">{}</div><div class="kpi-value">{}</div></div>
  <div class="kpi-cell"><div class="kpi-label">{}</div><div class="kpi-value">{:.1}%</div></div>
  <div class="kpi-cell"><div class="kpi-label">{}</div><div class="kpi-value">{:.1}%</div></div>
  <div class="kpi-cell"><div class="kpi-label">{}</div><div class="kpi-value">{}</div></div>
</section>
<div class="table-wrap">
  <table>
    <thead><tr><th>Skill</th><th>Total</th><th>{}</th><th>{}</th><th>{}</th><th>{}</th><th>{}</th></tr></thead>
    <tbody>{}</tbody>
  </table>
</div>"#,
        esc(&i18n.t("nav-telemetry")),
        tr(
            lang,
            "Quality outcomes and experiment discipline over the last 90 days.",
            "Resultados de qualidade e disciplina de experimentos nos últimos 90 dias."
        ),
        esc(&i18n.t("label-outcomes")),
        summary.desfechos,
        esc(&i18n.t("label-revert-rate")),
        summary.taxa_revert * 100.0,
        esc(&i18n.t("label-rework-rate")),
        summary.taxa_retrabalho * 100.0,
        esc(&i18n.t("label-killed-on-time")),
        killed,
        tr(lang, "Accepted", "Aceitos"),
        tr(lang, "Rework", "Retrabalho"),
        tr(lang, "Reverted", "Revertidos"),
        esc(&i18n.t("label-rework-rate")),
        esc(&i18n.t("label-avg-rounds")),
        if rows.is_empty() {
            format!(
                "<tr><td colspan=\"7\" class=\"muted\">{}</td></tr>",
                tr(
                    lang,
                    "No outcomes recorded yet.",
                    "Nenhum desfecho registrado ainda."
                )
            )
        } else {
            rows
        },
    );
    layout(i18n, "telemetry", &i18n.t("nav-telemetry"), &body)
}

fn short_ts(ts: &str) -> String {
    ts.chars().take(16).collect::<String>().replace('T', " ")
}

fn short_ts_str(ts: &str) -> &str {
    if ts.len() >= 16 { &ts[..16] } else { ts }
}

/// Server timeline with first verified receipt per machine, in UTC.
pub(crate) fn delivery_page(
    i: &I18n,
    log: &[sm_store::store::Delivery],
    filter: &str,
    offset: u32,
) -> String {
    use std::fmt::Write;
    let l = i.lang();
    let title = tr(l, "Sync log", "Histórico de sincronização");
    let hint = tr(
        l,
        "First verified Vault receipt per machine for new and updated skills. Tracking starts at the initial inventory. Times in UTC.",
        "Primeiro recebimento verificado no Vault de cada máquina. O histórico registra criações e alterações a partir do catálogo inicial. Horários em UTC.",
    );
    let search = tr(l, "Filter by skill", "Filtrar por skill");
    let q = esc(filter);
    let mut body = format!(
        r#"<div class="page-head"><div><h1>{title}</h1><p>{hint}</p></div></div>
    <form class="controls-row" method="get"><input type="search" name="skill" value="{q}" aria-label="{search}" placeholder="{search}"><button class="btn btn-primary">{search}</button></form>
    <div class="table-wrap"><table><thead><tr><th>{}</th><th>Skill</th><th>{}</th><th>{}</th><th>{}</th></tr></thead><tbody>"#,
        tr(l, "Server (UTC)", "Servidor (UTC)"),
        tr(l, "Source · edited", "Origem · alteração"),
        tr(l, "Delivery", "Entrega"),
        tr(l, "Machines", "Máquinas")
    );
    for row in log.iter().take(100) {
        let mode = match row.mode.as_str() {
            "disabled" => tr(l, "Disabled", "Desativada"),
            "on_demand" => tr(l, "On demand", "Sob demanda"),
            _ => tr(l, "Native", "Nativa"),
        };
        let kind = if row.baseline {
            tr(l, "Initial inventory", "Catálogo inicial")
        } else {
            tr(l, "Revision", "Revisão")
        };
        let _ = write!(
            body,
            r#"<tr><td>{}<br><small class="muted">{kind}</small></td><td><strong>{}</strong><br>rev {}</td><td>{}<br><small class="muted">{}</small></td><td>{mode}</td><td>"#,
            esc(&row
                .seen
                .chars()
                .take(19)
                .collect::<String>()
                .replace('T', " ")),
            esc(&row.skill),
            row.revision,
            esc(&row.source),
            esc(&row
                .changed
                .chars()
                .take(19)
                .collect::<String>()
                .replace('T', " "))
        );
        for (name, at) in &row.machines {
            let (class, label) = match at {
                Some(t) => (
                    "state-active",
                    t.chars().take(19).collect::<String>().replace('T', " "),
                ),
                None => (
                    "state-disabled",
                    tr(l, "Unconfirmed", "Sem confirmação").to_string(),
                ),
            };
            let _ = write!(
                body,
                r#"<div><span class="state-dot {class}">{}</span> <small>{}</small></div>"#,
                esc(name),
                esc(&label)
            );
        }
        body.push_str("</td></tr>");
    }
    body.push_str("</tbody></table></div>");
    if log.is_empty() {
        body.push_str(tr(
            l,
            "No matching revisions.",
            "Nenhuma revisão encontrada.",
        ));
    }
    let _ = write!(
        body,
        r#"<form class="controls-row mt-16" method="get"><input type="hidden" name="skill" value="{q}">"#
    );
    for (show, next, label) in [
        (
            offset > 0,
            offset.saturating_sub(100),
            tr(l, "Newer", "Mais recentes"),
        ),
        (
            log.len() > 100,
            offset.saturating_add(100),
            tr(l, "Older", "Mais antigas"),
        ),
    ] {
        if show {
            let _ = write!(
                body,
                r#"<button class="btn" name="offset" value="{next}">{label}</button>"#
            );
        }
    }
    body.push_str("</form>");
    layout(i, "sync-log", title, &body)
}

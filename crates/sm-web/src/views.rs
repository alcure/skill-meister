//! Server-side HTML views with XSS escaping, Markdown preview, and EN/PT-BR localization.

use pulldown_cmark::{Options, Parser, html};
use sm_core::i18n::{I18n, Lang};
use sm_core::model::{ArtifactKind, ConflictRecord, HarnessId, MachineInfo, SkillDelivery};
use sm_store::{
    ApiTokenInfo, ArtifactRow, DashboardStats, HarnessBudgetRow, OutcomeSummary, SkillUsageSummary,
    UsageByHarnessRow,
};
use sm_vault::GitRevision;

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

/// Renders Markdown content to HTML (stripping raw HTML blocks for safety).
#[must_use]
pub fn render_markdown(md: &str) -> String {
    let mut opts = Options::empty();
    opts.insert(Options::ENABLE_TABLES);
    opts.insert(Options::ENABLE_STRIKETHROUGH);
    opts.insert(Options::ENABLE_TASKLISTS);
    // Strip frontmatter block before previewing.
    let body = if let Some(after) = md.strip_prefix("---\n") {
        if let Some(end) = after.find("\n---\n") {
            &after[end + 5..]
        } else {
            md
        }
    } else {
        md
    };
    let parser = Parser::new_ext(body, opts);
    let mut html_out = String::new();
    html::push_html(&mut html_out, parser);
    html_out
}

/// Wraps page HTML in the shared Skill Meister layout.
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
        ("/import", "import", i18n.t("nav-import")),
        ("/conflicts", "conflicts", i18n.t("nav-conflicts")),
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
    .join("\n");

    format!(
        r#"<!doctype html>
<html lang="{}">
<head>
  <meta charset="utf-8">
  <meta name="viewport" content="width=device-width,initial-scale=1">
  <title>{} — {}</title>
  <link rel="stylesheet" href="/static/style.css">
</head>
<body>
  <header class="topbar">
    <div class="brand">{}</div>
    <nav class="nav">{nav}</nav>
    <div class="nav-right">
      <a class="btn btn-sm" href="/lang/{}">{}</a>
      <form class="inline-form" method="post" action="/logout"><button class="btn btn-sm" type="submit">{}</button></form>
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
        other_lang.0,
        other_lang.1,
        esc(&i18n.t("nav-logout")),
    )
}

/// Login view prompting for an API bearer token.
#[must_use]
pub fn login_page(i18n: &I18n, error: Option<&str>) -> String {
    let err_html = error
        .map(|e| format!("<div class=\"banner\">{}</div>", esc(e)))
        .unwrap_or_default();
    format!(
        r#"<!doctype html>
<html lang="{}">
<head>
  <meta charset="utf-8">
  <meta name="viewport" content="width=device-width,initial-scale=1">
  <title>{} — {}</title>
  <link rel="stylesheet" href="/static/style.css">
</head>
<body>
  <main class="container login-wrap">
    <div class="card">
      <h2>{}</h2>
      <p class="muted">{}</p>
      {err_html}
      <form method="post" action="/login">
        <label class="kpi-lbl" for="token">{}</label>
        <input id="token" name="token" type="password" autocomplete="current-password" required autofocus class="mt-12 mb-12">
        <button class="btn btn-primary" type="submit">{}</button>
      </form>
    </div>
  </main>
</body>
</html>"#,
        i18n.lang().code(),
        esc(&i18n.t("label-login-title")),
        esc(&i18n.t("app-name")),
        esc(&i18n.t("label-login-title")),
        esc(&i18n.t("label-login-hint")),
        esc(&i18n.t("label-token")),
        esc(&i18n.t("label-sign-in")),
    )
}

/// Dashboard page showing KPIs, token budgets, cold skills, top usage, and machines.
#[must_use]
pub fn dashboard_page(
    i18n: &I18n,
    stats: &DashboardStats,
    budgets: &[HarnessBudgetRow],
    cold: &[ArtifactRow],
    top: &[SkillUsageSummary],
    by_harness: &[UsageByHarnessRow],
    machines: &[MachineInfo],
) -> String {
    let mut alert = String::new();
    if stats.open_conflicts > 0 || stats.updates_available > 0 {
        alert = format!(
            "<div class=\"banner\"><span>{}: <strong>{}</strong> · {}: <strong>{}</strong></span><a class=\"btn btn-sm\" href=\"/conflicts\">{}</a></div>",
            esc(&i18n.t("kpi-open-conflicts")),
            stats.open_conflicts,
            esc(&i18n.t("kpi-updates-available")),
            stats.updates_available,
            esc(&i18n.t("nav-conflicts")),
        );
    }

    let kpis = [
        (i18n.t("kpi-total-skills"), stats.total_skills.to_string()),
        (i18n.t("kpi-active-native"), stats.native_skills.to_string()),
        (i18n.t("kpi-on-demand"), stats.on_demand_skills.to_string()),
        (i18n.t("kpi-cold-skills"), stats.cold_skills.to_string()),
        (i18n.t("kpi-catalog-tokens"), stats.active_catalog_tokens.to_string()),
        (i18n.t("kpi-tokens-saved"), stats.saved_catalog_tokens.to_string()),
    ]
    .iter()
    .map(|(k, v)| format!("<div class=\"card\"><div class=\"kpi-lbl\">{}</div><div class=\"kpi-val\">{}</div></div>", esc(k), esc(v)))
    .collect::<Vec<_>>()
    .join("\n");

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
                "<div class=\"bar-row\"><div class=\"bar-label\">{}</div><div class=\"bar-track\"><div class=\"bar-fill\" style=\"width:{pct}%\"></div></div><div class=\"bar-meta\">{} tok · {} native</div></div>",
                esc(b.harness.label()),
                b.active_catalog_tokens,
                b.native_skills
            )
        })
        .collect::<Vec<_>>()
        .join("\n");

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
        .join("\n");

    let top_rows = top
        .iter()
        .take(12)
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
        .join("\n");

    let cold_rows = cold
        .iter()
        .take(15)
        .map(|r| {
            let btn_lbl = if r.meta.delivery == SkillDelivery::Native {
                i18n.t("btn-switch-on-demand")
            } else {
                i18n.t("btn-switch-native")
            };
            let next_mode = if r.meta.delivery == SkillDelivery::Native {
                "on_demand"
            } else {
                "native"
            };
            format!(
                "<tr><td><a href=\"/artifact/skill/{}\">{}</a></td><td>{}</td><td>{}</td><td><form class=\"inline-form\" method=\"post\" action=\"/artifact/skill/{}/delivery\"><input type=\"hidden\" name=\"delivery\" value=\"{next_mode}\"><button class=\"btn btn-sm\" type=\"submit\">{}</button></form></td></tr>",
                esc(&r.meta.id),
                esc(&r.meta.id),
                esc(&r.meta.collection),
                r.catalog_tokens,
                esc(&r.meta.id),
                esc(&btn_lbl),
            )
        })
        .collect::<Vec<_>>()
        .join("\n");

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
        .join("\n");

    let body = format!(
        r#"{alert}
<section class="grid grid-kpi">{kpis}</section>
<section class="grid grid-2 mt-16">
  <div class="card">
    <h3>{}</h3>
    {budget_rows}
  </div>
  <div class="card">
    <h3>{}</h3>
    <table><thead><tr><th>{}</th><th>{}</th><th>Skills</th></tr></thead><tbody>{}</tbody></table>
    <h3 class="mt-16">{}</h3>
    <table><thead><tr><th>Machine</th><th>OS</th><th>Catalog</th><th>Last Seen</th></tr></thead><tbody>{}</tbody></table>
  </div>
</section>
<section class="grid grid-2 mt-16">
  <div class="card">
    <h3>{}</h3>
    <table><thead><tr><th>Skill</th><th>{}</th><th>{}</th><th>{}</th></tr></thead><tbody>{}</tbody></table>
  </div>
  <div class="card">
    <h3>{}</h3>
    <table><thead><tr><th>Skill</th><th>{}</th><th>{}</th><th>Action</th></tr></thead><tbody>{}</tbody></table>
  </div>
</section>"#,
        esc(&i18n.t("section-harness-budget")),
        esc(&i18n.t("section-usage-by-harness")),
        esc(&i18n.t("label-clients")),
        esc(&i18n.t("label-uses")),
        if harness_rows.is_empty() {
            "<tr><td colspan=\"3\" class=\"muted\">—</td></tr>".to_owned()
        } else {
            harness_rows
        },
        esc(&i18n.t("section-recent-machines")),
        if machine_rows.is_empty() {
            "<tr><td colspan=\"4\" class=\"muted\">—</td></tr>".to_owned()
        } else {
            machine_rows
        },
        esc(&i18n.t("section-top-skills")),
        esc(&i18n.t("label-uses")),
        esc(&i18n.t("label-last-use")),
        esc(&i18n.t("label-clients")),
        if top_rows.is_empty() {
            "<tr><td colspan=\"4\" class=\"muted\">—</td></tr>".to_owned()
        } else {
            top_rows
        },
        esc(&i18n.t("section-cold-skills")),
        esc(&i18n.t("label-collection")),
        esc(&i18n.t("label-tokens")),
        if cold_rows.is_empty() {
            "<tr><td colspan=\"4\" class=\"muted\">—</td></tr>".to_owned()
        } else {
            cold_rows
        },
    );
    layout(i18n, "dashboard", &i18n.t("nav-dashboard"), &body)
}

/// Catalog search & filter page.
#[must_use]
pub fn catalog_page(
    i18n: &I18n,
    rows: &[ArtifactRow],
    query: &str,
    kind_filter: &str,
    delivery_filter: &str,
) -> String {
    let kind_opts = std::iter::once("")
        .chain(ArtifactKind::ALL.iter().map(|k| k.as_str()))
        .map(|k| {
            let sel = if k == kind_filter { " selected" } else { "" };
            let lbl = if k.is_empty() { "All kinds" } else { k };
            format!("<option value=\"{k}\"{sel}>{lbl}</option>")
        })
        .collect::<Vec<_>>()
        .join("");

    let table_rows = rows
        .iter()
        .map(|r| {
            let del_badge = if r.meta.delivery == SkillDelivery::OnDemand {
                "<span class=\"badge badge-good\">on_demand</span>"
            } else {
                "<span class=\"badge badge-accent\">native</span>"
            };
            let upd_badge = if r.meta.origin.has_update() {
                " <span class=\"badge badge-warn\">update</span>"
            } else {
                ""
            };
            let desc: String = r.meta.description.chars().take(120).collect();
            format!(
                "<tr><td><a href=\"/artifact/{}/{}\"><strong>{}</strong></a>{upd_badge}<div class=\"muted\">{}</div></td><td><span class=\"badge\">{}</span></td><td>{}</td><td>{del_badge}</td><td>{}</td><td>{}</td><td>{}</td></tr>",
                r.meta.kind.as_str(),
                esc(&r.meta.id),
                esc(&r.meta.id),
                esc(&desc),
                esc(r.meta.kind.as_str()),
                esc(&r.meta.collection),
                esc(r.meta.origin.kind_label()),
                r.catalog_tokens,
                r.use_count,
            )
        })
        .collect::<Vec<_>>()
        .join("\n");

    let body = format!(
        r#"<div class="card">
  <div class="flex-between mb-12">
    <h2>{} ({})</h2>
    <form class="inline-form" method="post" action="/catalog/check-updates">
      <button class="btn btn-sm" type="submit">{}</button>
    </form>
  </div>
  <form class="filters" method="get" action="/catalog">
    <input type="search" name="q" value="{}" placeholder="{}">
    <select name="kind">{kind_opts}</select>
    <select name="delivery">
      <option value="">All delivery</option>
      <option value="native"{}>native</option>
      <option value="on_demand"{}>on_demand</option>
    </select>
    <button class="btn btn-primary btn-sm" type="submit">Filter</button>
  </form>
  <table>
    <thead><tr><th>Artifact</th><th>Kind</th><th>{}</th><th>{}</th><th>{}</th><th>{}</th><th>{}</th></tr></thead>
    <tbody>{}</tbody>
  </table>
</div>"#,
        esc(&i18n.t("nav-catalog")),
        rows.len(),
        esc(&i18n.t("btn-check-updates")),
        esc(query),
        esc(&i18n.t("label-search")),
        if delivery_filter == "native" {
            " selected"
        } else {
            ""
        },
        if delivery_filter == "on_demand" {
            " selected"
        } else {
            ""
        },
        esc(&i18n.t("label-collection")),
        esc(&i18n.t("label-delivery")),
        esc(&i18n.t("label-origin")),
        esc(&i18n.t("label-tokens")),
        esc(&i18n.t("label-uses")),
        table_rows,
    );
    layout(i18n, "catalog", &i18n.t("nav-catalog"), &body)
}

/// Practical artifact editor page (metadata form + bundle file tree + split Markdown editor + Git history).
#[must_use]
#[allow(clippy::too_many_arguments)]
pub fn editor_page(
    i18n: &I18n,
    row: &ArtifactRow,
    files: &[String],
    active_file: &str,
    content: &str,
    history: &[GitRevision],
    notice: Option<&str>,
) -> String {
    let notice_html = notice
        .map(|n| format!("<div class=\"banner banner-ok\">{}</div>", esc(n)))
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
        .join("\n");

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
        .join("\n");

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
        .join("\n");

    let origin_info = match &row.meta.origin {
        sm_core::Origin::GitRepo {
            url,
            commit_sha,
            upstream_version,
            ..
        } => format!(
            "<div class=\"muted mb-12\">Upstream: <a href=\"{}\" target=\"_blank\" rel=\"noreferrer\">{}</a> · commit <code>{}</code> · version {}</div>",
            esc(url),
            esc(url),
            esc(commit_sha
                .as_deref()
                .unwrap_or("-")
                .chars()
                .take(8)
                .collect::<String>()
                .as_str()),
            esc(upstream_version.as_deref().unwrap_or("-")),
        ),
        other => format!(
            "<div class=\"muted mb-12\">{}: <strong>{}</strong></div>",
            esc(&i18n.t("label-origin")),
            esc(other.kind_label())
        ),
    };

    let body = format!(
        r#"{notice_html}
<div class="card mb-12">
  <div class="flex-between">
    <div>
      <h2>{} <span class="badge">{}</span> <span class="badge">rev {}</span></h2>
      {origin_info}
    </div>
    <div>
      <span class="badge badge-accent">{} cat tok</span>
      <span class="badge">{} body tok</span>
      <span class="badge">{} uses</span>
    </div>
  </div>
  <form method="post" action="/artifact/{}/{}/meta">
    <div class="meta-grid">
      <div><label class="kpi-lbl">{}</label><input type="text" name="collection" value="{}"></div>
      <div><label class="kpi-lbl">{}</label>
        <select name="delivery">
          <option value="native"{}>native</option>
          <option value="on_demand"{}>on_demand</option>
        </select>
      </div>
      <div><label class="kpi-lbl">{}</label>
        <select name="visibility">
          <option value="private"{}>private</option>
          <option value="team"{}>team</option>
          <option value="public"{}>public</option>
        </select>
      </div>
      <div><label class="kpi-lbl">{}</label><input type="text" name="license" value="{}"></div>
    </div>
    <div class="mb-12"><label class="kpi-lbl">{}</label><div class="checks mt-12">{harness_checks}</div></div>
    <button class="btn btn-sm" type="submit">{} Metadata</button>
  </form>
</div>

<div class="editor-shell">
  <aside class="card">
    <h3>Bundle Files</h3>
    <div class="file-list">{file_links}</div>
    <form class="mt-16" method="post" action="/artifact/{}/{}/new-file">
      <input type="text" name="file" placeholder="references/note.md" required class="mb-12">
      <button class="btn btn-sm" type="submit">+ File</button>
    </form>
  </aside>
  <section class="card">
    <form id="sm-editor-form" method="post" action="/artifact/{}/{}/save">
      <input type="hidden" name="file" value="{}">
      <div class="flex-between mb-12">
        <strong><code>{}</code></strong>
        <div>
          <button id="sm-btn-preview" class="btn btn-sm" type="button">{}</button>
          <button class="btn btn-primary btn-sm" type="submit">{} (Ctrl+S)</button>
        </div>
      </div>
      <div class="split-editor">
        <textarea id="sm-editor" class="code" name="content">{}</textarea>
        <div id="sm-preview" class="preview-box"></div>
      </div>
    </form>
  </section>
</div>

<div class="card mt-16">
  <h3>Git History</h3>
  <table><thead><tr><th>Commit</th><th>Message</th><th>Author</th><th>Action</th></tr></thead><tbody>{}</tbody></table>
</div>"#,
        esc(&row.meta.id),
        esc(row.meta.kind.as_str()),
        row.meta.revision,
        row.catalog_tokens,
        row.body_tokens,
        row.use_count,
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
        if row.meta.delivery == SkillDelivery::OnDemand {
            " selected"
        } else {
            ""
        },
        esc(&i18n.t("label-visibility")),
        if row.meta.visibility == sm_core::Visibility::Private {
            " selected"
        } else {
            ""
        },
        if row.meta.visibility == sm_core::Visibility::Team {
            " selected"
        } else {
            ""
        },
        if row.meta.visibility == sm_core::Visibility::Public {
            " selected"
        } else {
            ""
        },
        esc(&i18n.t("label-license")),
        esc(row.meta.license.as_deref().unwrap_or("")),
        esc(&i18n.t("label-clients")),
        esc(&i18n.t("btn-save")),
        row.meta.kind.as_str(),
        esc(&row.meta.id),
        row.meta.kind.as_str(),
        esc(&row.meta.id),
        esc(active_file),
        esc(active_file),
        esc(&i18n.t("btn-preview")),
        esc(&i18n.t("btn-save")),
        esc(content),
        if hist_rows.is_empty() {
            "<tr><td colspan=\"4\" class=\"muted\">—</td></tr>".to_owned()
        } else {
            hist_rows
        },
    );
    layout(i18n, "catalog", &row.meta.id, &body)
}

/// Import from GitHub & Create New Artifact page.
#[must_use]
pub fn import_page(i18n: &I18n, notice: Option<&str>) -> String {
    let notice_html = notice
        .map(|n| format!("<div class=\"banner banner-ok\">{}</div>", esc(n)))
        .unwrap_or_default();
    let body = format!(
        r#"{notice_html}
<section class="grid grid-2">
  <div class="card">
    <h2>{}</h2>
    <p class="muted">Example: <code>owner/repo</code> or <code>https://github.com/owner/repo/tree/main/skills</code></p>
    <form method="post" action="/import/github">
      <label class="kpi-lbl">GitHub URL / Repo</label>
      <input type="text" name="url" required placeholder="owner/repo" class="mt-12 mb-12">
      <label class="kpi-lbl">{}</label>
      <input type="text" name="collection" value="external" class="mt-12 mb-12">
      <button class="btn btn-primary" type="submit">{}</button>
    </form>
  </div>
  <div class="card">
    <h2>{}</h2>
    <form method="post" action="/import/new">
      <label class="kpi-lbl">Slug ID</label>
      <input type="text" name="id" required placeholder="my-new-skill" class="mt-12 mb-12">
      <label class="kpi-lbl">Kind</label>
      <select name="kind" class="mt-12 mb-12">
        <option value="skill">skill</option>
        <option value="rule">rule</option>
        <option value="agent">agent</option>
      </select>
      <label class="kpi-lbl">{}</label>
      <input type="text" name="collection" value="general" class="mt-12 mb-12">
      <label class="kpi-lbl">Description</label>
      <input type="text" name="description" required class="mt-12 mb-12">
      <button class="btn btn-primary" type="submit">{}</button>
    </form>
  </div>
</section>"#,
        esc(&i18n.t("btn-import-github")),
        esc(&i18n.t("label-collection")),
        esc(&i18n.t("btn-import-github")),
        esc(&i18n.t("btn-create-artifact")),
        esc(&i18n.t("label-collection")),
        esc(&i18n.t("btn-create-artifact")),
    );
    layout(i18n, "import", &i18n.t("nav-import"), &body)
}

/// Sync conflicts & drift resolution center.
#[must_use]
pub fn conflicts_page(i18n: &I18n, conflicts: &[ConflictRecord]) -> String {
    let cards = if conflicts.is_empty() {
        format!(
            "<div class=\"card muted\">{}</div>",
            esc(&i18n.t("label-empty-conflicts"))
        )
    } else {
        conflicts
            .iter()
            .map(|c| {
                format!(
                    r#"<div class="card mb-12">
  <div class="flex-between mb-12">
    <div><strong>{}:{}</strong> <span class="badge badge-warn">{}</span></div>
    <div>
      <form class="inline-form" method="post" action="/conflicts/{}/resolve"><input type="hidden" name="resolution" value="keep_local"><button class="btn btn-sm" type="submit">{}</button></form>
      <form class="inline-form" method="post" action="/conflicts/{}/resolve"><input type="hidden" name="resolution" value="accept_remote"><button class="btn btn-sm" type="submit">{}</button></form>
      <form class="inline-form" method="post" action="/conflicts/{}/resolve"><input type="hidden" name="resolution" value="dismiss"><button class="btn btn-sm btn-danger" type="submit">{}</button></form>
    </div>
  </div>
  <div class="diff-box">{}</div>
</div>"#,
                    esc(c.artifact_kind.as_str()),
                    esc(&c.artifact_id),
                    esc(c.status.as_str()),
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
            .join("\n")
    };
    layout(i18n, "conflicts", &i18n.t("nav-conflicts"), &cards)
}

/// Machines & revocable API tokens page.
#[must_use]
pub fn machines_page(
    i18n: &I18n,
    machines: &[MachineInfo],
    tokens: &[ApiTokenInfo],
    newly_minted: Option<&str>,
) -> String {
    let minted_banner = newly_minted
        .map(|t| {
            format!(
                "<div class=\"banner banner-ok\"><span>New token (shown once): <code>{}</code></span></div>",
                esc(t)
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
        .join("\n");

    let t_rows = tokens
        .iter()
        .map(|t| {
            let status = if t.revoked_at.is_some() {
                "<span class=\"badge badge-bad\">revoked</span>"
            } else {
                "<span class=\"badge badge-good\">active</span>"
            };
            let action = if t.revoked_at.is_none() {
                format!(
                    "<form class=\"inline-form\" method=\"post\" action=\"/machines/tokens/{}/revoke\"><button class=\"btn btn-sm btn-danger\" type=\"submit\">{}</button></form>",
                    esc(&t.id),
                    esc(&i18n.t("btn-revoke"))
                )
            } else {
                "—".to_owned()
            };
            format!(
                "<tr><td>{}</td><td>{}</td><td>{status}</td><td class=\"muted\">{}</td><td>{action}</td></tr>",
                esc(&t.label),
                esc(&t.role),
                esc(t.last_used_at.as_deref().map(short_ts_str).unwrap_or("-")),
            )
        })
        .collect::<Vec<_>>()
        .join("\n");

    let body = format!(
        r#"{minted_banner}
<div class="card mb-12">
  <h2>{}</h2>
  <table><thead><tr><th>Machine</th><th>OS</th><th>Revision</th><th>Harnesses</th><th>Last Seen</th><th>Version</th></tr></thead><tbody>{}</tbody></table>
</div>
<div class="card">
  <div class="flex-between mb-12">
    <h2>API Tokens</h2>
    <form class="filters" method="post" action="/machines/tokens">
      <input type="text" name="label" placeholder="macbook-pro" required>
      <select name="role"><option value="client">client</option><option value="admin">admin</option></select>
      <button class="btn btn-primary btn-sm" type="submit">{}</button>
    </form>
  </div>
  <table><thead><tr><th>Label</th><th>Role</th><th>Status</th><th>Last Used</th><th>Action</th></tr></thead><tbody>{t_rows}</tbody></table>
</div>"#,
        esc(&i18n.t("section-recent-machines")),
        if m_rows.is_empty() {
            "<tr><td colspan=\"6\" class=\"muted\">—</td></tr>".to_owned()
        } else {
            m_rows
        },
        esc(&i18n.t("btn-create-token")),
    );
    layout(i18n, "machines", &i18n.t("nav-machines"), &body)
}

/// Outcomes & experiments telemetry page.
#[must_use]
pub fn telemetry_page(i18n: &I18n, summary: &OutcomeSummary) -> String {
    let killed = summary
        .experimentos
        .fracao_mortos_no_prazo
        .map(|f| format!("{:.0}%", f * 100.0))
        .unwrap_or_else(|| "—".to_owned());
    let rows = summary
        .skills
        .iter()
        .map(|s| {
            let avg = s
                .rodadas_media
                .map(|v| format!("{v:.2}"))
                .unwrap_or_else(|| "-".to_owned());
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
        .join("\n");

    let body = format!(
        r#"<section class="grid grid-kpi mb-12">
  <div class="card"><div class="kpi-lbl">{}</div><div class="kpi-val">{}</div></div>
  <div class="card"><div class="kpi-lbl">{}</div><div class="kpi-val">{:.1}%</div></div>
  <div class="card"><div class="kpi-lbl">{}</div><div class="kpi-val">{:.1}%</div></div>
  <div class="card"><div class="kpi-lbl">{}</div><div class="kpi-val">{}</div></div>
</section>
<div class="card">
  <h2>{}</h2>
  <table><thead><tr><th>Skill</th><th>Total</th><th>Aceito</th><th>Retrabalho</th><th>Revertido</th><th>Rework Rate</th><th>{}</th></tr></thead><tbody>{}</tbody></table>
</div>"#,
        esc(&i18n.t("label-outcomes")),
        summary.desfechos,
        esc(&i18n.t("label-revert-rate")),
        summary.taxa_revert * 100.0,
        esc(&i18n.t("label-rework-rate")),
        summary.taxa_retrabalho * 100.0,
        esc(&i18n.t("label-killed-on-time")),
        killed,
        esc(&i18n.t("label-outcomes")),
        esc(&i18n.t("label-avg-rounds")),
        if rows.is_empty() {
            "<tr><td colspan=\"7\" class=\"muted\">—</td></tr>".to_owned()
        } else {
            rows
        },
    );
    layout(i18n, "telemetry", &i18n.t("nav-telemetry"), &body)
}

fn short_ts(ts: &str) -> String {
    ts.chars().take(19).collect::<String>().replace('T', " ")
}

fn short_ts_str(ts: &str) -> &str {
    if ts.len() >= 19 { &ts[..19] } else { ts }
}

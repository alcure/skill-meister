use super::*;
use std::fmt::Write;

fn harness_name(id: &str) -> &str {
    id.parse::<HarnessId>().map(|h| h.label()).unwrap_or(id)
}

fn meter(value: u64, max: u64) -> String {
    let percent = value.saturating_mul(100) / max.max(1);
    format!(
        r#"<span class="meter" aria-hidden="true"><span style="width:{percent}%"></span></span>"#
    )
}

fn alerts(lang: Lang, stats: &DashboardStats) -> String {
    let mut links = String::new();
    for (count, route, singular, plural) in [
        (
            stats.open_conflicts,
            "/conflicts",
            tr(lang, "conflict", "conflito"),
            tr(lang, "conflicts", "conflitos"),
        ),
        (
            stats.updates_available,
            "/catalog",
            tr(lang, "update", "atualização"),
            tr(lang, "updates", "atualizações"),
        ),
    ] {
        if count == 0 {
            continue;
        }
        let label = if count == 1 { singular } else { plural };
        let _ = write!(
            links,
            r#"<a href="{route}" class="overview-alert">{} {count} {label}</a>"#,
            icon("alert")
        );
    }
    links
}

fn catalog_summary(i: &I18n, stats: &DashboardStats) -> String {
    let l = i.lang();
    let mut bar = String::new();
    let mut links = String::new();
    for (status, label, count) in [
        ("active", tr(l, "Native", "Nativas"), stats.native_skills),
        (
            "on_demand",
            tr(l, "On demand", "Sob demanda"),
            stats.on_demand_skills,
        ),
        (
            "disabled",
            tr(l, "Disabled", "Desativadas"),
            stats.disabled_skills,
        ),
    ] {
        if count > 0 {
            let _ = write!(
                bar,
                r#"<span class="part-{status}" style="flex:{count}"></span>"#
            );
        }
        let _ = write!(
            links,
            r#"<a href="/catalog?status={status}&amp;kind=skill"><span class="key part-{status}"></span>{label}<strong>{count}</strong></a>"#
        );
    }
    let count = stats.total_skills;
    let tokens = stats.active_catalog_tokens;
    let unit = if count == 1 { "skill" } else { "skills" };
    let weight = match l {
        Lang::En => format!("About {tokens} tokens per prompt"),
        Lang::PtBr => format!("Cerca de {tokens} tokens por prompt"),
    };
    format!(
        r#"<section class="catalog-summary">
  <div class="section-heading"><h2>{}</h2><a href="/catalog?kind=skill">{count} {unit} {}</a></div>
  <div class="distribution" aria-hidden="true">{bar}</div>
  <div class="distribution-links">{links}</div>
  <p class="muted">{weight}</p>
</section>"#,
        i.t("nav-catalog"),
        icon("arrow-right")
    )
}

fn suggestions(i: &I18n, recs: &[SkillRecommendation]) -> String {
    let lang = i.lang();
    let savings: u64 = recs.iter().map(|r| r.reclaimable_tokens).sum();
    let hint = match (lang, savings) {
        (_, 0) => String::new(),
        (Lang::En, n) => format!(r#"<p class="muted">Save up to {n} tokens per prompt.</p>"#),
        (Lang::PtBr, n) => format!(r#"<p class="muted">Economize até {n} tokens por prompt.</p>"#),
    };
    let mut list = String::new();
    for r in recs.iter().take(3) {
        let path = format!("/artifact/skill/{}", url_part(&r.skill_id));
        let action = match r.action {
            RecommendationAction::SwitchOnDemand => catalog::artifact_action(
                &path,
                "delivery",
                "delivery",
                "on_demand",
                tr(lang, "Use on demand", "Usar sob demanda"),
            ),
            RecommendationAction::Disable => {
                catalog::artifact_action(&path, "toggle", "enabled", "false", &i.t("btn-disable"))
            }
            RecommendationAction::ConsiderRemove => format!(
                r#"<a class="btn btn-sm" href="{path}">{}</a>"#,
                tr(lang, "Review", "Revisar")
            ),
        };
        let detail = if r.reclaimable_tokens == 0 {
            esc(tr_reason(lang, r).trim_end_matches('.'))
        } else {
            format!(
                "{} · {}&nbsp;tokens",
                esc(tr_reason(lang, r).trim_end_matches('.')),
                r.reclaimable_tokens
            )
        };
        let _ = write!(
            list,
            r#"<li><div><a href="{path}">{}</a><small>{detail}</small></div>{action}</li>"#,
            esc(&r.skill_id)
        );
    }
    if list.is_empty() {
        let _ = write!(
            list,
            r#"<li class="muted">{}</li>"#,
            tr(
                lang,
                "No suggestions right now.",
                "Nenhuma sugestão no momento."
            )
        );
    }
    format!(
        r#"<section class="suggestions">
  <div class="section-heading"><h2>{}</h2><a href="/advisor">{}{}</a></div>
  {hint}<ul>{list}</ul>
</section>"#,
        tr(lang, "Suggestions", "Sugestões"),
        i.t("nav-advisor"),
        icon("arrow-right")
    )
}

fn most_used(i: &I18n, top: &[SkillUsageSummary]) -> String {
    let l = i.lang();
    let max = top.iter().map(|row| row.use_count).max().unwrap_or(1);
    let mut rows = String::new();
    for row in top.iter().take(8) {
        let clients = row
            .harnesses
            .iter()
            .map(|s| harness_name(s))
            .collect::<Vec<_>>()
            .join(", ");
        let client_display = match row.harnesses.as_slice() {
            [first, rest @ ..] if !rest.is_empty() => {
                let all = esc(&clients);
                format!(
                    r#"<small class="all-tools">{all}</small><small class="few-tools" title="{all}" aria-label="{all}">{} +{}</small>"#,
                    esc(harness_name(first)),
                    rest.len()
                )
            }
            _ => format!("<small>{}</small>", esc(&clients)),
        };
        let _ = write!(
            rows,
            r#"<tr><td><a href="/artifact/skill/{}">{}</a>{client_display}</td>
<td class="numeric" data-sort-value="{}"><div class="usage-meter">{}<strong>{}</strong></div></td>
<td class="numeric muted" data-sort-value="{}">{}</td></tr>"#,
            url_part(&row.skill_id),
            esc(&row.skill_id),
            row.use_count,
            meter(row.use_count, max),
            row.use_count,
            esc(&row.last_use),
            local_date(l, &row.last_use)
        );
    }
    if rows.is_empty() {
        let _ = write!(
            rows,
            r#"<tr><td colspan="3">{} <a href="/catalog">{}</a></td></tr>"#,
            tr(l, "No recorded use yet.", "Ainda não há registros de uso."),
            tr(l, "Browse catalog", "Ver catálogo")
        );
    }
    let expand = if top.len() > 5 {
        format!(
            r#"<button type="button" class="expand-usage" aria-expanded="false" aria-controls="top-skills"><span>{}</span><span>{}</span>{}</button>"#,
            tr(l, "Show more", "Mostrar mais"),
            tr(l, "Show less", "Mostrar menos"),
            icon("chevron-down")
        )
    } else {
        String::new()
    };
    format!(
        r#"<section class="most-used"><h2>{}</h2><div class="table-wrap">
  <table id="top-skills" data-order="1:desc"><thead><tr><th>Skill</th><th class="numeric">{}</th><th class="numeric">{}</th></tr></thead>
  <tbody>{rows}</tbody></table></div>{expand}</section>"#,
        i.t("section-top-skills"),
        i.t("label-uses"),
        i.t("label-last-use")
    )
}

fn usage_by_harness(i: &I18n, budgets: &[HarnessBudgetRow], usage: &[UsageByHarnessRow]) -> String {
    let lang = i.lang();
    let max = budgets
        .iter()
        .map(|b| b.active_catalog_tokens)
        .max()
        .unwrap_or(1);
    let mut rows = String::new();
    let mut budgets = budgets.iter().collect::<Vec<_>>();
    budgets.sort_by_key(|b| std::cmp::Reverse(b.active_catalog_tokens));
    for b in &budgets {
        let row = usage.iter().find(|u| u.harness == b.harness.as_str());
        let (events, used) = row
            .map(|r| (r.event_count, r.distinct_skills))
            .unwrap_or_default();
        let _ = write!(
            rows,
            r#"<tr><td>{}</td><td class="numeric">{}</td>
<td class="numeric" data-sort-value="{}"><div class="usage-meter">{}{}</div></td>
<td class="numeric">{used}</td><td class="numeric">{events}</td></tr>"#,
            esc(b.harness.label()),
            b.native_skills,
            b.active_catalog_tokens,
            meter(b.active_catalog_tokens, max),
            b.active_catalog_tokens
        );
    }
    for row in usage
        .iter()
        .filter(|u| !budgets.iter().any(|b| b.harness.as_str() == u.harness))
    {
        let _ = write!(
            rows,
            r#"<tr><td>{}</td><td class="numeric">-</td><td class="numeric">-</td><td class="numeric">{}</td><td class="numeric">{}</td></tr>"#,
            esc(&row.harness),
            row.distinct_skills,
            row.event_count
        );
    }
    format!(
        r#"<section class="harness-usage"><h2>{}</h2><div class="table-wrap">
  <table data-order="2:desc"><thead><tr><th>{}</th><th class="numeric">{}</th><th class="numeric">{}</th><th class="numeric">{}</th><th class="numeric">{}</th></tr></thead>
  <tbody>{rows}</tbody></table></div></section>"#,
        tr(lang, "Prompt cost and usage", "Custo e uso por ferramenta"),
        tr(lang, "Tool", "Ferramenta"),
        tr(lang, "Native", "Nativas"),
        i.t("label-tokens"),
        tr(lang, "Used skills", "Usadas"),
        i.t("label-uses")
    )
}

fn recent_machines(i: &I18n, machines: &[MachineInfo]) -> String {
    let lang = i.lang();
    let mut list = String::new();
    for m in machines {
        let os = match m.os.as_str() {
            "macos" => "macOS",
            "windows" => "Windows",
            _ => "Linux",
        };
        let _ = write!(
            list,
            r#"<li><div><strong>{}</strong><small>{os} · rev. {}</small></div><small>{}</small></li>"#,
            esc(&m.machine_name),
            m.catalog_revision,
            local_date(lang, &m.last_seen_at)
        );
    }
    if list.is_empty() {
        let _ = write!(
            list,
            r#"<li class="muted">{}</li>"#,
            tr(lang, "No connected machines.", "Nenhuma máquina conectada.")
        );
    }
    format!(
        r#"<section class="recent-machines"><div class="section-heading"><h2>{}</h2><a href="/machines">{}{}</a></div><ul>{list}</ul></section>"#,
        i.t("nav-machines"),
        tr(lang, "Manage", "Gerenciar"),
        icon("arrow-right")
    )
}

/// A usage overview with direct entry to the catalog and machine details.
#[must_use]
#[allow(clippy::too_many_arguments)]
pub fn dashboard_page(
    i: &I18n,
    stats: &DashboardStats,
    budgets: &[HarnessBudgetRow],
    recs: &[SkillRecommendation],
    top: &[SkillUsageSummary],
    by_harness: &[UsageByHarnessRow],
    machines: &[MachineInfo],
) -> String {
    let lang = i.lang();
    let title = i.t("nav-dashboard");
    let uses = stats.total_usage_events;
    let devices = stats.total_machines;
    let uses_label = match (lang, uses) {
        (Lang::PtBr, 1) => "uso",
        (Lang::PtBr, _) => "usos",
        (Lang::En, 1) => "use",
        (Lang::En, _) => "uses",
    };
    let machines_label = match (lang, devices) {
        (Lang::PtBr, 1) => "máquina",
        (Lang::PtBr, _) => "máquinas",
        (Lang::En, 1) => "machine",
        (Lang::En, _) => "machines",
    };
    let body = format!(
        r#"<div class="page-head overview-head">
  <div><h1>{title}</h1><div class="overview-meta"><span>{uses} {uses_label} · {devices} {machines_label}</span>{}</div></div>
  <form role="search" action="/catalog" method="get">{}<kbd aria-hidden="true">/</kbd></form>
</div>
<div class="overview-grid">
  {}
  <div class="overview-side">{}{}</div>
  {}{}
</div>"#,
        alerts(lang, stats),
        search_box("q", "", &i.t("label-search")),
        most_used(i, top),
        catalog_summary(i, stats),
        suggestions(i, recs),
        usage_by_harness(i, budgets, by_harness),
        recent_machines(i, machines)
    );
    layout(i, "dashboard", &title, &body)
}

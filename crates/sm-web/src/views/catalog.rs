use super::*;
use std::fmt::Write;

fn kind_label(lang: Lang, kind: ArtifactKind) -> &'static str {
    match kind {
        ArtifactKind::Skill => "Skill",
        ArtifactKind::Rule => tr(lang, "Rule", "Regra"),
        ArtifactKind::Agent => tr(lang, "Agent", "Agente"),
        ArtifactKind::Hook => "Hook",
        ArtifactKind::Extension => tr(lang, "Extension", "Extensão"),
        ArtifactKind::Command => tr(lang, "Command", "Comando"),
        ArtifactKind::Plugin => "Plugin",
        ArtifactKind::Config => tr(lang, "Configuration", "Configuração"),
        ArtifactKind::ConditionalContext => tr(lang, "Conditional context", "Contexto condicional"),
        ArtifactKind::File => tr(lang, "File", "Arquivo"),
    }
}

fn option(value: &str, text: &str, selected: &str) -> String {
    let current = if value == selected { " selected" } else { "" };
    format!(
        r#"<option value="{}"{current}>{}</option>"#,
        esc(value),
        esc(text)
    )
}

fn status(lang: Lang, row: &ArtifactRow) -> (u8, String) {
    let (order, class, label) = match (row.meta.enabled, row.meta.delivery) {
        (false, _) => (3, "disabled", tr(lang, "Disabled", "Desativada")),
        (true, SkillDelivery::OnDemand) => (2, "ondemand", tr(lang, "On demand", "Sob demanda")),
        (true, SkillDelivery::Native) => (1, "active", tr(lang, "Native", "Nativa")),
    };
    (
        order,
        format!(r#"<span class="state-dot state-{class}">{label}</span>"#),
    )
}

pub(super) fn artifact_action(
    path: &str,
    action: &str,
    key: &str,
    value: &str,
    label: &str,
) -> String {
    format!(
        r#"<form class="inline-form" method="post" action="{path}/{action}"><input type="hidden" name="{key}" value="{value}"><button class="btn btn-sm" type="submit">{}</button></form>"#,
        esc(label)
    )
}

fn actions_label(lang: Lang, id: &str) -> String {
    format!("{} {id}", tr(lang, "Actions for", "Ações de"))
}

fn catalog_row(i: &I18n, row: &ArtifactRow) -> String {
    let l = i.lang();
    let m = &row.meta;
    let id = esc(&m.id);
    let path = format!("/artifact/{}/{}", m.kind.as_str(), url_part(&m.id));
    let mut actions = format!(
        r#"<a href="{path}">{}</a>"#,
        tr(l, "Open editor", "Abrir editor")
    );
    if m.kind == ArtifactKind::Skill {
        let (mode, label) = if m.delivery == SkillDelivery::Native {
            (
                "on_demand",
                tr(l, "Move to on demand", "Mover para sob demanda"),
            )
        } else {
            ("native", tr(l, "Make native", "Tornar nativa"))
        };
        actions.push_str(&artifact_action(&path, "delivery", "delivery", mode, label));
    }
    actions.push_str(&artifact_action(
        &path,
        "toggle",
        "enabled",
        if m.enabled { "false" } else { "true" },
        &i.t(if m.enabled {
            "btn-disable"
        } else {
            "btn-enable"
        }),
    ));
    let select = tr(l, "Select", "Selecionar");
    let (order, state) = status(l, row);
    let collection = esc(&m.collection);
    let kind = m.kind.as_str();
    let description = esc(&m.description);
    let menu = action_menu(&actions_label(l, &m.id), &actions);
    let tokens = row.catalog_tokens;
    let uses = row.use_count;
    let unit = if uses == 1 {
        tr(l, "use", "uso")
    } else {
        tr(l, "uses", "usos")
    };
    format!(
        r#"<tr>
  <td class="row-check"><label><input class="sm-row-check" type="checkbox" form="sm-bulk-form" name="ids" value="{kind}:{id}" aria-label="{select} {id}"></label></td>
  <td class="item"><a href="{path}">{id}</a><div class="desc-clip">{description}</div></td>
  <td data-sort-value="{order}">{state}</td><td>{collection}</td>
  <td class="numeric" data-sort-value="{tokens}">{tokens}<span class="compact-unit"> tokens</span></td>
  <td class="numeric" data-sort-value="{uses}">{uses}<span class="compact-unit"> {unit}</span></td>
  <td>{menu}</td>
</tr>"#
    )
}

/// Search and filter the catalog. Bulk operations only appear when items are selected.
#[must_use]
#[allow(clippy::too_many_arguments)]
pub fn catalog_page(
    i: &I18n,
    rows: &[ArtifactRow],
    groups: &[SkillGroup],
    query: &str,
    kind_filter: &str,
    status_filter: &str,
    group_filter: &str,
) -> String {
    let l = i.lang();
    let title = i.t("nav-catalog");
    let mut tabs = String::new();
    let mut status_options = String::new();
    let filters = format!(
        "kind={}&amp;group={}&amp;q={}",
        url_part(kind_filter),
        url_part(group_filter),
        url_part(query)
    );
    for (value, label) in [
        ("", tr(l, "All", "Todas")),
        ("active", tr(l, "Native", "Nativas")),
        ("on_demand", tr(l, "On demand", "Sob demanda")),
        ("disabled", tr(l, "Disabled", "Desativadas")),
        ("cold", tr(l, "Idle", "Ociosas")),
    ] {
        let current = if value == status_filter {
            r#" aria-current="page""#
        } else {
            ""
        };
        let _ = write!(
            tabs,
            r#"<a href="/catalog?status={value}&amp;{filters}"{current}>{label}</a>"#
        );
        status_options.push_str(&option(value, label, status_filter));
    }
    let kinds = ArtifactKind::ALL
        .iter()
        .map(|&k| option(k.as_str(), kind_label(l, k), kind_filter))
        .collect::<String>();
    let group_options = groups
        .iter()
        .map(|g| option(&g.id, &g.name, group_filter))
        .collect::<String>();
    let assignments = groups
        .iter()
        .map(|g| option(&g.id, &g.name, ""))
        .collect::<String>();
    let add_group = if groups.is_empty() {
        String::new()
    } else {
        option("add_group", tr(l, "Add to group", "Adicionar ao grupo"), "")
    };
    let total = rows.len();
    let select_all = tr(l, "Select all", "Selecionar todos");
    let table = if rows.is_empty() {
        let title = if query.trim().is_empty() {
            tr(l, "No matches", "Nenhum resultado").to_owned()
        } else {
            format!(
                "{} “{}”",
                tr(l, "No results for", "Nenhum resultado para"),
                esc(query)
            )
        };
        format!(
            r#"<div class="empty-results"><h2>{title}</h2><p class="muted">{}</p><a class="btn" href="/catalog">{}</a></div>"#,
            tr(
                l,
                "Try another name or clear the filters.",
                "Tente outro nome ou remova os filtros."
            ),
            tr(l, "Clear filters", "Limpar filtros")
        )
    } else {
        let content = rows
            .iter()
            .map(|row| catalog_row(i, row))
            .collect::<String>();
        // The server groups by kind and then ID. A mixed list has no single active column.
        let order = if rows.iter().all(|row| row.meta.kind == rows[0].meta.kind) {
            r#" data-order="1:asc""#
        } else {
            ""
        };
        format!(
            r#"<div class="table-wrap catalog-list">
  <table class="catalog-table" data-mobile-sort{order}>
    <thead><tr><th class="row-check" data-nosort><label><input id="sm-select-all" type="checkbox" aria-label="{select_all}"><span>{select_all}</span></label></th>
      <th>{}</th><th>{}</th><th>{}</th><th class="numeric">{}</th><th class="numeric">{}</th>
      <th class="actions" data-nosort><span class="sr-only">{}</span></th></tr></thead>
    <tbody>{content}</tbody>
  </table>
</div>"#,
            tr(l, "Name", "Nome"),
            i.t("label-status"),
            i.t("label-collection"),
            i.t("label-tokens"),
            i.t("label-uses"),
            tr(l, "Actions", "Ações")
        )
    };
    let search = tr(l, "Search catalog", "Buscar no catálogo");
    let count = [status_filter, kind_filter, group_filter]
        .iter()
        .filter(|s| !s.is_empty())
        .count();
    let mut filters_label = tr(l, "Filters", "Filtros").to_owned();
    if count > 0 {
        let _ = write!(filters_label, " ({count})");
    }
    let clear = if [kind_filter, group_filter, query, status_filter]
        .iter()
        .any(|s| !s.is_empty())
        && total > 0
    {
        format!(
            r#"<a href="/catalog" class="clear-filter">{}{}</a>"#,
            icon("close"),
            tr(l, "Clear", "Limpar")
        )
    } else {
        String::new()
    };
    let updates = i.t("btn-check-updates");
    let type_label = tr(l, "Type", "Tipo");
    let group_label = tr(l, "Group", "Grupo");
    let body = format!(
        r#"<div class="page-head catalog-head">
  <h1>{title} <span class="result-count">{total}</span></h1>
  <div class="row-actions">
    <form method="post" action="/catalog/check-updates"><button class="btn btn-ghost" type="submit" title="{updates}" aria-label="{updates}">{}<span>{updates}</span></button></form>
    <a class="btn btn-primary" href="/import">{}{}</a>
  </div>
</div>
<form class="catalog-filters" method="get" action="/catalog" role="search">
  <div class="search-box">
    <button type="submit" class="search-submit" aria-label="{search}">{}</button>
    <input type="search" name="q" value="{}" placeholder="{search}" aria-label="{search}">
    <button type="button" class="search-clear" aria-label="{}">{}</button>
  </div>
  <button class="btn filter-switch" type="button" aria-expanded="false" aria-controls="catalog-options">{}{filters_label}</button>
  <div id="catalog-options">
    <label class="compact-status"><span>{}</span><select name="status">{status_options}</select></label>
    <label><span>{type_label}</span><select name="kind" aria-label="{type_label}"><option value="">{type_label}</option>{kinds}</select></label>
    <label><span>{group_label}</span><select name="group" aria-label="{group_label}"><option value="">{group_label}</option>{group_options}</select></label>
    <button class="btn apply-filters" type="submit">{}</button>
  </div>
</form>
<div class="catalog-tabs"><nav aria-label="{}">{tabs}</nav>{clear}</div>
<form id="sm-bulk-form" class="bulk-bar" method="post" action="/catalog/bulk" hidden>
  <div class="selection-info"><output aria-live="polite"></output><span class="selection-scope"></span></div>
  <select name="action" aria-label="{}">
    <option value="on_demand">{}</option>
    <option value="native">{}</option>
    <option value="disable">{}</option>
    <option value="enable">{}</option>{add_group}
  </select>
  <select name="group_id" aria-label="{}" hidden disabled><option value="">{}</option>{assignments}</select>
  <button class="btn btn-primary btn-sm" type="submit">{}</button>
  <button class="icon-btn" type="button" data-clear-selection aria-label="{}">{}</button>
</form>
{table}"#,
        icon("refresh"),
        icon("plus"),
        tr(l, "Add", "Adicionar"),
        icon("search"),
        esc(query),
        tr(l, "Clear search", "Limpar busca"),
        icon("close"),
        icon("settings"),
        i.t("label-status"),
        tr(l, "Apply filters", "Aplicar filtros"),
        i.t("label-status"),
        tr(l, "Bulk action", "Ação em lote"),
        tr(l, "Move to on demand", "Mover para sob demanda"),
        tr(l, "Make native", "Tornar nativa"),
        i.t("btn-disable"),
        i.t("btn-enable"),
        tr(l, "Group", "Grupo"),
        tr(l, "Choose group", "Escolher grupo"),
        tr(l, "Apply", "Aplicar"),
        tr(l, "Clear selection", "Limpar seleção"),
        icon("close")
    );
    layout(i, "catalog", &title, &body)
}

/// A recommendation is distinct from a destructive action. Removals always require review.
#[must_use]
pub fn advisor_page(
    i: &I18n,
    recs: &[SkillRecommendation],
    stats: &DashboardStats,
    message: Option<&str>,
) -> String {
    let l = i.lang();
    let title = i.t("nav-advisor");
    let mut rows = String::new();
    let mut unused = Vec::new();
    let mut reclaimed = 0;
    for r in recs {
        let id = esc(&r.skill_id);
        let path = format!("/artifact/skill/{}", url_part(&r.skill_id));
        let recommend = artifact_action(
            &path,
            "delivery",
            "delivery",
            "on_demand",
            tr(l, "Use on demand", "Usar sob demanda"),
        );
        let disable = artifact_action(&path, "toggle", "enabled", "false", &i.t("btn-disable"));
        let (action, alternate) = match r.action {
            RecommendationAction::SwitchOnDemand => {
                if r.use_count == 0 {
                    unused.push(id.clone());
                    reclaimed += r.reclaimable_tokens;
                }
                (recommend, disable)
            }
            RecommendationAction::Disable => (disable, recommend),
            RecommendationAction::ConsiderRemove => (
                format!(
                    r#"<a class="btn btn-sm" href="{path}" title="{}">{}</a>"#,
                    tr(l, "Review before removal", "Revisar antes de remover"),
                    tr(l, "Review", "Revisar")
                ),
                recommend,
            ),
        };
        let remove = format!(
            r#"<form method="post" action="{path}/remove"><button class="btn btn-danger" type="submit" data-confirm="{} ‘{id}’?">{}</button></form>"#,
            tr(
                l,
                "Remove this skill from the vault",
                "Remover do cofre a skill"
            ),
            i.t("btn-remove")
        );
        let menu = action_menu(
            &actions_label(l, &r.skill_id),
            &format!("{alternate}{remove}"),
        );
        let tokens = r.reclaimable_tokens;
        let savings = if tokens > 0 {
            let verb = tr(l, "Save", "Economize");
            format!(r#"<span class="compact-unit">{verb} </span>{tokens} tokens"#)
        } else {
            format!(
                r#"<span class="muted">{}</span>"#,
                tr(l, "No savings", "Sem economia")
            )
        };
        let unit = if r.use_count == 1 {
            tr(l, "use", "uso")
        } else {
            tr(l, "uses", "usos")
        };
        let _ = write!(
            rows,
            r#"<tr><td><a href="{path}">{id}</a><div class="desc-wrap">{}</div></td>
<td>{}</td><td class="numeric" data-sort-value="{}">{}<span class="compact-unit"> {unit}</span></td><td class="numeric" data-sort-value="{tokens}">{savings}</td>
<td><div class="row-actions">{action}{menu}</div></td></tr>"#,
            esc(&tr_reason(l, r)),
            esc(&r.collection),
            r.use_count,
            r.use_count
        );
    }
    let bulk = if unused.is_empty() {
        String::new()
    } else {
        let count = unused.len();
        let label = match (l, count) {
            (Lang::En, 1) => "Move 1 skill to on demand".to_owned(),
            (Lang::PtBr, 1) => "Mover 1 skill para sob demanda".to_owned(),
            (Lang::En, _) => format!("Move {count} skills to on demand"),
            (Lang::PtBr, _) => format!("Mover {count} skills para sob demanda"),
        };
        let names = unused
            .into_iter()
            .map(|name| format!("<span>{name}</span>"))
            .collect::<Vec<_>>()
            .join(", ");
        let title = tr(
            l,
            "Native skills with no recorded use",
            "Nativas sem registro de uso",
        );
        let saving = match l {
            Lang::En => format!("Save {reclaimed} tokens per prompt"),
            Lang::PtBr => format!("Libere {reclaimed} tokens por prompt"),
        };
        let list = if count <= 3 {
            format!(r#"<div>{title} · {names}</div>"#)
        } else {
            format!(r#"<details><summary>{title} ({count})</summary><div>{names}</div></details>"#)
        };
        format!(
            r#"<form class="advisor-batch" method="post" action="/advisor/apply-unused"><div><strong>{saving}</strong>{list}</div><button class="btn btn-primary" type="submit">{label}</button></form>"#
        )
    };
    let notice = notice(i, message);
    let savings: u64 = recs.iter().map(|r| r.reclaimable_tokens).sum();
    let cost = stats.active_catalog_tokens;
    let subtitle = match l {
        Lang::PtBr => {
            format!("O catálogo usa cerca de {cost} tokens por prompt.")
        }
        Lang::En => format!("The catalog uses about {cost} tokens per prompt."),
    };
    let table = if recs.is_empty() {
        format!(
            r#"<p class="muted">{}</p>"#,
            tr(
                l,
                "No recommendations at the moment.",
                "Nenhuma sugestão no momento."
            )
        )
    } else {
        format!(
            r#"<div class="table-wrap">
<table class="responsive advisor-table" data-order="3:desc">
<thead><tr><th>Skill</th><th>{}</th><th class="numeric">{}</th><th class="numeric">{}</th><th class="actions" data-nosort>{}</th></tr></thead>
<tbody>{rows}</tbody></table></div>"#,
            i.t("label-collection"),
            i.t("label-uses"),
            tr(l, "Potential savings", "Economia"),
            tr(l, "Suggested action", "Ação sugerida")
        )
    };
    let total = if savings > 0 {
        let label = tr(
            l,
            "Estimated savings across all suggestions",
            "Economia estimada com todas as sugestões",
        );
        format!(r#"<p class="advisor-total">{label} <strong>{savings} tokens</strong></p>"#)
    } else {
        String::new()
    };
    let body = format!(
        r#"<div class="page-head"><div><h1>{title}</h1><p>{subtitle}</p></div></div>{notice}{bulk}{table}{total}"#
    );
    layout(i, "advisor", &title, &body)
}

/// A single form at a time, with separate POST targets and values preserved on switch.
#[must_use]
pub fn import_page(i: &I18n, message: Option<&str>) -> String {
    let l = i.lang();
    let title = tr(l, "Add to catalog", "Adicionar ao catálogo");
    let collection = tr(l, "Destination collection", "Coleção de destino");
    let repo_example = tr(l, "owner/repository", "autor/repositório");
    let cancel = tr(l, "Back to catalog", "Voltar ao catálogo");
    let description = tr(
        l,
        "What it does and when to use it",
        "O que faz e quando usar",
    );
    let hint = tr(
        l,
        "Separate words with hyphens.",
        "Use palavras curtas com hífens.",
    );
    let notice = notice(i, message);
    let types = [ArtifactKind::Skill, ArtifactKind::Rule, ArtifactKind::Agent]
        .into_iter()
        .map(|kind| option(kind.as_str(), kind_label(l, kind), "skill"))
        .collect::<String>();
    let body = format!(
        r#"<section class="add-artifact">
<h1>{title}</h1>
{notice}
<fieldset class="source-switch">
  <legend class="sr-only">{}</legend>
  <label><input type="radio" name="source" id="from-github" checked>GitHub</label>
  <label><input type="radio" name="source" id="from-scratch">{}</label>
</fieldset>
<form method="post" action="/import/github">
  <label class="field-label" for="repo">{}</label>
  <input id="repo" type="text" name="url" required aria-describedby="repo-hint" placeholder="{repo_example}" spellcheck="false">
  <small id="repo-hint" class="muted">{}</small>
  <label class="field-label" for="external-collection">{collection}</label>
  <input id="external-collection" type="text" name="collection" value="external">
  <div class="row-actions"><button class="btn btn-primary" type="submit">{}</button><a href="/catalog">{cancel}</a></div>
</form>
<form method="post" action="/import/new">
  <div class="field-grid">
    <div><label class="field-label" for="artifact-id">{}</label><input id="artifact-id" type="text" name="id" aria-describedby="identifier-hint" required placeholder="{}" spellcheck="false"><small id="identifier-hint" class="muted">{hint}</small></div>
    <div><label class="field-label" for="artifact-kind">{}</label><select id="artifact-kind" name="kind">{types}</select></div>
  </div>
  <label class="field-label" for="local-collection">{collection}</label>
  <input id="local-collection" type="text" name="collection" value="general">
  <label class="field-label" for="description">{}</label>
  <textarea id="description" name="description" rows="3" placeholder="{description}" required></textarea>
  <div class="row-actions"><button class="btn btn-primary" type="submit">{}</button><a href="/catalog">{cancel}</a></div>
</form>
</section>"#,
        tr(l, "Source", "Origem"),
        tr(l, "Create from scratch", "Criar do zero"),
        tr(l, "GitHub repository", "Repositório do GitHub"),
        tr(
            l,
            "Enter the owner and repository or a link to a specific folder.",
            "Informe o autor e o repositório ou o link para uma pasta específica."
        ),
        i.t("btn-import-github"),
        tr(l, "Identifier", "Identificador"),
        tr(l, "review-code", "revisar-codigo"),
        tr(l, "Type", "Tipo"),
        tr(l, "Description", "Descrição"),
        tr(l, "Create", "Criar")
    );
    layout(i, "catalog", title, &body)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn filter_links_preserve_reserved_characters_without_adding_new_parameters() {
        let page = catalog_page(
            &I18n::new(Lang::PtBr),
            &[],
            &[],
            "c++ & café#1",
            "skill",
            "active",
            "a&b\"",
        );
        assert!(page.contains("kind=skill&amp;group=a%26b%22&amp;q=c%2B%2B%20%26%20caf%C3%A9%231"));
        assert!(page.contains("value=\"c++ &amp; café#1\""));
        assert!(page.contains("Nenhum resultado"));
        assert!(page.contains(r#"<a class="btn" href="/catalog">Limpar filtros</a>"#));
    }

    #[test]
    fn advice_distinguishes_idle_from_unused_and_disabled() {
        let mut rec = SkillRecommendation {
            skill_id: "example".into(),
            action: RecommendationAction::SwitchOnDemand,
            reason: "Idle for more than 45 days. Move to on-demand.".into(),
            use_count: 3,
            last_use: None,
            catalog_tokens: 29,
            reclaimable_tokens: 29,
            collection: "Tests".into(),
        };
        let i = I18n::new(Lang::PtBr);
        let stats = DashboardStats::default();
        let show =
            |r: &SkillRecommendation| advisor_page(&i, std::slice::from_ref(r), &stats, None);
        let idle = show(&rec);
        assert!(idle.contains("Sem uso há mais de 45 dias."));
        assert!(!idle.contains("/advisor/apply-unused"));
        rec.use_count = 0;
        rec.reason = "Never used yet.".into();
        assert!(show(&rec).contains("/advisor/apply-unused"));
        rec.action = RecommendationAction::ConsiderRemove;
        rec.reason = "Disabled and never used.".into();
        let disabled = show(&rec);
        assert!(!disabled.contains("/example/toggle"));
        assert!(!disabled.contains("/advisor/apply-unused"));
        assert!(disabled.contains("Revisar antes de remover"));
        assert!(disabled.contains("data-confirm="));
    }
}

//! Group and project lists, curation review and outcome reporting.

use super::*;
use sm_core::model::{JudgeActionKind, JudgePlanAction};

fn dialog(lang: Lang, id: &str, title: &str, contents: &str) -> String {
    format!(
        r#"<dialog class="org-dialog" id="{id}" aria-labelledby="{id}-title">
  <div class="org-dialog-head">
    <h2 id="{id}-title">{}</h2>
    <button type="button" class="icon-btn" data-close-dialog aria-label="{}">{}</button>
  </div>
  {contents}
</dialog>"#,
        esc(title),
        tr(lang, "Close", "Fechar"),
        icon("close")
    )
}

fn form_actions(lang: Lang, save: &str) -> String {
    format!(
        r#"<div class="row-actions org-save">
  <button type="button" class="btn btn-ghost" data-close-dialog>{}</button>
  <button type="submit" class="btn btn-primary">{}</button>
</div>"#,
        tr(lang, "Cancel", "Cancelar"),
        esc(save)
    )
}

fn checkbox(name: &str, value: &str, checked: bool, label: &str) -> String {
    format!(
        r#"<label class="check-inline"><input type="checkbox" name="{name}" value="{}"{}> <span>{}</span></label>"#,
        esc(value),
        if checked { " checked" } else { "" },
        esc(label)
    )
}

fn group_choices(
    lang: Lang,
    groups: &[SkillGroup],
    selected: &[String],
    name: &str,
    title: &str,
) -> String {
    let mut choices = groups
        .iter()
        .map(|g| {
            checkbox(
                name,
                &g.id,
                selected.contains(&g.id),
                &format!("{} ({})", g.name, g.members.len()),
            )
        })
        .collect::<String>();
    // Saving replaces the complete selection. Keep references from other machines editable too.
    for id in selected
        .iter()
        .filter(|id| !groups.iter().any(|g| &g.id == *id))
    {
        let missing = tr(lang, "unavailable", "indisponível");
        choices.push_str(&checkbox(name, id, true, &format!("{id} ({missing})")));
    }
    if choices.is_empty() {
        choices = format!(
            r#"<span class="muted">{}</span>"#,
            tr(lang, "No groups yet.", "Nenhum grupo cadastrado.")
        );
    }
    format!(
        r#"<fieldset class="org-choices"><legend class="field-label">{}</legend><div class="checks">{choices}</div></fieldset>"#,
        esc(title)
    )
}

fn empty_state(title: &str, help: &str) -> String {
    format!(
        r#"<div class="org-empty"><h2>{}</h2><p class="muted">{}</p></div>"#,
        esc(title),
        esc(help)
    )
}

/// Skill groups and bulk actions, with collection-based creation in a dialog.
#[must_use]
pub fn groups_page(
    i18n: &I18n,
    groups: &[SkillGroup],
    collections: &[String],
    notice: Option<&str>,
) -> String {
    let lang = i18n.lang();
    let title = i18n.t("nav-groups");
    let new = tr(lang, "New group", "Novo grupo");
    let options = collections
        .iter()
        .map(|c| format!(r#"<option value="{0}">{0}</option>"#, esc(c)))
        .collect::<String>();
    let create = dialog(
        lang,
        "org-new-group",
        new,
        &format!(
            r#"<form class="org-form" method="post" action="/groups/create">
  <label><span class="field-label">{}</span><input name="name" type="text" required autofocus></label>
  <label><span class="field-label">{}</span><input name="description" type="text"></label>
  <label><span class="field-label">{}</span><select name="from_collection"><option value="">{}</option>{options}</select></label>
  {}
</form>"#,
            tr(lang, "Group name", "Nome do grupo"),
            tr(lang, "Description (optional)", "Descrição (opcional)"),
            tr(
                lang,
                "Copy skills from a collection",
                "Copiar skills de uma coleção"
            ),
            tr(lang, "Start empty", "Começar sem skills"),
            form_actions(lang, &i18n.t("btn-create-group"))
        ),
    );
    let content = if groups.is_empty() {
        empty_state(
            tr(lang, "No groups yet", "Nenhum grupo criado"),
            tr(
                lang,
                "Group skills to turn them on or off together.",
                "Reúna skills para ativar ou desativar todas de uma vez.",
            ),
        )
    } else {
        let rows = groups
            .iter()
            .map(|g| group_row(i18n, g))
            .collect::<String>();
        format!(
            r#"<div class="table-wrap">
  <table class="responsive org-groups" data-order="0:asc" aria-label="{}">
    <thead><tr><th>{}</th><th>{}</th><th>Skills</th><th class="actions" data-nosort>{}</th></tr></thead>
    <tbody>{rows}</tbody>
  </table>
</div>
<p class="muted org-note">{} <a href="/catalog">{}</a>.</p>"#,
            esc(&title),
            tr(lang, "Group", "Grupo"),
            tr(lang, "Status", "Estado"),
            tr(lang, "Actions", "Ações"),
            tr(lang, "Add skills from the", "Adicione skills pelo"),
            esc(&i18n.t("nav-catalog"))
        )
    };
    let body = format!(
        r#"<div class="page-head">
  <h1>{}</h1>
  <button type="button" class="btn btn-primary" data-dialog="org-new-group" aria-haspopup="dialog">{} {new}</button>
</div>
{}{content}{create}"#,
        esc(&title),
        icon("plus"),
        super::notice(i18n, notice)
    );
    layout(i18n, "groups", &title, &body)
}

fn group_row(i18n: &I18n, group: &SkillGroup) -> String {
    let lang = i18n.lang();
    let id = url_part(&group.id);
    let name = esc(&group.name);
    let (state, status, toggle) = if group.enabled {
        (
            "state-active",
            tr(lang, "Enabled", "Ativo"),
            i18n.t("btn-disable"),
        )
    } else {
        (
            "state-disabled",
            tr(lang, "Disabled", "Desativado"),
            i18n.t("btn-enable"),
        )
    };
    let actions = action_menu(
        &format!("{} {}", tr(lang, "Actions for", "Ações de"), group.name),
        &format!(
            r#"<form method="post" action="/groups/{id}/toggle">
  <input type="hidden" name="enabled" value="{}"><button class="btn" type="submit">{}</button>
</form>
<form method="post" action="/groups/{id}/delivery">
  <input type="hidden" name="delivery" value="on_demand"><button class="btn" type="submit">{}</button>
</form>
<hr>
<form method="post" action="/groups/{id}/delete">
  <button class="btn btn-danger" type="submit" data-confirm="{} “{name}”? {}">{}</button>
</form>"#,
            !group.enabled,
            esc(&toggle),
            tr(lang, "Move to on-demand", "Mover para sob demanda"),
            tr(lang, "Delete group", "Excluir o grupo"),
            tr(
                lang,
                "Its skills will be kept.",
                "As skills serão mantidas."
            ),
            esc(&i18n.t("btn-delete-group"))
        ),
    );
    let count = group.members.len();
    let unit = if count == 1 { "skill" } else { "skills" };
    let members = if count == 0 {
        format!(
            r#"<span class="muted">{}</span>"#,
            tr(lang, "No skills", "Sem skills")
        )
    } else {
        let preview = group.members.iter().take(3).enumerate().map(|(idx, skill)| {
            let skill = esc(skill);
            if idx == 2 && count > 3 {
                format!(
                    r#"<span>{skill}&nbsp;<a href="/catalog?group={id}" aria-label="{} {count} skills">+{}</a></span>"#,
                    tr(lang, "View all", "Ver todas as"), count - 3
                )
            } else {
                let separator = if idx + 1 < count.min(3) { "," } else { "" };
                format!("<span>{skill}{separator}</span>")
            }
        }).collect::<Vec<_>>().join(" ");
        format!(
            r#"<div class="org-members"><strong>{count}<span class="compact-unit"> {unit}</span></strong><span class="muted">{preview}</span></div>"#
        )
    };
    format!(
        r#"<tr>
  <td><a href="/catalog?group={id}"><strong>{name}</strong></a><div class="muted org-meta">{}</div></td>
  <td><span class="state-dot {state}">{status}</span></td>
  <td data-sort-value="{count}">{members}</td>
  <td>{actions}</td>
</tr>"#,
        esc(&group.description)
    )
}

/// Project profiles with a prefilled editor for each existing profile.
#[must_use]
pub fn projects_page(
    i18n: &I18n,
    projects: &[ProjectProfile],
    groups: &[SkillGroup],
    notice: Option<&str>,
) -> String {
    let lang = i18n.lang();
    let title = i18n.t("nav-projects");
    let new = tr(lang, "New project", "Novo projeto");
    let mut dialogs = project_dialog(i18n, groups, "org-new-project", None);
    let content = if projects.is_empty() {
        empty_state(
            tr(lang, "No projects yet", "Nenhum projeto criado"),
            tr(
                lang,
                "Create a profile to choose which skills run in each repository.",
                "Crie um perfil para escolher as skills de cada repositório.",
            ),
        )
    } else {
        let mut rows = String::new();
        for (idx, project) in projects.iter().enumerate() {
            let id = format!("org-project-{idx}");
            rows.push_str(&project_row(i18n, groups, project, &id));
            dialogs.push_str(&project_dialog(i18n, groups, &id, Some(project)));
        }
        format!(
            r#"<div class="table-wrap">
  <table class="responsive org-projects" data-order="0:asc" aria-label="{}">
    <thead><tr><th>{}</th><th>{}</th><th>{}</th><th>{}</th><th class="actions" data-nosort>{}</th></tr></thead>
    <tbody>{rows}</tbody>
  </table>
</div>"#,
            esc(&title),
            tr(lang, "Project", "Projeto"),
            tr(lang, "Folders", "Pastas"),
            tr(lang, "Groups and skills", "Grupos e skills"),
            tr(lang, "Updated", "Atualizado"),
            tr(lang, "Actions", "Ações")
        )
    };
    let body = format!(
        r#"<div class="page-head">
  <h1>{}</h1>
  <button type="button" class="btn btn-primary" data-dialog="org-new-project" aria-haspopup="dialog">{} {new}</button>
</div>
{}{content}{dialogs}"#,
        esc(&title),
        icon("plus"),
        super::notice(i18n, notice)
    );
    layout(i18n, "projects", &title, &body)
}

fn project_row(
    i18n: &I18n,
    groups: &[SkillGroup],
    project: &ProjectProfile,
    dialog_id: &str,
) -> String {
    let lang = i18n.lang();
    let name = esc(&project.name);
    let mut status = if project.sensitive {
        format!(
            r#"<span class="state-dot state-warn">{}</span>"#,
            esc(&i18n.t("label-sensitive"))
        )
    } else {
        String::new()
    };
    if !project.enabled {
        status.push_str(&format!(
            r#"<span class="state-dot state-disabled">{}</span>"#,
            tr(lang, "Disabled", "Desativado")
        ));
    }
    let mut paths = project
        .path_patterns
        .iter()
        .map(|path| format!("<code>{}</code>", esc(path)))
        .collect::<Vec<_>>();
    let hashes = project.project_hashes.len();
    if hashes > 0 {
        let unit = if hashes == 1 {
            tr(lang, "linked folder", "pasta vinculada")
        } else {
            tr(lang, "linked folders", "pastas vinculadas")
        };
        paths.push(format!(r#"<span class="muted">{hashes} {unit}</span>"#));
    }
    if paths.is_empty() {
        paths.push(tr(lang, "None", "Nenhuma").to_owned());
    }
    let mut settings = Vec::new();
    if !project.groups.is_empty() {
        let names = project
            .groups
            .iter()
            .map(|id| {
                groups
                    .iter()
                    .find(|g| &g.id == id)
                    .map_or(id.as_str(), |g| &g.name)
            })
            .collect::<Vec<_>>()
            .join(", ");
        settings.push(esc(&names));
    }
    for (skills, label) in [
        (&project.enable_skills, tr(lang, "Enable", "Ativar")),
        (&project.disable_skills, tr(lang, "Disable", "Desativar")),
    ] {
        if !skills.is_empty() {
            settings.push(format!(
                r#"<span class="muted">{label} {}</span>"#,
                esc(&skills.join(", "))
            ));
        }
    }
    if settings.is_empty() {
        settings.push(tr(lang, "None", "Nenhum").to_owned());
    }
    let edit = tr(lang, "Edit project", "Editar projeto");
    let actions = action_menu(
        &format!("{} {}", tr(lang, "Actions for", "Ações de"), project.name),
        &format!(
            r#"<button type="button" class="btn" data-dialog="{dialog_id}" aria-haspopup="dialog">{edit}</button>
<form method="post" action="/projects/{}/delete">
  <button class="btn btn-danger" type="submit" data-confirm="{} “{name}”?">{}</button>
</form>"#,
            url_part(&project.id),
            tr(lang, "Delete the profile for", "Excluir o perfil de"),
            esc(&i18n.t("btn-delete-project"))
        ),
    );
    format!(
        r#"<tr>
  <td>
    <button class="org-edit" type="button" data-dialog="{dialog_id}" aria-haspopup="dialog" aria-label="{edit} {name}"><strong>{name}</strong></button>
    <div class="org-profile-meta muted org-meta"><span>{}</span>{status}</div>
  </td>
  <td><div>{}</div></td>
  <td><div>{}</div></td>
  <td class="muted" data-sort-value="{}">{}</td>
  <td>{actions}</td>
</tr>"#,
        esc(&project.id),
        paths.join("<br>"),
        settings.join("<br>"),
        esc(&project.updated_at),
        local_date(lang, &project.updated_at)
    )
}

fn project_dialog(
    i18n: &I18n,
    groups: &[SkillGroup],
    id: &str,
    project: Option<&ProjectProfile>,
) -> String {
    let lang = i18n.lang();
    let (heading, readonly) = if project.is_some() {
        (tr(lang, "Edit project", "Editar projeto"), " readonly")
    } else {
        (tr(lang, "New project", "Novo projeto"), "")
    };
    let list =
        |field: fn(&ProjectProfile) -> &[String]| esc(&project.map_or(&[][..], field).join(", "));
    let show_skills =
        if project.is_some_and(|p| !p.enable_skills.is_empty() || !p.disable_skills.is_empty()) {
            " open"
        } else {
            ""
        };
    let choices = group_choices(
        lang,
        groups,
        project.map_or(&[], |p| p.groups.as_slice()),
        "groups",
        &i18n.t("nav-groups"),
    );
    let sensitive = checkbox(
        "sensitive",
        "true",
        project.is_some_and(|p| p.sensitive),
        tr(
            lang,
            "Sensitive project. Use local search only.",
            "Projeto sensível. Usar só busca local.",
        ),
    );
    let save = if project.is_some() {
        tr(lang, "Save changes", "Salvar alterações")
    } else {
        tr(lang, "Create project", "Criar projeto")
    };
    let profile_note = if project.is_none() {
        format!(
            r#"<small class="muted">{}</small>"#,
            tr(
                lang,
                "Using an existing identifier replaces the settings for that profile.",
                "Se o identificador já existir, as configurações desse perfil serão substituídas."
            )
        )
    } else if project.is_some_and(|p| !p.enabled) {
        format!(
            r#"<p class="notice">{}</p>"#,
            tr(
                lang,
                "Saving reactivates this profile.",
                "Salvar reativa este perfil."
            )
        )
    } else {
        String::new()
    };
    dialog(
        lang,
        id,
        heading,
        &format!(
            r#"<form class="org-form" method="post" action="/projects/save">
  <div class="field-grid">
    <label><span class="field-label">{}</span><input type="text" name="name" value="{}" required autofocus></label>
    <label><span class="field-label">{}</span><input type="text" name="id" value="{}" required{readonly} placeholder="app" spellcheck="false"></label>
  </div>
  {profile_note}
  <label><span class="field-label">{}</span><input type="text" name="description" value="{}"></label>
  <label><span class="field-label">{}</span><input type="text" name="path_patterns" value="{}" placeholder="**/app" spellcheck="false"></label>
  {choices}
  <details class="org-options"{show_skills}>
    <summary>{}</summary>
    <div class="org-fields">
      <div class="field-grid">
        <label><span class="field-label">{}</span><input type="text" name="enable_skills" value="{}" placeholder="skill-a, skill-b" spellcheck="false"></label>
        <label><span class="field-label">{}</span><input type="text" name="disable_skills" value="{}" placeholder="skill-c" spellcheck="false"></label>
      </div>
    </div>
  </details>
  {sensitive}
  {}
</form>"#,
            tr(lang, "Project name", "Nome do projeto"),
            esc(project.map_or("", |p| &p.name)),
            tr(lang, "Identifier", "Identificador"),
            esc(project.map_or("", |p| &p.id)),
            tr(lang, "Description (optional)", "Descrição (opcional)"),
            esc(project.map_or("", |p| &p.description)),
            tr(
                lang,
                "Folder patterns, separated by commas",
                "Padrões de pasta, separados por vírgula"
            ),
            list(|p| &p.path_patterns),
            tr(
                lang,
                "Extra skills and exclusions",
                "Skills extras e exclusões"
            ),
            tr(lang, "Extra skills to enable", "Skills extras para ativar"),
            list(|p| &p.enable_skills),
            tr(lang, "Skills to exclude", "Skills para excluir"),
            list(|p| &p.disable_skills),
            form_actions(lang, save)
        ),
    )
}

/// Prioritize actionable plans and recent activity over configuration.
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
    let title = i18n.t("nav-judge");
    let backend = match cfg.backend {
        JudgeBackend::Acp => format!(
            "{} · {}",
            tr(lang, "Local agent (ACP)", "Agente local (ACP)"),
            esc(&cfg.acp_harness)
        ),
        JudgeBackend::Http => format!(
            "HTTP · {}",
            if has_key {
                tr(lang, "API key configured", "Chave de API configurada")
            } else {
                tr(lang, "No API key", "Sem chave de API")
            }
        ),
        JudgeBackend::Disabled => tr(lang, "Analysis disabled", "Análise desativada").to_owned(),
    };
    let key_title = tr(lang, "HTTP API key", "Chave da API HTTP");
    let other_actions = action_menu(
        tr(lang, "More judge actions", "Mais ações do juiz"),
        &format!(
            r#"<form method="post" action="/judge/run/models"><button class="btn" type="submit">{} {}</button></form>
<button class="btn" type="button" data-dialog="org-api-key" aria-haspopup="dialog">{} {key_title}</button>"#,
            icon("refresh"),
            esc(&i18n.t("btn-discover-models")),
            icon("settings")
        ),
    );
    let mut review = String::new();
    let mut history = String::new();
    for (idx, plan) in plans.iter().enumerate() {
        let pending = matches!(plan.status.as_str(), "pending_review" | "partially_applied");
        let target = if pending { &mut review } else { &mut history };
        target.push_str(&plan_view(lang, plan, idx, pending));
    }
    let (settings_style, run_style) = match (review.is_empty(), cfg.backend) {
        (true, JudgeBackend::Disabled) => ("btn-primary", " btn-ghost"),
        (true, _) => ("btn-ghost", " btn-primary"),
        (false, _) => ("btn-ghost", ""),
    };
    if review.is_empty() {
        let hint = if cfg.backend == JudgeBackend::Disabled {
            tr(
                lang,
                "Choose ACP or HTTP in settings to start an analysis.",
                "Escolha ACP ou HTTP nas configurações para iniciar uma análise.",
            )
        } else {
            tr(
                lang,
                "Analyze the catalog to review suggested changes here.",
                "Analise o catálogo para revisar as sugestões aqui.",
            )
        };
        review = format!(r#"<p class="muted">{hint}</p>"#);
    }
    if !history.is_empty() {
        history = format!(
            r#"<details class="org-history"><summary>{}</summary>{history}</details>"#,
            tr(lang, "Previous plans", "Planos anteriores")
        );
    }
    let body = format!(
        r#"<div class="page-head">
  <div><h1>{}</h1><p>{backend}</p></div>
  <div class="row-actions org-judge-tools">
    <button class="btn {settings_style}" type="button" data-dialog="org-settings" aria-haspopup="dialog">{} {}</button>
    <form method="post" action="/judge/run/curate"><button class="btn{run_style}" type="submit">{}</button></form>
    {other_actions}
  </div>
</div>
{}
<div class="org-judge">
  <section>
    <h2>{}</h2>
    {review}{history}
  </section>
  <section>
    <h2>{}</h2>
    {}
  </section>
</div>
{}{}"#,
        esc(&title),
        icon("settings"),
        tr(lang, "Settings", "Configurar"),
        tr(lang, "Analyze catalog", "Analisar catálogo"),
        super::notice(i18n, notice),
        esc(&i18n.t("section-judge-plans")),
        tr(lang, "Recent activity", "Atividade recente"),
        activity(lang, jobs),
        judge_settings(i18n, cfg, groups, discovered_models),
        api_key_dialog(i18n, has_key, key_title)
    );
    layout(i18n, "judge", &title, &body)
}

fn job_label(lang: Lang, kind: &str) -> &str {
    match kind {
        "curate" => tr(lang, "Catalog analysis", "Análise do catálogo"),
        "project_auto" => tr(lang, "Project detection", "Detecção de projeto"),
        "discover_models" => tr(lang, "Model discovery", "Busca de modelos"),
        _ => kind,
    }
}

fn activity(lang: Lang, jobs: &[JudgeJob]) -> String {
    if jobs.is_empty() {
        return format!(
            r#"<p class="muted">{}</p>"#,
            tr(lang, "No recent activity.", "Nenhuma atividade recente.")
        );
    }
    let mut list = String::new();
    for job in jobs {
        let (state, label) = match job.status.as_str() {
            "pending" => ("state-warn", tr(lang, "Queued", "Na fila")),
            "claimed" => ("state-ondemand", tr(lang, "In progress", "Em andamento")),
            "completed" => ("state-active", tr(lang, "Completed", "Concluída")),
            "failed" => ("state-danger", tr(lang, "Failed", "Falhou")),
            other => ("state-disabled", other),
        };
        let machine = job
            .claimed_by
            .as_ref()
            .map(|m| format!("{} · ", esc(m)))
            .unwrap_or_default();
        let error = job
            .error
            .as_ref()
            .map(|e| format!(r#"<div class="org-error">{}</div>"#, esc(e)))
            .unwrap_or_default();
        list.push_str(&format!(
            r#"<li>
  <div class="org-line"><strong>{}</strong><span class="state-dot {state}">{}</span></div>
  <div class="muted org-meta">{machine}{}</div>{error}
</li>"#,
            esc(job_label(lang, &job.job_type)),
            esc(label),
            local_date(lang, &job.updated_at)
        ));
    }
    format!(r#"<ul class="org-activity">{list}</ul>"#)
}

fn plan_view(lang: Lang, plan: &JudgePlan, idx: usize, pending: bool) -> String {
    let path = format!("/judge/plans/{}", url_part(&plan.id));
    let (state, status) = match plan.status.as_str() {
        "pending_review" => ("state-warn", tr(lang, "Pending", "Pendente")),
        "partially_applied" => (
            "state-ondemand",
            tr(lang, "Partly applied", "Aplicado em parte"),
        ),
        "applied" => ("state-active", tr(lang, "Applied", "Aplicado")),
        "dismissed" => ("state-disabled", tr(lang, "Dismissed", "Ignorado")),
        other => ("state-disabled", other),
    };
    let source = match plan.backend_used.as_str() {
        "local_heuristic" => tr(lang, "Local rules", "Regras locais"),
        "acp" => "ACP",
        "http" => "HTTP",
        other => other,
    };
    let meta = [job_label(lang, &plan.scope), source, &plan.model_used]
        .into_iter()
        .filter(|s| !s.is_empty())
        .map(esc)
        .collect::<Vec<_>>()
        .join(" · ");
    let mut controls = String::new();
    let mut changes = plan
        .actions
        .iter()
        .map(|action| plan_action(lang, action, pending))
        .collect::<String>();
    if changes.is_empty() {
        changes = format!(
            r#"<p class="muted">{}</p>"#,
            tr(lang, "No changes suggested.", "Nenhuma alteração sugerida.")
        );
    } else if pending {
        controls.push_str(&format!(
            r#"<button type="submit" class="btn btn-primary" form="org-apply-{idx}">{}</button>"#,
            tr(lang, "Apply selection", "Aplicar seleção")
        ));
    }
    if plan.status == "pending_review" {
        controls.push_str(&format!(
            r#"<form method="post" action="{path}/dismiss"><button class="btn" type="submit">{}</button></form>"#,
            tr(lang, "Dismiss plan", "Ignorar plano")
        ));
    }
    if plan.applied_at.is_some() && plan.git_commit_before.is_some() {
        controls.push_str(&format!(
            r#"<form method="post" action="{path}/rollback"><button class="btn btn-danger" type="submit" data-confirm="{}">{}</button></form>"#,
            tr(lang, "Restore the entire vault to its state before this plan? Later changes will be undone.", "Restaurar todo o acervo ao estado anterior a este plano? As mudanças posteriores serão desfeitas."),
            tr(lang, "Roll back", "Reverter plano")
        ));
    }
    format!(
        r#"<article class="org-plan" aria-labelledby="org-plan-{idx}">
  <div class="org-line"><h3 id="org-plan-{idx}">{}</h3><span class="state-dot {state}">{}</span></div>
  <div class="muted org-meta">{meta} · {}</div>
  <form method="post" id="org-apply-{idx}" action="{path}/apply">{changes}</form>
  <div class="row-actions">{controls}</div>
</article>"#,
        esc(&plan.summary),
        esc(status),
        local_date(lang, &plan.created_at)
    )
}

fn plan_action(lang: Lang, action: &JudgePlanAction, pending: bool) -> String {
    let kind = match action.kind {
        JudgeActionKind::SetDelivery => tr(lang, "Change delivery", "Alterar modo de uso"),
        JudgeActionKind::SetEnabled => tr(lang, "Change status", "Alterar estado"),
        JudgeActionKind::CreateGroup => tr(lang, "Create group", "Criar grupo"),
        JudgeActionKind::UpdateGroup => tr(lang, "Update group", "Atualizar grupo"),
        JudgeActionKind::UpsertProject => tr(lang, "Save project", "Salvar projeto"),
        JudgeActionKind::EditDescription => tr(lang, "Edit description", "Editar descrição"),
    };
    let control = if action.applied || !pending {
        "<input type=\"checkbox\" disabled>".to_owned()
    } else {
        format!(
            r#"<input type="checkbox" name="action_idx" value="{}"{}>"#,
            action.index,
            if action.selected { " checked" } else { "" }
        )
    };
    let applied = if action.applied {
        format!(
            r#"<span class="state-dot state-active">{}</span>"#,
            tr(lang, "Applied", "Aplicada")
        )
    } else {
        String::new()
    };
    let summary = if action.summary.trim().is_empty() {
        kind
    } else {
        &action.summary
    };
    format!(
        r#"<label class="org-change" title="{kind}">
  {control}<span>
    <span class="org-change-text"><code>{}</code> <span>{}</span>{applied}</span>
    <span class="org-meta muted">{}</span>
  </span>
</label>"#,
        esc(&action.target_id),
        esc(summary),
        esc(&action.reason)
    )
}

fn judge_settings(
    i18n: &I18n,
    cfg: &JudgeConfig,
    groups: &[SkillGroup],
    sources: &[DiscoveredModels],
) -> String {
    let lang = i18n.lang();
    let selected = |active| if active { " selected" } else { "" };
    let models = sources
        .iter()
        .flat_map(|source| &source.models)
        .collect::<std::collections::BTreeSet<_>>();
    let options = models
        .iter()
        .map(|model| format!(r#"<option value="{}"></option>"#, esc(model)))
        .collect::<String>();
    let model_note = if sources.is_empty() {
        tr(
            lang,
            "Enter the model name used by your provider.",
            "Digite o nome do modelo usado pelo provedor.",
        )
        .to_owned()
    } else {
        sources
            .iter()
            .map(|d| {
                let unit = if d.models.len() == 1 {
                    tr(lang, "model", "modelo")
                } else {
                    tr(lang, "models", "modelos")
                };
                format!(
                    "{} ({}) · {} {unit}",
                    esc(&d.harness),
                    esc(&d.machine_name),
                    d.models.len()
                )
            })
            .collect::<Vec<_>>()
            .join("<br>")
    };
    let args_example = tr(lang, "e.g. --mode=acp", "Ex. --mode=acp");
    let protected_groups = group_choices(
        lang,
        groups,
        &cfg.pinned_global_groups,
        "pinned_global_groups",
        tr(lang, "Pinned groups", "Grupos fixos"),
    );
    let auto_detect = checkbox(
        "auto_detect_projects",
        "true",
        cfg.auto_detect_projects,
        tr(lang, "Detect new projects", "Detectar novos projetos"),
    );
    let description_edits = checkbox(
        "allow_description_edits",
        "true",
        cfg.allow_description_edits,
        tr(
            lang,
            "Suggest description edits",
            "Sugerir mudanças nas descrições",
        ),
    );
    let form = format!(
        r#"<form class="org-form org-settings" method="post" action="/judge/config">
  <label><span class="field-label">{}</span>
    <select name="backend" autofocus>
      <option value="acp"{}>{}</option>
      <option value="http"{}>HTTP · API</option>
      <option value="disabled"{}>{}</option>
    </select>
  </label>
  <div class="field-grid org-acp">
    <label><span class="field-label">{}</span><input type="text" name="acp_harness" value="{}" placeholder="omp" spellcheck="false"></label>
    <label><span class="field-label">{}</span><input type="text" name="acp_args" value="{}" placeholder="{args_example}" spellcheck="false"></label>
  </div>
  <label class="org-http"><span class="field-label">{}</span><input type="text" name="http_base_url" value="{}" spellcheck="false"></label>
  <div class="org-models">
    <label><span class="field-label">{}</span><input type="text" name="model" list="sm-judge-models" value="{}" spellcheck="false" aria-describedby="org-model-note"></label>
    <datalist id="sm-judge-models">{options}</datalist>
    <div class="org-meta muted" id="org-model-note">{model_note}</div>
  </div>
  <div class="org-options">
    <details>
      <summary>{}</summary>
      <div class="org-fields">
        <label><span class="field-label">{}</span><input type="text" name="fallback_models" value="{}" spellcheck="false"></label>
        <label><span class="field-label">{}</span>
          <select name="prompt_mode">
            <option value="fast_only"{}>{}</option>
            <option value="hybrid"{}>{}</option>
            <option value="off"{}>{}</option>
          </select>
        </label>
        <div class="field-grid">
          <label><span class="field-label">{}</span><input type="text" inputmode="numeric" name="max_prompt_suggestions" value="{}"></label>
          <label><span class="field-label">{}</span><input type="text" inputmode="numeric" name="hybrid_timeout_ms" value="{}"></label>
        </div>
      </div>
    </details>
    <details>
      <summary>{}</summary>
      <div class="org-fields">
        {protected_groups}
        <label><span class="field-label">{}</span><input type="text" name="pinned_global_skills" value="{}" spellcheck="false"></label>
        <div class="checks">{auto_detect}{description_edits}</div>
      </div>
    </details>
  </div>
  {}
</form>"#,
        tr(lang, "Connection", "Conexão"),
        selected(cfg.backend == JudgeBackend::Acp),
        tr(lang, "ACP · Local agent", "ACP · Agente local"),
        selected(cfg.backend == JudgeBackend::Http),
        selected(cfg.backend == JudgeBackend::Disabled),
        tr(lang, "Disabled", "Desativada"),
        tr(lang, "ACP command", "Comando ACP"),
        esc(&cfg.acp_harness),
        tr(
            lang,
            "Arguments (comma-separated)",
            "Argumentos (use vírgulas)"
        ),
        esc(&cfg.acp_args.join(", ")),
        tr(
            lang,
            "OpenAI-compatible API base URL",
            "URL base da API compatível com OpenAI"
        ),
        esc(&cfg.http_base_url),
        tr(lang, "Primary model", "Modelo principal"),
        esc(&cfg.model),
        tr(
            lang,
            "Models and prompt suggestions",
            "Modelos e sugestões no prompt"
        ),
        tr(
            lang,
            "Backup models, separated by commas",
            "Modelos alternativos, separados por vírgula"
        ),
        esc(&cfg.fallback_models.join(", ")),
        tr(lang, "Skill suggestions", "Sugestões de skills"),
        selected(cfg.prompt_mode == PromptJudgeMode::FastOnly),
        tr(lang, "Local search only", "Apenas busca local"),
        selected(cfg.prompt_mode == PromptJudgeMode::Hybrid),
        tr(lang, "Local search and model", "Busca local e modelo"),
        selected(cfg.prompt_mode == PromptJudgeMode::Off),
        tr(lang, "Off", "Desativadas"),
        tr(lang, "Max suggestions", "Limite de sugestões"),
        cfg.max_prompt_suggestions,
        tr(lang, "Model timeout (ms)", "Espera pelo modelo (ms)"),
        cfg.hybrid_timeout_ms,
        tr(
            lang,
            "Pinned skills and permissions",
            "Skills fixas e permissões"
        ),
        tr(
            lang,
            "Pinned skills, separated by commas",
            "Skills fixas, separadas por vírgula"
        ),
        esc(&cfg.pinned_global_skills.join(", ")),
        form_actions(lang, tr(lang, "Save settings", "Salvar configuração"))
    );
    dialog(lang, "org-settings", &i18n.t("section-judge-config"), &form)
}

fn api_key_dialog(i18n: &I18n, has_key: bool, title: &str) -> String {
    let lang = i18n.lang();
    let state = if has_key {
        tr(
            lang,
            "A key is already configured.",
            "Já existe uma chave configurada.",
        )
    } else {
        tr(lang, "No key configured.", "Nenhuma chave configurada.")
    };
    dialog(
        lang,
        "org-api-key",
        title,
        &format!(
            r#"<p class="muted">{state} {}</p>
<form class="org-form" method="post" action="/judge/api-key">
  <label><span class="field-label">{}</span><input type="password" name="api_key" autocomplete="off" autofocus></label>
  {}
</form>"#,
            tr(
                lang,
                "The key is stored locally and never shown again.",
                "A chave é salva localmente e não volta a ser exibida."
            ),
            tr(lang, "New API key", "Nova chave de API"),
            form_actions(lang, &i18n.t("btn-save-key"))
        ),
    )
}

fn decimal(lang: Lang, value: f64, precision: usize) -> String {
    let number = format!("{value:.precision$}");
    match lang {
        Lang::En => number,
        Lang::PtBr => number.replace('.', ","),
    }
}

/// Per-skill results over the last 90 days and the separate experiment rollup.
#[must_use]
pub fn telemetry_page(i18n: &I18n, summary: &OutcomeSummary) -> String {
    let lang = i18n.lang();
    let title = i18n.t("nav-telemetry");
    let total = summary.desfechos;
    let intro = if total == 0 {
        tr(
            lang,
            "No results in the last 90 days.",
            "Nenhum resultado nos últimos 90 dias.",
        )
        .to_owned()
    } else {
        let count = if total == 1 {
            tr(lang, "result", "resultado")
        } else {
            tr(lang, "results", "resultados")
        };
        let rework = decimal(lang, summary.taxa_retrabalho * 100.0, 1);
        let reversed = decimal(lang, summary.taxa_revert * 100.0, 1);
        match lang {
            Lang::En => format!(
                "<strong>{total} {count}</strong> in the last 90 days · <strong>{rework}%</strong> reworked · <strong>{reversed}%</strong> reverted"
            ),
            Lang::PtBr => format!(
                "<strong>{total} {count}</strong> nos últimos 90 dias · <strong>{rework}%</strong> de retrabalho · <strong>{reversed}%</strong> de reversão"
            ),
        }
    };
    let table = if summary.skills.is_empty() {
        String::new()
    } else {
        let mut by_rate = summary.skills.iter().collect::<Vec<_>>();
        by_rate.sort_by(|a, b| {
            b.taxa_retrabalho
                .total_cmp(&a.taxa_retrabalho)
                .then(b.total.cmp(&a.total))
        });
        let rows = by_rate
            .into_iter()
            .map(|s| {
                let average = s.rodadas_media.map_or_else(
                    || tr(lang, "No data", "Sem dados").to_owned(),
                    |v| decimal(lang, v, 2),
                );
                let rate = decimal(lang, s.taxa_retrabalho * 100.0, 1);
                format!(
                    r#"<tr>
  <td><strong>{}</strong></td>
  <td class="numeric">{}</td>
  <td class="numeric">{}</td>
  <td class="numeric">{}</td>
  <td class="numeric">{}</td>
  <td class="numeric org-rate" data-sort-value="{}"><strong>{rate}%</strong></td>
  <td class="numeric" data-sort-value="{}">{average}</td>
</tr>"#,
                    esc(&s.skill),
                    s.total,
                    s.aceito,
                    s.retrabalho,
                    s.revertido,
                    s.taxa_retrabalho,
                    s.rodadas_media.map(|v| v.to_string()).unwrap_or_default()
                )
            })
            .collect::<String>();
        format!(
            r#"<div class="table-wrap">
  <table class="responsive org-results" data-order="5:desc" aria-label="{}">
    <thead><tr>
      <th>Skill</th><th class="numeric">Total</th><th class="numeric">{}</th>
      <th class="numeric">{}</th><th class="numeric">{}</th>
      <th class="numeric">{}</th><th class="numeric">{}</th>
    </tr></thead>
    <tbody>{rows}</tbody>
  </table>
</div>"#,
            tr(lang, "Results by skill", "Resultados por skill"),
            tr(lang, "Accepted", "Aceitos"),
            tr(lang, "Reworked", "Retrabalho"),
            tr(lang, "Reverted", "Revertidos"),
            tr(lang, "Reworked or reverted", "Retrabalho ou reversão"),
            tr(lang, "Avg. rounds", "Média de rodadas")
        )
    };
    let experiments = &summary.experimentos;
    let report = if let Some(fraction) = experiments.fracao_mortos_no_prazo {
        let n = experiments.mortos_no_prazo;
        let due = experiments.prazo_vencido;
        let percent = decimal(lang, fraction * 100.0, 0);
        match lang {
            Lang::En => format!("Stopped on time · <strong>{n} of {due} ({percent}%)</strong>"),
            Lang::PtBr => {
                format!("Encerrados no prazo · <strong>{n} de {due} ({percent}%)</strong>")
            }
        }
    } else if experiments.declarados == 0 {
        tr(
            lang,
            "No experiments recorded.",
            "Nenhum experimento registrado.",
        )
        .to_owned()
    } else {
        tr(
            lang,
            "No experiment has reached its deadline yet.",
            "Nenhum experimento chegou ao prazo final.",
        )
        .to_owned()
    };
    let body = format!(
        r#"<div class="page-head"><div><h1>{}</h1><p class="org-intro">{intro}</p></div></div>
{table}
<section class="org-experiments mt-24"><h2>{}</h2><p class="muted">{report}</p></section>"#,
        esc(&title),
        esc(&i18n.t("label-experiments"))
    );
    layout(i18n, "telemetry", &title, &body)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn editing_a_project_keeps_its_identity_overrides_and_missing_groups() {
        let profile: ProjectProfile = serde_json::from_value(json!({
            "id": "portal", "name": "Portal", "description": "Docs & <tests>",
            "path_patterns": ["**/portal", "**/web"], "project_hashes": ["private-hash"],
            "groups": ["offline"], "enable_skills": ["a", "b"], "disable_skills": ["c"],
            "sensitive": true
        }))
        .unwrap();
        let html = project_dialog(&I18n::new(Lang::En), &[], "edit", Some(&profile));
        for expected in [
            r#"name="id" value="portal" required readonly"#,
            r#"name="description" value="Docs &amp; &lt;tests&gt;""#,
            r#"name="path_patterns" value="**/portal, **/web""#,
            r#"name="groups" value="offline" checked"#,
            r#"name="enable_skills" value="a, b""#,
            r#"name="disable_skills" value="c""#,
            r#"name="sensitive" value="true" checked"#,
        ] {
            assert!(html.contains(expected), "missing project value: {expected}");
        }
        assert!(!html.contains("private-hash"));
    }

    #[test]
    fn partial_plans_keep_the_server_indices_and_only_offer_valid_actions() {
        let plan: JudgePlan = serde_json::from_value(json!({
            "id": "a+b#", "scope": "curate", "status": "partially_applied",
            "backend_used": "acp", "model_used": "", "summary": "Review", "created_at": "",
            "applied_at": "2026-01-01T01:00:00Z", "git_commit_before": "before",
            "actions": [
                {"index": 2, "kind": "set_enabled", "target_id": "a", "summary": "A", "payload": {}, "applied": true},
                {"index": 7, "kind": "set_delivery", "target_id": "b", "summary": "B", "payload": {}, "selected": true}
            ]
        })).unwrap();
        let html = plan_view(Lang::PtBr, &plan, 0, true);
        assert_eq!(html.matches(r#"name="action_idx""#).count(), 1);
        assert!(html.contains(r#"name="action_idx" value="7" checked"#));
        assert!(html.contains("/judge/plans/a%2Bb%23/apply"));
        assert!(html.contains("/judge/plans/a%2Bb%23/rollback"));
        assert!(!html.contains("/dismiss"));
    }
}

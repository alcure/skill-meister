use super::{esc, icon, layout, tr, url_part};
use sm_core::i18n::I18n;
use sm_core::model::{HarnessId, SkillDelivery, SkillGroup, Visibility};
use sm_store::ArtifactRow;
use sm_vault::GitRevision;

/// Edit the active file alongside its live Markdown preview.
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
    let lang = i18n.lang();
    let meta = &row.meta;
    let id = esc(&meta.id);
    let path = format!("/artifact/{}/{}", meta.kind.as_str(), url_part(&meta.id));
    let notice_hidden = if notice.is_none() { " hidden" } else { "" };
    let notice_text = esc(notice.unwrap_or_default());
    let (state_class, state) = match (meta.enabled, meta.delivery) {
        (false, _) => ("state-disabled", tr(lang, "Disabled", "Desativada")),
        (true, SkillDelivery::OnDemand) => ("state-ondemand", tr(lang, "On demand", "Sob demanda")),
        (true, SkillDelivery::Native) => ("state-active", tr(lang, "Native", "Nativa")),
    };
    let toggle = i18n.t(if meta.enabled {
        "btn-disable"
    } else {
        "btn-enable"
    });
    let confirm_remove = tr(
        lang,
        "Remove this item from the vault?",
        "Remover este item do cofre?",
    );
    let properties = tr(lang, "Properties", "Propriedades");
    let edit = tr(lang, "Edit", "Editar");
    let preview = tr(lang, "Preview", "Prévia");
    let view = tr(lang, "File view", "Visualização do arquivo");
    let add_file = tr(lang, "New file", "Novo arquivo");
    let find = tr(lang, "Find in file", "Buscar no arquivo");
    let refresh = tr(lang, "Refresh preview", "Atualizar prévia");
    let close = tr(lang, "Close", "Fechar");
    let arrow = icon("chevron-down");
    let close_icon = icon("close");
    let file = esc(active_file);
    let files_html = files
        .iter()
        .map(|f| {
            let current = if f == active_file {
                r#" aria-current="page""#
            } else {
                ""
            };
            format!(
                r#"<a href="{path}?file={}"{current}>{}</a>"#,
                url_part(f),
                esc(f)
            )
        })
        .collect::<String>();
    let meta_dialog = properties_dialog(i18n, row, groups, &path, properties);
    let revisions = revision_history(i18n, history, &path);
    let body = format!(
        r#"<header class="artifact-head">
  <div class="artifact-title">
    <h1>{id}</h1>
    <details class="menu artifact-state" id="sm-artifact-state">
      <summary title="{}"><span class="state-dot {state_class}">{state}</span>{arrow}</summary>
      <div class="menu-list">
        <form action="{path}/toggle" method="post">
          <input type="hidden" name="enabled" value="{}">
          <button type="submit">{}</button>
        </form>
        <form action="{path}/remove" method="post">
          <button class="btn-danger" type="submit" data-confirm="{confirm_remove} ({id})">{}</button>
        </form>
      </div>
    </details>
  </div>
  <div class="artifact-actions">
    <button class="btn btn-ghost" type="button" data-dialog="sm-properties" aria-haspopup="dialog" title="{properties}">{}<span>{properties}</span></button>
    <button id="sm-save" class="btn" type="submit" form="sm-editor-form" aria-keyshortcuts="Control+S Meta+S">{}</button>
  </div>
</header>
<div id="sm-save-status" class="notice" role="status"{notice_hidden}>{notice_text}</div>
<div class="split-editor">
  <div id="sm-editor-tabs" role="tablist" aria-label="{view}" hidden>
    <button id="sm-tab-edit" type="button" role="tab" aria-controls="sm-edit-panel" aria-selected="true">{edit}</button>
    <button id="sm-tab-preview" type="button" role="tab" aria-controls="sm-preview-panel" aria-selected="false" tabindex="-1">{preview}</button>
  </div>
  <section id="sm-edit-panel" class="editor-source" aria-label="{}">
    <div class="file-bar">
      <details class="menu file-menu">
        <summary title="{file}">{}<span>{file}</span>{arrow}</summary>
        <div class="menu-list">
          <nav class="file-nav" aria-label="{}">{files_html}</nav>
          <button type="button" data-dialog="sm-new-file" aria-haspopup="dialog">{}{add_file}</button>
        </div>
      </details>
      <small id="sm-unsaved" role="status" hidden>{}</small>
      <button class="icon-btn" id="sm-btn-find" type="button" title="{find}" aria-label="{find}" aria-keyshortcuts="Control+F Meta+F" aria-controls="sm-find-bar" aria-expanded="false">{}</button>
    </div>
    <div id="sm-find-bar" class="find-bar" role="search" aria-label="{find}" hidden>
      <input type="search" id="sm-find-input" aria-label="{find}" placeholder="{find}" autocomplete="off">
      <span id="sm-find-status" role="status"></span>
      <button id="sm-find-next" class="btn btn-sm" type="button">{}</button>
      <button id="sm-find-close" class="icon-btn" type="button" title="{close}" aria-label="{close}">{close_icon}</button>
    </div>
    <form id="sm-editor-form" method="post" action="{path}/save">
      <input type="hidden" name="file" value="{file}">
      <div class="code-frame">
        <pre id="sm-gutter" class="line-gutter" aria-hidden="true">1</pre>
        <textarea id="sm-editor" class="code" name="content" aria-label="{file}" spellcheck="false" autocapitalize="off" autocomplete="off" wrap="off">
{}</textarea>
      </div>
    </form>
  </section>
  <section id="sm-preview-panel" class="editor-render" aria-label="{preview}">
    <div class="preview-bar">
      <span id="sm-preview-status" role="status">{preview}</span>
      <button id="sm-btn-preview" class="btn btn-sm btn-ghost" type="button" title="{refresh}" aria-label="{refresh}" aria-keyshortcuts="Control+P Meta+P">{}{}</button>
    </div>
    <div id="sm-preview" class="preview-box" tabindex="0"></div>
  </section>
</div>
<div class="editor-info">
  <span id="sm-editor-stats"></span>
  <details class="menu editor-keys">
    <summary>{}{arrow}</summary>
    <dl class="menu-list">
      <dt>{}</dt><dd><kbd>Ctrl S</kbd></dd>
      <dt>{find}</dt><dd><kbd>Ctrl F</kbd></dd>
      <dt>{}</dt><dd><kbd>Ctrl Z</kbd></dd>
      <dt>{}</dt><dd><kbd>Tab</kbd></dd>
      <dt>{refresh}</dt><dd><kbd>Ctrl P</kbd></dd>
      <dt>{}</dt><dd><kbd>Esc</kbd></dd>
    </dl>
  </details>
</div>
{revisions}
{meta_dialog}
<dialog id="sm-new-file" class="editor-dialog" aria-labelledby="sm-new-title">
  <div class="editor-dialog-head">
    <h2 id="sm-new-title">{add_file}</h2>
    <button class="icon-btn" type="button" data-close-dialog aria-label="{close}">{close_icon}</button>
  </div>
  <form method="post" action="{path}/new-file">
    <label for="sm-file-name" class="field-label">{}</label>
    <input type="text" name="file" id="sm-file-name" placeholder="references/notes.md" required autofocus>
    <button class="btn btn-primary" type="submit">{}</button>
  </form>
</dialog>"#,
        tr(lang, "Change status or remove", "Alterar status ou remover"),
        !meta.enabled,
        esc(&toggle),
        esc(&i18n.t("btn-remove")),
        icon("settings"),
        esc(&i18n.t("btn-save")),
        tr(lang, "Source", "Código-fonte"),
        icon("file"),
        tr(lang, "Bundle files", "Arquivos do pacote"),
        icon("plus"),
        tr(lang, "Unsaved", "Não salvo"),
        icon("search"),
        tr(lang, "Next", "Próximo"),
        esc(content),
        icon("refresh"),
        tr(lang, "Refresh", "Atualizar"),
        tr(lang, "Shortcuts", "Atalhos"),
        esc(&i18n.t("btn-save")),
        tr(lang, "Undo", "Desfazer"),
        tr(lang, "Indent two spaces", "Recuar dois espaços"),
        tr(lang, "Focus preview", "Ir para a prévia"),
        tr(lang, "File path", "Caminho do arquivo"),
        tr(lang, "Create file", "Criar arquivo"),
    );
    layout(i18n, "catalog", &meta.id, &body)
}

fn properties_dialog(
    i18n: &I18n,
    row: &ArtifactRow,
    groups: &[SkillGroup],
    path: &str,
    title: &str,
) -> String {
    let lang = i18n.lang();
    let meta = &row.meta;
    let selected = |value| if value { " selected" } else { "" };
    let checked = |value| if value { " checked" } else { "" };
    let mut tools = HarnessId::ALL.to_vec();
    tools.sort_by_key(|h| h.label().to_ascii_lowercase());
    let clients = tools
        .iter()
        .map(|h| {
            format!(
                r#"<label><input type="checkbox" name="clients" value="{}"{}> {}</label>"#,
                h.as_str(),
                checked(meta.allows_harness(*h)),
                esc(h.label())
            )
        })
        .collect::<String>();
    let group_checks = if groups.is_empty() {
        String::new()
    } else {
        let choices = groups
            .iter()
            .map(|g| {
                format!(
                    r#"<label><input type="checkbox" name="groups" value="{}"{}> {}</label>"#,
                    esc(&g.id),
                    checked(g.members.contains(&meta.id)),
                    esc(&g.name)
                )
            })
            .collect::<String>();
        format!(
            r#"<fieldset><legend>{}</legend><div class="checks">{choices}</div></fieldset>"#,
            esc(&i18n.t("nav-groups"))
        )
    };
    let license_hint = tr(lang, "Not specified", "Não informada");
    let artifact = esc(&meta.id);
    let last_use = row
        .last_use
        .as_deref()
        .map(|s| super::local_date(lang, s))
        .unwrap_or_else(|| tr(lang, "never", "nunca").to_owned());
    format!(
        r#"<dialog id="sm-properties" class="editor-dialog" aria-labelledby="sm-properties-title">
  <div class="editor-dialog-head">
    <h2 id="sm-properties-title">{title} <span class="muted">· {artifact}</span></h2>
    <button class="icon-btn" type="button" data-close-dialog aria-label="{}">{}</button>
  </div>
  <div class="editor-meta muted">
    <p><span>{}</span><span>{} {}</span><span>{} {}</span></p>
    <p><span>~{} {}</span><span>~{} {}</span></p>
  </div>
  <form method="post" action="{path}/meta">
    <div class="field-grid">
      <div>
        <label class="field-label" for="sm-collection">{}</label>
        <input type="text" id="sm-collection" name="collection" value="{}">
      </div>
      <div>
        <label class="field-label" for="sm-delivery">{}</label>
        <select id="sm-delivery" name="delivery">
          <option value="native"{}>{}</option>
          <option value="on_demand"{}>{}</option>
        </select>
      </div>
      <div>
        <label class="field-label" for="sm-visibility">{}</label>
        <select id="sm-visibility" name="visibility">
          <option value="private"{}>{}</option>
          <option value="team"{}>{}</option>
          <option value="public"{}>{}</option>
        </select>
      </div>
      <div>
        <label class="field-label" for="sm-license">{}</label>
        <input type="text" id="sm-license" placeholder="{license_hint}" name="license" value="{}">
      </div>
    </div>
    <fieldset><legend>{}</legend><div class="checks">{clients}</div></fieldset>
    {group_checks}
    <div class="row-actions dialog-actions">
      <button class="btn btn-ghost" type="button" data-close-dialog>{}</button>
      <button class="btn btn-primary" type="submit">{}</button>
    </div>
  </form>
</dialog>"#,
        tr(lang, "Close", "Fechar"),
        icon("close"),
        if row.use_count == 1 {
            tr(lang, "1 use", "1 uso").to_owned()
        } else {
            format!("{} {}", row.use_count, tr(lang, "uses", "usos"))
        },
        tr(lang, "Last used", "Último uso"),
        last_use,
        tr(lang, "Revision", "Revisão"),
        meta.revision,
        row.catalog_tokens,
        tr(lang, "prompt tokens", "tokens no prompt"),
        row.body_tokens,
        tr(lang, "body tokens", "tokens no conteúdo"),
        esc(&i18n.t("label-collection")),
        esc(&meta.collection),
        esc(&i18n.t("label-delivery")),
        selected(meta.delivery == SkillDelivery::Native),
        tr(lang, "Native", "Nativa"),
        selected(meta.delivery == SkillDelivery::OnDemand),
        tr(lang, "On demand", "Sob demanda"),
        esc(&i18n.t("label-visibility")),
        selected(meta.visibility == Visibility::Private),
        tr(lang, "Private", "Privada"),
        selected(meta.visibility == Visibility::Team),
        tr(lang, "Team", "Equipe"),
        selected(meta.visibility == Visibility::Public),
        tr(lang, "Public", "Pública"),
        esc(&i18n.t("label-license")),
        esc(meta.license.as_deref().unwrap_or("")),
        tr(lang, "Tools", "Ferramentas"),
        tr(lang, "Cancel", "Cancelar"),
        esc(&i18n.t("btn-save")),
    )
}

fn revision_history(i18n: &I18n, history: &[GitRevision], path: &str) -> String {
    let lang = i18n.lang();
    let rollback = esc(&i18n.t("btn-rollback"));
    let confirm = tr(
        lang,
        "Restore this revision and discard any unsaved changes?",
        "Restaurar esta revisão e descartar alterações não salvas?",
    );
    let rows = if history.is_empty() {
        format!(
            r#"<tr><td colspan="4" class="muted">{}</td></tr>"#,
            tr(lang, "No revisions yet.", "Nenhuma revisão ainda.")
        )
    } else {
        history.iter().map(|g| format!(
            r#"<tr><td><code>{}</code></td><td>{}</td><td class="muted">{}</td>
              <td><form method="post" action="{path}/rollback">
                <input type="hidden" name="commit" value="{}">
                <button class="btn btn-sm" type="submit" data-confirm="{confirm}">{rollback}</button>
              </form></td></tr>"#,
            esc(&g.short_commit), esc(&g.message), esc(&g.author), esc(&g.commit),
        )).collect::<String>()
    };
    format!(
        r#"<section class="revision-history">
  <h2>{}</h2>
  <div class="table-wrap">
    <table data-mobile-sort>
      <thead><tr><th>Commit</th><th>{}</th><th>{}</th><th data-nosort>{}</th></tr></thead>
      <tbody>{rows}</tbody>
    </table>
  </div>
</section>"#,
        tr(lang, "Revision history", "Histórico de revisões"),
        tr(lang, "Message", "Mensagem"),
        tr(lang, "Author", "Autor"),
        tr(lang, "Action", "Ação"),
    )
}

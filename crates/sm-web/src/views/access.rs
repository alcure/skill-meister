//! Sign-in, machine access, delivery history and conflict resolution.

use super::*;
use sm_core::model::{ConflictKind, OsTarget};
use std::fmt::Write;

/// Login screen prompting for an API token.
#[must_use]
pub fn login_page(i18n: &I18n, error: Option<&str>) -> String {
    let lang = i18n.lang();
    let brand = esc(&i18n.t("app-name"));
    let title = esc(&i18n.t("label-sign-in"));
    let preferences = preferences(lang);
    let hint = tr(
        lang,
        "Use your server’s API token to access your skills.",
        "Use o token de API do servidor para acessar suas skills.",
    );
    let err_html = error
        .map(|message| {
            format!(
                r#"<p class="notice notice-warn" role="alert">{}</p>"#,
                esc(message)
            )
        })
        .unwrap_or_default();
    let remember = tr(
        lang,
        "Stay signed in on this device for 1 year",
        "Manter a sessão neste dispositivo por 1 ano",
    );
    let recover = tr(
        lang,
        "Recover admin token",
        "Recuperar token de administrador",
    );
    format!(
        r#"<!doctype html>
<html lang="{}">
<head>
  <meta charset="utf-8">
  <meta name="viewport" content="width=device-width,initial-scale=1">
  <title>{title} | {brand}</title>
  <link rel="icon" type="image/png" href="/static/icon.png">
  <link rel="apple-touch-icon" href="/static/icon.png">
  <link rel="stylesheet" href="/static/style.css">
</head>
<body>
  <main class="login-shell">
    <div class="access-preferences">{preferences}</div>
    <div class="brand">{BRAND_ICON_IMG}<span>{brand}</span></div>
    <h1>{title}</h1>
    <p class="login-hint muted">{hint}</p>
    {err_html}
    <form method="post" action="/login">
      <div>
        <label class="field-label" for="token">{}</label>
        <input id="token" name="token" type="password" autocomplete="current-password" required autofocus>
      </div>
      <label class="check-inline"><input type="checkbox" name="remember" value="true" checked> {remember}</label>
      <button class="btn btn-primary" type="submit">{title}</button>
    </form>
    <a class="login-link" href="/recover">{recover}</a>
  </main>
  <script src="/static/editor.js"></script>
</body>
</html>"#,
        lang.code(),
        esc(&i18n.t("label-token")),
    )
}

/// Machines and their revocable API tokens.
#[must_use]
pub fn machines_page(
    i18n: &I18n,
    machines: &[MachineInfo],
    tokens: &[ApiTokenInfo],
    newly_minted: Option<&str>,
) -> String {
    let lang = i18n.lang();
    let title = i18n.t("nav-machines");
    let token_title = tr(lang, "API tokens", "Tokens de API");
    let mut body = format!(
        r##"<div class="page-head access-head">
  <div><h1>{}</h1><p>{}</p></div>
  <div class="row-actions"><a class="btn" href="#tokens-title">{token_title} {}</a>
  <a class="btn btn-ghost" href="/machines/recovery">{}</a></div>
</div>"##,
        esc(&title),
        tr(
            lang,
            "Last seen times are local.",
            "Últimos acessos em horário local."
        ),
        icon("chevron-down"),
        tr(lang, "Token recovery", "Recuperação de token"),
    );
    if let Some(token) = newly_minted {
        let _ = write!(
            body,
            r#"<div class="notice access-minted" role="status">
  <div><strong>{}</strong><code id="sm-new-token">{}</code></div>
  <button class="btn btn-sm" type="button" data-copy-target="sm-new-token">{}</button>
</div>"#,
            tr(
                lang,
                "Save your new token now. It will only be shown once.",
                "Guarde o novo token agora. Ele só será exibido uma vez.",
            ),
            esc(token),
            tr(lang, "Copy token", "Copiar token"),
        );
    }
    if machines.is_empty() {
        let _ = write!(
            body,
            r#"<p class="access-empty muted">{}</p>"#,
            tr(
                lang,
                "No machines connected yet. Use the setup instructions below to connect one.",
                "Nenhuma máquina conectada. Use as instruções de instalação abaixo para conectar a primeira.",
            ),
        );
    } else {
        let _ = write!(
            body,
            r#"<div class="table-wrap"><table class="responsive access-machines" data-order="4:desc" aria-label="{}">
  <thead><tr><th>{}</th><th>{}</th><th>{}</th><th>{}</th><th>{}</th><th>{}</th></tr></thead>
  <tbody>"#,
            esc(&title),
            tr(lang, "Machine", "Máquina"),
            tr(lang, "OS", "Sistema"),
            tr(lang, "Revision", "Revisão"),
            tr(lang, "Tools", "Ferramentas"),
            tr(lang, "Last seen", "Último acesso"),
            tr(lang, "Version", "Versão"),
        );
        for machine in machines {
            let os = match machine.os {
                OsTarget::Linux => "Linux",
                OsTarget::Macos => "macOS",
                OsTarget::Windows => "Windows",
            };
            let harnesses = machine
                .harnesses
                .iter()
                .map(|h| h.label())
                .collect::<Vec<_>>();
            let _ = write!(
                body,
                r#"<tr><td><strong>{}</strong><small class="compact-unit muted"> · {os} · v{}</small></td><td>{os}</td><td>{}</td>
  <td>{}</td><td data-sort-value="{}">{}</td><td>{}</td></tr>"#,
                esc(&machine.machine_name),
                esc(&machine.version),
                machine.catalog_revision,
                if harnesses.is_empty() {
                    tr(lang, "None", "Nenhum").to_owned()
                } else {
                    esc(&harnesses.join(", "))
                },
                esc(&machine.last_seen_at),
                local_date(lang, &machine.last_seen_at),
                esc(&machine.version),
            );
        }
        body.push_str("</tbody></table></div>");
    }

    let create = esc(&i18n.t("btn-create-token"));
    let label = tr(lang, "Label", "Rótulo");
    let role = tr(lang, "Role", "Perfil");
    let client = tr(lang, "Client", "Cliente");
    let admin = tr(lang, "Administrator", "Administrador");
    let _ = write!(
        body,
        r#"<section class="access-tokens" aria-labelledby="tokens-title">
  <div class="access-heading">
    <h2 id="tokens-title">{token_title}</h2>
    <button type="button" class="btn btn-primary" data-dialog="create-token">{} {create}</button>
  </div>
  <dialog id="create-token" aria-labelledby="create-token-title">
    <form method="post" action="/machines/tokens">
      <h2 id="create-token-title">{create}</h2>
      <label class="field-label" for="token-label">{label}</label>
      <input class="mb-16" type="text" id="token-label" name="label" placeholder="{}" required autofocus>
      <label class="field-label" for="token-role">{role}</label>
      <select id="token-role" name="role" aria-describedby="role-hint"><option value="client">{client}</option><option value="admin">{admin}</option></select>
      <small class="muted" id="role-hint">{}</small>
      <div class="row-actions mt-24">
        <button type="button" class="btn" data-close-dialog>{}</button>
        <button type="submit" class="btn btn-primary">{create}</button>
      </div>
    </form>
  </dialog>"#,
        icon("plus"),
        tr(lang, "e.g. Office laptop", "Ex. notebook do escritório"),
        tr(
            lang,
            "Client tokens connect devices. Administrators can also issue and revoke tokens.",
            "O perfil Cliente conecta dispositivos. Administradores também podem emitir e revogar tokens."
        ),
        tr(lang, "Cancel", "Cancelar"),
    );
    if tokens.is_empty() {
        let _ = write!(
            body,
            r#"<p class="access-empty muted">{}</p>"#,
            tr(lang, "No tokens issued yet.", "Nenhum token emitido."),
        );
    } else {
        let _ = write!(
            body,
            r#"<div class="table-wrap"><table class="responsive access-token-list" aria-labelledby="tokens-title">
  <thead><tr><th>{label}</th><th>{role}</th><th>{}</th><th>{}</th><th class="actions" data-nosort>{}</th></tr></thead>
  <tbody>"#,
            esc(&i18n.t("label-status")),
            tr(lang, "Last used", "Último uso"),
            tr(lang, "Actions", "Ações"),
        );
        for token in tokens {
            let (state, status, actions) = if token.revoked_at.is_some() {
                (
                    "state-disabled",
                    tr(lang, "Revoked", "Revogado"),
                    String::new(),
                )
            } else {
                let menu_label = format!("{} {}", tr(lang, "Actions for", "Ações de"), token.label);
                let revoke = format!(
                    r#"<form class="inline-form" method="post" action="/machines/tokens/{}/revoke"><button class="btn btn-danger btn-sm" type="submit" data-confirm="{} ‘{}’?">{}</button></form>"#,
                    url_part(&token.id),
                    tr(lang, "Revoke the token", "Revogar o token"),
                    esc(&token.label),
                    esc(&i18n.t("btn-revoke")),
                );
                (
                    "state-active",
                    tr(lang, "Active", "Ativo"),
                    action_menu(&menu_label, &revoke),
                )
            };
            let profile = match token.role.as_str() {
                "client" => client,
                "admin" => admin,
                other => other,
            };
            let last_used = token.last_used_at.as_deref();
            let _ = write!(
                body,
                r#"<tr><td><strong>{}</strong></td><td>{}</td><td><span class="state-dot {state}">{status}</span></td>
  <td data-sort-value="{}">{}</td><td class="access-actions">{actions}</td></tr>"#,
                esc(&token.label),
                esc(profile),
                esc(last_used.unwrap_or_default()),
                last_used
                    .map(|date| local_date(lang, date))
                    .unwrap_or_else(|| tr(lang, "Never", "Nunca").to_owned()),
            );
        }
        body.push_str("</tbody></table></div>");
    }
    let _ = write!(
        body,
        r#"</section>
<details class="access-install">
  <summary>{} {}</summary>
  <p class="muted">{}</p>
  <div class="snippet">skill-meister init --server-url https://YOUR-HOST:8445 --machine-name &lt;name&gt;
skill-meister sync --apply &amp;&amp; skill-meister hooks install &amp;&amp; skill-meister service install</div>
</details>"#,
        icon("chevron-right"),
        tr(lang, "Quick setup", "Instalação rápida"),
        tr(
            lang,
            "Replace YOUR-HOST and &lt;name&gt; with the server address and machine name.",
            "Substitua YOUR-HOST e &lt;name&gt; pelo endereço do servidor e pelo nome da máquina.",
        ),
    );
    layout(i18n, "machines", &title, &body)
}

// Delivery acknowledgements can occur seconds apart.
fn delivery_time(lang: Lang, timestamp: &str, same_day_as: Option<&str>) -> String {
    let Ok(ts) = timestamp.parse::<jiff::Timestamp>() else {
        return esc(timestamp);
    };
    let day = ts.strftime(tr(lang, "%b %-d, %Y", "%d/%m/%Y")).to_string();
    let clock = ts.strftime("%H:%M:%S");
    let same_day = same_day_as
        .and_then(|s| s.parse::<jiff::Timestamp>().ok())
        .is_some_and(|other| {
            other.as_second().div_euclid(86400) == ts.as_second().div_euclid(86400)
        });
    let display = if same_day {
        clock.to_string()
    } else {
        format!("<span>{day}</span> <span>{clock}</span>")
    };
    format!(
        r#"<time datetime="{}" title="{day} {clock} UTC">{display}</time>"#,
        esc(timestamp)
    )
}

/// Server timeline with first verified receipt per machine, in UTC.
pub(crate) fn delivery_page(
    i: &I18n,
    log: &[sm_store::store::Delivery],
    filter: &str,
    offset: u32,
) -> String {
    let lang = i.lang();
    let title = tr(lang, "Sync log", "Histórico de sincronização");
    let hint = tr(
        lang,
        "First receipt per machine, in UTC. Times without a date refer to the server date.",
        "Primeiro recebimento por máquina, em UTC. Horas sem data usam o dia do servidor.",
    );
    let search = tr(lang, "Skill name", "Nome da skill");
    let mut body = format!(
        r#"<div class="page-head"><div><h1>{title}</h1><p>{hint}</p></div></div>
<form class="controls-row access-filter" action="/sync-log" method="get" role="search">
  {}
  <button class="btn" type="submit">{}</button>"#,
        search_box("skill", filter, search),
        tr(lang, "Filter", "Filtrar"),
    );
    if !filter.is_empty() {
        let _ = write!(
            body,
            r#"<a class="btn btn-ghost" href="/sync-log">{}</a>"#,
            tr(lang, "Clear", "Limpar"),
        );
    }
    body.push_str("</form>");
    if log.is_empty() {
        let _ = write!(
            body,
            r#"<p class="access-empty muted">{}</p>"#,
            tr(
                lang,
                "No matching revisions.",
                "Nenhuma revisão encontrada."
            ),
        );
    } else {
        let _ = write!(
            body,
            r#"<div class="table-wrap"><table class="responsive access-log" data-order="1:desc" aria-label="{title}">
  <thead><tr><th>Skill</th><th>{}</th><th>{}</th><th>{}</th><th>{}</th></tr></thead>
  <tbody>"#,
            tr(lang, "Server date", "Data no servidor"),
            tr(lang, "Source", "Origem"),
            tr(lang, "Delivery", "Entrega"),
            tr(lang, "Machines", "Máquinas"),
        );
        for row in log.iter().take(100) {
            let mode = match row.mode.as_str() {
                "disabled" => tr(lang, "Disabled", "Desativada"),
                "on_demand" => tr(lang, "On demand", "Sob demanda"),
                _ => tr(lang, "Native", "Nativa"),
            };
            let revision = if row.baseline {
                format!(
                    "{} · rev {}",
                    tr(lang, "Initial inventory", "Catálogo inicial"),
                    row.revision
                )
            } else {
                format!("{} {}", tr(lang, "Revision", "Revisão"), row.revision)
            };
            let _ = write!(
                body,
                r#"<tr>
  <td><div><strong>{}</strong><small class="muted">{revision}</small></div></td>
  <td data-sort-value="{}">{}</td>
  <td><div>{}<small class="muted">{}</small></div></td>
  <td>{mode}</td>
  <td data-sort-value="{}">"#,
                esc(&row.skill),
                esc(&row.seen),
                delivery_time(lang, &row.seen, None),
                esc(&row.source),
                delivery_time(lang, &row.changed, Some(&row.seen)),
                row.machines
                    .iter()
                    .filter(|(_, stamp)| stamp.is_none())
                    .count(),
            );
            let all_received =
                !row.machines.is_empty() && row.machines.iter().all(|(_, stamp)| stamp.is_some());
            if all_received {
                let count = row.machines.len();
                let summary = match (lang, count) {
                    (Lang::PtBr, 1) => "1 de 1 recebeu".to_owned(),
                    (Lang::PtBr, _) => format!("{count} de {count} receberam"),
                    (Lang::En, _) => format!("{count} of {count} confirmed"),
                };
                let _ = write!(
                    body,
                    r#"<details class="receipt-details"><summary><span class="state-dot state-active">{summary}</span></summary>"#
                );
            }
            body.push_str(r#"<div class="access-receipts">"#);
            if row.machines.is_empty() {
                body.push_str(tr(lang, "No machines", "Sem máquinas"));
            }
            for (name, at) in &row.machines {
                let (state, timestamp) = match at {
                    Some(value) => ("state-active", delivery_time(lang, value, Some(&row.seen))),
                    None => (
                        "state-warn",
                        tr(lang, "Unconfirmed", "Sem confirmação").to_owned(),
                    ),
                };
                let _ = write!(
                    body,
                    r#"<div><span class="state-dot {state}">{}</span><small class="muted">{timestamp}</small></div>"#,
                    esc(name),
                );
            }
            body.push_str("</div>");
            if all_received {
                body.push_str("</details>");
            }
            body.push_str("</td></tr>");
        }
        body.push_str("</tbody></table></div>");
    }
    if offset > 0 || log.len() > 100 {
        let _ = write!(
            body,
            r#"<form class="controls-row access-pages mt-16" action="/sync-log" method="get">
  <input type="hidden" name="skill" value="{}">"#,
            esc(filter),
        );
        if offset > 0 {
            let _ = write!(
                body,
                r#"<button class="btn" name="offset" value="{}">{} {}</button>"#,
                offset.saturating_sub(100),
                icon("arrow-left"),
                tr(lang, "Newer", "Mais recentes"),
            );
        }
        if log.len() > 100 {
            let _ = write!(
                body,
                r#"<button class="btn" name="offset" value="{}">{} {}</button>"#,
                offset.saturating_add(100),
                tr(lang, "Older", "Mais antigas"),
                icon("arrow-right"),
            );
        }
        body.push_str("</form>");
    }
    layout(i, "sync-log", title, &body)
}

// Two sync clients report revision summaries instead of a line-by-line diff.
fn revisions(summary: &str) -> Option<(u64, u64)> {
    let first = summary.lines().next()?.strip_suffix(')')?;
    let (left, right) = if first.starts_with("Diverged ") {
        first
            .rsplit_once(" (local rev ")?
            .1
            .split_once(" vs remote rev ")?
    } else if first.starts_with("Concurrent edit on ") {
        first
            .rsplit_once(" (server rev ")?
            .1
            .split_once(", client rev ")?
    } else {
        return None;
    };
    Some((
        left.split_whitespace().next()?.parse().ok()?,
        right.split_whitespace().next()?.parse().ok()?,
    ))
}

// Incoming snippets may omit file labels. Never guess a local/remote direction
// from a plus or minus sign. The original is available even when a summary parses.
fn diff_preview(lang: Lang, diff: &str) -> String {
    if diff.is_empty() {
        return format!(
            r#"<p class="muted">{}</p>"#,
            tr(lang, "No preview available.", "Prévia indisponível.")
        );
    }
    let mut preview = String::new();
    let mut has_changes = false;
    let mut sides = ("", "");
    for line in diff.lines() {
        if let Some(header) = line.strip_prefix("@@ -")
            && let Some((before, after)) = header.split_once(" +")
            && let Some(start) = before
                .split(',')
                .next()
                .and_then(|x| x.parse::<usize>().ok())
            && let Some(end) = after
                .split([',', ' '])
                .next()
                .and_then(|x| x.parse::<usize>().ok())
        {
            let context = if start == end {
                start.to_string()
            } else {
                format!("{start} → {end}")
            };
            let _ = write!(
                preview,
                r#"<span class="diff-meta">{} {context}</span>"#,
                tr(lang, "Line", "Linha")
            );
            continue;
        }
        if let Some(file) = line.strip_prefix("--- ") {
            sides.0 = file;
            continue;
        }
        if let Some(file) = line.strip_prefix("+++ ") {
            sides.1 = file;
            continue;
        }
        let (class, label) = if line.starts_with('-') {
            ("diff-remove", tr(lang, "Removed", "Removido"))
        } else if line.starts_with('+') {
            ("diff-add", tr(lang, "Added", "Adicionado"))
        } else {
            let _ = write!(
                preview,
                r#"<span class="diff-context">{}</span>"#,
                esc(line)
            );
            continue;
        };
        has_changes = true;
        let _ = write!(
            preview,
            r#"<span class="{class}"><strong>{label}</strong><code>{}</code></span>"#,
            esc(line)
        );
    }
    let sources = if !has_changes {
        String::new()
    } else if sides.0.is_empty() || sides.1.is_empty() {
        let note = tr(
            lang,
            "This excerpt does not identify which side is local. Check the revision IDs before choosing.",
            "O trecho não identifica qual lado é o local. Confira as versões antes de escolher.",
        );
        format!(r#"<p class="diff-note notice notice-warn">{note}</p>"#)
    } else {
        format!(
            r#"<p class="diff-note">− {} · + {}</p>"#,
            esc(sides.0),
            esc(sides.1)
        )
    };
    let raw = tr(lang, "View original comparison", "Ver comparação original");
    format!(
        r#"<div class="diff-box">{preview}</div>{sources}<details class="original-diff"><summary>{raw}</summary><pre>{}</pre></details>"#,
        esc(diff)
    )
}

/// Conflict and drift resolution. Retain the original markers and whitespace
/// so the diff remains legible without styling and can be copied as plain text.
#[must_use]
pub fn conflicts_page(i18n: &I18n, conflicts: &[ConflictRecord]) -> String {
    let lang = i18n.lang();
    let title = i18n.t("nav-conflicts");
    let hint = if conflicts.is_empty() {
        tr(lang, "No pending conflicts.", "Nenhum conflito pendente.")
    } else {
        tr(
            lang,
            "Compare the changes and choose which version to keep.",
            "Compare as alterações e escolha qual versão manter.",
        )
    };
    let mut body = format!(
        r#"<div class="page-head"><div><h1>{}</h1><p>{hint}</p></div></div>"#,
        esc(&title),
    );
    for conflict in conflicts {
        let kind = match conflict.conflict_kind {
            ConflictKind::SyncDivergence => tr(lang, "Concurrent edits", "Edições simultâneas"),
            ConflictKind::HarnessDrift => tr(lang, "Local changes", "Alterações locais"),
        };
        let _ = write!(
            body,
            r#"<article class="access-conflict">
  <header class="access-heading">
    <h2><span class="muted">{} / </span>{}</h2>
    <small class="muted">{kind} · {} {}</small>
  </header>"#,
            esc(conflict.artifact_kind.as_str()),
            esc(&conflict.artifact_id),
            local_date(lang, &conflict.created_at),
            tr(lang, "local time", "hora local"),
        );
        let versions = revisions(&conflict.diff_text);
        body.push_str(r#"<div class="conflict-versions">"#);
        for (label, revision, hash) in [
            (
                tr(lang, "Local", "Local"),
                versions.map(|pair| pair.0),
                &conflict.local_hash,
            ),
            (
                tr(lang, "Remote", "Remota"),
                versions.map(|pair| pair.1),
                &conflict.remote_hash,
            ),
        ] {
            if revision.is_none() && hash.is_empty() {
                continue;
            }
            let rev = revision.map(|n| format!(" · rev. {n}")).unwrap_or_default();
            let id = esc(&hash.chars().take(10).collect::<String>());
            let _ = write!(body, r#"<span>{label}{rev} <code>{id}</code></span>"#);
        }
        body.push_str("</div>");
        if versions.is_none() {
            body.push_str(&diff_preview(lang, &conflict.diff_text));
        } else {
            let _ = write!(
                body,
                r#"<details class="original-diff"><summary>{}</summary><pre>{}</pre></details>"#,
                tr(lang, "View original record", "Ver registro original"),
                esc(&conflict.diff_text)
            );
        }
        body.push_str(r#"<div class="row-actions">"#);
        let id = url_part(&conflict.id);
        for (action, label) in [
            ("keep_local", tr(lang, "Keep local", "Manter local")),
            ("accept_remote", tr(lang, "Keep remote", "Manter remota")),
            ("dismiss", tr(lang, "Dismiss", "Ignorar")),
        ] {
            let _ = write!(
                body,
                r#"<form class="inline-form" method="post" action="/conflicts/{id}/resolve">
  <input type="hidden" name="resolution" value="{action}">
  <button class="btn" type="submit">{label}</button>
</form>"#,
            );
        }
        body.push_str("</div></article>");
    }
    layout(i18n, "conflicts", &title, &body)
}

#[cfg(test)]
mod tests {
    use super::{Lang, delivery_time, diff_preview, revisions};

    #[test]
    fn conflict_previews_keep_raw_text_and_do_not_assume_a_direction() {
        let html = diff_preview(Lang::PtBr, "@@ -3,1 +3,1 @@\n- Antigo\n+ <agora>");
        assert!(html.contains("Linha 3") && html.contains("não identifica"));
        assert!(html.contains("&lt;agora&gt;") && !html.contains("<agora>"));
        let labelled = diff_preview(Lang::En, "--- server\n+++ client\n-x\n+y");
        assert!(labelled.contains("− server · + client"));
    }

    #[test]
    fn same_day_receipts_keep_the_full_utc_date_available() {
        let html = delivery_time(
            Lang::PtBr,
            "2026-12-30T01:03:00Z",
            Some("2026-12-30T01:02:00Z"),
        );
        assert!(html.contains("30/12/2026 01:03:00 UTC") && html.contains(">01:03:00</time>"));
        assert!(
            delivery_time(
                Lang::PtBr,
                "2026-12-30T01:03:00Z",
                Some("2026-12-29T01:02:00Z")
            )
            .contains("<span>30/12/2026</span>")
        );
    }

    #[test]
    fn sync_summaries_keep_the_direction_of_each_revision() {
        assert_eq!(
            revisions("Diverged skill:test (local rev 3 vs remote rev 4)"),
            Some((3, 4))
        );
        assert_eq!(
            revisions(
                "Concurrent edit on skill:test (server rev 4 hash abcd, client rev 7 hash ef01)\n(open conflict center to inspect full bundles)"
            ),
            Some((4, 7))
        );
        assert_eq!(revisions("@@ -1 +1 @@\n-x\n+y"), None);
    }
}

//! Web enrollment and recovery for the administrator's own bearer token.

use super::*;
use crate::views::{esc, preferences, tr};

pub(super) fn admin(
    state: &AppState,
    headers: &HeaderMap,
) -> Result<sm_store::ApiTokenInfo, Response> {
    let info = require_web_auth(state, headers)?;
    if info.role != "admin" {
        return Err(StatusCode::FORBIDDEN.into_response());
    }
    Ok(info)
}

fn page(i: &I18n, title: &str, (href, back): (&str, &str), body: String) -> Response {
    let lang = i.lang().code();
    let brand = esc(&i.t("app-name"));
    html_resp(format!(
        r#"<!doctype html>
<html lang="{lang}">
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
    <div class="brand"><img src="/static/icon.png" alt="" width="32" height="32"><span>{brand}</span></div>
    <h1>{title}</h1>
    {body}
    <a class="login-link" href="{href}">{back}</a>
  </main>
  <script src="/static/editor.js"></script>
</body>
</html>"#
    ))
}

fn machines_link(lang: Lang) -> (&'static str, &'static str) {
    (
        "/machines",
        tr(lang, "Back to machines", "Voltar a Máquinas"),
    )
}

fn login_link(lang: Lang) -> (&'static str, &'static str) {
    ("/login", tr(lang, "Back to sign in", "Voltar ao login"))
}

fn fields(lang: Lang, confirm: bool) -> String {
    let action = if confirm {
        "/machines/recovery/confirm"
    } else {
        "/recover"
    };
    let label = tr(lang, "Recovery key", "Chave de recuperação");
    let otp = tr(
        lang,
        "6-digit authenticator code",
        "Código de 6 dígitos do autenticador",
    );
    let (button, warning) = if confirm {
        (
            tr(lang, "Confirm setup", "Confirmar configuração"),
            String::new(),
        )
    } else {
        let text = tr(
            lang,
            "A new token invalidates the previous one in all sessions and clients.",
            "O novo token invalida o anterior em todas as sessões e clientes.",
        );
        (
            tr(lang, "Issue new token", "Emitir novo token"),
            format!(r#"<p class="notice notice-warn">{text}</p>"#),
        )
    };
    format!(
        r#"<form method="post" action="{action}" autocomplete="off">
  <div>
    <label class="field-label" for="key">{label}</label>
    <input id="key" name="key" type="password" required autofocus maxlength="64" autocomplete="off">
  </div>
  <div>
    <label class="field-label" for="code">{otp}</label>
    <input id="code" name="code" type="text" inputmode="numeric" pattern="[0-9]{{6}}" maxlength="6" autocomplete="one-time-code" required>
  </div>
  {warning}
  <button type="submit" class="btn btn-primary">{button}</button>
</form>"#
    )
}

fn secret(lang: Lang, value: &str) -> String {
    let copy = tr(lang, "Copy", "Copiar");
    format!(
        r#"<div class="login-secret">
  <div class="snippet" id="recovery-value">{}</div>
  <button class="btn btn-sm" data-copy-target="recovery-value" type="button">{copy}</button>
</div>"#,
        esc(value)
    )
}

pub(super) async fn settings(
    State(s): State<AppState>,
    h: HeaderMap,
) -> Result<Response, Response> {
    let user = admin(&s, &h)?;
    let i = i18n_for(&s, &h);
    let l = i.lang();
    let preferences = preferences(l);
    let active = s
        .store
        .has_recovery(&user.id)
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR.into_response())?;
    if active {
        let status = tr(
            l,
            "To change authenticators, reset recovery from the server CLI first.",
            "Para trocar o autenticador, primeiro redefina a recuperação pelo terminal do servidor.",
        );
        return Ok(page(
            &i,
            tr(l, "Recovery is active", "Recuperação ativa"),
            machines_link(l),
            format!(
                r#"<div class="access-preferences">{preferences}</div><p class="login-hint muted">{status}</p>"#
            ),
        ));
    }
    let status = tr(
        l,
        "Confirm your admin token to link your authenticator.",
        "Confirme seu token para vincular um autenticador.",
    );
    let label = tr(l, "Current admin token", "Token de administrador atual");
    let button = tr(l, "Set up authenticator", "Configurar autenticador");
    Ok(page(
        &i,
        tr(l, "Set up recovery", "Ativar recuperação"),
        machines_link(l),
        format!(
            r#"<div class="access-preferences">{preferences}</div><p class="login-hint muted">{status}</p>
<form method="post" action="/machines/recovery">
  <div>
    <label for="token" class="field-label">{label}</label>
    <input id="token" type="password" name="token" autocomplete="current-password" required autofocus>
  </div>
  <button type="submit" class="btn btn-primary">{button}</button>
</form>"#
        ),
    ))
}

#[derive(Deserialize)]
pub(super) struct Verify {
    key: String,
    code: String,
}

pub(super) async fn begin(
    State(s): State<AppState>,
    h: HeaderMap,
    Form(f): Form<LoginForm>,
) -> Result<Response, Response> {
    require_same_origin(&h)?;
    let user = admin(&s, &h)?;
    let i = i18n_for(&s, &h);
    let l = i.lang();
    let setup = s
        .store
        .begin_recovery(&user.id, &f.token)
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR.into_response())?;
    let Some(setup) = setup else {
        return Ok(page(
            &i,
            tr(l, "Set up recovery", "Ativar recuperação"),
            machines_link(l),
            format!(
                r#"<p class="notice notice-warn" role="alert">{}</p>
<a class="btn btn-primary" href="/machines/recovery">{}</a>"#,
                tr(
                    l,
                    "Invalid admin token.",
                    "Token de administrador inválido."
                ),
                tr(l, "Try again", "Tentar novamente"),
            ),
        ));
    };
    let scan = tr(
        l,
        "Scan the QR code with your authenticator app.",
        "Escaneie o código QR com o aplicativo autenticador.",
    );
    let manual = tr(l, "Enter manually", "Configurar manualmente");
    let save = tr(
        l,
        "Save the recovery key separately in your password manager. It will only be shown once.",
        "Guarde a chave de recuperação separadamente no gerenciador de senhas. Ela só será exibida uma vez.",
    );
    let confirm = tr(
        l,
        "Paste your saved key and enter an authenticator code within 10 minutes.",
        "Cole a chave salva e digite um código do autenticador em até 10 minutos.",
    );
    Ok(page(
        &i,
        tr(l, "Set up authenticator", "Configurar autenticador"),
        machines_link(l),
        format!(
            r#"<ol class="login-setup">
  <li>{scan}
    <img src="data:image/png;base64,{}" width="208" height="208" alt="QR TOTP">
    <details><summary>{manual}</summary><code>{}</code></details>
  </li>
  <li><p><strong>{save}</strong></p>{}</li>
  <li>{confirm}</li>
</ol>
{}"#,
            setup.qr,
            esc(&setup.manual),
            secret(l, &setup.key),
            fields(l, true)
        ),
    ))
}

pub(super) async fn confirm(
    State(s): State<AppState>,
    h: HeaderMap,
    Form(f): Form<Verify>,
) -> Result<Response, Response> {
    require_same_origin(&h)?;
    let user = admin(&s, &h)?;
    let i = i18n_for(&s, &h);
    let l = i.lang();
    if s.store
        .confirm_recovery(&user.id, &f.key, &f.code)
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR.into_response())?
    {
        tracing::info!("admin recovery enabled");
        Ok(page(
            &i,
            tr(l, "Recovery enabled", "Recuperação ativada"),
            machines_link(l),
            format!(
                r#"<p class="notice" role="status">{}</p>"#,
                tr(
                    l,
                    "Your current token remains valid.",
                    "Seu token atual continua válido."
                ),
            ),
        ))
    } else {
        Ok(page(
            &i,
            tr(l, "Confirm setup", "Confirmar configuração"),
            machines_link(l),
            format!(
                r#"<p class="notice notice-warn" role="alert">{}</p>{}
<a class="login-link" href="/machines/recovery">{}</a>"#,
                tr(
                    l,
                    "Check the key and code or restart setup if it expired.",
                    "Confira a chave e o código ou reinicie a configuração se o prazo expirou."
                ),
                fields(l, true),
                tr(l, "Restart setup", "Reiniciar configuração")
            ),
        ))
    }
}

pub(super) async fn form(State(s): State<AppState>, h: HeaderMap) -> Response {
    let i = i18n_for(&s, &h);
    let l = i.lang();
    let preferences = preferences(l);
    let text = tr(
        l,
        "Use your saved key and authenticator to replace the admin token.",
        "Use a chave salva e o autenticador para substituir o token de administrador.",
    );
    let help = tr(
        l,
        "If you haven’t set up recovery, contact the server administrator.",
        "Se você ainda não configurou a recuperação, procure o administrador do servidor.",
    );
    page(
        &i,
        tr(l, "Recover access", "Recuperar acesso"),
        login_link(l),
        format!(
            r#"<div class="access-preferences">{preferences}</div><p class="login-hint muted">{text}</p>{}<p class="login-help muted">{help}</p>"#,
            fields(l, false),
        ),
    )
}

pub(super) async fn reset(
    State(s): State<AppState>,
    h: HeaderMap,
    Form(f): Form<Verify>,
) -> Result<Response, Response> {
    require_same_origin(&h)?;
    let i = i18n_for(&s, &h);
    let l = i.lang();
    let result = s
        .store
        .recover_token(&f.key, &f.code)
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR.into_response())?;
    if result.is_some() {
        tracing::info!("admin token replaced via authenticator");
    }
    match result {
        Some(token) => Ok(page(
            &i,
            tr(l, "New admin token", "Novo token de administrador"),
            login_link(l),
            format!(
                r#"<p class="notice notice-warn">{}</p>{}"#,
                tr(
                    l,
                    "Save your new token now. It will only be shown once. Use it to sign in again.",
                    "Guarde o novo token agora. Ele só será exibido uma vez. Use-o para entrar novamente."
                ),
                secret(l, &token)
            ),
        )),
        None => Ok(page(
            &i,
            tr(l, "Recover access", "Recuperar acesso"),
            login_link(l),
            format!(
                r#"<p class="notice notice-warn" role="alert">{}</p>{}"#,
                tr(
                    l,
                    "Check the key and use a fresh code. After five failures, wait 15 minutes.",
                    "Confira a chave e use um código novo. Após cinco erros, aguarde 15 minutos."
                ),
                fields(l, false)
            ),
        )),
    }
}

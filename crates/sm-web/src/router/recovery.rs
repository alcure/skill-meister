//! Web enrollment and recovery for the administrator's own bearer token.

use super::*;
use crate::views::{esc, tr};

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

fn page(i: &I18n, body: String) -> Response {
    let title = tr(
        i.lang(),
        "Admin token recovery",
        "Recuperação de token de administrador",
    );
    let back = tr(i.lang(), "Back to login", "Voltar ao login");
    let lang = i.lang().code();
    html_resp(format!(
        r#"<!doctype html><html lang="{lang}"><head>
<meta charset="utf-8"><meta name="viewport" content="width=device-width,initial-scale=1">
<title>{title} | Skill Meister</title><link rel="stylesheet" href="/static/style.css"></head>
<body><main class="login-shell" style="max-width:510px;margin:5vh auto"><div class="panel">
<div class="brand mb-12"><img width="24" height="24" src="/static/icon.png" alt="">Skill Meister</div>
<h1>{title}</h1>{body}<p class="mt-16"><a href="/login">{back}</a></p>
</div></main><script src="/static/editor.js"></script></body></html>"#
    ))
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
    let button = if confirm {
        tr(lang, "Confirm setup", "Confirmar configuração")
    } else {
        tr(lang, "Issue replacement token", "Emitir novo token")
    };
    format!(
        r#"<form class="mt-16" method="post" action="{action}" autocomplete="off">
<label class="field-label" for="key">{label}</label>
<input class="mb-12" id="key" name="key" type="password" required maxlength="64" autocomplete="off">
<label class="field-label" for="code">{otp}</label>
<input class="mb-12" id="code" name="code" type="text" inputmode="numeric" pattern="[0-9]{{6}}" maxlength="6" autocomplete="one-time-code" required>
<button type="submit" class="btn btn-primary">{button}</button></form>"#
    )
}

fn secret(lang: Lang, value: &str) -> String {
    let copy = tr(lang, "Copy", "Copiar");
    format!(
        r#"<div class="snippet mb-12" id="recovery-value" style="overflow-wrap:anywhere">{}</div><button class="btn btn-sm" data-copy-target="recovery-value" type="button">{copy}</button>"#,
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
    let active = s
        .store
        .has_recovery(&user.id)
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR.into_response())?;
    if active {
        let status = tr(
            l,
            "Recovery is active. To change authenticators, reset recovery from the server CLI first.",
            "Recuperação ativa. Para trocar o autenticador, redefina a recuperação pelo terminal do servidor.",
        );
        return Ok(page(
            &i,
            format!(
                r#"<p class="notice">{status}</p><a href="/machines">{}</a>"#,
                esc(&i.t("nav-machines"))
            ),
        ));
    }
    let status = tr(
        l,
        "Set up an authenticator and keep a separate recovery key in your password manager.",
        "Configure um autenticador e guarde a chave de recuperação separadamente no seu gerenciador de senhas.",
    );
    let label = tr(l, "Current admin token", "Token de administrador atual");
    let button = tr(l, "Set up authenticator", "Configurar autenticador");
    Ok(page(
        &i,
        format!(
            r#"<p class="mt-16">{status}</p>
<form class="mt-16" method="post" action="/machines/recovery">
<label for="token" class="field-label">{label}</label>
<input id="token" type="password" name="token" class="mb-12" autocomplete="current-password" required>
<button type="submit" class="btn btn-primary">{button}</button></form>"#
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
            format!(
                r#"<a href="/machines/recovery">{}</a>"#,
                tr(
                    l,
                    "Invalid token. Try again.",
                    "Token inválido. Tente novamente."
                )
            ),
        ));
    };
    let scan = tr(
        l,
        "1. Scan in your authenticator app.",
        "1. Escaneie com o aplicativo autenticador.",
    );
    let manual = tr(l, "Enter manually", "Configurar manualmente");
    let save = tr(
        l,
        "2. Save this recovery key separately. It is shown only once.",
        "2. Guarde esta chave de recuperação separadamente. Ela só aparece uma vez.",
    );
    let confirm = tr(
        l,
        "3. Paste the saved key and enter a code within 10 minutes.",
        "3. Cole a chave salva e digite um código em até 10 minutos.",
    );
    Ok(page(
        &i,
        format!(
            r#"<p class="mt-16">{scan}</p>
<img src="data:image/png;base64,{}" width="208" style="max-width:100%;image-rendering:pixelated" alt="QR TOTP">
<details><summary>{manual}</summary><code style="overflow-wrap:anywhere">{}</code></details>
<p class="mt-16">{save}</p>{}<p class="mt-16">{confirm}</p>{}"#,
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
            format!(
                r#"<p class="notice">{}</p><a href="/machines">{}</a>"#,
                tr(
                    l,
                    "Recovery enabled. Your current token remains valid.",
                    "Recuperação ativada. Seu token atual continua válido."
                ),
                esc(&i.t("nav-machines"))
            ),
        ))
    } else {
        Ok(page(
            &i,
            format!(
                r#"<p class="notice notice-warn">{}</p>{}<a href="/machines/recovery">{}</a>"#,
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
    let text = tr(
        i.lang(),
        "Use your saved key and authenticator. This invalidates the previous admin token in all sessions and clients using it. Without prior setup, contact the server administrator.",
        "Use a chave salva e o autenticador. O token anterior perde a validade em todas as sessões e clientes que o utilizam. Sem configuração prévia, procure o administrador do servidor.",
    );
    page(
        &i,
        format!(r#"<p class="mt-16">{text}</p>{}"#, fields(i.lang(), false)),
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
            format!(
                r#"<p class="mt-16">{}</p>{}"#,
                tr(
                    l,
                    "Save the new token now. It is shown only once. Sign in again using this token.",
                    "Guarde o novo token agora. Ele só aparece uma vez. Use-o para entrar novamente."
                ),
                secret(l, &token)
            ),
        )),
        None => Ok(page(
            &i,
            format!(
                r#"<p class="notice notice-warn">{}</p>{}"#,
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

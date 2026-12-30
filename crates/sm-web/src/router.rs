//! Axum router wiring REST APIs, sync endpoints, redesigned SSR Web UI, and opt-in `/mcp`.

mod recovery;

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Arc;

use axum::extract::{Form, Path, Query, State};
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::response::{Html, IntoResponse, Redirect, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use serde::Deserialize;
use serde_json::{Value, json};
use sm_core::i18n::{I18n, Lang};
use sm_core::model::{
    ArtifactKind, ArtifactMeta, DiscoveredModels, HarnessId, JudgeBackend, JudgePlan, MachineInfo,
    Origin, ProjectProfile, PromptJudgeMode, RecommendationAction, SkillDelivery, SkillGroup,
    Visibility, now_rfc3339,
};
use sm_judge::{apply_judge_plan, fetch_http_models, has_api_key, run_curate_judge, save_api_key};
use sm_mcp::McpServer;
use sm_store::{ArtifactFilter, Store};
use sm_sync::{
    EventsBatchRequest, OutcomesBatchRequest, PullRequest, PullResponse, PushBundle, PushRequest,
    apply_server_push, build_manifest, resolve_conflict,
};
use sm_vault::{GitHubSpec, Vault, check_upstream, import_github_repo};

use crate::views;

const STYLE_CSS: &str = concat!(
    include_str!("../assets/style.css"),
    include_str!("../assets/catalog.css"),
    include_str!("../assets/overview.css"),
    include_str!("../assets/editor.css"),
    include_str!("../assets/organization.css"),
    include_str!("../assets/access.css"),
);
const EDITOR_JS: &str = concat!(
    include_str!("../assets/app.js"),
    include_str!("../assets/editor.js"),
);
const ICON_PNG: &[u8] = include_bytes!("../../../assets/icons/skill-meister-128.png");
const SESSION_COOKIE: &str = "sm_session";
const LANG_COOKIE: &str = "sm_lang";

/// Shared application state for the Axum server.
#[derive(Clone)]
pub struct AppState {
    /// Vault handle.
    pub vault: Vault,
    /// SQLite store handle.
    pub store: Store,
    /// Server machine name used for Git commit attribution.
    pub machine_name: String,
    /// Server machine ID.
    pub machine_id: String,
    /// Home directory path.
    pub home_dir: PathBuf,
    /// Data directory path (holds SQLite, spool, and owner-only key files).
    pub data_dir: PathBuf,
    /// Cold-skill threshold in days.
    pub cold_days: u64,
    /// Whether `/mcp` endpoint is enabled.
    pub enable_mcp: bool,
    /// Default fallback language.
    pub default_lang: Lang,
    /// Optional MCP handler.
    pub mcp: Arc<McpServer>,
}

/// Builds the complete Axum [`Router`].
pub fn build_router(state: AppState) -> Router {
    let mut r = Router::new()
        .route("/healthz", get(healthz))
        .route("/static/style.css", get(serve_css))
        .route("/static/editor.js", get(serve_js))
        .route("/static/icon.png", get(serve_icon_png))
        .route(
            "/login",
            get(login_get)
                .post(login_post)
                .layer(axum::extract::DefaultBodyLimit::max(2048)),
        )
        .route(
            "/recover",
            get(recovery::form)
                .post(recovery::reset)
                .layer(axum::extract::DefaultBodyLimit::max(2048)),
        )
        .route(
            "/machines/recovery",
            get(recovery::settings)
                .post(recovery::begin)
                .layer(axum::extract::DefaultBodyLimit::max(2048)),
        )
        .route(
            "/machines/recovery/confirm",
            post(recovery::confirm).layer(axum::extract::DefaultBodyLimit::max(2048)),
        )
        .route("/logout", post(logout_post))
        .route("/lang/{code}", get(set_lang))
        // Web UI routes
        .route("/", get(dashboard_get))
        .route("/catalog", get(catalog_get))
        .route("/catalog/bulk", post(catalog_bulk))
        .route("/catalog/check-updates", post(catalog_check_updates))
        .route("/advisor", get(advisor_get))
        .route("/advisor/apply-unused", post(advisor_apply_unused))
        .route("/groups", get(groups_get))
        .route("/groups/create", post(groups_create))
        .route("/groups/{id}/toggle", post(groups_toggle))
        .route("/groups/{id}/delivery", post(groups_delivery))
        .route("/groups/{id}/delete", post(groups_delete))
        .route("/projects", get(projects_get))
        .route("/projects/save", post(projects_save))
        .route("/projects/{id}/delete", post(projects_delete))
        .route("/judge", get(judge_get))
        .route("/judge/config", post(judge_config_save))
        .route("/judge/api-key", post(judge_api_key_save))
        .route("/judge/run/curate", post(judge_run_curate))
        .route("/judge/run/models", post(judge_run_models))
        .route("/judge/plans/{id}/apply", post(judge_plan_apply))
        .route("/judge/plans/{id}/dismiss", post(judge_plan_dismiss))
        .route("/judge/plans/{id}/rollback", post(judge_plan_rollback))
        .route("/artifact/{kind}/{id}", get(artifact_get))
        .route("/artifact/{kind}/{id}/save", post(artifact_save))
        .route("/artifact/{kind}/{id}/meta", post(artifact_meta_save))
        .route("/artifact/{kind}/{id}/new-file", post(artifact_new_file))
        .route("/artifact/{kind}/{id}/rollback", post(artifact_rollback))
        .route("/artifact/{kind}/{id}/delivery", post(artifact_delivery))
        .route("/artifact/{kind}/{id}/toggle", post(artifact_toggle))
        .route("/artifact/{kind}/{id}/remove", post(artifact_remove))
        .route("/import", get(import_get))
        .route("/import/github", post(import_github_post))
        .route("/import/new", post(import_new_post))
        .route("/conflicts", get(conflicts_get))
        .route("/conflicts/{id}/resolve", post(conflicts_resolve))
        .route("/sync-log", get(sync_log))
        .route(
            "/api/v1/sync/receipts",
            post(receipts).layer(axum::extract::DefaultBodyLimit::max(1024 * 1024)),
        )
        .route("/machines", get(machines_get))
        .route("/machines/tokens", post(machines_create_token))
        .route("/machines/tokens/{id}/revoke", post(machines_revoke_token))
        .route("/telemetry", get(telemetry_get))
        // JSON API routes
        .route("/api/v1/healthz", get(healthz))
        .route("/api/v1/sync/manifest", get(api_manifest))
        .route("/api/v1/sync/push", post(api_push))
        .route("/api/v1/sync/pull", post(api_pull))
        .route("/api/v1/events/batch", post(api_events_batch))
        .route("/api/v1/events/reset-backfill", post(api_reset_backfill))
        .route("/api/v1/outcomes/batch", post(api_outcomes_batch))
        .route("/api/v1/machines/heartbeat", post(api_heartbeat))
        .route("/api/v1/machines", get(api_machines))
        .route("/api/v1/usage", get(api_usage))
        .route("/api/v1/catalog", get(api_catalog))
        .route("/api/v1/advisor", get(api_advisor))
        .route("/api/v1/groups", get(api_groups))
        .route("/api/v1/projects", get(api_projects))
        .route("/api/v1/judge/config", get(api_judge_config))
        .route("/api/v1/judge/plans", get(api_judge_plans))
        .route("/api/v1/judge/jobs", get(api_judge_jobs))
        .route("/api/v1/judge/jobs/enqueue", post(api_judge_jobs_enqueue))
        .route("/api/v1/judge/jobs/claim", post(api_judge_jobs_claim))
        .route(
            "/api/v1/judge/jobs/{id}/complete",
            post(api_judge_jobs_complete),
        )
        .route("/api/v1/judge/jobs/{id}/fail", post(api_judge_jobs_fail))
        .route("/api/v1/judge/models", get(api_judge_models))
        .route("/api/v1/judge/models/report", post(api_judge_models_report))
        .route("/api/v1/conflicts", get(api_conflicts))
        .route("/api/v1/preview", post(api_preview));

    if state.enable_mcp {
        r = r.route("/mcp", post(mcp_http_post));
    }

    r.layer(axum::extract::DefaultBodyLimit::max(64 * 1024 * 1024))
        .with_state(state)
}

fn sec_headers(mut resp: Response) -> Response {
    let h = resp.headers_mut();
    h.insert(
        header::CONTENT_SECURITY_POLICY,
        HeaderValue::from_static(
            "default-src 'self'; script-src 'self'; style-src 'self' 'unsafe-inline'; img-src 'self' data:; frame-ancestors 'none'",
        ),
    );
    h.insert(header::X_FRAME_OPTIONS, HeaderValue::from_static("DENY"));
    h.insert(
        header::CACHE_CONTROL,
        HeaderValue::from_static("private, no-store"),
    );
    resp
}

fn html_resp(body: String) -> Response {
    sec_headers(Html(body).into_response())
}

fn i18n_for(state: &AppState, headers: &HeaderMap) -> I18n {
    if let Some(code) = cookie_value(headers, LANG_COOKIE) {
        return I18n::new(Lang::from_tag(&code));
    }
    if let Some(accept) = headers
        .get(header::ACCEPT_LANGUAGE)
        .and_then(|v| v.to_str().ok())
    {
        return I18n::new(Lang::from_tag(accept));
    }
    I18n::new(state.default_lang)
}

fn cookie_value(headers: &HeaderMap, key: &str) -> Option<String> {
    let raw = headers.get(header::COOKIE)?.to_str().ok()?;
    for part in raw.split(';') {
        let trimmed = part.trim();
        if let Some(val) = trimmed.strip_prefix(&format!("{key}=")) {
            return Some(val.to_owned());
        }
    }
    None
}

fn extract_auth_token(headers: &HeaderMap) -> Option<String> {
    if let Some(auth) = headers
        .get(header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        && let Some(tok) = auth
            .strip_prefix("Bearer ")
            .or_else(|| auth.strip_prefix("bearer "))
    {
        return Some(tok.trim().to_owned());
    }
    cookie_value(headers, SESSION_COOKIE)
}

fn require_api_auth(
    state: &AppState,
    headers: &HeaderMap,
) -> Result<sm_store::ApiTokenInfo, Response> {
    let Some(tok) = extract_auth_token(headers) else {
        return Err((
            StatusCode::UNAUTHORIZED,
            Json(json!({"error":"unauthorized"})),
        )
            .into_response());
    };
    match state.store.verify_token(&tok) {
        Ok(Some(info)) => Ok(info),
        _ => Err((
            StatusCode::UNAUTHORIZED,
            Json(json!({"error":"invalid_token"})),
        )
            .into_response()),
    }
}

fn require_web_auth(
    state: &AppState,
    headers: &HeaderMap,
) -> Result<sm_store::ApiTokenInfo, Response> {
    let Some(tok) = extract_auth_token(headers) else {
        return Err(Redirect::to("/login").into_response());
    };
    match state.store.verify_token(&tok) {
        Ok(Some(info)) => Ok(info),
        _ => Err(Redirect::to("/login").into_response()),
    }
}

fn require_same_origin(headers: &HeaderMap) -> Result<(), Response> {
    if headers
        .get("sec-fetch-site")
        .and_then(|v| v.to_str().ok())
        .is_some_and(|v| v.eq_ignore_ascii_case("cross-site"))
    {
        return Err((StatusCode::FORBIDDEN, "cross-site request rejected").into_response());
    }
    Ok(())
}

fn safe_relative_referer(headers: &HeaderMap) -> String {
    let Some(raw) = headers.get(header::REFERER).and_then(|v| v.to_str().ok()) else {
        return "/".to_owned();
    };
    if raw.starts_with('/') && !raw.starts_with("//") {
        return raw.to_owned();
    }
    if let Some(idx) = raw.find("://")
        && let Some(slash) = raw[idx + 3..].find('/')
    {
        let path = &raw[idx + 3 + slash..];
        if path.starts_with('/') && !path.starts_with("//") {
            return path.to_owned();
        }
    }
    "/".to_owned()
}

async fn healthz() -> impl IntoResponse {
    Json(json!({ "status": "ok", "version": env!("CARGO_PKG_VERSION") }))
}

async fn serve_css() -> impl IntoResponse {
    (
        [(header::CONTENT_TYPE, "text/css; charset=utf-8")],
        STYLE_CSS,
    )
}

async fn serve_js() -> impl IntoResponse {
    (
        [(
            header::CONTENT_TYPE,
            "application/javascript; charset=utf-8",
        )],
        EDITOR_JS,
    )
}

async fn serve_icon_png() -> impl IntoResponse {
    ([(header::CONTENT_TYPE, "image/png")], ICON_PNG)
}

async fn login_get(State(state): State<AppState>, headers: HeaderMap) -> Response {
    let i18n = i18n_for(&state, &headers);
    html_resp(views::login_page(&i18n, None))
}

#[derive(Deserialize)]
struct LoginForm {
    token: String,
    #[serde(default)]
    remember: Option<String>,
}

fn is_https_request(headers: &HeaderMap) -> bool {
    if headers
        .get("x-forwarded-proto")
        .and_then(|v| v.to_str().ok())
        .is_some_and(|v| v.eq_ignore_ascii_case("https"))
    {
        return true;
    }
    for key in [header::ORIGIN, header::REFERER] {
        if headers
            .get(key)
            .and_then(|v| v.to_str().ok())
            .is_some_and(|v| v.starts_with("https://"))
        {
            return true;
        }
    }
    false
}

async fn login_post(
    State(state): State<AppState>,
    headers: HeaderMap,
    Form(form): Form<LoginForm>,
) -> Response {
    let i18n = i18n_for(&state, &headers);
    match state.store.verify_token(&form.token) {
        Ok(Some(_)) => {
            let remember = form
                .remember
                .as_deref()
                .is_some_and(|v| v == "true" || v == "on" || v == "1");
            let max_age = if remember { "; Max-Age=31536000" } else { "" };
            let secure = if is_https_request(&headers) {
                "; Secure"
            } else {
                ""
            };
            let cookie = format!(
                "{SESSION_COOKIE}={}; Path=/{max_age}; HttpOnly; SameSite=Lax{secure}",
                form.token.trim()
            );
            let mut resp = Redirect::to("/").into_response();
            if let Ok(val) = HeaderValue::from_str(&cookie) {
                resp.headers_mut().insert(header::SET_COOKIE, val);
            }
            sec_headers(resp)
        }
        _ => html_resp(views::login_page(
            &i18n,
            Some(views::tr(
                i18n.lang(),
                "Invalid or revoked token.",
                "Token inválido ou revogado.",
            )),
        )),
    }
}

async fn logout_post() -> Response {
    let mut resp = Redirect::to("/login").into_response();
    resp.headers_mut().insert(
        header::SET_COOKIE,
        HeaderValue::from_static("sm_session=; Path=/; Max-Age=0; HttpOnly; SameSite=Lax"),
    );
    resp
}

async fn set_lang(Path(code): Path<String>, headers: HeaderMap) -> Response {
    let lang = Lang::from_tag(&code);
    let referer = safe_relative_referer(&headers);
    // These actions render a result at a POST-only URL. Return to its GET page.
    let destination = match referer.split('?').next() {
        Some("/machines/tokens") => "/machines",
        Some("/import/github" | "/import/new") => "/import",
        _ => &referer,
    };
    let mut resp = Redirect::to(destination).into_response();
    let cookie = format!(
        "{LANG_COOKIE}={}; Path=/; Max-Age=31536000; SameSite=Lax",
        lang.code()
    );
    if let Ok(val) = HeaderValue::from_str(&cookie) {
        resp.headers_mut().insert(header::SET_COOKIE, val);
    }
    resp
}

async fn dashboard_get(State(state): State<AppState>, headers: HeaderMap) -> Response {
    if let Err(r) = require_web_auth(&state, &headers) {
        return r;
    }
    let i18n = i18n_for(&state, &headers);
    let stats = state
        .store
        .dashboard_stats(state.cold_days)
        .unwrap_or_default();
    let budgets = state.store.harness_token_budgets().unwrap_or_default();
    let pinned = state.vault.pinned_global_skill_ids().unwrap_or_default();
    let recs = state
        .store
        .recommendations_excluding(state.cold_days, &pinned)
        .unwrap_or_default();
    let top = state.store.usage_summary().unwrap_or_default();
    let by_h = state.store.usage_by_harness().unwrap_or_default();
    let machines = state.store.list_machines().unwrap_or_default();
    html_resp(views::dashboard_page(
        &i18n, &stats, &budgets, &recs, &top, &by_h, &machines,
    ))
}

#[derive(Deserialize)]
struct CatalogQuery {
    #[serde(default)]
    q: String,
    #[serde(default)]
    kind: String,
    #[serde(default)]
    status: String,
    #[serde(default)]
    group: String,
}

async fn catalog_get(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(q): Query<CatalogQuery>,
) -> Response {
    if let Err(r) = require_web_auth(&state, &headers) {
        return r;
    }
    let i18n = i18n_for(&state, &headers);
    let groups = state.vault.list_groups().unwrap_or_default();
    let only_ids = if q.group.trim().is_empty() {
        None
    } else {
        groups
            .iter()
            .find(|g| g.id == q.group)
            .map(|g| g.members.clone())
    };
    let filter = ArtifactFilter {
        query: (!q.q.trim().is_empty()).then(|| q.q.trim().to_owned()),
        kind: q.kind.parse::<ArtifactKind>().ok(),
        delivery: match q.status.as_str() {
            "active" => Some(SkillDelivery::Native),
            "on_demand" => Some(SkillDelivery::OnDemand),
            _ => None,
        },
        enabled: match q.status.as_str() {
            "disabled" => Some(false),
            "active" | "on_demand" => Some(true),
            _ => None,
        },
        only_ids,
        ..Default::default()
    };
    let mut rows = state
        .store
        .list_artifacts(&filter, state.cold_days)
        .unwrap_or_default();
    if q.status == "cold" {
        rows.retain(|r| r.meta.enabled && r.is_cold);
    }
    html_resp(views::catalog_page(
        &i18n, &rows, &groups, &q.q, &q.kind, &q.status, &q.group,
    ))
}

async fn catalog_bulk(
    State(state): State<AppState>,
    headers: HeaderMap,
    raw: axum::body::Bytes,
) -> Response {
    if let Err(r) = require_web_auth(&state, &headers) {
        return r;
    }
    if let Err(r) = require_same_origin(&headers) {
        return r;
    }
    let pairs = form_urlencoded_parse(&raw);
    let mut action = String::new();
    let mut group_id = String::new();
    let mut ids = Vec::new();
    for (k, v) in pairs {
        match k.as_str() {
            "action" => action = v,
            "group_id" => group_id = v,
            "ids" => ids.push(v),
            _ => {}
        }
    }
    for entry in ids {
        let Some((ks, id)) = entry.split_once(':') else {
            continue;
        };
        let Ok(kind) = ks.parse::<ArtifactKind>() else {
            continue;
        };
        match action.as_str() {
            "on_demand" => {
                if let Ok(saved) = state.vault.set_artifact_delivery(
                    kind,
                    id,
                    SkillDelivery::OnDemand,
                    &state.machine_name,
                ) {
                    let _ = state.store.upsert_artifact_from_vault(&state.vault, &saved);
                }
            }
            "native" => {
                if let Ok(saved) = state.vault.set_artifact_delivery(
                    kind,
                    id,
                    SkillDelivery::Native,
                    &state.machine_name,
                ) {
                    let _ = state.store.upsert_artifact_from_vault(&state.vault, &saved);
                }
            }
            "disable" => {
                if let Ok(saved) =
                    state
                        .vault
                        .set_artifact_enabled(kind, id, false, &state.machine_name)
                {
                    let _ = state.store.upsert_artifact_from_vault(&state.vault, &saved);
                }
            }
            "enable" => {
                if let Ok(saved) =
                    state
                        .vault
                        .set_artifact_enabled(kind, id, true, &state.machine_name)
                {
                    let _ = state.store.upsert_artifact_from_vault(&state.vault, &saved);
                }
            }
            "add_group" if !group_id.is_empty() => {
                if let Ok(mut groups) = state.vault.list_groups()
                    && let Some(mut g) = groups.drain(..).find(|g| g.id == group_id)
                {
                    g.members.push(id.to_owned());
                    let _ = state
                        .vault
                        .upsert_group(g, &format!("bulk add to group {group_id}"));
                }
            }
            _ => {}
        }
    }
    Redirect::to(&safe_relative_referer(&headers)).into_response()
}

async fn catalog_check_updates(State(state): State<AppState>, headers: HeaderMap) -> Response {
    if let Err(r) = require_web_auth(&state, &headers) {
        return r;
    }
    if let Err(r) = require_same_origin(&headers) {
        return r;
    }
    if let Ok(artifacts) = state.vault.list_artifacts() {
        for m in artifacts {
            if matches!(m.origin, Origin::GitRepo { .. }) {
                let _ = check_upstream(&state.vault, &m).await;
            }
        }
        let _ = state.store.rebuild_from_vault(&state.vault);
    }
    Redirect::to("/catalog").into_response()
}

#[derive(Deserialize)]
struct NoticeQuery {
    notice: Option<String>,
}

async fn advisor_get(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(q): Query<NoticeQuery>,
) -> Response {
    if let Err(r) = require_web_auth(&state, &headers) {
        return r;
    }
    let i18n = i18n_for(&state, &headers);
    let pinned = state.vault.pinned_global_skill_ids().unwrap_or_default();
    let recs = state
        .store
        .recommendations_excluding(state.cold_days, &pinned)
        .unwrap_or_default();
    let stats = state
        .store
        .dashboard_stats(state.cold_days)
        .unwrap_or_default();
    html_resp(views::advisor_page(
        &i18n,
        &recs,
        &stats,
        q.notice.as_deref(),
    ))
}

async fn advisor_apply_unused(State(state): State<AppState>, headers: HeaderMap) -> Response {
    if let Err(r) = require_web_auth(&state, &headers) {
        return r;
    }
    if let Err(r) = require_same_origin(&headers) {
        return r;
    }
    let pinned = state.vault.pinned_global_skill_ids().unwrap_or_default();
    let recs = state
        .store
        .recommendations_excluding(state.cold_days, &pinned)
        .unwrap_or_default();
    let mut moved = 0usize;
    for r in recs {
        if r.action == RecommendationAction::SwitchOnDemand
            && r.use_count == 0
            && let Ok(saved) = state.vault.set_artifact_delivery(
                ArtifactKind::Skill,
                &r.skill_id,
                SkillDelivery::OnDemand,
                &state.machine_name,
            )
        {
            let _ = state.store.upsert_artifact_from_vault(&state.vault, &saved);
            moved += 1;
        }
    }
    let msg = match (i18n_for(&state, &headers).lang(), moved) {
        (Lang::PtBr, 1) => "1 skill movida para sob demanda.".to_owned(),
        (Lang::PtBr, _) => format!("{moved} skills movidas para sob demanda."),
        (Lang::En, 1) => "Moved 1 skill to on demand.".to_owned(),
        (Lang::En, _) => format!("Moved {moved} skills to on demand."),
    };
    Redirect::to(&format!("/advisor?notice={}", views::url_part(&msg))).into_response()
}

async fn groups_get(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(q): Query<NoticeQuery>,
) -> Response {
    if let Err(r) = require_web_auth(&state, &headers) {
        return r;
    }
    let i18n = i18n_for(&state, &headers);
    let groups = state.vault.list_groups().unwrap_or_default();
    let mut cols: Vec<String> = state
        .vault
        .list_artifacts()
        .unwrap_or_default()
        .into_iter()
        .filter(|m| m.kind == ArtifactKind::Skill)
        .map(|m| m.collection)
        .collect();
    cols.sort();
    cols.dedup();
    html_resp(views::groups_page(
        &i18n,
        &groups,
        &cols,
        q.notice.as_deref(),
    ))
}

#[derive(Deserialize)]
struct CreateGroupForm {
    name: String,
    #[serde(default)]
    description: String,
    #[serde(default)]
    from_collection: String,
}

async fn groups_create(
    State(state): State<AppState>,
    headers: HeaderMap,
    Form(form): Form<CreateGroupForm>,
) -> Response {
    if let Err(r) = require_web_auth(&state, &headers) {
        return r;
    }
    if let Err(r) = require_same_origin(&headers) {
        return r;
    }
    let id = slugify(&form.name);
    if id.is_empty() {
        return Redirect::to("/groups?notice=Invalid+group+name").into_response();
    }
    let members: Vec<String> = if form.from_collection.trim().is_empty() {
        Vec::new()
    } else {
        state
            .vault
            .list_artifacts()
            .unwrap_or_default()
            .into_iter()
            .filter(|m| m.kind == ArtifactKind::Skill && m.collection == form.from_collection)
            .map(|m| m.id)
            .collect()
    };
    let result = state.vault.upsert_group(
        SkillGroup {
            id: id.clone(),
            name: form.name.trim().to_owned(),
            description: form.description.trim().to_owned(),
            enabled: true,
            members,
            updated_at: now_rfc3339(),
        },
        &format!("create group {id}"),
    );
    if result.is_err() {
        return Redirect::to("/groups?notice=Group+save+failed").into_response();
    }
    Redirect::to("/groups?notice=Group+saved").into_response()
}

#[derive(Deserialize)]
struct ToggleForm {
    enabled: String,
}

async fn groups_toggle(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
    Form(form): Form<ToggleForm>,
) -> Response {
    if let Err(r) = require_web_auth(&state, &headers) {
        return r;
    }
    if let Err(r) = require_same_origin(&headers) {
        return r;
    }
    let en = form.enabled == "true";
    let _ = state
        .vault
        .apply_group_enabled(&id, en, &state.machine_name);
    let _ = state.store.rebuild_from_vault(&state.vault);
    Redirect::to("/groups?notice=Group+updated").into_response()
}

#[derive(Deserialize)]
struct DeliveryForm {
    delivery: String,
}

async fn groups_delivery(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
    Form(form): Form<DeliveryForm>,
) -> Response {
    if let Err(r) = require_web_auth(&state, &headers) {
        return r;
    }
    if let Err(r) = require_same_origin(&headers) {
        return r;
    }
    let mode = if form.delivery == "on_demand" {
        SkillDelivery::OnDemand
    } else {
        SkillDelivery::Native
    };
    let _ = state
        .vault
        .apply_group_delivery(&id, mode, &state.machine_name);
    let _ = state.store.rebuild_from_vault(&state.vault);
    Redirect::to("/groups?notice=Group+delivery+updated").into_response()
}

async fn groups_delete(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> Response {
    if let Err(r) = require_web_auth(&state, &headers) {
        return r;
    }
    if let Err(r) = require_same_origin(&headers) {
        return r;
    }
    let _ = state.vault.delete_group(&id, &format!("delete group {id}"));
    Redirect::to("/groups?notice=Group+deleted").into_response()
}

async fn projects_get(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(q): Query<NoticeQuery>,
) -> Response {
    if let Err(r) = require_web_auth(&state, &headers) {
        return r;
    }
    let i18n = i18n_for(&state, &headers);
    let projects = state.vault.list_projects().unwrap_or_default();
    let groups = state.vault.list_groups().unwrap_or_default();
    html_resp(views::projects_page(
        &i18n,
        &projects,
        &groups,
        q.notice.as_deref(),
    ))
}

// CLI profile IDs can contain uppercase letters, underscores or dots. Only
// normalize a new identifier. The editor submits an existing key unchanged.
fn profile_id(value: &str, profiles: &[ProjectProfile]) -> String {
    if profiles.iter().any(|p| p.id == value) {
        value.to_owned()
    } else {
        slugify(value)
    }
}

async fn projects_save(
    State(state): State<AppState>,
    headers: HeaderMap,
    raw: axum::body::Bytes,
) -> Response {
    if let Err(r) = require_web_auth(&state, &headers) {
        return r;
    }
    if let Err(r) = require_same_origin(&headers) {
        return r;
    }
    let pairs = form_urlencoded_parse(&raw);
    let mut id = String::new();
    let mut name = String::new();
    let mut description = String::new();
    let mut path_patterns = Vec::new();
    let mut groups = Vec::new();
    let mut enable_skills = Vec::new();
    let mut disable_skills = Vec::new();
    let mut sensitive = false;
    for (k, v) in pairs {
        match k.as_str() {
            "id" => id = v,
            "name" => name = v.trim().to_owned(),
            "description" => description = v.trim().to_owned(),
            "path_patterns" => path_patterns = split_csv(&v),
            "groups" => groups.push(v),
            "enable_skills" => enable_skills = split_csv(&v),
            "disable_skills" => disable_skills = split_csv(&v),
            "sensitive" => sensitive = v == "true" || v == "on",
            _ => {}
        }
    }
    let Ok(profiles) = state.vault.list_projects() else {
        return Redirect::to("/projects?notice=Project+save+failed").into_response();
    };
    let id = profile_id(&id, &profiles);
    if id.is_empty() {
        return Redirect::to("/projects?notice=Invalid+project+identifier").into_response();
    }
    let existing = profiles.into_iter().find(|p| p.id == id);
    let hashes = existing.map(|e| e.project_hashes).unwrap_or_default();
    let result = state.vault.upsert_project(
        ProjectProfile {
            id: id.clone(),
            name: if name.is_empty() { id.clone() } else { name },
            description,
            path_patterns,
            project_hashes: hashes,
            groups,
            enable_skills,
            disable_skills,
            sensitive,
            enabled: true,
            deleted: false,
            updated_at: now_rfc3339(),
        },
        &format!("upsert project {id}"),
    );
    if result.is_err() {
        return Redirect::to("/projects?notice=Project+save+failed").into_response();
    }
    Redirect::to("/projects?notice=Project+saved").into_response()
}

async fn projects_delete(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> Response {
    if let Err(r) = require_web_auth(&state, &headers) {
        return r;
    }
    if let Err(r) = require_same_origin(&headers) {
        return r;
    }
    let _ = state
        .vault
        .delete_project(&id, &format!("delete project {id}"));
    Redirect::to("/projects?notice=Project+deleted").into_response()
}

async fn judge_get(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(q): Query<NoticeQuery>,
) -> Response {
    if let Err(r) = require_web_auth(&state, &headers) {
        return r;
    }
    let i18n = i18n_for(&state, &headers);
    let cfg = state.vault.get_judge_config().unwrap_or_default();
    let has_key = has_api_key(&state.data_dir.join("judge-api-key"));
    let groups = state.vault.list_groups().unwrap_or_default();
    let discovered = state.store.list_discovered_models().unwrap_or_default();
    let jobs = state.store.list_judge_jobs(10).unwrap_or_default();
    let plans = state.store.list_judge_plans(15).unwrap_or_default();
    html_resp(views::judge_page(
        &i18n,
        &cfg,
        has_key,
        &groups,
        &discovered,
        &jobs,
        &plans,
        q.notice.as_deref(),
    ))
}

async fn judge_config_save(
    State(state): State<AppState>,
    headers: HeaderMap,
    raw: axum::body::Bytes,
) -> Response {
    if let Err(r) = require_web_auth(&state, &headers) {
        return r;
    }
    if let Err(r) = require_same_origin(&headers) {
        return r;
    }
    let pairs = form_urlencoded_parse(&raw);
    let mut cfg = state.vault.get_judge_config().unwrap_or_default();
    cfg.pinned_global_groups.clear();
    cfg.auto_detect_projects = false;
    cfg.allow_description_edits = false;
    for (k, v) in pairs {
        match k.as_str() {
            "backend" => {
                if let Ok(b) = v.parse::<JudgeBackend>() {
                    cfg.backend = b;
                }
            }
            "acp_harness" => cfg.acp_harness = v.trim().to_owned(),
            "acp_args" => cfg.acp_args = split_csv(&v),
            "http_base_url" => cfg.http_base_url = v.trim().to_owned(),
            "model" => cfg.model = v.trim().to_owned(),
            "fallback_models" => cfg.fallback_models = split_csv(&v),
            "prompt_mode" => {
                if let Ok(pm) = v.parse::<PromptJudgeMode>() {
                    cfg.prompt_mode = pm;
                }
            }
            "max_prompt_suggestions" => {
                if let Ok(n) = v.trim().parse::<usize>() {
                    cfg.max_prompt_suggestions = n.clamp(1, 8);
                }
            }
            "hybrid_timeout_ms" => {
                if let Ok(ms) = v.trim().parse::<u64>() {
                    cfg.hybrid_timeout_ms = ms.clamp(500, 10_000);
                }
            }
            "pinned_global_groups" => cfg.pinned_global_groups.push(v),
            "pinned_global_skills" => cfg.pinned_global_skills = split_csv(&v),
            "auto_detect_projects" => cfg.auto_detect_projects = v == "true" || v == "on",
            "allow_description_edits" => cfg.allow_description_edits = v == "true" || v == "on",
            _ => {}
        }
    }
    let _ = state.vault.save_judge_config(cfg, "update judge config");
    Redirect::to("/judge?notice=Judge+config+saved").into_response()
}

#[derive(Deserialize)]
struct ApiKeyForm {
    api_key: String,
}

async fn judge_api_key_save(
    State(state): State<AppState>,
    headers: HeaderMap,
    Form(form): Form<ApiKeyForm>,
) -> Response {
    if let Err(r) = require_web_auth(&state, &headers) {
        return r;
    }
    if let Err(r) = require_same_origin(&headers) {
        return r;
    }
    let key_path = state.data_dir.join("judge-api-key");
    let notice = match save_api_key(&key_path, &form.api_key) {
        Ok(()) => "API+key+saved+(0600)",
        Err(_) => "API+key+rejected",
    };
    Redirect::to(&format!("/judge?notice={notice}")).into_response()
}

async fn judge_run_curate(State(state): State<AppState>, headers: HeaderMap) -> Response {
    if let Err(r) = require_web_auth(&state, &headers) {
        return r;
    }
    if let Err(r) = require_same_origin(&headers) {
        return r;
    }
    let cfg = state.vault.get_judge_config().unwrap_or_default();
    let notice = match cfg.backend {
        JudgeBackend::Http => {
            match run_curate_judge(
                &state.vault,
                &state.store,
                &state.data_dir.join("judge-api-key"),
            )
            .await
            {
                Ok(_) => "Curate+plan+created",
                Err(_) => "HTTP+curate+failed",
            }
        }
        JudgeBackend::Acp => {
            let _ = state.store.enqueue_judge_job("curate", "{}");
            "Queued+curate+job+for+online+ACP+daemon"
        }
        JudgeBackend::Disabled => "Judge+backend+is+disabled",
    };
    Redirect::to(&format!("/judge?notice={notice}")).into_response()
}

async fn judge_run_models(State(state): State<AppState>, headers: HeaderMap) -> Response {
    if let Err(r) = require_web_auth(&state, &headers) {
        return r;
    }
    if let Err(r) = require_same_origin(&headers) {
        return r;
    }
    let cfg = state.vault.get_judge_config().unwrap_or_default();
    let notice = match cfg.backend {
        JudgeBackend::Http => {
            match fetch_http_models(&cfg, &state.data_dir.join("judge-api-key")).await {
                Ok(models) => {
                    let _ = state.store.save_discovered_models(&DiscoveredModels {
                        harness: "http".to_owned(),
                        machine_name: state.machine_name.clone(),
                        models,
                        updated_at: now_rfc3339(),
                    });
                    "Models+refreshed"
                }
                Err(_) => "HTTP+model+discovery+failed",
            }
        }
        JudgeBackend::Acp => {
            let _ = state.store.enqueue_judge_job("discover_models", "{}");
            "Queued+model+discovery+for+online+ACP+daemon"
        }
        JudgeBackend::Disabled => "Judge+backend+is+disabled",
    };
    Redirect::to(&format!("/judge?notice={notice}")).into_response()
}

async fn judge_plan_apply(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
    raw: axum::body::Bytes,
) -> Response {
    if let Err(r) = require_web_auth(&state, &headers) {
        return r;
    }
    if let Err(r) = require_same_origin(&headers) {
        return r;
    }
    let selected: Vec<usize> = form_urlencoded_parse(&raw)
        .into_iter()
        .filter(|(k, _)| k == "action_idx")
        .filter_map(|(_, v)| v.parse::<usize>().ok())
        .collect();
    let _ = apply_judge_plan(
        &state.vault,
        &state.store,
        &id,
        Some(&selected),
        &state.machine_name,
    );
    Redirect::to("/judge?notice=Plan+actions+applied").into_response()
}

async fn judge_plan_dismiss(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> Response {
    if let Err(r) = require_web_auth(&state, &headers) {
        return r;
    }
    if let Err(r) = require_same_origin(&headers) {
        return r;
    }
    if let Ok(Some(plan)) = state.store.get_judge_plan(&id) {
        let _ = state.store.update_judge_plan_status(
            &id,
            "dismissed",
            &plan.actions,
            plan.applied_at.as_deref(),
            plan.git_commit_before.as_deref(),
        );
    }
    Redirect::to("/judge?notice=Plan+dismissed").into_response()
}

async fn judge_plan_rollback(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> Response {
    if let Err(r) = require_web_auth(&state, &headers) {
        return r;
    }
    if let Err(r) = require_same_origin(&headers) {
        return r;
    }
    let notice = if let Ok(Some(plan)) = state.store.get_judge_plan(&id)
        && let Some(ref sha) = plan.git_commit_before
        && state
            .vault
            .rollback_to_commit(sha, &format!("rollback judge plan {id}"))
            .is_ok()
    {
        let _ = state.store.rebuild_from_vault(&state.vault);
        let _ = state
            .store
            .update_judge_plan_status(&id, "dismissed", &plan.actions, None, None);
        "Rolled+back+vault+to+pre-plan+commit"
    } else {
        "Rollback+unavailable"
    };
    Redirect::to(&format!("/judge?notice={notice}")).into_response()
}

fn split_csv(raw: &str) -> Vec<String> {
    raw.split(',')
        .map(|s| s.trim().to_owned())
        .filter(|s| !s.is_empty())
        .collect()
}

#[derive(Deserialize)]
struct FileQuery {
    file: Option<String>,
    saved: Option<String>,
}

async fn artifact_get(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((kind_s, id)): Path<(String, String)>,
    Query(q): Query<FileQuery>,
) -> Response {
    if let Err(r) = require_web_auth(&state, &headers) {
        return r;
    }
    let i18n = i18n_for(&state, &headers);
    let Ok(kind) = kind_s.parse::<ArtifactKind>() else {
        return (StatusCode::NOT_FOUND, "unknown kind").into_response();
    };
    let all = state
        .store
        .list_artifacts(
            &ArtifactFilter {
                kind: Some(kind),
                ..Default::default()
            },
            state.cold_days,
        )
        .unwrap_or_default();
    let Some(row) = all.into_iter().find(|r| r.meta.id == id) else {
        return (StatusCode::NOT_FOUND, "artifact not found").into_response();
    };
    let groups = state.vault.list_groups().unwrap_or_default();
    let files = state.vault.list_bundle_files(kind, &id).unwrap_or_default();
    let active_file = q
        .file
        .filter(|f| files.contains(f))
        .or_else(|| files.iter().find(|f| *f == "SKILL.md").cloned())
        .or_else(|| files.first().cloned())
        .unwrap_or_else(|| "SKILL.md".to_owned());
    let content = state
        .vault
        .read_bundle_file(kind, &id, &active_file)
        .unwrap_or_default();
    let history = state
        .vault
        .git_history(Some((kind, &id)), 20)
        .unwrap_or_default();
    let notice = q.saved.as_deref().map(|_| i18n.t("label-editor-saved"));
    html_resp(views::editor_page(
        &i18n,
        &row,
        &groups,
        &files,
        &active_file,
        &content,
        &history,
        notice.as_deref(),
    ))
}

#[derive(Deserialize)]
struct SaveFileForm {
    file: String,
    content: String,
}

async fn artifact_save(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((kind_s, id)): Path<(String, String)>,
    Form(form): Form<SaveFileForm>,
) -> Response {
    if let Err(r) = require_web_auth(&state, &headers) {
        return r;
    }
    if let Err(r) = require_same_origin(&headers) {
        return r;
    }
    let Ok(kind) = kind_s.parse::<ArtifactKind>() else {
        return StatusCode::BAD_REQUEST.into_response();
    };
    let Ok(meta) =
        state
            .vault
            .save_bundle_file(kind, &id, &form.file, &form.content, &state.machine_name)
    else {
        return (
            StatusCode::INTERNAL_SERVER_ERROR,
            views::tr(
                i18n_for(&state, &headers).lang(),
                "Could not confirm the save. Go back to the editor and try again.",
                "Não foi possível confirmar a gravação. Volte ao editor e tente novamente.",
            ),
        )
            .into_response();
    };
    let _ = state.store.upsert_artifact_from_vault(&state.vault, &meta);
    Redirect::to(&format!(
        "/artifact/{kind_s}/{}?file={}&saved=1",
        views::url_part(&id),
        views::url_part(&form.file)
    ))
    .into_response()
}

#[derive(Deserialize)]
struct NewFileForm {
    file: String,
}

async fn artifact_new_file(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((kind_s, id)): Path<(String, String)>,
    Form(form): Form<NewFileForm>,
) -> Response {
    if let Err(r) = require_web_auth(&state, &headers) {
        return r;
    }
    if let Err(r) = require_same_origin(&headers) {
        return r;
    }
    let Ok(kind) = kind_s.parse::<ArtifactKind>() else {
        return StatusCode::BAD_REQUEST.into_response();
    };
    if let Ok(meta) = state
        .vault
        .save_bundle_file(kind, &id, &form.file, "", &state.machine_name)
    {
        let _ = state.store.upsert_artifact_from_vault(&state.vault, &meta);
    }
    Redirect::to(&format!(
        "/artifact/{kind_s}/{}?file={}",
        views::url_part(&id),
        views::url_part(&form.file)
    ))
    .into_response()
}

#[derive(Deserialize)]
struct RollbackForm {
    commit: String,
}

async fn artifact_rollback(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((kind_s, id)): Path<(String, String)>,
    Form(form): Form<RollbackForm>,
) -> Response {
    if let Err(r) = require_web_auth(&state, &headers) {
        return r;
    }
    if let Err(r) = require_same_origin(&headers) {
        return r;
    }
    let Ok(kind) = kind_s.parse::<ArtifactKind>() else {
        return StatusCode::BAD_REQUEST.into_response();
    };
    if let Ok(meta) = state
        .vault
        .rollback_artifact(kind, &id, &form.commit, &state.machine_name)
    {
        let _ = state.store.upsert_artifact_from_vault(&state.vault, &meta);
    }
    Redirect::to(&format!(
        "/artifact/{kind_s}/{}?saved=1",
        views::url_part(&id)
    ))
    .into_response()
}

async fn artifact_delivery(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((kind_s, id)): Path<(String, String)>,
    Form(form): Form<DeliveryForm>,
) -> Response {
    if let Err(r) = require_web_auth(&state, &headers) {
        return r;
    }
    if let Err(r) = require_same_origin(&headers) {
        return r;
    }
    let Ok(kind) = kind_s.parse::<ArtifactKind>() else {
        return StatusCode::BAD_REQUEST.into_response();
    };
    let mode = if form.delivery == "on_demand" {
        SkillDelivery::OnDemand
    } else {
        SkillDelivery::Native
    };
    if let Ok(saved) = state
        .vault
        .set_artifact_delivery(kind, &id, mode, &state.machine_name)
    {
        let _ = state.store.upsert_artifact_from_vault(&state.vault, &saved);
    }
    Redirect::to(&safe_relative_referer(&headers)).into_response()
}

async fn artifact_toggle(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((kind_s, id)): Path<(String, String)>,
    Form(form): Form<ToggleForm>,
) -> Response {
    if let Err(r) = require_web_auth(&state, &headers) {
        return r;
    }
    if let Err(r) = require_same_origin(&headers) {
        return r;
    }
    let Ok(kind) = kind_s.parse::<ArtifactKind>() else {
        return StatusCode::BAD_REQUEST.into_response();
    };
    let en = form.enabled == "true";
    if let Ok(saved) = state
        .vault
        .set_artifact_enabled(kind, &id, en, &state.machine_name)
    {
        let _ = state.store.upsert_artifact_from_vault(&state.vault, &saved);
    }
    Redirect::to(&safe_relative_referer(&headers)).into_response()
}

async fn artifact_remove(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((kind_s, id)): Path<(String, String)>,
) -> Response {
    if let Err(r) = require_web_auth(&state, &headers) {
        return r;
    }
    if let Err(r) = require_same_origin(&headers) {
        return r;
    }
    let Ok(kind) = kind_s.parse::<ArtifactKind>() else {
        return StatusCode::BAD_REQUEST.into_response();
    };
    if state
        .vault
        .remove_artifact(kind, &id, "removed via web ui")
        .is_ok()
    {
        let _ = state.store.rebuild_from_vault(&state.vault);
    }
    Redirect::to("/catalog").into_response()
}

async fn artifact_meta_save(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((kind_s, id)): Path<(String, String)>,
    raw: axum::body::Bytes,
) -> Response {
    if let Err(r) = require_web_auth(&state, &headers) {
        return r;
    }
    if let Err(r) = require_same_origin(&headers) {
        return r;
    }
    let Ok(kind) = kind_s.parse::<ArtifactKind>() else {
        return StatusCode::BAD_REQUEST.into_response();
    };
    let Ok(mut meta) = state.vault.load_meta(kind, &id) else {
        return StatusCode::NOT_FOUND.into_response();
    };
    let mut clients = Vec::new();
    let mut selected_groups = Vec::new();
    let pairs = form_urlencoded_parse(&raw);
    for (k, v) in pairs {
        match k.as_str() {
            "collection" if !v.trim().is_empty() => meta.collection = v.trim().to_owned(),
            "delivery" => {
                meta.delivery = if v == "on_demand" {
                    SkillDelivery::OnDemand
                } else {
                    SkillDelivery::Native
                };
            }
            "visibility" => {
                meta.visibility = match v.as_str() {
                    "public" => Visibility::Public,
                    "team" => Visibility::Team,
                    _ => Visibility::Private,
                };
            }
            "license" => {
                meta.license = (!v.trim().is_empty()).then(|| v.trim().to_owned());
            }
            "clients" => {
                if let Ok(h) = v.parse::<HarnessId>() {
                    clients.push(h);
                }
            }
            "groups" => selected_groups.push(v),
            _ => {}
        }
    }
    meta.clients = if clients.len() == HarnessId::ALL.len() || clients.is_empty() {
        None
    } else {
        Some(clients)
    };
    meta.base_revision = meta.revision;
    meta.revision += 1;
    meta.updated_at = now_rfc3339();
    meta.updated_by_machine = state.machine_name.clone();
    if let Ok(saved) = state
        .vault
        .save_meta(meta, &format!("update meta {kind}:{id}"))
    {
        let _ = state.store.upsert_artifact_from_vault(&state.vault, &saved);
    }
    // Sync group membership checkboxes.
    if let Ok(all_groups) = state.vault.list_groups() {
        for mut g in all_groups {
            let should_have = selected_groups.contains(&g.id);
            let has = g.members.contains(&id);
            if should_have && !has {
                g.members.push(id.clone());
                let _ = state.vault.upsert_group(g, &format!("assign {id}"));
            } else if !should_have && has {
                g.members.retain(|m| m != &id);
                let _ = state.vault.upsert_group(g, &format!("unassign {id}"));
            }
        }
    }
    Redirect::to(&format!(
        "/artifact/{kind_s}/{}?saved=1",
        views::url_part(&id)
    ))
    .into_response()
}

fn form_urlencoded_parse(raw: &[u8]) -> Vec<(String, String)> {
    let text = String::from_utf8_lossy(raw);
    text.split('&')
        .filter(|p| !p.is_empty())
        .map(|pair| {
            let (k, v) = pair.split_once('=').unwrap_or((pair, ""));
            (percent_decode(k), percent_decode(v))
        })
        .collect()
}

fn percent_decode(input: &str) -> String {
    let mut bytes = Vec::with_capacity(input.len());
    let b = input.as_bytes();
    let mut i = 0;
    while i < b.len() {
        match b[i] {
            b'+' => {
                bytes.push(b' ');
                i += 1;
            }
            b'%' if i + 2 < b.len() => {
                if let (Some(h), Some(l)) = (hex_val(b[i + 1]), hex_val(b[i + 2])) {
                    bytes.push((h << 4) | l);
                    i += 3;
                } else {
                    bytes.push(b[i]);
                    i += 1;
                }
            }
            c => {
                bytes.push(c);
                i += 1;
            }
        }
    }
    String::from_utf8_lossy(&bytes).into_owned()
}

const fn hex_val(c: u8) -> Option<u8> {
    match c {
        b'0'..=b'9' => Some(c - b'0'),
        b'a'..=b'f' => Some(c - b'a' + 10),
        b'A'..=b'F' => Some(c - b'A' + 10),
        _ => None,
    }
}

fn slugify(raw: &str) -> String {
    let mut out = String::new();
    let mut dash = false;
    for c in raw.trim().chars() {
        if c.is_ascii_alphanumeric() {
            out.push(c.to_ascii_lowercase());
            dash = false;
        } else if !dash && !out.is_empty() {
            out.push('-');
            dash = true;
        }
    }
    out.trim_matches('-').to_owned()
}

async fn import_get(State(state): State<AppState>, headers: HeaderMap) -> Response {
    if let Err(r) = require_web_auth(&state, &headers) {
        return r;
    }
    let i18n = i18n_for(&state, &headers);
    html_resp(views::import_page(&i18n, None))
}

#[derive(Deserialize)]
struct ImportGithubForm {
    url: String,
    collection: String,
}

async fn import_github_post(
    State(state): State<AppState>,
    headers: HeaderMap,
    Form(form): Form<ImportGithubForm>,
) -> Response {
    if let Err(r) = require_web_auth(&state, &headers) {
        return r;
    }
    if let Err(r) = require_same_origin(&headers) {
        return r;
    }
    let l = i18n_for(&state, &headers).lang();
    let msg = match GitHubSpec::parse(&form.url) {
        Ok(spec) => match import_github_repo(
            &state.vault,
            &spec,
            &form.collection,
            Visibility::Private,
            None,
            &state.machine_name,
            None,
        )
        .await
        {
            Ok(list) => {
                for m in &list {
                    let _ = state.store.upsert_artifact_from_vault(&state.vault, m);
                }
                format!(
                    "{} {}",
                    views::tr(l, "Skills imported", "Skills importadas"),
                    list.len()
                )
            }
            Err(e) => format!(
                "{} {e}",
                views::tr(l, "Import failed.", "Falha ao importar.")
            ),
        },
        Err(e) => format!("{} {e}", views::tr(l, "Invalid URL.", "URL inválida.")),
    };
    html_resp(views::import_page(&I18n::new(l), Some(&msg)))
}

#[derive(Deserialize)]
struct NewArtifactForm {
    id: String,
    kind: String,
    collection: String,
    description: String,
}

async fn import_new_post(
    State(state): State<AppState>,
    headers: HeaderMap,
    Form(form): Form<NewArtifactForm>,
) -> Response {
    if let Err(r) = require_web_auth(&state, &headers) {
        return r;
    }
    if let Err(r) = require_same_origin(&headers) {
        return r;
    }
    let kind = form
        .kind
        .parse::<ArtifactKind>()
        .unwrap_or(ArtifactKind::Skill);
    let id = slugify(&form.id);
    let filename = if kind == ArtifactKind::Skill {
        "SKILL.md"
    } else {
        "content.md"
    };
    let body = format!(
        "---\nname: {id}\ndescription: \"{}\"\n---\n\n# {id}\n\nDescribe when to use this artifact and the steps to follow.\n",
        form.description.replace('"', "\\\"")
    );
    let meta = ArtifactMeta {
        id: id.clone(),
        kind,
        name: id.clone(),
        description: form.description,
        collection: form.collection,
        tags: Vec::new(),
        clients: None,
        os: None,
        delivery: SkillDelivery::Native,
        enabled: true,
        visibility: Visibility::Private,
        license: None,
        origin: Origin::Local,
        destination: None,
        gate_scope: None,
        legal_gate: false,
        windows_source: None,
        windows_launcher: None,
        installed_key: None,
        omp_group: None,
        content_hash: String::new(),
        revision: 1,
        base_revision: 0,
        updated_at: now_rfc3339(),
        updated_by_machine: state.machine_name.clone(),
    };
    let files = BTreeMap::from([(filename.to_owned(), (body.into_bytes(), false))]);
    let Ok(saved) = state
        .vault
        .write_artifact_files(meta, &files, &format!("create {kind}:{id}"))
    else {
        let i = i18n_for(&state, &headers);
        return html_resp(views::import_page(
            &i,
            Some("Creation failed. Check the identifier and try again."),
        ));
    };
    let _ = state.store.upsert_artifact_from_vault(&state.vault, &saved);
    Redirect::to(&format!(
        "/artifact/{}/{}",
        kind.as_str(),
        views::url_part(&id)
    ))
    .into_response()
}

async fn conflicts_get(State(state): State<AppState>, headers: HeaderMap) -> Response {
    if let Err(r) = require_web_auth(&state, &headers) {
        return r;
    }
    let i18n = i18n_for(&state, &headers);
    let conflicts = state.store.list_conflicts(true).unwrap_or_default();
    html_resp(views::conflicts_page(&i18n, &conflicts))
}

#[derive(Deserialize)]
struct ResolveForm {
    resolution: String,
}

async fn conflicts_resolve(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
    Form(form): Form<ResolveForm>,
) -> Response {
    if let Err(r) = require_web_auth(&state, &headers) {
        return r;
    }
    if let Err(r) = require_same_origin(&headers) {
        return r;
    }
    let _ = resolve_conflict(
        &state.vault,
        &state.store,
        &id,
        &form.resolution,
        &state.machine_name,
    );
    Redirect::to("/conflicts").into_response()
}

async fn receipts(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(report): Json<sm_store::store::Receipts>,
) -> Result<Response, Response> {
    require_api_auth(&state, &headers)?;
    let accepted = state
        .store
        .record_receipts(&report)
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR.into_response())?;
    Ok(Json(json!({"accepted":accepted})).into_response())
}

async fn sync_log(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(q): Query<BTreeMap<String, String>>,
) -> Result<Response, Response> {
    require_web_auth(&state, &headers)?;
    let filter = q.get("skill").map(String::as_str).unwrap_or("").trim();
    let offset = q.get("offset").and_then(|v| v.parse().ok()).unwrap_or(0);
    let log = state
        .store
        .delivery_log(filter, offset)
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR.into_response())?;
    Ok(html_resp(views::delivery_page(
        &i18n_for(&state, &headers),
        &log,
        filter,
        offset,
    )))
}

async fn machines_get(State(state): State<AppState>, headers: HeaderMap) -> Response {
    if let Err(r) = recovery::admin(&state, &headers) {
        return r;
    }
    let i18n = i18n_for(&state, &headers);
    let machines = state.store.list_machines().unwrap_or_default();
    let tokens = state.store.list_tokens().unwrap_or_default();
    html_resp(views::machines_page(&i18n, &machines, &tokens, None))
}

#[derive(Deserialize)]
struct CreateTokenForm {
    label: String,
    role: String,
}

async fn machines_create_token(
    State(state): State<AppState>,
    headers: HeaderMap,
    Form(form): Form<CreateTokenForm>,
) -> Response {
    if let Err(r) = recovery::admin(&state, &headers) {
        return r;
    }
    if let Err(r) = require_same_origin(&headers) {
        return r;
    }
    let i18n = i18n_for(&state, &headers);
    let minted = state
        .store
        .create_token(form.label.trim(), form.role.trim())
        .ok()
        .map(|(_, tok)| tok);
    let machines = state.store.list_machines().unwrap_or_default();
    let tokens = state.store.list_tokens().unwrap_or_default();
    html_resp(views::machines_page(
        &i18n,
        &machines,
        &tokens,
        minted.as_deref(),
    ))
}

async fn machines_revoke_token(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> Response {
    if let Err(r) = recovery::admin(&state, &headers) {
        return r;
    }
    if let Err(r) = require_same_origin(&headers) {
        return r;
    }
    let _ = state.store.revoke_token(&id);
    Redirect::to("/machines").into_response()
}

async fn telemetry_get(State(state): State<AppState>, headers: HeaderMap) -> Response {
    if let Err(r) = require_web_auth(&state, &headers) {
        return r;
    }
    let i18n = i18n_for(&state, &headers);
    let sum = state.store.outcome_summary(90).unwrap_or_default();
    html_resp(views::telemetry_page(&i18n, &sum))
}

// --- JSON API Endpoints ---

async fn api_manifest(State(state): State<AppState>, headers: HeaderMap) -> Response {
    if let Err(r) = require_api_auth(&state, &headers) {
        return r;
    }
    match build_manifest(&state.vault) {
        Ok(m) => Json(m).into_response(),
        Err(e) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({"error": e.to_string()})),
        )
            .into_response(),
    }
}

async fn api_push(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(req): Json<PushRequest>,
) -> Response {
    if let Err(r) = require_api_auth(&state, &headers) {
        return r;
    }
    match apply_server_push(&state.vault, &state.store, &req) {
        Ok(r) => Json(r).into_response(),
        Err(e) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({"error": e.to_string()})),
        )
            .into_response(),
    }
}

async fn api_pull(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(req): Json<PullRequest>,
) -> Response {
    if let Err(r) = require_api_auth(&state, &headers) {
        return r;
    }
    let mut bundles = Vec::new();
    for key in req.keys {
        if let Ok(meta) = state.vault.load_meta(key.kind, &key.id)
            && let Ok(payload_b64) = state.vault.pack_artifact_b64(key.kind, &key.id)
        {
            bundles.push(PushBundle { meta, payload_b64 });
        }
    }
    let manifest = state.vault.load_manifest().unwrap_or_default();
    let judge = (!manifest.judge.updated_at.is_empty()).then_some(manifest.judge);
    Json(PullResponse {
        bundles,
        tombstones: manifest.tombstones,
        groups: manifest.groups,
        projects: manifest.projects,
        judge,
    })
    .into_response()
}

async fn api_events_batch(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(req): Json<EventsBatchRequest>,
) -> Response {
    if let Err(r) = require_api_auth(&state, &headers) {
        return r;
    }
    match state.store.record_usage_batch(&req.events) {
        Ok(inserted) => Json(json!({ "inserted": inserted })).into_response(),
        Err(e) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({"error": e.to_string()})),
        )
            .into_response(),
    }
}

async fn api_reset_backfill(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(q): Query<BTreeMap<String, String>>,
) -> Response {
    if let Err(r) = require_api_auth(&state, &headers) {
        return r;
    }
    let machine_id = q
        .get("machine_id")
        .filter(|s| !s.is_empty())
        .map(String::as_str);
    match state.store.clear_backfill_events(machine_id) {
        Ok(deleted) => Json(json!({ "deleted": deleted })).into_response(),
        Err(e) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({"error": e.to_string()})),
        )
            .into_response(),
    }
}

async fn api_outcomes_batch(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(req): Json<OutcomesBatchRequest>,
) -> Response {
    if let Err(r) = require_api_auth(&state, &headers) {
        return r;
    }
    let o = state.store.record_outcome_batch(&req.outcomes).unwrap_or(0);
    let e = state
        .store
        .record_experiment_batch(&req.experiments)
        .unwrap_or(0);
    Json(json!({ "outcomes_inserted": o, "experiments_inserted": e })).into_response()
}

async fn api_heartbeat(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(mut info): Json<MachineInfo>,
) -> Response {
    if let Err(r) = require_api_auth(&state, &headers) {
        return r;
    }
    info.last_seen_at = now_rfc3339();
    match state.store.upsert_machine(&info) {
        Ok(()) => Json(json!({ "ok": true })).into_response(),
        Err(e) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({"error": e.to_string()})),
        )
            .into_response(),
    }
}

async fn api_machines(State(state): State<AppState>, headers: HeaderMap) -> Response {
    if let Err(r) = require_api_auth(&state, &headers) {
        return r;
    }
    Json(state.store.list_machines().unwrap_or_default()).into_response()
}

async fn api_usage(State(state): State<AppState>, headers: HeaderMap) -> Response {
    if let Err(r) = require_api_auth(&state, &headers) {
        return r;
    }
    Json(json!({
        "stats": state.store.dashboard_stats(state.cold_days).unwrap_or_default(),
        "skills": state.store.usage_summary().unwrap_or_default(),
        "by_harness": state.store.usage_by_harness().unwrap_or_default(),
        "budgets": state.store.harness_token_budgets().unwrap_or_default(),
    }))
    .into_response()
}

async fn api_catalog(State(state): State<AppState>, headers: HeaderMap) -> Response {
    if let Err(r) = require_api_auth(&state, &headers) {
        return r;
    }
    let rows = state
        .store
        .list_artifacts(&ArtifactFilter::default(), state.cold_days)
        .unwrap_or_default();
    Json(rows).into_response()
}

async fn api_advisor(State(state): State<AppState>, headers: HeaderMap) -> Response {
    if let Err(r) = require_api_auth(&state, &headers) {
        return r;
    }
    let pinned = state.vault.pinned_global_skill_ids().unwrap_or_default();
    Json(
        state
            .store
            .recommendations_excluding(state.cold_days, &pinned)
            .unwrap_or_default(),
    )
    .into_response()
}

async fn api_groups(State(state): State<AppState>, headers: HeaderMap) -> Response {
    if let Err(r) = require_api_auth(&state, &headers) {
        return r;
    }
    Json(state.vault.list_groups().unwrap_or_default()).into_response()
}

async fn api_projects(State(state): State<AppState>, headers: HeaderMap) -> Response {
    if let Err(r) = require_api_auth(&state, &headers) {
        return r;
    }
    Json(state.vault.list_projects().unwrap_or_default()).into_response()
}

async fn api_judge_config(State(state): State<AppState>, headers: HeaderMap) -> Response {
    if let Err(r) = require_api_auth(&state, &headers) {
        return r;
    }
    let cfg = state.vault.get_judge_config().unwrap_or_default();
    let key_status = if has_api_key(&state.data_dir.join("judge-api-key")) {
        "configured"
    } else {
        "not_set"
    };
    Json(json!({ "config": cfg, "api_key": key_status })).into_response()
}

async fn api_judge_plans(State(state): State<AppState>, headers: HeaderMap) -> Response {
    if let Err(r) = require_api_auth(&state, &headers) {
        return r;
    }
    Json(state.store.list_judge_plans(25).unwrap_or_default()).into_response()
}

async fn api_judge_jobs(State(state): State<AppState>, headers: HeaderMap) -> Response {
    if let Err(r) = require_api_auth(&state, &headers) {
        return r;
    }
    Json(state.store.list_judge_jobs(25).unwrap_or_default()).into_response()
}

#[derive(Deserialize)]
struct EnqueueJobReq {
    job_type: String,
    #[serde(default)]
    payload: Value,
}

async fn api_judge_jobs_enqueue(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(req): Json<EnqueueJobReq>,
) -> Response {
    if let Err(r) = require_api_auth(&state, &headers) {
        return r;
    }
    let payload_json = if req.payload.is_null() {
        "{}".to_owned()
    } else {
        serde_json::to_string(&req.payload).unwrap_or_else(|_| "{}".to_owned())
    };
    match state.store.enqueue_judge_job(&req.job_type, &payload_json) {
        Ok(job) => Json(job).into_response(),
        Err(e) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({"error": e.to_string()})),
        )
            .into_response(),
    }
}

#[derive(Deserialize)]
struct ClaimJobReq {
    machine_name: String,
}

async fn api_judge_jobs_claim(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(req): Json<ClaimJobReq>,
) -> Response {
    if let Err(r) = require_api_auth(&state, &headers) {
        return r;
    }
    match state.store.claim_next_judge_job(req.machine_name.trim()) {
        Ok(job) => Json(json!({ "job": job })).into_response(),
        Err(e) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({"error": e.to_string()})),
        )
            .into_response(),
    }
}

#[derive(Deserialize)]
struct CompleteJobReq {
    plan: Option<JudgePlan>,
}

async fn api_judge_jobs_complete(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
    Json(req): Json<CompleteJobReq>,
) -> Response {
    if let Err(r) = require_api_auth(&state, &headers) {
        return r;
    }
    let plan_id = if let Some(ref plan) = req.plan {
        let _ = state.store.save_judge_plan(plan);
        Some(plan.id.as_str())
    } else {
        None
    };
    match state.store.complete_judge_job(&id, plan_id) {
        Ok(()) => Json(json!({ "ok": true })).into_response(),
        Err(e) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({"error": e.to_string()})),
        )
            .into_response(),
    }
}

#[derive(Deserialize)]
struct FailJobReq {
    error: String,
}

async fn api_judge_jobs_fail(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
    Json(req): Json<FailJobReq>,
) -> Response {
    if let Err(r) = require_api_auth(&state, &headers) {
        return r;
    }
    match state.store.fail_judge_job(&id, &req.error) {
        Ok(()) => Json(json!({ "ok": true })).into_response(),
        Err(e) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({"error": e.to_string()})),
        )
            .into_response(),
    }
}

async fn api_judge_models(State(state): State<AppState>, headers: HeaderMap) -> Response {
    if let Err(r) = require_api_auth(&state, &headers) {
        return r;
    }
    Json(state.store.list_discovered_models().unwrap_or_default()).into_response()
}

async fn api_judge_models_report(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(entry): Json<DiscoveredModels>,
) -> Response {
    if let Err(r) = require_api_auth(&state, &headers) {
        return r;
    }
    match state.store.save_discovered_models(&entry) {
        Ok(()) => Json(json!({ "ok": true })).into_response(),
        Err(e) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({"error": e.to_string()})),
        )
            .into_response(),
    }
}

async fn api_conflicts(State(state): State<AppState>, headers: HeaderMap) -> Response {
    if let Err(r) = require_api_auth(&state, &headers) {
        return r;
    }
    Json(state.store.list_conflicts(true).unwrap_or_default()).into_response()
}

#[derive(Deserialize)]
struct PreviewRequest {
    content: String,
}

async fn api_preview(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(req): Json<PreviewRequest>,
) -> Response {
    if let Err(r) = require_api_auth(&state, &headers) {
        return r;
    }
    Json(json!({ "html": views::render_markdown(&req.content) })).into_response()
}

async fn mcp_http_post(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(msg): Json<Value>,
) -> Response {
    if let Err(r) = require_api_auth(&state, &headers) {
        return r;
    }
    match state.mcp.handle_message(&msg, &state.home_dir).await {
        Some(resp) => Json(resp).into_response(),
        None => StatusCode::ACCEPTED.into_response(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::body::Body;
    use http::Request;
    use tempfile::TempDir;
    use tower::ServiceExt;

    #[test]
    fn edits_preserve_cli_project_identifiers() {
        let profile: ProjectProfile = serde_json::from_value(json!({
            "id": "My_App.v2", "name": "Project", "project_hashes": ["test"]
        }))
        .unwrap();
        assert_eq!(profile_id("My_App.v2", &[profile]), "My_App.v2");
        assert_eq!(profile_id("New App", &[]), "new-app");
    }

    fn web_fixture(dir: &TempDir) -> (AppState, String) {
        let vault = Vault::open_or_init(dir.path().join("vault")).unwrap();
        vault.ensure_builtin_skill().unwrap();
        let store = Store::open_in_memory().unwrap();
        store.rebuild_from_vault(&vault).unwrap();
        let (_, token) = store.create_token("harness", "admin").unwrap();

        let state = AppState {
            mcp: Arc::new(McpServer::new(
                vault.clone(),
                store.clone(),
                "m1".to_owned(),
                "srv".to_owned(),
            )),
            vault,
            store,
            machine_name: "srv".to_owned(),
            machine_id: "m1".to_owned(),
            home_dir: dir.path().to_path_buf(),
            data_dir: dir.path().to_path_buf(),
            cold_days: 30,
            enable_mcp: true,
            default_lang: Lang::En,
        };
        (state, token)
    }

    #[tokio::test]
    async fn changing_language_returns_to_a_readable_page() {
        for (from, expected) in [
            ("/machines/tokens", "/machines"),
            ("/import/github", "/import"),
            ("/import/new", "/import"),
            ("/catalog?group=design", "/catalog?group=design"),
        ] {
            let mut headers = HeaderMap::new();
            headers.insert(
                header::REFERER,
                format!("http://localhost{from}").parse().unwrap(),
            );
            let resp = set_lang(Path("en".to_owned()), headers).await;
            assert_eq!(resp.headers()[header::LOCATION], expected);
        }
    }

    #[tokio::test]
    async fn failed_writes_do_not_report_a_successful_save() {
        let dir = TempDir::new().unwrap();
        let (state, token) = web_fixture(&dir);
        let app = build_router(state);
        for (path, body, notice) in [
            (
                "/groups/create",
                "name=---",
                Some("/groups?notice=Invalid+group+name"),
            ),
            (
                "/projects/save",
                "id=---",
                Some("/projects?notice=Invalid+project+identifier"),
            ),
            (
                "/artifact/skill/absent/save",
                "file=SKILL.md&content=sample",
                None,
            ),
        ] {
            let request = Request::post(path)
                .header(header::AUTHORIZATION, format!("Bearer {token}"))
                .header(header::CONTENT_TYPE, "application/x-www-form-urlencoded")
                .body(Body::from(body))
                .unwrap();
            let resp = app.clone().oneshot(request).await.unwrap();
            if let Some(target) = notice {
                assert_eq!(resp.headers()[header::LOCATION], target);
            } else {
                assert_eq!(resp.status(), StatusCode::INTERNAL_SERVER_ERROR);
                assert!(!resp.headers().contains_key(header::LOCATION));
            }
        }
    }

    #[tokio::test]
    async fn web_auth_gate_and_new_routes_render_both_locales() {
        let dir = TempDir::new().unwrap();
        let (state, token) = web_fixture(&dir);
        let (_, client) = state.store.create_token("machine", "client").unwrap();
        let app = build_router(state);

        for (uri, method, body) in [
            ("/machines", "GET", ""),
            ("/machines/recovery", "GET", ""),
            ("/machines/tokens", "POST", "role=admin&label=web"),
            ("/machines/tokens/any/revoke", "POST", ""),
        ] {
            let resp = app
                .clone()
                .oneshot(
                    Request::builder()
                        .uri(uri)
                        .method(method)
                        .header(header::AUTHORIZATION, format!("Bearer {client}"))
                        .header(header::CONTENT_TYPE, "application/x-www-form-urlencoded")
                        .body(Body::from(body))
                        .unwrap(),
                )
                .await
                .unwrap();
            assert_eq!(resp.status(), StatusCode::FORBIDDEN);
        }
        for uri in [
            "/recover",
            "/machines/recovery",
            "/machines/recovery/confirm",
        ] {
            for (body, status) in [
                (
                    "token=x&key=x&code=000000".to_owned(),
                    StatusCode::FORBIDDEN,
                ),
                ("x".repeat(2049), StatusCode::PAYLOAD_TOO_LARGE),
            ] {
                let resp = app
                    .clone()
                    .oneshot(
                        Request::builder()
                            .uri(uri)
                            .method("POST")
                            .header(header::AUTHORIZATION, format!("Bearer {token}"))
                            .header("sec-fetch-site", "cross-site")
                            .header(header::CONTENT_TYPE, "application/x-www-form-urlencoded")
                            .body(Body::from(body))
                            .unwrap(),
                    )
                    .await
                    .unwrap();
                assert_eq!(resp.status(), status);
            }
        }
        let public = app
            .clone()
            .oneshot(
                Request::builder()
                    .uri("/recover")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(public.status(), StatusCode::OK);
        assert_eq!(public.headers()[header::CACHE_CONTROL], "private, no-store");

        for lang_hdr in ["pt-BR", "en-US"] {
            for uri in [
                "/",
                "/catalog",
                "/advisor",
                "/login",
                "/recover",
                "/import",
                "/conflicts",
                "/groups",
                "/projects",
                "/judge",
                "/artifact/skill/skill-meister",
                "/machines",
                "/machines/recovery",
                "/sync-log",
                "/telemetry",
                "/api/v1/projects",
                "/api/v1/judge/config",
                "/api/v1/judge/plans",
                "/api/v1/judge/jobs",
                "/api/v1/judge/models",
            ] {
                let resp = app
                    .clone()
                    .oneshot(
                        Request::builder()
                            .uri(uri)
                            .header(header::AUTHORIZATION, format!("Bearer {token}"))
                            .header(header::ACCEPT_LANGUAGE, lang_hdr)
                            .body(Body::empty())
                            .unwrap(),
                    )
                    .await
                    .unwrap();
                assert_eq!(resp.status(), StatusCode::OK, "route {uri} ({lang_hdr})");
            }
        }

        // Persistent cookie when remember=true (with Secure on HTTPS).
        let login_resp = app
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/login")
                    .header(header::CONTENT_TYPE, "application/x-www-form-urlencoded")
                    .header("x-forwarded-proto", "https")
                    .body(Body::from(format!("token={token}&remember=true")))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(login_resp.status(), StatusCode::SEE_OTHER);
        let set_cookie = login_resp
            .headers()
            .get(header::SET_COOKIE)
            .unwrap()
            .to_str()
            .unwrap();
        assert!(set_cookie.contains("Max-Age=31536000"));
        assert!(set_cookie.contains("HttpOnly"));
        assert!(set_cookie.contains("Secure"));
    }
}

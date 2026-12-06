use std::sync::Arc;

use axum::{
    Json, Router,
    extract::{Query, State},
    http::StatusCode,
    middleware,
    response::{IntoResponse, Redirect},
    routing::{get, post},
};
use axum_extra::extract::CookieJar;
use serde::{Deserialize, Serialize};

use crate::{
    auth::{
        audit::{AuditEvent, record_audit},
        extractor::{AuthMethod, AuthUser},
        jellyfin, oidc,
        permissions::{compute_effective_permissions, load_user_roles},
        plex::{self, PlexPollResult},
    },
    db::entities::users,
    error::AppError,
    middleware::{proxy::RequestContext, rate_limit::auth_rate_limit_middleware},
    routes::{
        AppState,
        auth::{AuthUserResponse, build_session_cookie, parse_user_preferences},
    },
};

#[derive(Deserialize)]
struct OidcCallbackQuery {
    code: Option<String>,
    state: Option<String>,
    error: Option<String>,
    error_description: Option<String>,
}

#[derive(Deserialize)]
struct OidcTestRequest {
    issuer_url: String,
    #[serde(default)]
    allow_insecure_tls: bool,
}

#[derive(Deserialize)]
struct PlexCallbackRequest {
    pin_id: i64,
}

#[derive(Serialize)]
struct PlexCallbackResponse {
    pending: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    user: Option<AuthUserResponse>,
}

#[derive(Deserialize)]
struct JellyfinLoginRequest {
    username: String,
    password: String,
}

#[derive(Deserialize)]
struct JellyfinTestRequest {
    server_url: String,
    #[serde(default)]
    allow_insecure_tls: bool,
}

pub fn router(state: Arc<AppState>) -> Router<Arc<AppState>> {
    let rate_limited = Router::new()
        .route("/plex/pin", post(plex_create_pin))
        .route("/plex/callback", post(plex_callback))
        .route("/jellyfin/login", post(jellyfin_login))
        .route_layer(middleware::from_fn_with_state(
            state.auth_rate_limiter.clone(),
            auth_rate_limit_middleware,
        ));

    Router::new()
        .route("/oidc/login", get(oidc_login))
        .route("/oidc/callback", get(oidc_callback))
        .route("/oidc/test", post(oidc_test_discovery))
        .route("/jellyfin/test", post(jellyfin_test_connection))
        .merge(rate_limited)
}

fn canonical_base_url(state: &AppState, ctx: &RequestContext) -> String {
    let proxy = state.proxy_config.snapshot();
    if let Some(public) = &proxy.public_url {
        return public.as_str().trim_end_matches('/').to_string();
    }
    let origin = ctx
        .effective_origin()
        .unwrap_or_else(|| format!("http://{}", state.config.bind_addr));
    format!("{origin}{}", proxy.base_path)
}

async fn oidc_login(
    State(state): State<Arc<AppState>>,
    ctx: RequestContext,
) -> Result<impl IntoResponse, AppError> {
    let (cfg, _) = oidc::load_config(&state.db, &state.secret_key)
        .await
        .map_err(AppError::Internal)?;

    if !cfg.enabled {
        return Err(AppError::Forbidden("OIDC login is not enabled".to_string()));
    }

    let redirect_uri = format!(
        "{}/api/v1/auth/oidc/callback",
        canonical_base_url(&state, &ctx)
    );

    let auth_url = oidc::build_authorization_url(
        &state.http_client,
        &state.oidc_flows,
        &cfg,
        &redirect_uri,
    )
    .await
    .map_err(|e| AppError::ServiceUnavailable(format!("OIDC login start failed: {e}")))?;

    Ok(Redirect::temporary(&auth_url))
}

async fn oidc_callback(
    State(state): State<Arc<AppState>>,
    ctx: RequestContext,
    jar: CookieJar,
    Query(query): Query<OidcCallbackQuery>,
) -> Result<impl IntoResponse, AppError> {
    if let Some(err) = query.error {
        let desc = query.error_description.unwrap_or_default();
        return Err(AppError::Unauthorized(format!("OIDC error: {err} {desc}")));
    }

    let (Some(code), Some(state_param)) = (query.code, query.state) else {
        return Err(AppError::BadRequest(
            "Missing OIDC callback 'code' or 'state' parameter".to_string(),
        ));
    };

    let (cfg, client_secret) = oidc::load_config(&state.db, &state.secret_key)
        .await
        .map_err(AppError::Internal)?;

    if !cfg.enabled {
        return Err(AppError::Forbidden("OIDC login is not enabled".to_string()));
    }

    let user = oidc::complete_callback(
        &state.db,
        &state.http_client,
        &state.oidc_flows,
        &cfg,
        client_secret.as_deref(),
        &code,
        &state_param,
    )
    .await?;

    let ip_str = ctx.client_ip.to_string();
    let (raw_token, _) = state
        .sessions
        .create(&state.db, &user.id, Some(ip_str.clone()), ctx.user_agent.clone())
        .await
        .map_err(AppError::Internal)?;

    record_audit(
        &state.db,
        AuditEvent {
            user_id: Some(&user.id),
            event_type: "auth.login.success",
            provider: Some("oidc"),
            ip_address: Some(&ip_str),
            user_agent: ctx.user_agent.as_deref(),
            details: None,
        },
    )
    .await;

    let proxy_snap = state.proxy_config.snapshot();
    let cookie = build_session_cookie(&proxy_snap, raw_token, ctx.is_https);
    let target = format!("{}/", proxy_snap.base_path);
    Ok((jar.add(cookie), Redirect::temporary(&target)))
}

async fn oidc_test_discovery(
    State(state): State<Arc<AppState>>,
    auth: AuthUser,
    Json(body): Json<OidcTestRequest>,
) -> Result<Json<oidc::OidcDiscoveryDoc>, AppError> {
    auth.require_permission("system.settings")?;
    crate::http_client::reject_cloud_metadata_url(&body.issuer_url)
        .map_err(|e| AppError::BadRequest(e.to_string()))?;
    let doc = oidc::discover(&state.http_client, &body.issuer_url, body.allow_insecure_tls)
        .await
        .map_err(|e| AppError::ServiceUnavailable(format!("OIDC discovery failed: {e}")))?;
    Ok(Json(doc))
}

async fn plex_create_pin(
    State(state): State<Arc<AppState>>,
    ctx: RequestContext,
) -> Result<Json<plex::PlexPinResponse>, AppError> {
    let cfg = plex::load_config(&state.db, &state.secret_key)
        .await
        .map_err(AppError::Internal)?;
    if !cfg.enabled {
        return Err(AppError::Forbidden("Plex login is not enabled".to_string()));
    }

    let forward_url = format!("{}/login", canonical_base_url(&state, &ctx));
    let pin = plex::create_pin(&state.http_client, &state.plex_pins, &cfg, Some(&forward_url))
        .await?;
    Ok(Json(pin))
}

async fn plex_callback(
    State(state): State<Arc<AppState>>,
    ctx: RequestContext,
    jar: CookieJar,
    Json(body): Json<PlexCallbackRequest>,
) -> Result<impl IntoResponse, AppError> {
    let cfg = plex::load_config(&state.db, &state.secret_key)
        .await
        .map_err(AppError::Internal)?;
    if !cfg.enabled {
        return Err(AppError::Forbidden("Plex login is not enabled".to_string()));
    }

    match plex::poll_and_authenticate(
        &state.db,
        &state.http_client,
        &state.plex_pins,
        &cfg,
        body.pin_id,
    )
    .await?
    {
        PlexPollResult::Pending => Ok((
            StatusCode::ACCEPTED,
            jar,
            Json(PlexCallbackResponse {
                pending: true,
                user: None,
            }),
        )),
        PlexPollResult::Authenticated(user) => {
            let (jar, user_resp) =
                issue_session_response(&state, &ctx, jar, user, "plex").await?;
            Ok((
                StatusCode::OK,
                jar,
                Json(PlexCallbackResponse {
                    pending: false,
                    user: Some(user_resp),
                }),
            ))
        }
    }
}

async fn jellyfin_login(
    State(state): State<Arc<AppState>>,
    ctx: RequestContext,
    jar: CookieJar,
    Json(body): Json<JellyfinLoginRequest>,
) -> Result<impl IntoResponse, AppError> {
    let cfg = jellyfin::load_config(&state.db, &state.secret_key)
        .await
        .map_err(AppError::Internal)?;
    if !cfg.enabled {
        return Err(AppError::Forbidden(
            "Jellyfin/Emby login is not enabled".to_string(),
        ));
    }

    if body.username.trim().is_empty() || body.password.is_empty() {
        return Err(AppError::BadRequest(
            "Username and password are required".to_string(),
        ));
    }

    let user = jellyfin::authenticate(
        &state.db,
        &state.http_client,
        &cfg,
        body.username.trim(),
        &body.password,
    )
    .await?;

    let (jar, user_resp) = issue_session_response(
        &state,
        &ctx,
        jar,
        user,
        cfg.server_type.as_provider_str(),
    )
    .await?;

    Ok((StatusCode::OK, jar, Json(user_resp)))
}

async fn jellyfin_test_connection(
    State(state): State<Arc<AppState>>,
    auth: AuthUser,
    Json(body): Json<JellyfinTestRequest>,
) -> Result<Json<jellyfin::PublicServerInfo>, AppError> {
    auth.require_permission("system.settings")?;
    crate::http_client::reject_cloud_metadata_url(&body.server_url)
        .map_err(|e| AppError::BadRequest(e.to_string()))?;
    let info = jellyfin::test_connection(
        &state.http_client,
        &body.server_url,
        body.allow_insecure_tls,
    )
    .await?;
    Ok(Json(info))
}

async fn issue_session_response(
    state: &AppState,
    ctx: &RequestContext,
    jar: CookieJar,
    user: users::Model,
    provider: &str,
) -> Result<(CookieJar, AuthUserResponse), AppError> {
    let ip_str = ctx.client_ip.to_string();
    let (raw_token, _) = state
        .sessions
        .create(&state.db, &user.id, Some(ip_str.clone()), ctx.user_agent.clone())
        .await
        .map_err(AppError::Internal)?;

    record_audit(
        &state.db,
        AuditEvent {
            user_id: Some(&user.id),
            event_type: "auth.login.success",
            provider: Some(provider),
            ip_address: Some(&ip_str),
            user_agent: ctx.user_agent.as_deref(),
            details: None,
        },
    )
    .await;

    let role_models = load_user_roles(&state.db, &user.id)
        .await
        .map_err(AppError::Internal)?;
    let overrides = user
        .policy_overrides
        .as_deref()
        .and_then(|s| serde_json::from_str(s).ok());
    let perms = compute_effective_permissions(&role_models, overrides.as_ref());

    let proxy_snap = state.proxy_config.snapshot();
    let cookie = build_session_cookie(&proxy_snap, raw_token, ctx.is_https);
    let resp = AuthUserResponse {
        id: user.id,
        username: user.username,
        email: user.email,
        roles: role_models.into_iter().map(|r| r.name).collect(),
        permissions: perms.into_iter().collect(),
        auth_method: AuthMethod::Session,
        preferences: parse_user_preferences(user.preferences.as_deref()),
    };

    Ok((jar.add(cookie), resp))
}

use std::sync::Arc;

use axum::{
    Json, Router,
    extract::{Path, Query, State},
    http::StatusCode,
    middleware,
    response::{IntoResponse, Redirect},
    routing::{delete, get, post},
};
use axum_extra::extract::{
    CookieJar,
    cookie::{Cookie, SameSite},
};
use chrono::Utc;
use sea_orm::{ActiveModelTrait, ColumnTrait, EntityTrait, PaginatorTrait, QueryFilter, Set};
use serde::{Deserialize, Serialize};
use url::form_urlencoded;
use uuid::Uuid;

use crate::{
    auth::{
        audit::{AuditEvent, record_audit},
        extractor::{AuthMethod, AuthUser},
        jellyfin, oidc,
        permissions::{compute_effective_permissions, load_user_roles},
        plex::{self, PlexPollResult, PlexVerifyResult},
    },
    db::entities::{user_identities, users},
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

const OIDC_STATE_COOKIE: &str = "marquee_oidc_state";
const PLEX_PIN_COOKIE: &str = "marquee_plex_pin";

#[derive(Deserialize)]
struct PlexCallbackRequest {
    pin_id: i64,
    #[serde(default)]
    code: Option<String>,
}

#[derive(Serialize)]
struct PlexCallbackResponse {
    pending: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    user: Option<AuthUserResponse>,
}

#[derive(Serialize)]
struct LinkedIdentityView {
    id: String,
    provider: String,
    subject: String,
    username: Option<String>,
    email: Option<String>,
    thumb: Option<String>,
    created_at: String,
}

#[derive(Serialize)]
struct PlexLinkCallbackResponse {
    pending: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    identity: Option<LinkedIdentityView>,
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
        .route("/oidc/login", get(oidc_login))
        .route("/oidc/callback", get(oidc_callback))
        .route("/plex/pin", post(plex_create_pin))
        .route("/plex/callback", post(plex_callback))
        .route("/jellyfin/login", post(jellyfin_login))
        .route_layer(middleware::from_fn_with_state(
            state.auth_rate_limiter.clone(),
            auth_rate_limit_middleware,
        ));

    Router::new()
        .route("/oidc/test", post(oidc_test_discovery))
        .route("/jellyfin/test", post(jellyfin_test_connection))
        .route("/identities", get(list_my_identities))
        .route("/identities/{provider}", delete(unlink_my_identity))
        .route("/plex/link/pin", post(plex_link_create_pin))
        .route("/plex/link/callback", post(plex_link_callback))
        .merge(rate_limited)
}

fn build_ephemeral_cookie(
    proxy_config: &crate::runtime_config::RuntimeProxyConfig,
    name: &'static str,
    value: String,
    is_https: bool,
) -> Cookie<'static> {
    Cookie::build((name, value))
        .path(proxy_config.cookie_path().to_string())
        .http_only(true)
        .same_site(SameSite::Lax)
        .secure(is_https)
        .max_age(time::Duration::seconds(600))
        .build()
}

fn build_ephemeral_removal_cookie(
    proxy_config: &crate::runtime_config::RuntimeProxyConfig,
    name: &'static str,
    is_https: bool,
) -> Cookie<'static> {
    Cookie::build((name, ""))
        .path(proxy_config.cookie_path().to_string())
        .http_only(true)
        .same_site(SameSite::Lax)
        .secure(is_https)
        .max_age(time::Duration::ZERO)
        .build()
}

fn oidc_error_redirect(
    proxy_config: &crate::runtime_config::RuntimeProxyConfig,
    jar: CookieJar,
    is_https: bool,
    message: &str,
) -> (CookieJar, Redirect) {
    let encoded: String = form_urlencoded::Serializer::new(String::new())
        .append_pair("error", message)
        .finish();
    let target = format!("{}/login?{encoded}", proxy_config.base_path);
    let clear = build_ephemeral_removal_cookie(proxy_config, OIDC_STATE_COOKIE, is_https);
    (jar.add(clear), Redirect::temporary(&target))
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
    jar: CookieJar,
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

    let (auth_url, state_token) = oidc::build_authorization_url(
        &state.http_client,
        &state.oidc_flows,
        &cfg,
        &redirect_uri,
    )
    .await
    .map_err(|e| AppError::ServiceUnavailable(format!("OIDC login start failed: {e}")))?;

    let proxy_snap = state.proxy_config.snapshot();
    let state_cookie =
        build_ephemeral_cookie(&proxy_snap, OIDC_STATE_COOKIE, state_token, ctx.is_https);
    Ok((jar.add(state_cookie), Redirect::temporary(&auth_url)))
}

async fn oidc_callback(
    State(state): State<Arc<AppState>>,
    ctx: RequestContext,
    jar: CookieJar,
    Query(query): Query<OidcCallbackQuery>,
) -> Result<impl IntoResponse, AppError> {
    let proxy_snap = state.proxy_config.snapshot();
    let ip_str = ctx.client_ip.to_string();

    if let Some(err) = query.error {
        let desc = query.error_description.unwrap_or_default();
        let msg = if desc.trim().is_empty() {
            format!("OIDC sign-in error: {err}")
        } else {
            format!("OIDC sign-in error: {err} ({desc})")
        };
        record_audit(
            &state.db,
            AuditEvent {
                user_id: None,
                event_type: "auth.login.failed",
                provider: Some("oidc"),
                ip_address: Some(&ip_str),
                user_agent: ctx.user_agent.as_deref(),
                details: Some(serde_json::json!({ "reason": "provider_error", "error": err })),
            },
        )
        .await;
        return Ok(oidc_error_redirect(&proxy_snap, jar, ctx.is_https, &msg));
    }

    let (Some(code), Some(state_param)) = (query.code, query.state) else {
        record_audit(
            &state.db,
            AuditEvent {
                user_id: None,
                event_type: "auth.login.failed",
                provider: Some("oidc"),
                ip_address: Some(&ip_str),
                user_agent: ctx.user_agent.as_deref(),
                details: Some(serde_json::json!({ "reason": "missing_callback_params" })),
            },
        )
        .await;
        return Ok(oidc_error_redirect(
            &proxy_snap,
            jar,
            ctx.is_https,
            "Missing OIDC callback 'code' or 'state' parameter.",
        ));
    };

    // Bind the OIDC callback to the browser that initiated /oidc/login (prevents login CSRF).
    let cookie_state = jar.get(OIDC_STATE_COOKIE).map(|c| c.value());
    if cookie_state != Some(state_param.as_str()) {
        record_audit(
            &state.db,
            AuditEvent {
                user_id: None,
                event_type: "auth.login.failed",
                provider: Some("oidc"),
                ip_address: Some(&ip_str),
                user_agent: ctx.user_agent.as_deref(),
                details: Some(serde_json::json!({ "reason": "state_cookie_mismatch" })),
            },
        )
        .await;
        return Ok(oidc_error_redirect(
            &proxy_snap,
            jar,
            ctx.is_https,
            "OIDC login session verification failed. Please try signing in again.",
        ));
    }

    let (cfg, client_secret) = oidc::load_config(&state.db, &state.secret_key)
        .await
        .map_err(AppError::Internal)?;

    if !cfg.enabled {
        return Ok(oidc_error_redirect(
            &proxy_snap,
            jar,
            ctx.is_https,
            "OIDC login is not enabled.",
        ));
    }

    let user = match oidc::complete_callback(
        &state.db,
        &state.http_client,
        &state.oidc_flows,
        &cfg,
        client_secret.as_deref(),
        &code,
        &state_param,
    )
    .await
    {
        Ok(u) => u,
        Err(err) => {
            let reason = err.to_string();
            record_audit(
                &state.db,
                AuditEvent {
                    user_id: None,
                    event_type: "auth.login.failed",
                    provider: Some("oidc"),
                    ip_address: Some(&ip_str),
                    user_agent: ctx.user_agent.as_deref(),
                    details: Some(serde_json::json!({ "reason": reason })),
                },
            )
            .await;
            return Ok(oidc_error_redirect(&proxy_snap, jar, ctx.is_https, &reason));
        }
    };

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

    let clear_state = build_ephemeral_removal_cookie(&proxy_snap, OIDC_STATE_COOKIE, ctx.is_https);
    let cookie = build_session_cookie(&proxy_snap, raw_token, ctx.is_https);
    let target = format!("{}/", proxy_snap.base_path);
    Ok((jar.add(clear_state).add(cookie), Redirect::temporary(&target)))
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
    jar: CookieJar,
) -> Result<impl IntoResponse, AppError> {
    let cfg = plex::load_config(&state.db, &state.secret_key)
        .await
        .map_err(AppError::Internal)?;
    if !cfg.enabled {
        return Err(AppError::Forbidden("Plex login is not enabled".to_string()));
    }

    let forward_url = format!("{}/login", canonical_base_url(&state, &ctx));
    let pin = plex::create_pin(&state.http_client, &state.plex_pins, &cfg, Some(&forward_url))
        .await?;

    let proxy_snap = state.proxy_config.snapshot();
    let pin_cookie = build_ephemeral_cookie(
        &proxy_snap,
        PLEX_PIN_COOKIE,
        format!("{}:{}", pin.pin_id, pin.code),
        ctx.is_https,
    );
    Ok((jar.add(pin_cookie), Json(pin)))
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

    // Require caller proof of PIN ownership via the HttpOnly cookie set by /plex/pin
    // (or explicit `code` in the request body for non-cookie API clients).
    let cookie_code = jar.get(PLEX_PIN_COOKIE).and_then(|c| {
        let (id_str, code) = c.value().split_once(':')?;
        if id_str.parse::<i64>().ok()? == body.pin_id {
            Some(code.to_string())
        } else {
            None
        }
    });
    let caller_code = cookie_code
        .or_else(|| body.code.as_deref().map(str::trim).filter(|s| !s.is_empty()).map(str::to_string))
        .unwrap_or_default();

    let ip_str = ctx.client_ip.to_string();
    let result = match plex::poll_and_authenticate(
        &state.db,
        &state.http_client,
        &state.plex_pins,
        &cfg,
        body.pin_id,
        &caller_code,
    )
    .await
    {
        Ok(res) => res,
        Err(err) => {
            record_audit(
                &state.db,
                AuditEvent {
                    user_id: None,
                    event_type: "auth.login.failed",
                    provider: Some("plex"),
                    ip_address: Some(&ip_str),
                    user_agent: ctx.user_agent.as_deref(),
                    details: Some(serde_json::json!({ "reason": err.to_string() })),
                },
            )
            .await;
            return Err(err);
        }
    };

    match result {
        PlexPollResult::Pending => Ok((
            StatusCode::ACCEPTED,
            jar,
            Json(PlexCallbackResponse {
                pending: true,
                user: None,
            }),
        )),
        PlexPollResult::Authenticated(user) => {
            let proxy_snap = state.proxy_config.snapshot();
            let clear_pin =
                build_ephemeral_removal_cookie(&proxy_snap, PLEX_PIN_COOKIE, ctx.is_https);
            let (jar, user_resp) =
                issue_session_response(&state, &ctx, jar.add(clear_pin), user, "plex").await?;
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

fn identity_to_view(model: user_identities::Model) -> LinkedIdentityView {
    let meta: Option<serde_json::Value> = model
        .metadata
        .as_deref()
        .and_then(|raw| serde_json::from_str(raw).ok());
    let str_field = |key: &str| {
        meta.as_ref()
            .and_then(|v| v.get(key))
            .and_then(|v| v.as_str())
            .map(str::to_string)
    };
    LinkedIdentityView {
        id: model.id,
        provider: model.provider,
        subject: model.provider_subject,
        username: str_field("username"),
        email: str_field("email"),
        thumb: str_field("thumb"),
        created_at: model.created_at.to_rfc3339(),
    }
}

async fn list_my_identities(
    State(state): State<Arc<AppState>>,
    auth: AuthUser,
) -> Result<Json<Vec<LinkedIdentityView>>, AppError> {
    let rows = user_identities::Entity::find()
        .filter(user_identities::Column::UserId.eq(&auth.user.id))
        .all(&state.db)
        .await
        .map_err(|e| AppError::Internal(e.into()))?;

    Ok(Json(rows.into_iter().map(identity_to_view).collect()))
}

async fn unlink_my_identity(
    State(state): State<Arc<AppState>>,
    auth: AuthUser,
    ctx: RequestContext,
    Path(provider): Path<String>,
) -> Result<StatusCode, AppError> {
    if auth.auth_method == AuthMethod::ApiKey {
        return Err(AppError::Forbidden(
            "API keys cannot modify linked external identities".to_string(),
        ));
    }

    let provider_norm = provider.trim().to_lowercase();
    let existing = user_identities::Entity::find()
        .filter(user_identities::Column::UserId.eq(&auth.user.id))
        .filter(user_identities::Column::Provider.eq(&provider_norm))
        .one(&state.db)
        .await
        .map_err(|e| AppError::Internal(e.into()))?
        .ok_or(AppError::NotFound)?;

    let total_identities = user_identities::Entity::find()
        .filter(user_identities::Column::UserId.eq(&auth.user.id))
        .count(&state.db)
        .await
        .map_err(|e| AppError::Internal(e.into()))?;

    if auth.user.password_hash.is_none() && total_identities <= 1 {
        return Err(AppError::BadRequest(
            "Cannot unlink your only sign-in method. Set a local password first.".to_string(),
        ));
    }

    user_identities::Entity::delete_by_id(&existing.id)
        .exec(&state.db)
        .await
        .map_err(|e| AppError::Internal(e.into()))?;

    let ip_str = ctx.client_ip.to_string();
    record_audit(
        &state.db,
        AuditEvent {
            user_id: Some(&auth.user.id),
            event_type: "auth.identity.unlinked",
            provider: Some(&provider_norm),
            ip_address: Some(&ip_str),
            user_agent: ctx.user_agent.as_deref(),
            details: Some(serde_json::json!({ "subject": existing.provider_subject })),
        },
    )
    .await;

    Ok(StatusCode::NO_CONTENT)
}

async fn plex_link_create_pin(
    State(state): State<Arc<AppState>>,
    auth: AuthUser,
    ctx: RequestContext,
    jar: CookieJar,
) -> Result<impl IntoResponse, AppError> {
    if auth.auth_method == AuthMethod::ApiKey {
        return Err(AppError::Forbidden(
            "API keys cannot link external identities".to_string(),
        ));
    }

    let cfg = plex::load_config(&state.db, &state.secret_key)
        .await
        .map_err(AppError::Internal)?;
    if !cfg.enabled {
        return Err(AppError::Forbidden("Plex login is not enabled".to_string()));
    }

    let forward_url = format!("{}/account/profile", canonical_base_url(&state, &ctx));
    let pin = plex::create_pin(&state.http_client, &state.plex_pins, &cfg, Some(&forward_url))
        .await?;

    let proxy_snap = state.proxy_config.snapshot();
    let pin_cookie = build_ephemeral_cookie(
        &proxy_snap,
        PLEX_PIN_COOKIE,
        format!("{}:{}", pin.pin_id, pin.code),
        ctx.is_https,
    );
    Ok((jar.add(pin_cookie), Json(pin)))
}

async fn plex_link_callback(
    State(state): State<Arc<AppState>>,
    auth: AuthUser,
    ctx: RequestContext,
    jar: CookieJar,
    Json(body): Json<PlexCallbackRequest>,
) -> Result<impl IntoResponse, AppError> {
    if auth.auth_method == AuthMethod::ApiKey {
        return Err(AppError::Forbidden(
            "API keys cannot link external identities".to_string(),
        ));
    }

    let cfg = plex::load_config(&state.db, &state.secret_key)
        .await
        .map_err(AppError::Internal)?;
    if !cfg.enabled {
        return Err(AppError::Forbidden("Plex login is not enabled".to_string()));
    }

    let cookie_code = jar.get(PLEX_PIN_COOKIE).and_then(|c| {
        let (id_str, code) = c.value().split_once(':')?;
        if id_str.parse::<i64>().ok()? == body.pin_id {
            Some(code.to_string())
        } else {
            None
        }
    });
    let caller_code = cookie_code
        .or_else(|| {
            body.code
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_string)
        })
        .unwrap_or_default();

    let verified = match plex::poll_and_verify_user(
        &state.http_client,
        &state.plex_pins,
        &cfg,
        body.pin_id,
        &caller_code,
    )
    .await?
    {
        PlexVerifyResult::Pending => {
            return Ok((
                StatusCode::ACCEPTED,
                jar,
                Json(PlexLinkCallbackResponse {
                    pending: true,
                    identity: None,
                }),
            ));
        }
        PlexVerifyResult::Verified(v) => v,
    };

    let now = Utc::now().fixed_offset();
    let metadata_str = Some(
        serde_json::json!({
            "username": verified.username,
            "email": verified.email,
            "thumb": verified.thumb,
        })
        .to_string(),
    );

    // Check if this Plex subject is already linked to any user.
    let existing_subject = user_identities::Entity::find()
        .filter(user_identities::Column::Provider.eq("plex"))
        .filter(user_identities::Column::ProviderSubject.eq(&verified.plex_user_id))
        .one(&state.db)
        .await
        .map_err(|e| AppError::Internal(e.into()))?;

    let saved = if let Some(existing) = existing_subject {
        if existing.user_id != auth.user.id {
            return Err(AppError::Conflict(
                "This Plex account is already linked to another Marquee user".to_string(),
            ));
        }
        let mut active: user_identities::ActiveModel = existing.into();
        active.metadata = Set(metadata_str);
        active.updated_at = Set(now);
        active
            .update(&state.db)
            .await
            .map_err(|e| AppError::Internal(e.into()))?
    } else {
        // Ensure this user doesn't already have a different Plex account linked.
        let existing_for_user = user_identities::Entity::find()
            .filter(user_identities::Column::UserId.eq(&auth.user.id))
            .filter(user_identities::Column::Provider.eq("plex"))
            .one(&state.db)
            .await
            .map_err(|e| AppError::Internal(e.into()))?;
        if existing_for_user.is_some() {
            return Err(AppError::Conflict(
                "A Plex account is already linked to your profile. Unlink it first.".to_string(),
            ));
        }

        user_identities::ActiveModel {
            id: Set(Uuid::new_v4().to_string()),
            user_id: Set(auth.user.id.clone()),
            provider: Set("plex".to_string()),
            provider_subject: Set(verified.plex_user_id.clone()),
            metadata: Set(metadata_str),
            created_at: Set(now),
            updated_at: Set(now),
        }
        .insert(&state.db)
        .await
        .map_err(|e| AppError::Internal(e.into()))?
    };

    let ip_str = ctx.client_ip.to_string();
    record_audit(
        &state.db,
        AuditEvent {
            user_id: Some(&auth.user.id),
            event_type: "auth.identity.linked",
            provider: Some("plex"),
            ip_address: Some(&ip_str),
            user_agent: ctx.user_agent.as_deref(),
            details: Some(serde_json::json!({ "subject": verified.plex_user_id })),
        },
    )
    .await;

    let proxy_snap = state.proxy_config.snapshot();
    let clear_pin = build_ephemeral_removal_cookie(&proxy_snap, PLEX_PIN_COOKIE, ctx.is_https);

    Ok((
        StatusCode::OK,
        jar.add(clear_pin),
        Json(PlexLinkCallbackResponse {
            pending: false,
            identity: Some(identity_to_view(saved)),
        }),
    ))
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

    let ip_str = ctx.client_ip.to_string();
    let provider_str = cfg.server_type.as_provider_str();
    let user = match jellyfin::authenticate(
        &state.db,
        &state.http_client,
        &cfg,
        body.username.trim(),
        &body.password,
    )
    .await
    {
        Ok(u) => u,
        Err(err) => {
            record_audit(
                &state.db,
                AuditEvent {
                    user_id: None,
                    event_type: "auth.login.failed",
                    provider: Some(provider_str),
                    ip_address: Some(&ip_str),
                    user_agent: ctx.user_agent.as_deref(),
                    details: Some(serde_json::json!({ "reason": err.to_string() })),
                },
            )
            .await;
            return Err(err);
        }
    };

    let (jar, user_resp) =
        issue_session_response(&state, &ctx, jar, user, provider_str).await?;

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

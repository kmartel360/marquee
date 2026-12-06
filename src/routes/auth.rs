use std::sync::Arc;

use axum::{
    Json, Router,
    extract::State,
    http::StatusCode,
    middleware,
    response::IntoResponse,
    routing::{get, post},
};
use axum_extra::extract::cookie::{Cookie, CookieJar, SameSite};
use chrono::Utc;
use sea_orm::{
    ActiveModelTrait, ColumnTrait, EntityTrait, PaginatorTrait, QueryFilter, Set, TransactionTrait,
};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::{
    auth::{
        audit::{AuditEvent, record_audit},
        extractor::{AuthMethod, AuthUser},
        permissions::{ROLE_ADMIN, compute_effective_permissions, load_user_roles},
        session::{DEFAULT_SESSION_TTL_DAYS, SESSION_COOKIE_NAME},
    },
    crypto::{hash_password, verify_password},
    db::{
        entities::{roles, user_roles, users},
        settings_store::{SETTING_LOCAL_AUTH_ENABLED, get_bool_setting},
    },
    error::AppError,
    middleware::{proxy::RequestContext, rate_limit::auth_rate_limit_middleware},
    routes::AppState,
};

#[derive(Serialize)]
pub struct AuthStatusResponse {
    pub setup_required: bool,
    pub local_login_enabled: bool,
    pub base_path: String,
    pub providers: AuthProvidersStatus,
}

#[derive(Serialize)]
pub struct AuthProvidersStatus {
    pub oidc: OidcStatus,
    pub plex: ToggleStatus,
    pub jellyfin: JellyfinStatus,
    pub forward_auth: ToggleStatus,
}

#[derive(Serialize)]
pub struct OidcStatus {
    pub enabled: bool,
    pub button_label: String,
}

#[derive(Serialize)]
pub struct ToggleStatus {
    pub enabled: bool,
}

#[derive(Serialize)]
pub struct JellyfinStatus {
    pub enabled: bool,
    pub server_type: crate::auth::jellyfin::MediaServerType,
}

#[derive(Deserialize)]
pub struct SetupRequest {
    pub username: String,
    pub email: Option<String>,
    pub password: String,
}

#[derive(Deserialize)]
pub struct LoginRequest {
    /// Accepts username or email.
    pub username: String,
    pub password: String,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct AppearancePreferences {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub color_mode: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub theme: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub radius: Option<String>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct UserPreferences {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub appearance: Option<AppearancePreferences>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub dashboard: Option<serde_json::Value>,
}

pub fn parse_user_preferences(raw: Option<&str>) -> UserPreferences {
    raw.and_then(|s| serde_json::from_str::<UserPreferences>(s).ok())
        .unwrap_or_default()
}

fn validate_appearance(app: &AppearancePreferences) -> Result<(), AppError> {
    if let Some(ref mode) = app.color_mode {
        if !matches!(mode.as_str(), "dark" | "light" | "system") {
            return Err(AppError::BadRequest(format!(
                "Invalid color_mode '{}': expected dark, light, or system",
                mode
            )));
        }
    }
    if let Some(ref theme) = app.theme {
        if !matches!(
            theme.as_str(),
            "neutral" | "amber" | "cobalt" | "emerald" | "violet" | "crimson" | "oled"
        ) {
            return Err(AppError::BadRequest(format!("Invalid theme '{}'", theme)));
        }
    }
    if let Some(ref radius) = app.radius {
        if !matches!(radius.as_str(), "sharp" | "compact" | "standard" | "rounded") {
            return Err(AppError::BadRequest(format!("Invalid radius '{}'", radius)));
        }
    }
    Ok(())
}

#[derive(Serialize)]
pub struct AuthUserResponse {
    pub id: String,
    pub username: String,
    pub email: Option<String>,
    pub roles: Vec<String>,
    pub permissions: Vec<String>,
    pub auth_method: AuthMethod,
    pub preferences: UserPreferences,
}

pub fn router(state: Arc<AppState>) -> Router<Arc<AppState>> {
    let rate_limited = Router::new()
        .route("/setup", post(setup))
        .route("/login", post(login))
        .route_layer(middleware::from_fn_with_state(
            state.auth_rate_limiter.clone(),
            auth_rate_limit_middleware,
        ));

    Router::new()
        .route("/status", get(status))
        .route("/logout", post(logout))
        .route("/me", get(me).patch(update_me))
        .route("/me/preferences", get(get_preferences).patch(update_preferences))
        .merge(rate_limited)
        .merge(crate::routes::providers::router(state))
}

async fn status(State(state): State<Arc<AppState>>) -> Result<Json<AuthStatusResponse>, AppError> {
    let user_count = users::Entity::find()
        .count(&state.db)
        .await
        .map_err(|e| AppError::Internal(e.into()))?;

    let local_login_enabled = get_bool_setting(
        &state.db,
        &state.secret_key,
        SETTING_LOCAL_AUTH_ENABLED,
        true,
    )
    .await
    .map_err(AppError::Internal)?;

    let (oidc_cfg, _) = crate::auth::oidc::load_config(&state.db, &state.secret_key)
        .await
        .map_err(AppError::Internal)?;
    let plex_cfg = crate::auth::plex::load_config(&state.db, &state.secret_key)
        .await
        .map_err(AppError::Internal)?;
    let jf_cfg = crate::auth::jellyfin::load_config(&state.db, &state.secret_key)
        .await
        .map_err(AppError::Internal)?;
    let fa_cfg = crate::auth::forward_auth::load_config(&state.db, &state.secret_key)
        .await
        .map_err(AppError::Internal)?;

    let proxy_snap = state.proxy_config.snapshot();
    Ok(Json(AuthStatusResponse {
        setup_required: user_count == 0,
        local_login_enabled,
        base_path: proxy_snap.base_path.clone(),
        providers: AuthProvidersStatus {
            oidc: OidcStatus {
                enabled: oidc_cfg.enabled,
                button_label: oidc_cfg.button_label,
            },
            plex: ToggleStatus {
                enabled: plex_cfg.enabled,
            },
            jellyfin: JellyfinStatus {
                enabled: jf_cfg.enabled,
                server_type: jf_cfg.server_type,
            },
            forward_auth: ToggleStatus {
                enabled: fa_cfg.enabled && !proxy_snap.trusted_proxies.is_empty(),
            },
        },
    }))
}

async fn setup(
    State(state): State<Arc<AppState>>,
    ctx: RequestContext,
    jar: CookieJar,
    Json(body): Json<SetupRequest>,
) -> Result<impl IntoResponse, AppError> {
    let user_count = users::Entity::find()
        .count(&state.db)
        .await
        .map_err(|e| AppError::Internal(e.into()))?;

    if user_count > 0 {
        return Err(AppError::Conflict(
            "Initial setup has already been completed".to_string(),
        ));
    }

    let username = body.username.trim().to_string();
    if username.len() < 2 || username.len() > 64 {
        return Err(AppError::BadRequest(
            "Username must be between 2 and 64 characters".to_string(),
        ));
    }
    if body.password.len() < 8 {
        return Err(AppError::BadRequest(
            "Password must be at least 8 characters long".to_string(),
        ));
    }

    let email = body
        .email
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_lowercase);

    let pw = body.password.clone();
    let password_hash = tokio::task::spawn_blocking(move || hash_password(&pw))
        .await
        .map_err(|e| AppError::Internal(e.into()))?
        .map_err(AppError::Internal)?;

    let admin_role = roles::Entity::find()
        .filter(roles::Column::Name.eq(ROLE_ADMIN))
        .one(&state.db)
        .await
        .map_err(|e| AppError::Internal(e.into()))?
        .ok_or_else(|| AppError::Internal(anyhow::anyhow!("Built-in Admin role missing")))?;

    let user_id = Uuid::new_v4().to_string();
    let now = Utc::now().fixed_offset();

    let txn = state
        .db
        .begin()
        .await
        .map_err(|e| AppError::Internal(e.into()))?;

    let user_model = users::ActiveModel {
        id: Set(user_id.clone()),
        username: Set(username.clone()),
        email: Set(email.clone()),
        password_hash: Set(Some(password_hash)),
        disabled: Set(false),
        policy_overrides: Set(None),
        preferences: Set(None),
        created_at: Set(now),
        updated_at: Set(now),
    };
    let created_user = user_model
        .insert(&txn)
        .await
        .map_err(|e| AppError::Internal(e.into()))?;

    let role_link = user_roles::ActiveModel {
        user_id: Set(user_id.clone()),
        role_id: Set(admin_role.id.clone()),
        source: Set("manual".to_string()),
    };
    role_link
        .insert(&txn)
        .await
        .map_err(|e| AppError::Internal(e.into()))?;

    txn.commit()
        .await
        .map_err(|e| AppError::Internal(e.into()))?;

    let ip_str = ctx.client_ip.to_string();
    let (raw_token, _session_id) = state
        .sessions
        .create(&state.db, &user_id, Some(ip_str.clone()), ctx.user_agent.clone())
        .await
        .map_err(AppError::Internal)?;

    record_audit(
        &state.db,
        AuditEvent {
            user_id: Some(&user_id),
            event_type: "setup.completed",
            provider: Some("local"),
            ip_address: Some(&ip_str),
            user_agent: ctx.user_agent.as_deref(),
            details: Some(serde_json::json!({ "username": username })),
        },
    )
    .await;

    let proxy_snap = state.proxy_config.snapshot();
    let cookie = build_session_cookie(&proxy_snap, raw_token, ctx.is_https);
    let perms = compute_effective_permissions(&[admin_role], None);

    Ok((
        StatusCode::CREATED,
        jar.add(cookie),
        Json(AuthUserResponse {
            id: created_user.id,
            username: created_user.username,
            email: created_user.email,
            roles: vec![ROLE_ADMIN.to_string()],
            permissions: perms.into_iter().collect(),
            auth_method: AuthMethod::Session,
            preferences: UserPreferences::default(),
        }),
    ))
}

async fn login(
    State(state): State<Arc<AppState>>,
    ctx: RequestContext,
    jar: CookieJar,
    Json(body): Json<LoginRequest>,
) -> Result<impl IntoResponse, AppError> {
    let local_enabled = get_bool_setting(
        &state.db,
        &state.secret_key,
        SETTING_LOCAL_AUTH_ENABLED,
        true,
    )
    .await
    .map_err(AppError::Internal)?;

    if !local_enabled {
        return Err(AppError::Forbidden(
            "Local password login is currently disabled".to_string(),
        ));
    }

    let identifier = body.username.trim();
    if identifier.is_empty() || body.password.is_empty() {
        return Err(AppError::BadRequest(
            "Username and password are required".to_string(),
        ));
    }

    let ip_str = ctx.client_ip.to_string();
    let lower_id = identifier.to_lowercase();

    let user = users::Entity::find()
        .filter(
            sea_orm::Condition::any()
                .add(users::Column::Username.eq(identifier))
                .add(users::Column::Email.eq(&lower_id)),
        )
        .one(&state.db)
        .await
        .map_err(|e| AppError::Internal(e.into()))?;

    let Some(user) = user else {
        record_audit(
            &state.db,
            AuditEvent {
                user_id: None,
                event_type: "auth.login.failed",
                provider: Some("local"),
                ip_address: Some(&ip_str),
                user_agent: ctx.user_agent.as_deref(),
                details: Some(serde_json::json!({ "reason": "unknown_user", "identifier": identifier })),
            },
        )
        .await;
        return Err(AppError::Unauthorized(
            "Invalid username or password".to_string(),
        ));
    };

    if user.disabled {
        record_audit(
            &state.db,
            AuditEvent {
                user_id: Some(&user.id),
                event_type: "auth.login.failed",
                provider: Some("local"),
                ip_address: Some(&ip_str),
                user_agent: ctx.user_agent.as_deref(),
                details: Some(serde_json::json!({ "reason": "account_disabled" })),
            },
        )
        .await;
        return Err(AppError::Unauthorized(
            "Invalid username or password".to_string(),
        ));
    }

    let Some(stored_hash) = user.password_hash.clone() else {
        record_audit(
            &state.db,
            AuditEvent {
                user_id: Some(&user.id),
                event_type: "auth.login.failed",
                provider: Some("local"),
                ip_address: Some(&ip_str),
                user_agent: ctx.user_agent.as_deref(),
                details: Some(serde_json::json!({ "reason": "no_local_password" })),
            },
        )
        .await;
        return Err(AppError::Unauthorized(
            "Invalid username or password".to_string(),
        ));
    };

    let pw = body.password.clone();
    let valid = tokio::task::spawn_blocking(move || verify_password(&pw, &stored_hash))
        .await
        .map_err(|e| AppError::Internal(e.into()))?;

    if !valid {
        record_audit(
            &state.db,
            AuditEvent {
                user_id: Some(&user.id),
                event_type: "auth.login.failed",
                provider: Some("local"),
                ip_address: Some(&ip_str),
                user_agent: ctx.user_agent.as_deref(),
                details: Some(serde_json::json!({ "reason": "invalid_password" })),
            },
        )
        .await;
        return Err(AppError::Unauthorized(
            "Invalid username or password".to_string(),
        ));
    }

    let (raw_token, _session_id) = state
        .sessions
        .create(&state.db, &user.id, Some(ip_str.clone()), ctx.user_agent.clone())
        .await
        .map_err(AppError::Internal)?;

    record_audit(
        &state.db,
        AuditEvent {
            user_id: Some(&user.id),
            event_type: "auth.login.success",
            provider: Some("local"),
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

    Ok((
        StatusCode::OK,
        jar.add(cookie),
        Json(AuthUserResponse {
            id: user.id,
            username: user.username,
            email: user.email,
            roles: role_models.into_iter().map(|r| r.name).collect(),
            permissions: perms.into_iter().collect(),
            auth_method: AuthMethod::Session,
            preferences: parse_user_preferences(user.preferences.as_deref()),
        }),
    ))
}

async fn logout(
    State(state): State<Arc<AppState>>,
    ctx: RequestContext,
    jar: CookieJar,
) -> Result<impl IntoResponse, AppError> {
    let mut user_id = None;
    if let Some(cookie) = jar.get(SESSION_COOKIE_NAME) {
        if let Ok(Some(sess)) = state.sessions.validate(&state.db, cookie.value()).await {
            user_id = Some(sess.user_id);
        }
        state
            .sessions
            .revoke_by_token(&state.db, cookie.value())
            .await
            .map_err(AppError::Internal)?;
    }

    let ip_str = ctx.client_ip.to_string();
    record_audit(
        &state.db,
        AuditEvent {
            user_id: user_id.as_deref(),
            event_type: "auth.logout",
            provider: Some("session"),
            ip_address: Some(&ip_str),
            user_agent: ctx.user_agent.as_deref(),
            details: None,
        },
    )
    .await;

    let proxy_snap = state.proxy_config.snapshot();
    let removal = build_removal_cookie(&proxy_snap, ctx.is_https);
    Ok((StatusCode::NO_CONTENT, jar.add(removal)))
}

#[derive(Deserialize)]
struct UpdateMeRequest {
    email: Option<String>,
    current_password: Option<String>,
    new_password: Option<String>,
}

async fn update_me(
    State(state): State<Arc<AppState>>,
    auth: AuthUser,
    ctx: RequestContext,
    Json(body): Json<UpdateMeRequest>,
) -> Result<Json<AuthUserResponse>, AppError> {
    if auth.auth_method == AuthMethod::ApiKey {
        return Err(AppError::Forbidden(
            "API keys cannot update account profile; use an interactive session".to_string(),
        ));
    }

    let mut active: users::ActiveModel = auth.user.clone().into();
    let mut changed_email = false;
    let mut changed_password = false;

    if let Some(raw_email) = body.email {
        let trimmed = raw_email.trim().to_lowercase();
        let next_email = if trimmed.is_empty() {
            None
        } else {
            Some(trimmed)
        };
        if next_email != auth.user.email {
            active.email = Set(next_email);
            changed_email = true;
        }
    }

    if let Some(new_pw) = body.new_password.filter(|s| !s.is_empty()) {
        if new_pw.len() < 8 {
            return Err(AppError::BadRequest(
                "New password must be at least 8 characters long".to_string(),
            ));
        }
        if let Some(existing_hash) = auth.user.password_hash.clone() {
            let cur = body.current_password.unwrap_or_default();
            if cur.is_empty() {
                return Err(AppError::BadRequest(
                    "Current password is required to set a new password".to_string(),
                ));
            }
            let valid = tokio::task::spawn_blocking(move || verify_password(&cur, &existing_hash))
                .await
                .map_err(|e| AppError::Internal(e.into()))?;
            if !valid {
                return Err(AppError::BadRequest(
                    "Current password is incorrect".to_string(),
                ));
            }
        }
        let hashed = tokio::task::spawn_blocking(move || hash_password(&new_pw))
            .await
            .map_err(|e| AppError::Internal(e.into()))?
            .map_err(AppError::Internal)?;
        active.password_hash = Set(Some(hashed));
        changed_password = true;
    }

    let updated = if changed_email || changed_password {
        active.updated_at = Set(Utc::now().fixed_offset());
        let saved = active.update(&state.db).await.map_err(|e| {
            tracing::warn!(error = ?e, user_id = %auth.user.id, "failed to update profile");
            AppError::Conflict("Could not update profile (email may already be in use)".to_string())
        })?;
        let ip = ctx.client_ip.to_string();
        record_audit(
            &state.db,
            AuditEvent {
                user_id: Some(&auth.user.id),
                event_type: "auth.profile.updated",
                provider: None,
                ip_address: Some(&ip),
                user_agent: ctx.user_agent.as_deref(),
                details: Some(serde_json::json!({
                    "changed_email": changed_email,
                    "changed_password": changed_password,
                })),
            },
        )
        .await;
        saved
    } else {
        auth.user.clone()
    };

    let preferences = parse_user_preferences(updated.preferences.as_deref());
    Ok(Json(AuthUserResponse {
        id: updated.id,
        username: updated.username,
        email: updated.email,
        roles: auth.roles,
        permissions: auth.permissions.into_iter().collect(),
        auth_method: auth.auth_method,
        preferences,
    }))
}

async fn me(auth: AuthUser) -> Json<AuthUserResponse> {
    let preferences = parse_user_preferences(auth.user.preferences.as_deref());
    Json(AuthUserResponse {
        id: auth.user.id,
        username: auth.user.username,
        email: auth.user.email,
        roles: auth.roles,
        permissions: auth.permissions.into_iter().collect(),
        auth_method: auth.auth_method,
        preferences,
    })
}

async fn get_preferences(auth: AuthUser) -> Json<UserPreferences> {
    Json(parse_user_preferences(auth.user.preferences.as_deref()))
}

async fn update_preferences(
    State(state): State<Arc<AppState>>,
    auth: AuthUser,
    Json(patch): Json<UserPreferences>,
) -> Result<Json<UserPreferences>, AppError> {
    if let Some(ref appearance) = patch.appearance {
        validate_appearance(appearance)?;
    }

    let mut current = parse_user_preferences(auth.user.preferences.as_deref());
    if let Some(incoming_appearance) = patch.appearance {
        let mut merged = current.appearance.unwrap_or_default();
        if incoming_appearance.color_mode.is_some() {
            merged.color_mode = incoming_appearance.color_mode;
        }
        if incoming_appearance.theme.is_some() {
            merged.theme = incoming_appearance.theme;
        }
        if incoming_appearance.radius.is_some() {
            merged.radius = incoming_appearance.radius;
        }
        current.appearance = Some(merged);
    }
    if patch.dashboard.is_some() {
        current.dashboard = patch.dashboard;
    }

    let serialized = serde_json::to_string(&current)
        .map_err(|e| AppError::Internal(anyhow::anyhow!("Failed to serialize preferences: {e}")))?;

    let mut active: users::ActiveModel = auth.user.into();
    active.preferences = Set(Some(serialized));
    active.updated_at = Set(Utc::now().fixed_offset());
    active
        .update(&state.db)
        .await
        .map_err(|e| AppError::Internal(e.into()))?;

    Ok(Json(current))
}

pub fn build_session_cookie(
    proxy_config: &crate::runtime_config::RuntimeProxyConfig,
    token: String,
    is_https: bool,
) -> Cookie<'static> {
    Cookie::build((SESSION_COOKIE_NAME, token))
        .path(proxy_config.cookie_path().to_string())
        .http_only(true)
        .same_site(SameSite::Lax)
        .secure(is_https)
        .max_age(time::Duration::days(DEFAULT_SESSION_TTL_DAYS))
        .build()
}

pub(crate) fn build_removal_cookie(
    proxy_config: &crate::runtime_config::RuntimeProxyConfig,
    is_https: bool,
) -> Cookie<'static> {
    Cookie::build((SESSION_COOKIE_NAME, ""))
        .path(proxy_config.cookie_path().to_string())
        .http_only(true)
        .same_site(SameSite::Lax)
        .secure(is_https)
        .max_age(time::Duration::ZERO)
        .build()
}

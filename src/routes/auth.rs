use std::sync::Arc;

use axum::{
    Json, Router,
    body::Bytes,
    extract::{Query, State},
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
    crypto::{MAX_PASSWORD_BYTES, hash_password, verify_dummy_password, verify_password},
    db::{
        entities::{
            download_clients, indexers, libraries, media_servers, notification_channels, roles,
            user_roles, users,
        },
        settings_store::{
            SETTING_LOCAL_AUTH_ENABLED, SETTING_ONBOARDING_STATE, get_bool_setting, get_setting,
            set_setting,
        },
    },
    error::AppError,
    middleware::{proxy::RequestContext, rate_limit::auth_rate_limit_middleware},
    routes::AppState,
    tasks::{self, BackupFileInfo, BackupRestoreSummary},
};

#[derive(Serialize)]
pub struct AuthStatusResponse {
    pub setup_required: bool,
    pub onboarding_completed: bool,
    pub local_login_enabled: bool,
    pub base_path: String,
    pub read_only_mode: bool,
    pub read_only_env_locked: bool,
    pub recycle_bin_configured: bool,
    pub providers: AuthProvidersStatus,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct OnboardingState {
    pub completed: bool,
    /// `"quick"` or `"full"`
    pub mode: String,
    /// `"metadata"` | `"libraries"` | `"downloads"` | `"indexers"` | `"media_servers"` | `"finish"`
    pub current_step: String,
    pub checklist_dismissed: bool,
}

impl Default for OnboardingState {
    fn default() -> Self {
        Self {
            completed: false,
            mode: "quick".to_string(),
            current_step: "metadata".to_string(),
            checklist_dismissed: false,
        }
    }
}

#[derive(Serialize)]
pub struct OnboardingChecklist {
    pub has_tmdb: bool,
    pub libraries_count: u64,
    pub download_clients_count: u64,
    pub indexers_count: u64,
    pub media_servers_count: u64,
    pub notifications_count: u64,
}

#[derive(Serialize)]
pub struct OnboardingResponse {
    pub state: OnboardingState,
    pub checklist: OnboardingChecklist,
}

#[derive(Deserialize)]
pub struct UpdateOnboardingRequest {
    pub completed: Option<bool>,
    pub mode: Option<String>,
    pub current_step: Option<String>,
    pub checklist_dismissed: Option<bool>,
}

#[derive(Deserialize)]
pub struct SetupRestoreQuery {
    pub filename: Option<String>,
}

#[derive(Serialize)]
pub struct SetupRestoreResponse {
    pub summary: BackupRestoreSummary,
    pub users_restored: bool,
    /// `"login"` when users were restored, or `"admin"` when a legacy settings-only backup was restored.
    pub next: String,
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
    /// Optional wizard mode: `"quick"` (default) or `"full"`.
    #[serde(default)]
    pub mode: Option<String>,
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
    pub locale: Option<String>,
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

fn validate_locale(locale: &str) -> Result<(), AppError> {
    if locale == "auto" {
        return Ok(());
    }
    let valid_bcp47 = !locale.is_empty()
        && locale.len() <= 35
        && locale
            .split('-')
            .enumerate()
            .all(|(idx, part)| {
                if idx == 0 {
                    (2..=3).contains(&part.len()) && part.bytes().all(|b| b.is_ascii_lowercase())
                } else {
                    (2..=8).contains(&part.len())
                        && part.bytes().all(|b| b.is_ascii_alphanumeric())
                }
            });
    if !valid_bcp47 {
        return Err(AppError::BadRequest(format!(
            "Invalid locale '{}': expected 'auto' or a BCP-47 language tag (e.g. 'en', 'pt-BR')",
            locale
        )));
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
        .route("/setup/restore", post(setup_restore))
        .route("/login", post(login))
        .route("/me", axum::routing::patch(update_me))
        .route_layer(middleware::from_fn_with_state(
            state.auth_rate_limiter.clone(),
            auth_rate_limit_middleware,
        ));

    Router::new()
        .route("/status", get(status))
        .route("/setup/backups", get(setup_list_backups))
        .route("/onboarding", get(get_onboarding).patch(update_onboarding))
        .route("/logout", post(logout))
        .route("/me", get(me))
        .route("/me/preferences", get(get_preferences).patch(update_preferences))
        .merge(rate_limited)
        .merge(crate::routes::providers::router(state))
}

async fn load_onboarding_state(
    state: &AppState,
    user_count: u64,
) -> Result<OnboardingState, AppError> {
    let raw = get_setting(&state.db, &state.secret_key, SETTING_ONBOARDING_STATE)
        .await
        .map_err(AppError::Internal)?;

    if let Some(json_str) = raw {
        if let Ok(parsed) = serde_json::from_str::<OnboardingState>(&json_str) {
            return Ok(parsed);
        }
    }

    // Existing instances (with users created prior to onboarding state tracking) are treated as completed.
    Ok(OnboardingState {
        completed: user_count > 0,
        ..OnboardingState::default()
    })
}

async fn save_onboarding_state(
    state: &AppState,
    onboarding: &OnboardingState,
) -> Result<(), AppError> {
    let json_str = serde_json::to_string(onboarding).map_err(|e| AppError::Internal(e.into()))?;
    set_setting(
        &state.db,
        &state.secret_key,
        SETTING_ONBOARDING_STATE,
        &json_str,
        false,
    )
    .await
    .map_err(AppError::Internal)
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

    let onboarding = load_onboarding_state(&state, user_count).await?;
    let proxy_snap = state.proxy_config.snapshot();
    let mm_cfg = crate::library::media_management::load_config(&state.db, &state.secret_key)
        .await
        .unwrap_or_default();
    let read_only_env_locked = state.config.read_only_mode;
    let read_only_mode = read_only_env_locked || mm_cfg.read_only_mode;
    let recycle_bin_configured = mm_cfg
        .recycle_bin_path
        .as_deref()
        .is_some_and(|p| !p.trim().is_empty());
    Ok(Json(AuthStatusResponse {
        setup_required: user_count == 0,
        onboarding_completed: onboarding.completed,
        local_login_enabled,
        base_path: proxy_snap.base_path.clone(),
        read_only_mode,
        read_only_env_locked,
        recycle_bin_configured,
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
    if body.password.len() < 8 || body.password.len() > MAX_PASSWORD_BYTES {
        return Err(AppError::BadRequest(format!(
            "Password must be between 8 and {MAX_PASSWORD_BYTES} bytes"
        )));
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

    // Re-check inside the transaction to prevent concurrent first-run setup races.
    let txn_user_count = users::Entity::find()
        .count(&txn)
        .await
        .map_err(|e| AppError::Internal(e.into()))?;
    if txn_user_count > 0 {
        return Err(AppError::Conflict(
            "Initial setup has already been completed".to_string(),
        ));
    }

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

    let mode = match body.mode.as_deref() {
        Some("full") => "full".to_string(),
        _ => "quick".to_string(),
    };
    save_onboarding_state(
        &state,
        &OnboardingState {
            completed: false,
            mode,
            current_step: "metadata".to_string(),
            checklist_dismissed: false,
        },
    )
    .await?;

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
        let pw = body.password.clone();
        let _ = tokio::task::spawn_blocking(move || verify_dummy_password(&pw)).await;
        record_audit(
            &state.db,
            AuditEvent {
                user_id: None,
                event_type: "auth.login.failed",
                provider: Some("local"),
                ip_address: Some(&ip_str),
                user_agent: ctx.user_agent.as_deref(),
                details: Some(serde_json::json!({ "reason": "unknown_user" })),
            },
        )
        .await;
        return Err(AppError::Unauthorized(
            "Invalid username or password".to_string(),
        ));
    };

    if user.disabled {
        let pw = body.password.clone();
        let _ = tokio::task::spawn_blocking(move || verify_dummy_password(&pw)).await;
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
        let pw = body.password.clone();
        let _ = tokio::task::spawn_blocking(move || verify_dummy_password(&pw)).await;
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
    headers: axum::http::HeaderMap,
    jar: CookieJar,
) -> Result<impl IntoResponse, AppError> {
    if headers.contains_key(crate::middleware::security::API_KEY_HEADER_NAME)
        || headers
            .get(axum::http::header::AUTHORIZATION)
            .and_then(|v| v.to_str().ok())
            .is_some_and(|s| {
                s.trim()
                    .get(..7)
                    .is_some_and(|p| p.eq_ignore_ascii_case("bearer "))
            })
    {
        return Err(AppError::Forbidden(
            "Session logout cannot be invoked with API key headers".to_string(),
        ));
    }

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

    if user_id.is_some() {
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
    }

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
    jar: CookieJar,
    Json(body): Json<UpdateMeRequest>,
) -> Result<impl IntoResponse, AppError> {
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
        if new_pw.len() < 8 || new_pw.len() > MAX_PASSWORD_BYTES {
            return Err(AppError::BadRequest(format!(
                "New password must be between 8 and {MAX_PASSWORD_BYTES} bytes"
            )));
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
                let ip = ctx.client_ip.to_string();
                record_audit(
                    &state.db,
                    AuditEvent {
                        user_id: Some(&auth.user.id),
                        event_type: "auth.password_change.failed",
                        provider: Some("local"),
                        ip_address: Some(&ip),
                        user_agent: ctx.user_agent.as_deref(),
                        details: Some(serde_json::json!({ "reason": "invalid_current_password" })),
                    },
                )
                .await;
                return Err(AppError::BadRequest(
                    "Current password is incorrect".to_string(),
                ));
            }
        } else {
            let local_enabled =
                get_bool_setting(&state.db, &state.secret_key, SETTING_LOCAL_AUTH_ENABLED, true)
                    .await
                    .map_err(AppError::Internal)?;
            if !local_enabled {
                return Err(AppError::Forbidden(
                    "Local password login is disabled by an administrator".to_string(),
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

    let mut out_jar = jar;
    let updated = if changed_email || changed_password {
        active.updated_at = Set(Utc::now().fixed_offset());
        let saved = active.update(&state.db).await.map_err(|e| {
            tracing::warn!(error = ?e, user_id = %auth.user.id, "failed to update profile");
            AppError::Conflict("Could not update profile (email may already be in use)".to_string())
        })?;
        let ip = ctx.client_ip.to_string();
        if changed_password {
            // Revoke all existing sessions and rotate the current interactive session cookie.
            state
                .sessions
                .revoke_all_for_user(&state.db, &auth.user.id)
                .await
                .map_err(AppError::Internal)?;
            if auth.auth_method == AuthMethod::Session {
                let (raw_token, _sid) = state
                    .sessions
                    .create(
                        &state.db,
                        &auth.user.id,
                        Some(ip.clone()),
                        ctx.user_agent.clone(),
                    )
                    .await
                    .map_err(AppError::Internal)?;
                let proxy_snap = state.proxy_config.snapshot();
                out_jar = out_jar.add(build_session_cookie(&proxy_snap, raw_token, ctx.is_https));
            }
        }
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
    Ok((
        out_jar,
        Json(AuthUserResponse {
            id: updated.id,
            username: updated.username,
            email: updated.email,
            roles: auth.roles,
            permissions: auth.permissions.into_iter().collect(),
            auth_method: auth.auth_method,
            preferences,
        }),
    ))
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
    if let Some(ref locale) = patch.locale {
        validate_locale(locale)?;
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
    if patch.locale.is_some() {
        current.locale = patch.locale;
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

async fn setup_list_backups(
    State(state): State<Arc<AppState>>,
) -> Result<Json<Vec<BackupFileInfo>>, AppError> {
    let user_count = users::Entity::find()
        .count(&state.db)
        .await
        .map_err(|e| AppError::Internal(e.into()))?;
    if user_count > 0 {
        return Err(AppError::Conflict(
            "Initial setup has already been completed".to_string(),
        ));
    }
    Ok(Json(tasks::list_backups(&state.config)))
}

async fn setup_restore(
    State(state): State<Arc<AppState>>,
    ctx: RequestContext,
    Query(query): Query<SetupRestoreQuery>,
    body: Bytes,
) -> Result<Json<SetupRestoreResponse>, AppError> {
    let user_count = users::Entity::find()
        .count(&state.db)
        .await
        .map_err(|e| AppError::Internal(e.into()))?;
    if user_count > 0 {
        return Err(AppError::Conflict(
            "Initial setup has already been completed".to_string(),
        ));
    }

    let summary = if let Some(filename) = query.filename.as_deref().filter(|s| !s.trim().is_empty())
    {
        let path = tasks::safe_backup_path(&state.config, filename)
            .map_err(|e| AppError::BadRequest(e.to_string()))?;
        tasks::restore_backup(&state.db, &state.secret_key, &path)
            .await
            .map_err(|e| AppError::BadRequest(e.to_string()))?
    } else {
        if body.is_empty() {
            return Err(AppError::BadRequest(
                "Provide a backup file upload or server backup filename".to_string(),
            ));
        }
        tasks::restore_backup_bytes(&state.db, &state.secret_key, &body)
            .await
            .map_err(|e| AppError::BadRequest(e.to_string()))?
    };

    // Reload in-memory runtime settings so restored proxy/automation settings apply immediately.
    if let Err(err) = state
        .proxy_config
        .load_overrides(&state.db, &state.secret_key)
        .await
    {
        tracing::warn!(error = ?err, "failed to reload proxy_config after setup restore");
    }
    if let Ok(auto_cfg) =
        crate::automation::config::load_automation_config(&state.db, &state.secret_key).await
    {
        state
            .tasks
            .set_interval("completed_download_handling", auto_cfg.cdh_interval_secs)
            .await;
        state
            .tasks
            .set_interval("rss_sync", auto_cfg.rss_interval_secs)
            .await;
        state
            .tasks
            .set_interval("missing_upgrade_sweep", auto_cfg.sweep_interval_secs)
            .await;
    }

    let post_user_count = users::Entity::find()
        .count(&state.db)
        .await
        .map_err(|e| AppError::Internal(e.into()))?;
    let users_restored = post_user_count > 0;

    if users_restored {
        // Ensure restored full backups don't re-trap the admin in the first-run wizard.
        let mut onboarding = load_onboarding_state(&state, post_user_count).await?;
        onboarding.completed = true;
        save_onboarding_state(&state, &onboarding).await?;
    }

    let ip = ctx.client_ip.to_string();
    record_audit(
        &state.db,
        AuditEvent {
            user_id: None,
            event_type: "auth.setup.restored",
            provider: None,
            ip_address: Some(&ip),
            user_agent: ctx.user_agent.as_deref(),
            details: Some(serde_json::json!({
                "schema_version": summary.schema_version,
                "total_records": summary.total_records,
                "users_restored": users_restored,
            })),
        },
    )
    .await;

    Ok(Json(SetupRestoreResponse {
        summary,
        users_restored,
        next: if users_restored {
            "login".to_string()
        } else {
            "admin".to_string()
        },
    }))
}

async fn get_onboarding(
    State(state): State<Arc<AppState>>,
    _auth: AuthUser,
) -> Result<Json<OnboardingResponse>, AppError> {
    let user_count = users::Entity::find()
        .count(&state.db)
        .await
        .map_err(|e| AppError::Internal(e.into()))?;
    let onboarding = load_onboarding_state(&state, user_count).await?;

    let has_tmdb = crate::library::tmdb::load_api_key(&state.db, &state.secret_key)
        .await
        .map(|k| k.is_some())
        .unwrap_or(false);
    let libraries_count = libraries::Entity::find()
        .count(&state.db)
        .await
        .map_err(|e| AppError::Internal(e.into()))?;
    let download_clients_count = download_clients::Entity::find()
        .count(&state.db)
        .await
        .map_err(|e| AppError::Internal(e.into()))?;
    let indexers_count = indexers::Entity::find()
        .count(&state.db)
        .await
        .map_err(|e| AppError::Internal(e.into()))?;
    let media_servers_count = media_servers::Entity::find()
        .count(&state.db)
        .await
        .map_err(|e| AppError::Internal(e.into()))?;
    let notifications_count = notification_channels::Entity::find()
        .count(&state.db)
        .await
        .map_err(|e| AppError::Internal(e.into()))?;

    Ok(Json(OnboardingResponse {
        state: onboarding,
        checklist: OnboardingChecklist {
            has_tmdb,
            libraries_count,
            download_clients_count,
            indexers_count,
            media_servers_count,
            notifications_count,
        },
    }))
}

async fn update_onboarding(
    State(state): State<Arc<AppState>>,
    auth: AuthUser,
    Json(body): Json<UpdateOnboardingRequest>,
) -> Result<Json<OnboardingState>, AppError> {
    auth.require_permission("system.settings")?;

    let user_count = users::Entity::find()
        .count(&state.db)
        .await
        .map_err(|e| AppError::Internal(e.into()))?;
    let mut current = load_onboarding_state(&state, user_count).await?;

    if let Some(completed) = body.completed {
        current.completed = completed;
    }
    if let Some(mode) = body.mode {
        if matches!(mode.as_str(), "quick" | "full") {
            current.mode = mode;
        } else {
            return Err(AppError::BadRequest(format!(
                "Invalid onboarding mode '{mode}': expected 'quick' or 'full'"
            )));
        }
    }
    if let Some(step) = body.current_step {
        if matches!(
            step.as_str(),
            "metadata" | "libraries" | "downloads" | "indexers" | "media_servers" | "finish"
        ) {
            current.current_step = step;
        } else {
            return Err(AppError::BadRequest(format!(
                "Invalid onboarding step '{step}'"
            )));
        }
    }
    if let Some(dismissed) = body.checklist_dismissed {
        current.checklist_dismissed = dismissed;
    }

    save_onboarding_state(&state, &current).await?;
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validate_locale_accepts_auto_and_bcp47_tags() {
        assert!(validate_locale("auto").is_ok());
        assert!(validate_locale("en").is_ok());
        assert!(validate_locale("es").is_ok());
        assert!(validate_locale("pt-BR").is_ok());
        assert!(validate_locale("zh-Hans-CN").is_ok());
    }

    #[test]
    fn validate_locale_rejects_malformed_values() {
        assert!(validate_locale("").is_err());
        assert!(validate_locale("EN").is_err());
        assert!(validate_locale("en_US").is_err());
        assert!(validate_locale("en-").is_err());
        assert!(validate_locale("../etc/passwd").is_err());
        assert!(validate_locale("en; drop table users").is_err());
    }

    #[test]
    fn parse_user_preferences_roundtrips_locale() {
        let prefs = parse_user_preferences(Some(
            r#"{"appearance":{"color_mode":"dark"},"locale":"pt-BR"}"#,
        ));
        assert_eq!(prefs.locale.as_deref(), Some("pt-BR"));
        assert_eq!(
            prefs.appearance.and_then(|a| a.color_mode).as_deref(),
            Some("dark")
        );
    }
}

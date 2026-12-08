use std::collections::BTreeSet;
use std::sync::Arc;

use axum::{
    extract::FromRequestParts,
    http::{header, request::Parts},
};
use axum_extra::extract::CookieJar;
use chrono::Utc;
use sea_orm::{ActiveModelTrait, ColumnTrait, EntityTrait, QueryFilter, Set};
use serde::Serialize;

use crate::{
    auth::{
        permissions::{UserPolicyOverrides, compute_effective_permissions, load_user_roles},
        session::SESSION_COOKIE_NAME,
    },
    crypto::sha256_hex,
    db::entities::{api_keys, users},
    error::AppError,
    middleware::security::API_KEY_HEADER_NAME,
    routes::AppState,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum AuthMethod {
    Session,
    ApiKey,
    ForwardAuth,
}

#[derive(Debug, Clone)]
pub struct AuthUser {
    pub user: users::Model,
    pub roles: Vec<String>,
    pub permissions: BTreeSet<String>,
    pub auth_method: AuthMethod,
    pub session_id: Option<String>,
}

impl AuthUser {
    pub fn has_permission(&self, perm: &str) -> bool {
        self.permissions.contains(perm)
    }

    pub fn require_permission(&self, perm: &str) -> Result<(), AppError> {
        if self.has_permission(perm) {
            Ok(())
        } else {
            Err(AppError::Forbidden(format!(
                "Missing required permission: {perm}"
            )))
        }
    }
}

impl FromRequestParts<Arc<AppState>> for AuthUser {
    type Rejection = AppError;

    async fn from_request_parts(
        parts: &mut Parts,
        state: &Arc<AppState>,
    ) -> Result<Self, Self::Rejection> {
        // 1. Try X-Api-Key or Authorization: Bearer header first (decoupled from browser sessions/CSRF).
        // If either header is present, never fall through to session cookies or forward-auth.
        if let Some(val) = parts.headers.get(API_KEY_HEADER_NAME) {
            let raw_key = val
                .to_str()
                .ok()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .ok_or_else(|| AppError::Unauthorized("Invalid API key".to_string()))?;
            return authenticate_api_key(state, raw_key).await;
        }
        if let Some(val) = parts.headers.get(header::AUTHORIZATION)
            && let Ok(raw) = val.to_str()
        {
            let trimmed = raw.trim();
            if trimmed
                .get(..7)
                .is_some_and(|prefix| prefix.eq_ignore_ascii_case("bearer "))
            {
                let raw_key = trimmed[7..].trim();
                if raw_key.is_empty() {
                    return Err(AppError::Unauthorized("Invalid API key".to_string()));
                }
                return authenticate_api_key(state, raw_key).await;
            }
        }

        // 2. Try browser session cookie.
        let jar = CookieJar::from_headers(&parts.headers);
        if let Some(cookie) = jar.get(SESSION_COOKIE_NAME)
            && let Some(session) = state
                .sessions
                .validate(&state.db, cookie.value())
                .await
                .map_err(AppError::Internal)?
        {
            return load_auth_user(
                state,
                &session.user_id,
                AuthMethod::Session,
                Some(session.session_id),
                None,
            )
            .await;
        }

        // 3. Try Trusted Header / Forward-Auth (strictly gated by TRUSTED_PROXIES).
        let proxy_snap = state.proxy_config.snapshot();
        if let Some(ctx) = parts.extensions.get::<crate::middleware::proxy::RequestContext>()
            && let Some(user) = crate::auth::forward_auth::try_authenticate(
                &state.db,
                &state.secret_key,
                &proxy_snap,
                &state.http_client,
                &state.jwks_cache,
                ctx,
                &parts.headers,
            )
            .await?
        {
            return load_auth_user(state, &user.id, AuthMethod::ForwardAuth, None, None).await;
        }

        Err(AppError::Unauthorized("Authentication required".to_string()))
    }
}

pub(crate) async fn authenticate_api_key(
    state: &Arc<AppState>,
    raw_key: &str,
) -> Result<AuthUser, AppError> {
    let key_hash = sha256_hex(raw_key);
    let Some(key_row) = api_keys::Entity::find()
        .filter(api_keys::Column::KeyHash.eq(&key_hash))
        .one(&state.db)
        .await
        .map_err(|e| AppError::Internal(e.into()))?
    else {
        return Err(AppError::Unauthorized("Invalid API key".to_string()));
    };

    let scopes: Option<BTreeSet<String>> = match key_row.scopes.as_deref() {
        Some(raw) => {
            let parsed: Vec<String> = serde_json::from_str(raw).map_err(|e| {
                tracing::error!(key_id = %key_row.id, error = ?e, "failed to parse API key scopes");
                AppError::Internal(anyhow::anyhow!("Corrupted API key scopes"))
            })?;
            Some(parsed.into_iter().collect())
        }
        None => None,
    };

    let user_id = key_row.user_id.clone();
    let key_id = key_row.id.clone();

    // Debounce `last_used_at` DB writes (at most once per 5 minutes per key) to
    // prevent SQLite write contention under high-frequency API pollers.
    if state.api_key_touch_cache.get(&key_id).await.is_none() {
        state.api_key_touch_cache.insert(key_id, ()).await;
        let mut active: api_keys::ActiveModel = key_row.into();
        active.last_used_at = Set(Some(Utc::now().fixed_offset()));
        let _ = active.update(&state.db).await;
    }

    load_auth_user(state, &user_id, AuthMethod::ApiKey, None, scopes).await
}

async fn load_auth_user(
    state: &Arc<AppState>,
    user_id: &str,
    auth_method: AuthMethod,
    session_id: Option<String>,
    api_key_scopes: Option<BTreeSet<String>>,
) -> Result<AuthUser, AppError> {
    let Some(user) = users::Entity::find_by_id(user_id)
        .one(&state.db)
        .await
        .map_err(|e| AppError::Internal(e.into()))?
    else {
        return Err(AppError::Unauthorized("User account not found".to_string()));
    };

    if user.disabled {
        return Err(AppError::Forbidden("User account is disabled".to_string()));
    }

    let role_models = load_user_roles(&state.db, &user.id)
        .await
        .map_err(AppError::Internal)?;

    let overrides: Option<UserPolicyOverrides> = user
        .policy_overrides
        .as_deref()
        .and_then(|raw| serde_json::from_str(raw).ok());

    let mut permissions = compute_effective_permissions(&role_models, overrides.as_ref());
    if let Some(scopes) = api_key_scopes {
        // Explicit API key scopes narrow (intersect with) the user's effective permissions.
        permissions = permissions.intersection(&scopes).cloned().collect();
    }

    let roles = role_models.into_iter().map(|r| r.name).collect();

    Ok(AuthUser {
        user,
        roles,
        permissions,
        auth_method,
        session_id,
    })
}

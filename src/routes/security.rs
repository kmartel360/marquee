use std::collections::{BTreeSet, HashMap};
use std::sync::Arc;

use axum::{
    Json, Router,
    extract::{Path, Query, State},
    http::StatusCode,
    response::IntoResponse,
    routing::{delete, get, post},
};
use axum_extra::extract::cookie::CookieJar;
use chrono::Utc;
use sea_orm::{ActiveModelTrait, ColumnTrait, EntityTrait, QueryFilter, QueryOrder, QuerySelect, Set};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::{
    auth::{
        audit::{AuditEvent, record_audit},
        extractor::{AuthMethod, AuthUser},
        permissions::{
            ALL_PERMISSIONS, UserPolicyOverrides, compute_effective_permissions, load_user_roles,
        },
    },
    crypto::{generate_opaque_token, sha256_hex},
    db::entities::{api_keys, audit_logs, sessions, users},
    error::AppError,
    middleware::proxy::RequestContext,
    routes::AppState,
};

fn require_interactive_auth(auth: &AuthUser) -> Result<(), AppError> {
    if auth.auth_method == AuthMethod::ApiKey {
        return Err(AppError::Forbidden(
            "API keys cannot manage sessions or API keys; use an interactive login session"
                .to_string(),
        ));
    }
    Ok(())
}

async fn ensure_caller_dominates_target_user(
    db: &sea_orm::DatabaseConnection,
    auth: &AuthUser,
    target_user_id: &str,
    action: &str,
) -> Result<(), AppError> {
    let Some(target_user) = users::Entity::find_by_id(target_user_id)
        .one(db)
        .await
        .map_err(|e| AppError::Internal(e.into()))?
    else {
        return Ok(());
    };
    let target_roles = load_user_roles(db, target_user_id)
        .await
        .map_err(AppError::Internal)?;
    let target_overrides: Option<UserPolicyOverrides> = target_user
        .policy_overrides
        .as_deref()
        .and_then(|s| serde_json::from_str(s).ok());
    let effective = compute_effective_permissions(&target_roles, target_overrides.as_ref());
    for perm in &effective {
        if !auth.has_permission(perm) {
            return Err(AppError::Forbidden(format!(
                "Cannot {action} for a user with higher privileges (missing permission: {perm})"
            )));
        }
    }
    Ok(())
}

#[derive(Serialize)]
struct SessionView {
    id: String,
    user_id: String,
    ip_address: Option<String>,
    user_agent: Option<String>,
    created_at: String,
    expires_at: String,
    is_current: bool,
}

#[derive(Serialize)]
struct ApiKeyView {
    id: String,
    name: String,
    key_prefix: String,
    scopes: Option<Vec<String>>,
    last_used_at: Option<String>,
    created_at: String,
}

#[derive(Deserialize)]
struct CreateApiKeyRequest {
    name: String,
    scopes: Option<Vec<String>>,
}

#[derive(Serialize)]
struct CreateApiKeyResponse {
    key: ApiKeyView,
    /// Shown ONCE on creation; never retrievable again.
    raw_key: String,
}

#[derive(Deserialize)]
struct AuditQuery {
    limit: Option<u64>,
    event_prefix: Option<String>,
}

#[derive(Serialize)]
struct AuditLogView {
    id: String,
    user_id: Option<String>,
    username: Option<String>,
    event_type: String,
    provider: Option<String>,
    ip_address: Option<String>,
    user_agent: Option<String>,
    details: Option<serde_json::Value>,
    created_at: String,
}

pub fn router() -> Router<Arc<AppState>> {
    Router::new()
        .route("/sessions", get(list_sessions))
        .route("/sessions/{id}", delete(revoke_session))
        .route("/sessions/revoke-all", post(revoke_all_sessions))
        .route("/api-keys", get(list_api_keys).post(create_api_key))
        .route("/api-keys/{id}", delete(delete_api_key))
        .route("/audit-logs", get(list_audit_logs))
}

async fn list_sessions(
    State(state): State<Arc<AppState>>,
    auth: AuthUser,
) -> Result<Json<Vec<SessionView>>, AppError> {
    require_interactive_auth(&auth)?;
    let now = Utc::now().fixed_offset();
    let rows = sessions::Entity::find()
        .filter(sessions::Column::UserId.eq(&auth.user.id))
        .filter(sessions::Column::ExpiresAt.gt(now))
        .order_by_desc(sessions::Column::CreatedAt)
        .all(&state.db)
        .await
        .map_err(|e| AppError::Internal(e.into()))?;

    let views = rows
        .into_iter()
        .map(|s| {
            let is_current = auth.session_id.as_deref() == Some(s.id.as_str());
            SessionView {
                id: s.id,
                user_id: s.user_id,
                ip_address: s.ip_address,
                user_agent: s.user_agent,
                created_at: s.created_at.to_rfc3339(),
                expires_at: s.expires_at.to_rfc3339(),
                is_current,
            }
        })
        .collect();

    Ok(Json(views))
}

async fn revoke_session(
    State(state): State<Arc<AppState>>,
    auth: AuthUser,
    ctx: RequestContext,
    jar: CookieJar,
    Path(session_id): Path<String>,
) -> Result<impl IntoResponse, AppError> {
    require_interactive_auth(&auth)?;
    let Some(row) = sessions::Entity::find_by_id(&session_id)
        .one(&state.db)
        .await
        .map_err(|e| AppError::Internal(e.into()))?
    else {
        return Err(AppError::NotFound);
    };

    if row.user_id != auth.user.id {
        if !auth.has_permission("system.users") {
            return Err(AppError::Forbidden(
                "Cannot revoke another user's session".to_string(),
            ));
        }
        ensure_caller_dominates_target_user(&state.db, &auth, &row.user_id, "revoke session")
            .await?;
    }

    state
        .sessions
        .revoke_by_id(&state.db, &session_id)
        .await
        .map_err(AppError::Internal)?;

    let ip = ctx.client_ip.to_string();
    record_audit(
        &state.db,
        AuditEvent {
            user_id: Some(&auth.user.id),
            event_type: "security.session.revoked",
            provider: None,
            ip_address: Some(&ip),
            user_agent: ctx.user_agent.as_deref(),
            details: Some(serde_json::json!({
                "session_id": session_id,
                "target_user_id": row.user_id,
            })),
        },
    )
    .await;

    let out_jar = if auth.session_id.as_deref() == Some(session_id.as_str()) {
        let proxy_snap = state.proxy_config.snapshot();
        jar.add(crate::routes::auth::build_removal_cookie(
            &proxy_snap,
            ctx.is_https,
        ))
    } else {
        jar
    };

    Ok((StatusCode::NO_CONTENT, out_jar))
}

async fn revoke_all_sessions(
    State(state): State<Arc<AppState>>,
    auth: AuthUser,
    ctx: RequestContext,
    jar: CookieJar,
) -> Result<impl IntoResponse, AppError> {
    require_interactive_auth(&auth)?;
    state
        .sessions
        .revoke_all_for_user(&state.db, &auth.user.id)
        .await
        .map_err(AppError::Internal)?;

    let ip = ctx.client_ip.to_string();
    record_audit(
        &state.db,
        AuditEvent {
            user_id: Some(&auth.user.id),
            event_type: "security.sessions.revoked_all",
            provider: None,
            ip_address: Some(&ip),
            user_agent: ctx.user_agent.as_deref(),
            details: None,
        },
    )
    .await;

    let proxy_snap = state.proxy_config.snapshot();
    let removal = crate::routes::auth::build_removal_cookie(&proxy_snap, ctx.is_https);
    Ok((StatusCode::NO_CONTENT, jar.add(removal)))
}

async fn list_api_keys(
    State(state): State<Arc<AppState>>,
    auth: AuthUser,
) -> Result<Json<Vec<ApiKeyView>>, AppError> {
    require_interactive_auth(&auth)?;
    let rows = api_keys::Entity::find()
        .filter(api_keys::Column::UserId.eq(&auth.user.id))
        .order_by_desc(api_keys::Column::CreatedAt)
        .all(&state.db)
        .await
        .map_err(|e| AppError::Internal(e.into()))?;

    Ok(Json(rows.into_iter().map(key_to_view).collect()))
}

async fn create_api_key(
    State(state): State<Arc<AppState>>,
    auth: AuthUser,
    ctx: RequestContext,
    Json(body): Json<CreateApiKeyRequest>,
) -> Result<(StatusCode, Json<CreateApiKeyResponse>), AppError> {
    require_interactive_auth(&auth)?;
    let name = body.name.trim().to_string();
    if name.is_empty() || name.len() > 128 {
        return Err(AppError::BadRequest(
            "API key name must be between 1 and 128 characters".to_string(),
        ));
    }

    let normalized_scopes: Option<Vec<String>> = if let Some(scopes) = &body.scopes {
        if scopes.is_empty() {
            return Err(AppError::BadRequest(
                "API key scopes cannot be empty; omit scopes for full account access".to_string(),
            ));
        }
        let mut dedup = BTreeSet::new();
        for scope in scopes {
            if !ALL_PERMISSIONS.contains(&scope.as_str()) {
                return Err(AppError::BadRequest(format!(
                    "Unknown API key scope: {scope}"
                )));
            }
            if !auth.has_permission(scope) {
                return Err(AppError::Forbidden(format!(
                    "Cannot grant scope '{scope}' that your account does not hold"
                )));
            }
            dedup.insert(scope.clone());
        }
        Some(dedup.into_iter().collect())
    } else {
        None
    };

    let raw_key = format!("mq_{}", generate_opaque_token());
    let prefix = raw_key.chars().take(12).collect::<String>();
    let key_hash = sha256_hex(&raw_key);

    let scopes_json = match &normalized_scopes {
        Some(list) => Some(serde_json::to_string(list).map_err(|e| AppError::Internal(e.into()))?),
        None => None,
    };

    let created = api_keys::ActiveModel {
        id: Set(Uuid::new_v4().to_string()),
        user_id: Set(auth.user.id.clone()),
        name: Set(name.clone()),
        key_prefix: Set(prefix),
        key_hash: Set(key_hash),
        scopes: Set(scopes_json),
        last_used_at: Set(None),
        created_at: Set(Utc::now().fixed_offset()),
    }
    .insert(&state.db)
    .await
    .map_err(|e| AppError::Internal(e.into()))?;

    let ip = ctx.client_ip.to_string();
    record_audit(
        &state.db,
        AuditEvent {
            user_id: Some(&auth.user.id),
            event_type: "security.api_key.created",
            provider: None,
            ip_address: Some(&ip),
            user_agent: ctx.user_agent.as_deref(),
            details: Some(serde_json::json!({
                "name": name,
                "scopes": normalized_scopes.as_deref().map(|s| serde_json::json!(s)).unwrap_or_else(|| serde_json::json!("full")),
            })),
        },
    )
    .await;

    Ok((
        StatusCode::CREATED,
        Json(CreateApiKeyResponse {
            key: key_to_view(created),
            raw_key,
        }),
    ))
}

async fn delete_api_key(
    State(state): State<Arc<AppState>>,
    auth: AuthUser,
    ctx: RequestContext,
    Path(key_id): Path<String>,
) -> Result<StatusCode, AppError> {
    require_interactive_auth(&auth)?;
    let Some(row) = api_keys::Entity::find_by_id(&key_id)
        .one(&state.db)
        .await
        .map_err(|e| AppError::Internal(e.into()))?
    else {
        return Err(AppError::NotFound);
    };

    if row.user_id != auth.user.id {
        if !auth.has_permission("system.users") {
            return Err(AppError::Forbidden(
                "Cannot delete another user's API key".to_string(),
            ));
        }
        ensure_caller_dominates_target_user(&state.db, &auth, &row.user_id, "delete API key")
            .await?;
    }

    api_keys::Entity::delete_by_id(&key_id)
        .exec(&state.db)
        .await
        .map_err(|e| AppError::Internal(e.into()))?;

    let ip = ctx.client_ip.to_string();
    record_audit(
        &state.db,
        AuditEvent {
            user_id: Some(&auth.user.id),
            event_type: "security.api_key.deleted",
            provider: None,
            ip_address: Some(&ip),
            user_agent: ctx.user_agent.as_deref(),
            details: Some(serde_json::json!({
                "key_id": key_id,
                "name": row.name,
                "target_user_id": row.user_id,
            })),
        },
    )
    .await;

    Ok(StatusCode::NO_CONTENT)
}

async fn list_audit_logs(
    State(state): State<Arc<AppState>>,
    auth: AuthUser,
    Query(query): Query<AuditQuery>,
) -> Result<Json<Vec<AuditLogView>>, AppError> {
    auth.require_permission("system.audit")?;

    let limit = query.limit.unwrap_or(100).min(500);
    let mut finder = audit_logs::Entity::find().order_by_desc(audit_logs::Column::CreatedAt);
    if let Some(prefix) = query
        .event_prefix
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        finder = finder.filter(audit_logs::Column::EventType.starts_with(prefix));
    }

    let rows = finder
        .limit(limit)
        .all(&state.db)
        .await
        .map_err(|e| AppError::Internal(e.into()))?;

    let user_ids: Vec<String> = rows
        .iter()
        .filter_map(|r| r.user_id.clone())
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect();

    let username_map: HashMap<String, String> = if user_ids.is_empty() {
        HashMap::new()
    } else {
        users::Entity::find()
            .filter(users::Column::Id.is_in(user_ids))
            .all(&state.db)
            .await
            .map_err(|e| AppError::Internal(e.into()))?
            .into_iter()
            .map(|u| (u.id, u.username))
            .collect()
    };

    let views = rows
        .into_iter()
        .map(|a| {
            let username = a
                .user_id
                .as_deref()
                .and_then(|uid| username_map.get(uid).cloned());
            AuditLogView {
                id: a.id,
                user_id: a.user_id,
                username,
                event_type: a.event_type,
                provider: a.provider,
                ip_address: a.ip_address,
                user_agent: a.user_agent,
                details: a.details.as_deref().and_then(|s| serde_json::from_str(s).ok()),
                created_at: a.created_at.to_rfc3339(),
            }
        })
        .collect();

    Ok(Json(views))
}

fn key_to_view(k: api_keys::Model) -> ApiKeyView {
    let scopes = k
        .scopes
        .as_deref()
        .and_then(|s| serde_json::from_str(s).ok());
    ApiKeyView {
        id: k.id,
        name: k.name,
        key_prefix: k.key_prefix,
        scopes,
        last_used_at: k.last_used_at.map(|t| t.to_rfc3339()),
        created_at: k.created_at.to_rfc3339(),
    }
}

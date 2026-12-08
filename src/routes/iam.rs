use std::collections::BTreeSet;
use std::sync::Arc;

use axum::{
    Json, Router,
    extract::{Path, State},
    http::StatusCode,
    routing::{get, patch},
};
use chrono::Utc;
use sea_orm::{
    ActiveModelTrait, ColumnTrait, EntityTrait, QueryFilter, QueryOrder, Set, TransactionTrait,
};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::{
    auth::{
        audit::{AuditEvent, record_audit},
        extractor::AuthUser,
        permissions::{
            ALL_PERMISSIONS, ROLE_ADMIN, UserPolicyOverrides,
            compute_effective_permissions, ensure_not_last_admin, expand_role_permissions,
            is_builtin_role, load_user_roles,
        },
    },
    crypto::{MAX_PASSWORD_BYTES, hash_password},
    db::entities::{roles, user_roles, users},
    error::AppError,
    middleware::proxy::RequestContext,
    routes::AppState,
};

#[derive(Serialize)]
struct UserView {
    id: String,
    username: String,
    email: Option<String>,
    disabled: bool,
    roles: Vec<String>,
    policy_overrides: Option<UserPolicyOverrides>,
    created_at: String,
}

#[derive(Serialize)]
struct RoleView {
    id: String,
    name: String,
    description: String,
    is_system: bool,
    is_builtin: bool,
    permissions: Vec<String>,
}

#[derive(Serialize)]
struct RolesListResponse {
    roles: Vec<RoleView>,
    all_permissions: Vec<&'static str>,
}

#[derive(Deserialize)]
struct CreateUserRequest {
    username: String,
    email: Option<String>,
    password: String,
    role_names: Vec<String>,
}

/// Distinguishes an omitted JSON field (`None`) from an explicit `null` (`Some(None)`).
fn deserialize_double_option<'de, T, D>(deserializer: D) -> Result<Option<Option<T>>, D::Error>
where
    T: Deserialize<'de>,
    D: serde::Deserializer<'de>,
{
    Deserialize::deserialize(deserializer).map(Some)
}

#[derive(Deserialize)]
struct UpdateUserRequest {
    disabled: Option<bool>,
    /// When `Some(s)`: sets email to trimmed lowercase `s`, or clears it if `s` is blank.
    email: Option<String>,
    /// When `Some(pw)` (non-empty): resets the user's local password and revokes their sessions.
    new_password: Option<String>,
    role_names: Option<Vec<String>>,
    #[serde(default, deserialize_with = "deserialize_double_option")]
    policy_overrides: Option<Option<UserPolicyOverrides>>,
}

#[derive(Deserialize)]
struct CreateRoleRequest {
    name: String,
    #[serde(default)]
    description: String,
    permissions: Vec<String>,
}

#[derive(Deserialize)]
struct UpdateRoleRequest {
    description: Option<String>,
    permissions: Option<Vec<String>>,
}

pub fn router() -> Router<Arc<AppState>> {
    Router::new()
        .route("/users", get(list_users).post(create_user))
        .route("/users/{id}", patch(update_user).delete(delete_user))
        .route("/roles", get(list_roles).post(create_role))
        .route("/roles/{id}", patch(update_role).delete(delete_role))
}

/// Validates a permission list against `ALL_PERMISSIONS` and enforces the
/// no-privilege-escalation rule: a caller may only grant/modify permissions
/// they themselves hold.
fn validate_permission_list(
    auth: &AuthUser,
    perms: &[String],
    allow_wildcard: bool,
) -> Result<(), AppError> {
    for p in perms {
        if p == "*" && allow_wildcard {
            if !ALL_PERMISSIONS.iter().all(|req| auth.has_permission(req)) {
                return Err(AppError::Forbidden(
                    "Cannot grant wildcard permissions you do not hold".to_string(),
                ));
            }
            continue;
        }
        if !ALL_PERMISSIONS.contains(&p.as_str()) {
            return Err(AppError::BadRequest(format!("Unknown permission: {p}")));
        }
        if !auth.has_permission(p) {
            return Err(AppError::Forbidden(format!(
                "Cannot grant or modify permission you do not hold: {p}"
            )));
        }
    }
    Ok(())
}

/// Ensures the caller holds every permission in `target_perms`.
fn ensure_caller_dominates_permissions(
    auth: &AuthUser,
    target_perms: &BTreeSet<String>,
    action: &str,
) -> Result<(), AppError> {
    for p in target_perms {
        if !auth.has_permission(p) {
            return Err(AppError::Forbidden(format!(
                "Cannot {action} with higher privileges (missing permission: {p})"
            )));
        }
    }
    Ok(())
}

/// Ensures the caller holds every permission granted by `role_models`.
fn ensure_caller_dominates_roles(
    auth: &AuthUser,
    role_models: &[roles::Model],
    action: &str,
) -> Result<(), AppError> {
    let mut union = BTreeSet::new();
    for r in role_models {
        union.extend(expand_role_permissions(r));
    }
    ensure_caller_dominates_permissions(auth, &union, action)
}

/// Validates per-user permission overrides against `ALL_PERMISSIONS` and the
/// caller's own permissions.
fn validate_user_overrides(auth: &AuthUser, overrides: &UserPolicyOverrides) -> Result<(), AppError> {
    validate_permission_list(auth, &overrides.grant_permissions, false)?;
    validate_permission_list(auth, &overrides.deny_permissions, false)?;
    Ok(())
}

async fn list_users(
    State(state): State<Arc<AppState>>,
    auth: AuthUser,
) -> Result<Json<Vec<UserView>>, AppError> {
    auth.require_permission("system.users")?;

    let all_users = users::Entity::find()
        .order_by_asc(users::Column::CreatedAt)
        .all(&state.db)
        .await
        .map_err(|e| AppError::Internal(e.into()))?;

    let mut views = Vec::with_capacity(all_users.len());
    for u in all_users {
        let user_role_models = load_user_roles(&state.db, &u.id)
            .await
            .map_err(AppError::Internal)?;
        let overrides = u
            .policy_overrides
            .as_deref()
            .and_then(|s| serde_json::from_str(s).ok());
        views.push(UserView {
            id: u.id,
            username: u.username,
            email: u.email,
            disabled: u.disabled,
            roles: user_role_models.into_iter().map(|r| r.name).collect(),
            policy_overrides: overrides,
            created_at: u.created_at.to_rfc3339(),
        });
    }

    Ok(Json(views))
}

async fn create_user(
    State(state): State<Arc<AppState>>,
    auth: AuthUser,
    ctx: RequestContext,
    Json(body): Json<CreateUserRequest>,
) -> Result<(StatusCode, Json<UserView>), AppError> {
    auth.require_permission("system.users")?;

    let username = body.username.trim().to_string();
    if username.len() < 2 || username.len() > 64 {
        return Err(AppError::BadRequest(
            "Username must be between 2 and 64 characters".to_string(),
        ));
    }
    if body.password.len() < 8 {
        return Err(AppError::BadRequest(
            "Password must be at least 8 characters".to_string(),
        ));
    }
    if body.password.len() > MAX_PASSWORD_BYTES {
        return Err(AppError::BadRequest(format!(
            "Password must be at most {MAX_PASSWORD_BYTES} bytes"
        )));
    }

    let email = body
        .email
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_lowercase);

    let pw = body.password.clone();
    let hash = tokio::task::spawn_blocking(move || hash_password(&pw))
        .await
        .map_err(|e| AppError::Internal(e.into()))?
        .map_err(AppError::Internal)?;

    let desired_roles = if body.role_names.is_empty() {
        vec!["User".to_string()]
    } else {
        body.role_names.clone()
    };

    let matched_roles = roles::Entity::find()
        .filter(roles::Column::Name.is_in(desired_roles))
        .all(&state.db)
        .await
        .map_err(|e| AppError::Internal(e.into()))?;

    if matched_roles.is_empty() {
        return Err(AppError::BadRequest("No valid roles specified".to_string()));
    }
    ensure_caller_dominates_roles(&auth, &matched_roles, "assign role")?;

    let user_id = Uuid::new_v4().to_string();
    let now = Utc::now().fixed_offset();

    let txn = state
        .db
        .begin()
        .await
        .map_err(|e| AppError::Internal(e.into()))?;

    let created = users::ActiveModel {
        id: Set(user_id.clone()),
        username: Set(username.clone()),
        email: Set(email),
        password_hash: Set(Some(hash)),
        disabled: Set(false),
        policy_overrides: Set(None),
        preferences: Set(None),
        created_at: Set(now),
        updated_at: Set(now),
    }
    .insert(&txn)
    .await
    .map_err(|e| {
        tracing::warn!(error = ?e, username = %username, "failed to create user");
        AppError::Conflict("Unable to create user (username or email may already exist)".to_string())
    })?;

    let mut role_names = Vec::new();
    for r in matched_roles {
        role_names.push(r.name);
        user_roles::ActiveModel {
            user_id: Set(user_id.clone()),
            role_id: Set(r.id),
            source: Set("manual".to_string()),
        }
        .insert(&txn)
        .await
        .map_err(|e| AppError::Internal(e.into()))?;
    }

    txn.commit()
        .await
        .map_err(|e| AppError::Internal(e.into()))?;

    let ip = ctx.client_ip.to_string();
    record_audit(
        &state.db,
        AuditEvent {
            user_id: Some(&auth.user.id),
            event_type: "iam.user.created",
            provider: Some("local"),
            ip_address: Some(&ip),
            user_agent: ctx.user_agent.as_deref(),
            details: Some(serde_json::json!({ "target_user": username, "roles": role_names })),
        },
    )
    .await;

    Ok((
        StatusCode::CREATED,
        Json(UserView {
            id: created.id,
            username: created.username,
            email: created.email,
            disabled: created.disabled,
            roles: role_names,
            policy_overrides: None,
            created_at: created.created_at.to_rfc3339(),
        }),
    ))
}

async fn update_user(
    State(state): State<Arc<AppState>>,
    auth: AuthUser,
    ctx: RequestContext,
    Path(target_id): Path<String>,
    Json(body): Json<UpdateUserRequest>,
) -> Result<Json<UserView>, AppError> {
    auth.require_permission("system.users")?;

    let Some(user) = users::Entity::find_by_id(&target_id)
        .one(&state.db)
        .await
        .map_err(|e| AppError::Internal(e.into()))?
    else {
        return Err(AppError::NotFound);
    };

    // Enforce no-privilege-escalation: caller must dominate target user's current
    // effective permissions before modifying them.
    let existing_roles = load_user_roles(&state.db, &target_id)
        .await
        .map_err(AppError::Internal)?;
    let existing_overrides: Option<UserPolicyOverrides> = user
        .policy_overrides
        .as_deref()
        .and_then(|s| serde_json::from_str(s).ok());
    let current_effective =
        compute_effective_permissions(&existing_roles, existing_overrides.as_ref());
    ensure_caller_dominates_permissions(&auth, &current_effective, "modify user")?;

    // Validate requested overrides and roles before mutating anything.
    if let Some(Some(ref ov)) = body.policy_overrides {
        validate_user_overrides(&auth, ov)?;
    }

    let matched_roles = if let Some(ref role_names) = body.role_names {
        let matched = roles::Entity::find()
            .filter(roles::Column::Name.is_in(role_names.clone()))
            .all(&state.db)
            .await
            .map_err(|e| AppError::Internal(e.into()))?;
        if matched.is_empty() {
            return Err(AppError::BadRequest(
                "At least one valid role is required".to_string(),
            ));
        }
        ensure_caller_dominates_roles(&auth, &matched, "assign role")?;
        Some(matched)
    } else {
        None
    };

    // Enforce no-privilege-escalation on the *resulting* effective permissions too:
    // clearing or narrowing `deny_permissions` must never grant a permission the caller
    // does not hold (including on the caller's own account).
    let next_roles = matched_roles.as_deref().unwrap_or(&existing_roles);
    let next_overrides = match &body.policy_overrides {
        Some(ov) => ov.as_ref(),
        None => existing_overrides.as_ref(),
    };
    let next_effective = compute_effective_permissions(next_roles, next_overrides);
    ensure_caller_dominates_permissions(&auth, &next_effective, "grant permissions to user")?;

    // Validate optional admin password reset before mutating anything.
    let new_password_hash = if let Some(ref raw_pw) = body.new_password {
        if raw_pw.is_empty() {
            None
        } else {
            if raw_pw.len() < 8 {
                return Err(AppError::BadRequest(
                    "New password must be at least 8 characters".to_string(),
                ));
            }
            if raw_pw.len() > MAX_PASSWORD_BYTES {
                return Err(AppError::BadRequest(format!(
                    "New password must be at most {MAX_PASSWORD_BYTES} bytes"
                )));
            }
            let pw = raw_pw.clone();
            let hashed = tokio::task::spawn_blocking(move || hash_password(&pw))
                .await
                .map_err(|e| AppError::Internal(e.into()))?
                .map_err(AppError::Internal)?;
            Some(hashed)
        }
    } else {
        None
    };

    // Enforce last-admin protection when disabling or removing Admin role.
    let removing_admin = matched_roles
        .as_ref()
        .is_some_and(|list| !list.iter().any(|r| r.name == ROLE_ADMIN));
    if body.disabled == Some(true) || removing_admin {
        ensure_not_last_admin(&state.db, &target_id)
            .await
            .map_err(|e| AppError::BadRequest(e.to_string()))?;
    }

    let txn = state
        .db
        .begin()
        .await
        .map_err(|e| AppError::Internal(e.into()))?;

    let mut active: users::ActiveModel = user.into();
    let mut changed_email = false;
    let reset_password = new_password_hash.is_some();
    if let Some(disabled) = body.disabled {
        active.disabled = Set(disabled);
    }
    if let Some(ref raw_email) = body.email {
        let normalized = raw_email.trim().to_lowercase();
        active.email = Set(if normalized.is_empty() {
            None
        } else {
            Some(normalized)
        });
        changed_email = true;
    }
    if let Some(hash) = new_password_hash {
        active.password_hash = Set(Some(hash));
    }
    if let Some(ov) = body.policy_overrides {
        let serialized = match ov {
            Some(v) => Some(serde_json::to_string(&v).map_err(|e| AppError::Internal(e.into()))?),
            None => None,
        };
        active.policy_overrides = Set(serialized);
    }
    active.updated_at = Set(Utc::now().fixed_offset());

    let updated = active
        .update(&txn)
        .await
        .map_err(|e| {
            if changed_email {
                AppError::Conflict("Unable to update user (email may already be in use)".to_string())
            } else {
                AppError::Internal(e.into())
            }
        })?;

    if let Some(matched) = matched_roles {
        user_roles::Entity::delete_many()
            .filter(user_roles::Column::UserId.eq(&target_id))
            .exec(&txn)
            .await
            .map_err(|e| AppError::Internal(e.into()))?;

        for r in matched {
            user_roles::ActiveModel {
                user_id: Set(target_id.clone()),
                role_id: Set(r.id),
                source: Set("manual".to_string()),
            }
            .insert(&txn)
            .await
            .map_err(|e| AppError::Internal(e.into()))?;
        }
    }

    txn.commit()
        .await
        .map_err(|e| AppError::Internal(e.into()))?;

    if body.disabled == Some(true) || reset_password {
        let _ = state.sessions.revoke_all_for_user(&state.db, &target_id).await;
    }

    let final_roles = load_user_roles(&state.db, &target_id)
        .await
        .map_err(AppError::Internal)?;
    let overrides = updated
        .policy_overrides
        .as_deref()
        .and_then(|s| serde_json::from_str(s).ok());

    let ip = ctx.client_ip.to_string();
    record_audit(
        &state.db,
        AuditEvent {
            user_id: Some(&auth.user.id),
            event_type: "iam.user.updated",
            provider: None,
            ip_address: Some(&ip),
            user_agent: ctx.user_agent.as_deref(),
            details: Some(serde_json::json!({
                "target_user_id": target_id,
                "changed_email": changed_email,
                "reset_password": reset_password,
            })),
        },
    )
    .await;

    Ok(Json(UserView {
        id: updated.id,
        username: updated.username,
        email: updated.email,
        disabled: updated.disabled,
        roles: final_roles.into_iter().map(|r| r.name).collect(),
        policy_overrides: overrides,
        created_at: updated.created_at.to_rfc3339(),
    }))
}

async fn delete_user(
    State(state): State<Arc<AppState>>,
    auth: AuthUser,
    ctx: RequestContext,
    Path(target_id): Path<String>,
) -> Result<StatusCode, AppError> {
    auth.require_permission("system.users")?;

    let Some(user) = users::Entity::find_by_id(&target_id)
        .one(&state.db)
        .await
        .map_err(|e| AppError::Internal(e.into()))?
    else {
        return Err(AppError::NotFound);
    };

    let existing_roles = load_user_roles(&state.db, &target_id)
        .await
        .map_err(AppError::Internal)?;
    let existing_overrides: Option<UserPolicyOverrides> = user
        .policy_overrides
        .as_deref()
        .and_then(|s| serde_json::from_str(s).ok());
    let current_effective =
        compute_effective_permissions(&existing_roles, existing_overrides.as_ref());
    ensure_caller_dominates_permissions(&auth, &current_effective, "delete user")?;

    ensure_not_last_admin(&state.db, &target_id)
        .await
        .map_err(|e| AppError::BadRequest(e.to_string()))?;

    let _ = state.sessions.revoke_all_for_user(&state.db, &target_id).await;

    let res = users::Entity::delete_by_id(&target_id)
        .exec(&state.db)
        .await
        .map_err(|e| AppError::Internal(e.into()))?;

    if res.rows_affected == 0 {
        return Err(AppError::NotFound);
    }

    let ip = ctx.client_ip.to_string();
    record_audit(
        &state.db,
        AuditEvent {
            user_id: Some(&auth.user.id),
            event_type: "iam.user.deleted",
            provider: None,
            ip_address: Some(&ip),
            user_agent: ctx.user_agent.as_deref(),
            details: Some(serde_json::json!({ "target_user_id": target_id })),
        },
    )
    .await;

    Ok(StatusCode::NO_CONTENT)
}

async fn list_roles(
    State(state): State<Arc<AppState>>,
    auth: AuthUser,
) -> Result<Json<RolesListResponse>, AppError> {
    auth.require_permission("system.users")?;

    let all = roles::Entity::find()
        .order_by_desc(roles::Column::IsSystem)
        .order_by_asc(roles::Column::Name)
        .all(&state.db)
        .await
        .map_err(|e| AppError::Internal(e.into()))?;

    let views = all.into_iter().map(role_to_view).collect();

    Ok(Json(RolesListResponse {
        roles: views,
        all_permissions: ALL_PERMISSIONS.to_vec(),
    }))
}

async fn create_role(
    State(state): State<Arc<AppState>>,
    auth: AuthUser,
    ctx: RequestContext,
    Json(body): Json<CreateRoleRequest>,
) -> Result<(StatusCode, Json<RoleView>), AppError> {
    auth.require_permission("system.users")?;

    let name = body.name.trim().to_string();
    if name.len() < 2 || name.len() > 64 {
        return Err(AppError::BadRequest(
            "Role name must be between 2 and 64 characters".to_string(),
        ));
    }

    validate_permission_list(&auth, &body.permissions, true)?;

    let now = Utc::now().fixed_offset();
    let created = roles::ActiveModel {
        id: Set(Uuid::new_v4().to_string()),
        name: Set(name.clone()),
        description: Set(body.description),
        is_system: Set(false),
        permissions: Set(
            serde_json::to_string(&body.permissions).map_err(|e| AppError::Internal(e.into()))?,
        ),
        policy: Set("{}".to_string()),
        created_at: Set(now),
        updated_at: Set(now),
    }
    .insert(&state.db)
    .await
    .map_err(|e| {
        tracing::warn!(error = ?e, "failed to create role");
        AppError::Conflict("Unable to create role (role name may already exist)".to_string())
    })?;

    let ip = ctx.client_ip.to_string();
    record_audit(
        &state.db,
        AuditEvent {
            user_id: Some(&auth.user.id),
            event_type: "iam.role.created",
            provider: None,
            ip_address: Some(&ip),
            user_agent: ctx.user_agent.as_deref(),
            details: Some(serde_json::json!({
                "role_id": created.id,
                "name": name,
                "permissions": body.permissions,
            })),
        },
    )
    .await;

    Ok((StatusCode::CREATED, Json(role_to_view(created))))
}

async fn update_role(
    State(state): State<Arc<AppState>>,
    auth: AuthUser,
    ctx: RequestContext,
    Path(role_id): Path<String>,
    Json(body): Json<UpdateRoleRequest>,
) -> Result<Json<RoleView>, AppError> {
    auth.require_permission("system.users")?;

    let Some(role) = roles::Entity::find_by_id(&role_id)
        .one(&state.db)
        .await
        .map_err(|e| AppError::Internal(e.into()))?
    else {
        return Err(AppError::NotFound);
    };

    if role.is_system {
        return Err(AppError::BadRequest(
            "System Admin role permissions are locked and cannot be modified".to_string(),
        ));
    }

    ensure_caller_dominates_permissions(&auth, &expand_role_permissions(&role), "modify role")?;

    if let Some(ref perms) = body.permissions {
        validate_permission_list(&auth, perms, true)?;
    }

    let role_name = role.name.clone();
    let mut active: roles::ActiveModel = role.into();
    if let Some(desc) = body.description {
        active.description = Set(desc);
    }
    if let Some(perms) = body.permissions {
        active.permissions = Set(
            serde_json::to_string(&perms).map_err(|e| AppError::Internal(e.into()))?,
        );
    }
    active.updated_at = Set(Utc::now().fixed_offset());

    let updated = active
        .update(&state.db)
        .await
        .map_err(|e| AppError::Internal(e.into()))?;

    let ip = ctx.client_ip.to_string();
    record_audit(
        &state.db,
        AuditEvent {
            user_id: Some(&auth.user.id),
            event_type: "iam.role.updated",
            provider: None,
            ip_address: Some(&ip),
            user_agent: ctx.user_agent.as_deref(),
            details: Some(serde_json::json!({
                "role_id": role_id,
                "name": role_name,
            })),
        },
    )
    .await;

    Ok(Json(role_to_view(updated)))
}

async fn delete_role(
    State(state): State<Arc<AppState>>,
    auth: AuthUser,
    ctx: RequestContext,
    Path(role_id): Path<String>,
) -> Result<StatusCode, AppError> {
    auth.require_permission("system.users")?;

    let Some(role) = roles::Entity::find_by_id(&role_id)
        .one(&state.db)
        .await
        .map_err(|e| AppError::Internal(e.into()))?
    else {
        return Err(AppError::NotFound);
    };

    if role.is_system || is_builtin_role(&role.name) {
        return Err(AppError::BadRequest(
            "Built-in system roles cannot be deleted".to_string(),
        ));
    }

    ensure_caller_dominates_permissions(&auth, &expand_role_permissions(&role), "delete role")?;

    let role_name = role.name.clone();
    roles::Entity::delete_by_id(&role_id)
        .exec(&state.db)
        .await
        .map_err(|e| AppError::Internal(e.into()))?;

    let ip = ctx.client_ip.to_string();
    record_audit(
        &state.db,
        AuditEvent {
            user_id: Some(&auth.user.id),
            event_type: "iam.role.deleted",
            provider: None,
            ip_address: Some(&ip),
            user_agent: ctx.user_agent.as_deref(),
            details: Some(serde_json::json!({
                "role_id": role_id,
                "name": role_name,
            })),
        },
    )
    .await;

    Ok(StatusCode::NO_CONTENT)
}

fn role_to_view(r: roles::Model) -> RoleView {
    let permissions = serde_json::from_str(&r.permissions).unwrap_or_default();
    let is_builtin = r.is_system || is_builtin_role(&r.name);
    RoleView {
        id: r.id,
        name: r.name,
        description: r.description,
        is_system: r.is_system,
        is_builtin,
        permissions,
    }
}

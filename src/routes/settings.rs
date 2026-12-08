use std::sync::Arc;

use axum::{
    Json, Router,
    extract::{Path, Query, State},
    http::StatusCode,
    routing::{delete, get, post, put},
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
        extractor::{AuthMethod, AuthUser},
        forward_auth::{self, ForwardAuthConfig},
        jellyfin::{self, JellyfinConfig},
        oidc::{self, OidcConfig},
        permissions::{ROLE_USER, compute_effective_permissions, load_user_roles},
        plex::{self, PlexConfig},
    },
    automation::config::{
        AutomationConfig, has_cross_seed_api_key, load_automation_config, save_automation_config,
        save_cross_seed_api_key,
    },
    crypto::SecretKeySource,
    db::{
        entities::{delay_profiles, roles, user_identities, user_roles, users},
        settings_store::{SETTING_LOCAL_AUTH_ENABLED, get_bool_setting, set_setting},
    },
    error::AppError,
    media_servers::plex_discovery::{self, PlexDiscoveryPollResponse},
    middleware::proxy::{ObservedProxyHeaders, RequestContext},
    routes::AppState,
    runtime_config::RuntimeProxyConfig,
};

#[derive(Serialize)]
struct GeneralSettingsResponse {
    public_url: Option<String>,
    base_path: String,
    mounted_base_path: String,
    trusted_proxies: Vec<String>,
    frame_ancestors: String,
    config_dir: String,
    database_engine: &'static str,
    secret_key_source: &'static str,
    postgres_key_warning: bool,
    loaded_ca_certs: Vec<String>,
    observed_peer_ip: String,
    effective_client_ip: String,
    effective_origin: Option<String>,
    is_https: bool,
    matched_trusted_proxy: bool,
    observed_headers: ObservedProxyHeaders,
    outbound_proxy_configured: bool,
}

#[derive(Serialize)]
struct AuthSettingsResponse {
    local_login_enabled: bool,
    trusted_proxies_configured: bool,
    oidc: OidcSettingsView,
    plex: PlexConfig,
    jellyfin: JellyfinConfig,
    forward_auth: ForwardAuthConfig,
}

#[derive(Serialize)]
struct OidcSettingsView {
    #[serde(flatten)]
    config: OidcConfig,
    has_client_secret: bool,
}

#[derive(Deserialize)]
struct UpdateLocalAuthRequest {
    enabled: bool,
}

#[derive(Deserialize)]
struct UpdateOidcRequest {
    #[serde(flatten)]
    config: OidcConfig,
    /// Optional: only updates stored AEAD-encrypted secret when non-empty.
    client_secret: Option<String>,
}

#[derive(Deserialize)]
struct UpdateGeneralRequest {
    public_url: Option<String>,
    trusted_proxies: String,
    frame_ancestors: Option<String>,
}

pub fn router() -> Router<Arc<AppState>> {
    Router::new()
        .route("/general", get(get_general).put(update_general))
        .route("/auth", get(get_auth))
        .route("/auth/local", put(update_local_auth))
        .route("/auth/oidc", put(update_oidc))
        .route("/auth/plex", put(update_plex))
        .route("/auth/plex/discovery/pin", post(create_plex_auth_discovery_pin))
        .route("/auth/plex/discovery/pin/{pin_id}", get(poll_plex_auth_discovery_pin))
        .route("/auth/plex/users", get(list_plex_auth_users))
        .route("/auth/plex/users/grant", post(grant_plex_auth_user))
        .route("/auth/plex/users/{plex_id}", delete(revoke_plex_auth_user))
        .route("/auth/jellyfin", put(update_jellyfin))
        .route("/auth/forward-auth", put(update_forward_auth))
        .route("/automation", get(get_automation).put(update_automation))
        .route("/delay-profiles", get(list_delay_profiles).post(create_delay_profile))
        .route("/delay-profiles/{id}", put(update_delay_profile).delete(delete_delay_profile))
}

fn outbound_proxy_env_configured() -> bool {
    [
        "HTTP_PROXY",
        "http_proxy",
        "HTTPS_PROXY",
        "https_proxy",
        "ALL_PROXY",
        "all_proxy",
    ]
    .iter()
    .any(|key| std::env::var(key).ok().is_some_and(|v| !v.trim().is_empty()))
}

fn build_general_response(
    state: &AppState,
    proxy: &RuntimeProxyConfig,
    ctx: &RequestContext,
) -> GeneralSettingsResponse {
    let is_pg = state.config.is_postgres();
    let key_from_file = state.secret_key.source == SecretKeySource::File;
    let matched_trusted = proxy.is_trusted_proxy(ctx.peer_ip);

    GeneralSettingsResponse {
        public_url: proxy
            .public_url
            .as_ref()
            .map(|u| u.as_str().trim_end_matches('/').to_string()),
        base_path: proxy.base_path.clone(),
        mounted_base_path: state.config.base_path.clone(),
        trusted_proxies: proxy.trusted_proxies.iter().map(|n| n.to_string()).collect(),
        frame_ancestors: proxy.frame_ancestors.clone(),
        config_dir: state.config.config_dir.display().to_string(),
        database_engine: if is_pg { "postgres" } else { "sqlite" },
        secret_key_source: match state.secret_key.source {
            SecretKeySource::EnvVar => "env",
            SecretKeySource::File => "file",
        },
        postgres_key_warning: is_pg && key_from_file,
        loaded_ca_certs: state.http_client.loaded_cert_files().to_vec(),
        observed_peer_ip: ctx.peer_ip.to_string(),
        effective_client_ip: ctx.client_ip.to_string(),
        effective_origin: ctx.effective_origin(),
        is_https: ctx.is_https,
        matched_trusted_proxy: matched_trusted,
        observed_headers: ctx.observed_headers.clone(),
        outbound_proxy_configured: outbound_proxy_env_configured(),
    }
}

async fn get_general(
    State(state): State<Arc<AppState>>,
    auth: AuthUser,
    ctx: RequestContext,
) -> Result<Json<GeneralSettingsResponse>, AppError> {
    auth.require_permission("system.settings")?;
    let proxy = state.proxy_config.snapshot();
    Ok(Json(build_general_response(&state, &proxy, &ctx)))
}

async fn ensure_auth_method_remains(
    state: &AppState,
    local_override: Option<bool>,
    oidc_override: Option<bool>,
    plex_override: Option<bool>,
    jellyfin_override: Option<bool>,
    forward_auth_override: Option<bool>,
    trusted_proxies_override: Option<bool>,
) -> Result<(), AppError> {
    let local_enabled = match local_override {
        Some(v) => v,
        None => get_bool_setting(
            &state.db,
            &state.secret_key,
            SETTING_LOCAL_AUTH_ENABLED,
            true,
        )
        .await
        .map_err(AppError::Internal)?,
    };
    if local_enabled {
        return Ok(());
    }

    let oidc_enabled = match oidc_override {
        Some(v) => v,
        None => oidc::load_config(&state.db, &state.secret_key)
            .await
            .map_err(AppError::Internal)?
            .0
            .enabled,
    };
    let plex_enabled = match plex_override {
        Some(v) => v,
        None => plex::load_config(&state.db, &state.secret_key)
            .await
            .map_err(AppError::Internal)?
            .enabled,
    };
    let jf_enabled = match jellyfin_override {
        Some(v) => v,
        None => jellyfin::load_config(&state.db, &state.secret_key)
            .await
            .map_err(AppError::Internal)?
            .enabled,
    };
    let fa_enabled = match forward_auth_override {
        Some(v) => v,
        None => forward_auth::load_config(&state.db, &state.secret_key)
            .await
            .map_err(AppError::Internal)?
            .enabled,
    };
    let has_trusted_proxies = match trusted_proxies_override {
        Some(v) => v,
        None => !state.proxy_config.snapshot().trusted_proxies.is_empty(),
    };

    let has_external = oidc_enabled || plex_enabled || jf_enabled || (fa_enabled && has_trusted_proxies);
    if !has_external {
        return Err(AppError::BadRequest(
            "Cannot disable the last active authentication method while local password login is disabled. Re-enable local login or another provider first."
                .to_string(),
        ));
    }

    Ok(())
}

async fn update_general(
    State(state): State<Arc<AppState>>,
    auth: AuthUser,
    ctx: RequestContext,
    Json(body): Json<UpdateGeneralRequest>,
) -> Result<Json<GeneralSettingsResponse>, AppError> {
    auth.require_permission("system.settings")?;

    if body.trusted_proxies.trim().is_empty() {
        ensure_auth_method_remains(&state, None, None, None, None, None, Some(false)).await?;
    }

    let updated = state
        .proxy_config
        .update(
            &state.db,
            &state.secret_key,
            body.public_url.as_deref(),
            &body.trusted_proxies,
            body.frame_ancestors.as_deref(),
        )
        .await
        .map_err(|e| AppError::BadRequest(e.to_string()))?;

    let ip = ctx.client_ip.to_string();
    record_audit(
        &state.db,
        AuditEvent {
            user_id: Some(&auth.user.id),
            event_type: "settings.general.updated",
            provider: None,
            ip_address: Some(&ip),
            user_agent: ctx.user_agent.as_deref(),
            details: Some(serde_json::json!({
                "public_url": updated.public_url.as_ref().map(|u| u.as_str()),
                "trusted_proxies_count": updated.trusted_proxies.len(),
            })),
        },
    )
    .await;

    Ok(Json(build_general_response(&state, &updated, &ctx)))
}

async fn get_auth(
    State(state): State<Arc<AppState>>,
    auth: AuthUser,
) -> Result<Json<AuthSettingsResponse>, AppError> {
    auth.require_permission("system.settings")?;

    let local_login_enabled = get_bool_setting(
        &state.db,
        &state.secret_key,
        SETTING_LOCAL_AUTH_ENABLED,
        true,
    )
    .await
    .map_err(AppError::Internal)?;

    let (oidc_cfg, oidc_secret) = oidc::load_config(&state.db, &state.secret_key)
        .await
        .map_err(AppError::Internal)?;
    let plex_cfg = plex::load_config(&state.db, &state.secret_key)
        .await
        .map_err(AppError::Internal)?;
    let jf_cfg = jellyfin::load_config(&state.db, &state.secret_key)
        .await
        .map_err(AppError::Internal)?;
    let fa_cfg = forward_auth::load_config(&state.db, &state.secret_key)
        .await
        .map_err(AppError::Internal)?;

    Ok(Json(AuthSettingsResponse {
        local_login_enabled,
        trusted_proxies_configured: !state.proxy_config.snapshot().trusted_proxies.is_empty(),
        oidc: OidcSettingsView {
            config: oidc_cfg,
            has_client_secret: oidc_secret.is_some(),
        },
        plex: plex_cfg,
        jellyfin: jf_cfg,
        forward_auth: fa_cfg,
    }))
}

async fn update_local_auth(
    State(state): State<Arc<AppState>>,
    auth: AuthUser,
    ctx: RequestContext,
    Json(body): Json<UpdateLocalAuthRequest>,
) -> Result<Json<serde_json::Value>, AppError> {
    auth.require_permission("system.settings")?;

    // Lockout guardrail: refuse to disable local login unless at least one external provider is enabled.
    if !body.enabled {
        ensure_auth_method_remains(&state, Some(false), None, None, None, None, None).await?;
    }

    set_setting(
        &state.db,
        &state.secret_key,
        SETTING_LOCAL_AUTH_ENABLED,
        if body.enabled { "true" } else { "false" },
        false,
    )
    .await
    .map_err(AppError::Internal)?;

    let ip = ctx.client_ip.to_string();
    record_audit(
        &state.db,
        AuditEvent {
            user_id: Some(&auth.user.id),
            event_type: "settings.auth.local_updated",
            provider: Some("local"),
            ip_address: Some(&ip),
            user_agent: ctx.user_agent.as_deref(),
            details: Some(serde_json::json!({ "enabled": body.enabled })),
        },
    )
    .await;

    Ok(Json(serde_json::json!({ "local_login_enabled": body.enabled })))
}

/// Prevents privilege escalation where a non-Admin with `system.settings` configures an external
/// auth provider to grant `Admin` (or any role containing permissions the caller does not hold).
async fn ensure_caller_dominates_role_names(
    db: &sea_orm::DatabaseConnection,
    caller: &AuthUser,
    role_names: &[&str],
) -> Result<(), AppError> {
    if caller.roles.iter().any(|r| r == crate::auth::permissions::ROLE_ADMIN) {
        return Ok(());
    }
    use sea_orm::EntityTrait;
    let all_roles = crate::db::entities::roles::Entity::find()
        .all(db)
        .await
        .map_err(|e| AppError::Internal(e.into()))?;

    for raw_name in role_names {
        let name = raw_name.trim();
        if name.is_empty() {
            continue;
        }
        if let Some(role) = all_roles
            .iter()
            .find(|r| r.name.eq_ignore_ascii_case(name))
        {
            let perms: Vec<String> = serde_json::from_str(&role.permissions).unwrap_or_default();
            for perm in perms {
                if !caller.has_permission(&perm) {
                    return Err(AppError::Forbidden(format!(
                        "Cannot configure auth provider role '{name}': you do not hold permission '{perm}'"
                    )));
                }
            }
        } else if name.eq_ignore_ascii_case(crate::auth::permissions::ROLE_ADMIN) {
            return Err(AppError::Forbidden(
                "Only an Admin can configure auth providers to assign the Admin role".to_string(),
            ));
        }
    }
    Ok(())
}

async fn update_oidc(
    State(state): State<Arc<AppState>>,
    auth: AuthUser,
    ctx: RequestContext,
    Json(body): Json<UpdateOidcRequest>,
) -> Result<Json<serde_json::Value>, AppError> {
    auth.require_permission("system.settings")?;
    let mut role_refs: Vec<&str> = vec![body.config.default_role.as_str()];
    for v in body.config.group_role_map.values() {
        role_refs.push(v.as_str());
    }
    ensure_caller_dominates_role_names(&state.db, &auth, &role_refs).await?;
    let issuer = body.config.issuer_url.trim();
    if !issuer.is_empty() {
        crate::http_client::reject_cloud_metadata_url(issuer)
            .map_err(|e| AppError::BadRequest(e.to_string()))?;
    }
    if body.config.enabled {
        if issuer.is_empty() {
            return Err(AppError::BadRequest(
                "OIDC Issuer URL is required when OIDC is enabled".to_string(),
            ));
        }
        if body.config.client_id.trim().is_empty() {
            return Err(AppError::BadRequest(
                "OIDC Client ID is required when OIDC is enabled".to_string(),
            ));
        }
    } else {
        ensure_auth_method_remains(&state, None, Some(false), None, None, None, None).await?;
    }
    // Pass Some("") through so callers can explicitly clear a saved client secret
    // (e.g. when switching to a public PKCE-only OIDC client); None keeps the existing secret.
    let secret = body.client_secret.as_deref().map(str::trim);

    oidc::save_config(&state.db, &state.secret_key, &body.config, secret)
        .await
        .map_err(AppError::Internal)?;

    let ip = ctx.client_ip.to_string();
    record_audit(
        &state.db,
        AuditEvent {
            user_id: Some(&auth.user.id),
            event_type: "settings.auth.oidc_updated",
            provider: Some("oidc"),
            ip_address: Some(&ip),
            user_agent: ctx.user_agent.as_deref(),
            details: Some(serde_json::json!({ "enabled": body.config.enabled })),
        },
    )
    .await;

    Ok(Json(serde_json::json!({ "saved": true })))
}

async fn update_plex(
    State(state): State<Arc<AppState>>,
    auth: AuthUser,
    ctx: RequestContext,
    Json(body): Json<PlexConfig>,
) -> Result<Json<serde_json::Value>, AppError> {
    auth.require_permission("system.settings")?;
    ensure_caller_dominates_role_names(&state.db, &auth, &[body.default_role.as_str()]).await?;
    let api_base = body.api_base_url.trim();
    if !api_base.is_empty() {
        crate::http_client::reject_cloud_metadata_url(api_base)
            .map_err(|e| AppError::BadRequest(e.to_string()))?;
    }
    if body.enabled {
        let has_machine_id = body
            .server_machine_id
            .as_deref()
            .map(str::trim)
            .is_some_and(|s| !s.is_empty());
        if !has_machine_id {
            return Err(AppError::BadRequest(
                "Plex Server Machine ID is required when Plex authentication is enabled (prevents unrestricted sign-in by any Plex.tv user)"
                    .to_string(),
            ));
        }
    } else {
        ensure_auth_method_remains(&state, None, None, Some(false), None, None, None).await?;
    }
    plex::save_config(&state.db, &state.secret_key, &body)
        .await
        .map_err(AppError::Internal)?;

    let ip = ctx.client_ip.to_string();
    record_audit(
        &state.db,
        AuditEvent {
            user_id: Some(&auth.user.id),
            event_type: "settings.auth.plex_updated",
            provider: Some("plex"),
            ip_address: Some(&ip),
            user_agent: ctx.user_agent.as_deref(),
            details: Some(serde_json::json!({ "enabled": body.enabled })),
        },
    )
    .await;

    Ok(Json(serde_json::json!({ "saved": true })))
}

#[derive(Deserialize)]
struct PlexUsersQuery {
    discovery_token: Option<String>,
    machine_id: Option<String>,
}

#[derive(Serialize)]
struct PlexServerUserAccessView {
    plex_id: String,
    username: String,
    email: Option<String>,
    thumb: Option<String>,
    is_owner: bool,
    linked_user_id: Option<String>,
    linked_username: Option<String>,
    linked_roles: Vec<String>,
}

#[derive(Serialize)]
struct PlexLinkedUserView {
    plex_id: String,
    plex_username: Option<String>,
    plex_email: Option<String>,
    user_id: String,
    username: String,
    email: Option<String>,
    roles: Vec<String>,
    created_at: String,
}

#[derive(Serialize)]
struct MarqueeUserOption {
    id: String,
    username: String,
    email: Option<String>,
    roles: Vec<String>,
}

#[derive(Serialize)]
struct PlexAuthUsersResponse {
    server_users: Vec<PlexServerUserAccessView>,
    linked_users: Vec<PlexLinkedUserView>,
    marquee_users: Vec<MarqueeUserOption>,
}

#[derive(Deserialize)]
struct GrantPlexUserRequest {
    plex_id: String,
    plex_username: String,
    plex_email: Option<String>,
    plex_thumb: Option<String>,
    /// Link to an existing Marquee user ID; when omitted, creates a new Marquee user.
    existing_user_id: Option<String>,
    /// Role assigned when creating a new Marquee user (defaults to `User`).
    role_name: Option<String>,
}

async fn create_plex_auth_discovery_pin(
    State(state): State<Arc<AppState>>,
    auth: AuthUser,
) -> Result<Json<plex::PlexPinResponse>, AppError> {
    auth.require_permission("system.settings")?;
    let pin = plex_discovery::create_discovery_pin(
        &state.db,
        &state.secret_key,
        &state.http_client,
        &state.plex_discovery,
        &auth.user.id,
    )
    .await?;
    Ok(Json(pin))
}

async fn poll_plex_auth_discovery_pin(
    State(state): State<Arc<AppState>>,
    auth: AuthUser,
    Path(pin_id): Path<i64>,
) -> Result<Json<PlexDiscoveryPollResponse>, AppError> {
    auth.require_permission("system.settings")?;
    let res = plex_discovery::poll_discovery_pin(
        &state.http_client,
        &state.plex_discovery,
        &auth.user.id,
        pin_id,
    )
    .await?;
    Ok(Json(res))
}

async fn list_plex_auth_users(
    State(state): State<Arc<AppState>>,
    auth: AuthUser,
    Query(query): Query<PlexUsersQuery>,
) -> Result<Json<PlexAuthUsersResponse>, AppError> {
    auth.require_permission("system.settings")?;
    auth.require_permission("system.users")?;

    let all_users = users::Entity::find()
        .order_by_asc(users::Column::Username)
        .all(&state.db)
        .await
        .map_err(|e| AppError::Internal(e.into()))?;

    let mut user_map = std::collections::HashMap::new();
    let mut user_roles_map: std::collections::HashMap<String, Vec<String>> =
        std::collections::HashMap::new();
    for u in &all_users {
        let r = load_user_roles(&state.db, &u.id)
            .await
            .map_err(AppError::Internal)?;
        let role_names: Vec<String> = r.into_iter().map(|role| role.name).collect();
        user_roles_map.insert(u.id.clone(), role_names);
        user_map.insert(u.id.clone(), u);
    }

    let plex_identities = user_identities::Entity::find()
        .filter(user_identities::Column::Provider.eq("plex"))
        .all(&state.db)
        .await
        .map_err(|e| AppError::Internal(e.into()))?;

    let mut identity_by_subject: std::collections::HashMap<String, &user_identities::Model> =
        std::collections::HashMap::new();
    let mut linked_users = Vec::new();
    for id in &plex_identities {
        identity_by_subject.insert(id.provider_subject.clone(), id);
        if let Some(u) = user_map.get(&id.user_id) {
            let meta: Option<serde_json::Value> = id
                .metadata
                .as_deref()
                .and_then(|raw| serde_json::from_str(raw).ok());
            linked_users.push(PlexLinkedUserView {
                plex_id: id.provider_subject.clone(),
                plex_username: meta
                    .as_ref()
                    .and_then(|v| v.get("username"))
                    .and_then(|v| v.as_str())
                    .map(str::to_string),
                plex_email: meta
                    .as_ref()
                    .and_then(|v| v.get("email"))
                    .and_then(|v| v.as_str())
                    .map(str::to_string),
                user_id: u.id.clone(),
                username: u.username.clone(),
                email: u.email.clone(),
                roles: user_roles_map.get(&u.id).cloned().unwrap_or_default(),
                created_at: id.created_at.to_rfc3339(),
            });
        }
    }

    let mut server_users = Vec::new();
    if let (Some(dt), Some(mid)) = (
        query
            .discovery_token
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty()),
        query
            .machine_id
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty()),
    ) {
        let discovered = plex_discovery::fetch_server_users(
            &state.http_client,
            &state.plex_discovery,
            &auth.user.id,
            dt,
            mid,
        )
        .await?;

        for du in discovered {
            let linked = identity_by_subject
                .get(&du.plex_id)
                .and_then(|ident| user_map.get(&ident.user_id));
            server_users.push(PlexServerUserAccessView {
                plex_id: du.plex_id,
                username: du.username,
                email: du.email,
                thumb: du.thumb,
                is_owner: du.is_owner,
                linked_user_id: linked.map(|u| u.id.clone()),
                linked_username: linked.map(|u| u.username.clone()),
                linked_roles: linked
                    .and_then(|u| user_roles_map.get(&u.id).cloned())
                    .unwrap_or_default(),
            });
        }
    }

    let marquee_users = all_users
        .iter()
        .filter(|u| !u.disabled)
        .map(|u| MarqueeUserOption {
            id: u.id.clone(),
            username: u.username.clone(),
            email: u.email.clone(),
            roles: user_roles_map.get(&u.id).cloned().unwrap_or_default(),
        })
        .collect();

    Ok(Json(PlexAuthUsersResponse {
        server_users,
        linked_users,
        marquee_users,
    }))
}

async fn grant_plex_auth_user(
    State(state): State<Arc<AppState>>,
    auth: AuthUser,
    ctx: RequestContext,
    Json(body): Json<GrantPlexUserRequest>,
) -> Result<Json<PlexLinkedUserView>, AppError> {
    auth.require_permission("system.settings")?;
    auth.require_permission("system.users")?;
    if auth.auth_method == AuthMethod::ApiKey {
        return Err(AppError::Forbidden(
            "API keys cannot grant Plex user access".to_string(),
        ));
    }

    let plex_id = body.plex_id.trim();
    if plex_id.is_empty() {
        return Err(AppError::BadRequest("plex_id is required".to_string()));
    }

    if user_identities::Entity::find()
        .filter(user_identities::Column::Provider.eq("plex"))
        .filter(user_identities::Column::ProviderSubject.eq(plex_id))
        .one(&state.db)
        .await
        .map_err(|e| AppError::Internal(e.into()))?
        .is_some()
    {
        return Err(AppError::Conflict(
            "This Plex account is already granted access to a Marquee user".to_string(),
        ));
    }

    let now = Utc::now().fixed_offset();
    let meta_str = Some(
        serde_json::json!({
            "username": body.plex_username.trim(),
            "email": body.plex_email.as_deref().map(str::trim).filter(|s| !s.is_empty()),
            "thumb": body.plex_thumb.as_deref().map(str::trim).filter(|s| !s.is_empty()),
        })
        .to_string(),
    );

    let (target_user, assigned_roles) = if let Some(existing_uid) = body
        .existing_user_id
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        let Some(target) = users::Entity::find_by_id(existing_uid)
            .one(&state.db)
            .await
            .map_err(|e| AppError::Internal(e.into()))?
        else {
            return Err(AppError::NotFound);
        };

        let target_roles = load_user_roles(&state.db, &target.id)
            .await
            .map_err(AppError::Internal)?;
        let target_overrides = target
            .policy_overrides
            .as_deref()
            .and_then(|s| serde_json::from_str(s).ok());
        let effective = compute_effective_permissions(&target_roles, target_overrides.as_ref());
        for perm in &effective {
            if !auth.has_permission(perm) {
                return Err(AppError::Forbidden(format!(
                    "Cannot link Plex to a user with permission '{perm}' that you do not hold"
                )));
            }
        }

        if user_identities::Entity::find()
            .filter(user_identities::Column::UserId.eq(&target.id))
            .filter(user_identities::Column::Provider.eq("plex"))
            .one(&state.db)
            .await
            .map_err(|e| AppError::Internal(e.into()))?
            .is_some()
        {
            return Err(AppError::Conflict(
                "That Marquee user already has a Plex account linked. Revoke it first.".to_string(),
            ));
        }

        user_identities::ActiveModel {
            id: Set(Uuid::new_v4().to_string()),
            user_id: Set(target.id.clone()),
            provider: Set("plex".to_string()),
            provider_subject: Set(plex_id.to_string()),
            metadata: Set(meta_str),
            created_at: Set(now),
            updated_at: Set(now),
        }
        .insert(&state.db)
        .await
        .map_err(|e| AppError::Internal(e.into()))?;

        let role_names = target_roles.into_iter().map(|r| r.name).collect();
        (target, role_names)
    } else {
        let role_name = body
            .role_name
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or(ROLE_USER);
        ensure_caller_dominates_role_names(&state.db, &auth, &[role_name]).await?;

        let Some(role) = roles::Entity::find()
            .filter(roles::Column::Name.eq(role_name))
            .one(&state.db)
            .await
            .map_err(|e| AppError::Internal(e.into()))?
        else {
            return Err(AppError::BadRequest(format!("Unknown role '{role_name}'")));
        };

        let base: String = body
            .plex_username
            .trim()
            .chars()
            .filter(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'))
            .take(48)
            .collect();
        let base = if base.len() >= 2 {
            base
        } else {
            format!("plex_{plex_id}")
        };
        let mut username = base.clone();
        if users::Entity::find()
            .filter(users::Column::Username.eq(&username))
            .one(&state.db)
            .await
            .map_err(|e| AppError::Internal(e.into()))?
            .is_some()
        {
            for i in 2..1000 {
                let cand = format!("{base}_{i}");
                if users::Entity::find()
                    .filter(users::Column::Username.eq(&cand))
                    .one(&state.db)
                    .await
                    .map_err(|e| AppError::Internal(e.into()))?
                    .is_none()
                {
                    username = cand;
                    break;
                }
            }
        }

        let normalized_email = body
            .plex_email
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_lowercase);
        let email_to_store = match normalized_email {
            Some(em) => {
                let exists = users::Entity::find()
                    .filter(users::Column::Email.eq(&em))
                    .one(&state.db)
                    .await
                    .map_err(|e| AppError::Internal(e.into()))?
                    .is_some();
                if exists { None } else { Some(em) }
            }
            None => None,
        };

        let txn = state
            .db
            .begin()
            .await
            .map_err(|e| AppError::Internal(e.into()))?;
        let user_id = Uuid::new_v4().to_string();
        let created = users::ActiveModel {
            id: Set(user_id.clone()),
            username: Set(username),
            email: Set(email_to_store),
            password_hash: Set(None),
            disabled: Set(false),
            policy_overrides: Set(None),
            preferences: Set(None),
            created_at: Set(now),
            updated_at: Set(now),
        }
        .insert(&txn)
        .await
        .map_err(|e| AppError::Internal(e.into()))?;

        user_roles::ActiveModel {
            user_id: Set(user_id.clone()),
            role_id: Set(role.id),
            source: Set("manual".to_string()),
        }
        .insert(&txn)
        .await
        .map_err(|e| AppError::Internal(e.into()))?;

        user_identities::ActiveModel {
            id: Set(Uuid::new_v4().to_string()),
            user_id: Set(user_id),
            provider: Set("plex".to_string()),
            provider_subject: Set(plex_id.to_string()),
            metadata: Set(meta_str),
            created_at: Set(now),
            updated_at: Set(now),
        }
        .insert(&txn)
        .await
        .map_err(|e| AppError::Internal(e.into()))?;

        txn.commit()
            .await
            .map_err(|e| AppError::Internal(e.into()))?;

        (created, vec![role.name])
    };

    let ip = ctx.client_ip.to_string();
    record_audit(
        &state.db,
        AuditEvent {
            user_id: Some(&auth.user.id),
            event_type: "settings.auth.plex_user_granted",
            provider: Some("plex"),
            ip_address: Some(&ip),
            user_agent: ctx.user_agent.as_deref(),
            details: Some(serde_json::json!({
                "plex_id": plex_id,
                "target_user_id": target_user.id,
                "target_username": target_user.username,
            })),
        },
    )
    .await;

    Ok(Json(PlexLinkedUserView {
        plex_id: plex_id.to_string(),
        plex_username: Some(body.plex_username.trim().to_string()),
        plex_email: body.plex_email,
        user_id: target_user.id,
        username: target_user.username,
        email: target_user.email,
        roles: assigned_roles,
        created_at: now.to_rfc3339(),
    }))
}

async fn revoke_plex_auth_user(
    State(state): State<Arc<AppState>>,
    auth: AuthUser,
    ctx: RequestContext,
    Path(plex_id): Path<String>,
) -> Result<StatusCode, AppError> {
    auth.require_permission("system.settings")?;
    auth.require_permission("system.users")?;
    if auth.auth_method == AuthMethod::ApiKey {
        return Err(AppError::Forbidden(
            "API keys cannot revoke Plex user access".to_string(),
        ));
    }

    let existing = user_identities::Entity::find()
        .filter(user_identities::Column::Provider.eq("plex"))
        .filter(user_identities::Column::ProviderSubject.eq(plex_id.trim()))
        .one(&state.db)
        .await
        .map_err(|e| AppError::Internal(e.into()))?
        .ok_or(AppError::NotFound)?;

    if let Some(target) = users::Entity::find_by_id(&existing.user_id)
        .one(&state.db)
        .await
        .map_err(|e| AppError::Internal(e.into()))?
    {
        let target_roles = load_user_roles(&state.db, &target.id)
            .await
            .map_err(AppError::Internal)?;
        let target_overrides = target
            .policy_overrides
            .as_deref()
            .and_then(|s| serde_json::from_str(s).ok());
        let effective = compute_effective_permissions(&target_roles, target_overrides.as_ref());
        for perm in &effective {
            if !auth.has_permission(perm) {
                return Err(AppError::Forbidden(format!(
                    "Cannot revoke Plex access for a user with permission '{perm}' that you do not hold"
                )));
            }
        }
    }

    user_identities::Entity::delete_by_id(&existing.id)
        .exec(&state.db)
        .await
        .map_err(|e| AppError::Internal(e.into()))?;

    let ip = ctx.client_ip.to_string();
    record_audit(
        &state.db,
        AuditEvent {
            user_id: Some(&auth.user.id),
            event_type: "settings.auth.plex_user_revoked",
            provider: Some("plex"),
            ip_address: Some(&ip),
            user_agent: ctx.user_agent.as_deref(),
            details: Some(serde_json::json!({
                "plex_id": existing.provider_subject,
                "target_user_id": existing.user_id,
            })),
        },
    )
    .await;

    Ok(StatusCode::NO_CONTENT)
}

async fn update_jellyfin(
    State(state): State<Arc<AppState>>,
    auth: AuthUser,
    ctx: RequestContext,
    Json(body): Json<JellyfinConfig>,
) -> Result<Json<serde_json::Value>, AppError> {
    auth.require_permission("system.settings")?;
    ensure_caller_dominates_role_names(&state.db, &auth, &[body.default_role.as_str()]).await?;
    let server_url = body.server_url.trim();
    if !server_url.is_empty() {
        crate::http_client::reject_cloud_metadata_url(server_url)
            .map_err(|e| AppError::BadRequest(e.to_string()))?;
    }
    if body.enabled {
        if server_url.is_empty() {
            return Err(AppError::BadRequest(
                "Jellyfin / Emby Server URL is required when enabled".to_string(),
            ));
        }
    } else {
        ensure_auth_method_remains(&state, None, None, None, Some(false), None, None).await?;
    }
    jellyfin::save_config(&state.db, &state.secret_key, &body)
        .await
        .map_err(AppError::Internal)?;

    let ip = ctx.client_ip.to_string();
    record_audit(
        &state.db,
        AuditEvent {
            user_id: Some(&auth.user.id),
            event_type: "settings.auth.jellyfin_updated",
            provider: Some(body.server_type.as_provider_str()),
            ip_address: Some(&ip),
            user_agent: ctx.user_agent.as_deref(),
            details: Some(serde_json::json!({ "enabled": body.enabled })),
        },
    )
    .await;

    Ok(Json(serde_json::json!({ "saved": true })))
}

async fn update_forward_auth(
    State(state): State<Arc<AppState>>,
    auth: AuthUser,
    ctx: RequestContext,
    Json(body): Json<ForwardAuthConfig>,
) -> Result<Json<serde_json::Value>, AppError> {
    auth.require_permission("system.settings")?;
    let mut role_refs: Vec<&str> = vec![body.default_role.as_str()];
    for v in body.group_role_map.values() {
        role_refs.push(v.as_str());
    }
    ensure_caller_dominates_role_names(&state.db, &auth, &role_refs).await?;
    let cf_domain = body.cf_team_domain.trim();
    if !cf_domain.is_empty() {
        let candidate = if cf_domain.starts_with("http://") || cf_domain.starts_with("https://") {
            cf_domain.to_string()
        } else {
            format!("https://{cf_domain}")
        };
        crate::http_client::reject_cloud_metadata_url(&candidate)
            .map_err(|e| AppError::BadRequest(e.to_string()))?;
    }
    if body.enabled {
        match body.preset {
            forward_auth::ForwardAuthPreset::Cloudflare
                if body.cf_verify_jwt
                    && (cf_domain.is_empty() || body.cf_audience_tag.trim().is_empty()) =>
            {
                return Err(AppError::BadRequest(
                    "Cloudflare Team Domain and Audience Tag are required when Cloudflare Access JWT verification is enabled".to_string(),
                ));
            }
            forward_auth::ForwardAuthPreset::Custom if body.user_header.trim().is_empty() => {
                return Err(AppError::BadRequest(
                    "User header name is required for Custom Forward-Auth".to_string(),
                ));
            }
            _ => {}
        }
    } else {
        ensure_auth_method_remains(&state, None, None, None, None, Some(false), None).await?;
    }
    let proxy_snap = state.proxy_config.snapshot();
    forward_auth::save_config(&state.db, &state.secret_key, &proxy_snap, &body).await?;

    let ip = ctx.client_ip.to_string();
    record_audit(
        &state.db,
        AuditEvent {
            user_id: Some(&auth.user.id),
            event_type: "settings.auth.forward_auth_updated",
            provider: Some("forward_auth"),
            ip_address: Some(&ip),
            user_agent: ctx.user_agent.as_deref(),
            details: Some(serde_json::json!({ "enabled": body.enabled, "preset": body.preset })),
        },
    )
    .await;

    Ok(Json(serde_json::json!({ "saved": true })))
}

#[derive(Serialize)]
struct AutomationSettingsView {
    #[serde(flatten)]
    config: AutomationConfig,
    has_cross_seed_api_key: bool,
}

#[derive(Deserialize)]
struct UpdateAutomationRequest {
    #[serde(flatten)]
    config: AutomationConfig,
    /// `None` = keep existing, `Some("")` = clear, `Some(val)` = encrypt & save.
    #[serde(default)]
    cross_seed_api_key: Option<String>,
}

async fn get_automation(
    State(state): State<Arc<AppState>>,
    auth: AuthUser,
) -> Result<Json<AutomationSettingsView>, AppError> {
    auth.require_permission("system.settings")?;
    let config = load_automation_config(&state.db, &state.secret_key)
        .await
        .map_err(AppError::Internal)?;
    let has_cross_seed_api_key = has_cross_seed_api_key(&state.db, &state.secret_key)
        .await
        .unwrap_or(false);
    Ok(Json(AutomationSettingsView {
        config,
        has_cross_seed_api_key,
    }))
}

async fn update_automation(
    State(state): State<Arc<AppState>>,
    auth: AuthUser,
    ctx: RequestContext,
    Json(req): Json<UpdateAutomationRequest>,
) -> Result<Json<AutomationSettingsView>, AppError> {
    auth.require_permission("system.settings")?;
    let mut body = req.config;

    // Clamp operational bounds
    body.cdh_interval_secs = body.cdh_interval_secs.clamp(15, 3600);
    body.max_import_retries = body.max_import_retries.clamp(1, 20);
    body.rss_interval_secs = body.rss_interval_secs.clamp(60, 86_400);
    body.sweep_interval_secs = body.sweep_interval_secs.clamp(300, 604_800);
    body.sweep_batch_size = body.sweep_batch_size.clamp(1, 100);
    body.sweep_cooldown_hours = body.sweep_cooldown_hours.clamp(0, 168);
    body.max_active_downloads = body.max_active_downloads.clamp(1, 500);
    body.max_auto_grabs_per_hour = body.max_auto_grabs_per_hour.clamp(1, 500);
    body.default_seed_ratio_limit = body.default_seed_ratio_limit.filter(|r| *r >= 0.0);
    body.default_seed_time_limit_mins = body.default_seed_time_limit_mins.filter(|m| *m >= 0);
    body.max_stalled_mins = body.max_stalled_mins.clamp(5, 10_080);
    body.max_metadata_mins = body.max_metadata_mins.clamp(1, 1440);
    body.protocol_preference = match body.protocol_preference.trim().to_ascii_lowercase().as_str() {
        "usenet_first" => "usenet_first".to_string(),
        "torrent_first" => "torrent_first".to_string(),
        _ => "score_only".to_string(),
    };
    body.cross_seed_webhook_url = body
        .cross_seed_webhook_url
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string);
    if let Some(ref url) = body.cross_seed_webhook_url {
        crate::http_client::reject_cloud_metadata_url(url)
            .map_err(|e| AppError::BadRequest(e.to_string()))?;
    }
    body.blocked_extensions = body
        .blocked_extensions
        .into_iter()
        .map(|ext| {
            let clean = ext.trim().to_ascii_lowercase();
            if clean.is_empty() || clean.starts_with('.') {
                clean
            } else {
                format!(".{clean}")
            }
        })
        .filter(|ext| ext.len() > 1)
        .collect();
    body.blocked_extensions.sort();
    body.blocked_extensions.dedup();

    save_automation_config(&state.db, &state.secret_key, &body)
        .await
        .map_err(AppError::Internal)?;
    save_cross_seed_api_key(
        &state.db,
        &state.secret_key,
        req.cross_seed_api_key.as_deref(),
    )
    .await
    .map_err(AppError::Internal)?;

    state
        .tasks
        .set_interval("completed_download_handling", body.cdh_interval_secs)
        .await;
    state
        .tasks
        .set_interval("rss_sync", body.rss_interval_secs)
        .await;
    state
        .tasks
        .set_interval("missing_upgrade_sweep", body.sweep_interval_secs)
        .await;

    let ip = ctx.client_ip.to_string();
    record_audit(
        &state.db,
        AuditEvent {
            user_id: Some(&auth.user.id),
            event_type: "settings.automation.updated",
            provider: None,
            ip_address: Some(&ip),
            user_agent: ctx.user_agent.as_deref(),
            details: Some(serde_json::json!({
                "cdh_enabled": body.cdh_enabled,
                "rss_enabled": body.rss_enabled,
                "sweep_enabled": body.sweep_enabled,
                "upgrade_sweep_enabled": body.upgrade_sweep_enabled,
                "sweep_cooldown_hours": body.sweep_cooldown_hours,
            })),
        },
    )
    .await;

    let has_cross_seed_api_key = has_cross_seed_api_key(&state.db, &state.secret_key)
        .await
        .unwrap_or(false);
    Ok(Json(AutomationSettingsView {
        config: body,
        has_cross_seed_api_key,
    }))
}

#[derive(Serialize)]
struct DelayProfileView {
    id: String,
    name: String,
    priority: i32,
    enabled: bool,
    is_default: bool,
    preferred_protocol: String,
    usenet_delay_mins: i32,
    torrent_delay_mins: i32,
    fallback_protocol_delay_mins: i32,
    min_usenet_age_mins: i32,
    bypass_if_highest_quality: bool,
    bypass_if_above_cf_score: Option<i32>,
    tags: Vec<String>,
}

impl From<delay_profiles::Model> for DelayProfileView {
    fn from(m: delay_profiles::Model) -> Self {
        let tags: Vec<String> = serde_json::from_str(&m.tags_json).unwrap_or_default();
        Self {
            id: m.id,
            name: m.name,
            priority: m.priority,
            enabled: m.enabled,
            is_default: m.is_default,
            preferred_protocol: m.preferred_protocol,
            usenet_delay_mins: m.usenet_delay_mins,
            torrent_delay_mins: m.torrent_delay_mins,
            fallback_protocol_delay_mins: m.fallback_protocol_delay_mins,
            min_usenet_age_mins: m.min_usenet_age_mins,
            bypass_if_highest_quality: m.bypass_if_highest_quality,
            bypass_if_above_cf_score: m.bypass_if_above_cf_score,
            tags,
        }
    }
}

#[derive(Deserialize)]
struct UpsertDelayProfileRequest {
    name: String,
    #[serde(default = "default_dp_priority")]
    priority: i32,
    #[serde(default = "default_dp_true")]
    enabled: bool,
    #[serde(default = "default_dp_protocol")]
    preferred_protocol: String,
    #[serde(default)]
    usenet_delay_mins: i32,
    #[serde(default)]
    torrent_delay_mins: i32,
    #[serde(default = "default_dp_fallback")]
    fallback_protocol_delay_mins: i32,
    #[serde(default = "default_dp_usenet_age")]
    min_usenet_age_mins: i32,
    #[serde(default = "default_dp_true")]
    bypass_if_highest_quality: bool,
    #[serde(default)]
    bypass_if_above_cf_score: Option<i32>,
    #[serde(default)]
    tags: Vec<String>,
}

fn default_dp_priority() -> i32 {
    10
}
fn default_dp_true() -> bool {
    true
}
fn default_dp_protocol() -> String {
    "usenet".to_string()
}
fn default_dp_fallback() -> i32 {
    60
}
fn default_dp_usenet_age() -> i32 {
    15
}

fn normalize_dp_protocol(raw: &str) -> String {
    match raw.trim().to_ascii_lowercase().as_str() {
        "usenet" => "usenet".to_string(),
        "torrent" => "torrent".to_string(),
        _ => "none".to_string(),
    }
}

fn clean_tags(tags: Vec<String>) -> Vec<String> {
    let mut out: Vec<String> = tags
        .into_iter()
        .map(|t| t.trim().to_ascii_lowercase())
        .filter(|t| !t.is_empty())
        .collect();
    out.sort();
    out.dedup();
    out
}

async fn list_delay_profiles(
    State(state): State<Arc<AppState>>,
    auth: AuthUser,
) -> Result<Json<Vec<DelayProfileView>>, AppError> {
    auth.require_permission("system.settings")?;
    let rows = delay_profiles::Entity::find()
        .order_by_asc(delay_profiles::Column::IsDefault)
        .order_by_asc(delay_profiles::Column::Priority)
        .order_by_asc(delay_profiles::Column::Name)
        .all(&state.db)
        .await
        .map_err(|e| AppError::Internal(e.into()))?;
    Ok(Json(rows.into_iter().map(DelayProfileView::from).collect()))
}

async fn create_delay_profile(
    State(state): State<Arc<AppState>>,
    auth: AuthUser,
    Json(body): Json<UpsertDelayProfileRequest>,
) -> Result<(StatusCode, Json<DelayProfileView>), AppError> {
    auth.require_permission("system.settings")?;
    let name = body.name.trim().to_string();
    if name.is_empty() {
        return Err(AppError::BadRequest(
            "Delay profile name is required".to_string(),
        ));
    }
    let now = Utc::now().fixed_offset();
    let tags = clean_tags(body.tags);
    let inserted = delay_profiles::ActiveModel {
        id: Set(Uuid::new_v4().to_string()),
        name: Set(name),
        priority: Set(body.priority.clamp(1, 1000)),
        enabled: Set(body.enabled),
        is_default: Set(false),
        preferred_protocol: Set(normalize_dp_protocol(&body.preferred_protocol)),
        usenet_delay_mins: Set(body.usenet_delay_mins.clamp(0, 10_080)),
        torrent_delay_mins: Set(body.torrent_delay_mins.clamp(0, 10_080)),
        fallback_protocol_delay_mins: Set(body.fallback_protocol_delay_mins.clamp(0, 10_080)),
        min_usenet_age_mins: Set(body.min_usenet_age_mins.clamp(0, 1440)),
        bypass_if_highest_quality: Set(body.bypass_if_highest_quality),
        bypass_if_above_cf_score: Set(body.bypass_if_above_cf_score),
        tags_json: Set(serde_json::to_string(&tags).unwrap_or_else(|_| "[]".to_string())),
        created_at: Set(now),
        updated_at: Set(now),
    }
    .insert(&state.db)
    .await
    .map_err(|e| AppError::Internal(e.into()))?;

    Ok((StatusCode::CREATED, Json(DelayProfileView::from(inserted))))
}

async fn update_delay_profile(
    State(state): State<Arc<AppState>>,
    auth: AuthUser,
    Path(id): Path<String>,
    Json(body): Json<UpsertDelayProfileRequest>,
) -> Result<Json<DelayProfileView>, AppError> {
    auth.require_permission("system.settings")?;
    let Some(existing) = delay_profiles::Entity::find_by_id(&id)
        .one(&state.db)
        .await
        .map_err(|e| AppError::Internal(e.into()))?
    else {
        return Err(AppError::NotFound);
    };
    let name = body.name.trim().to_string();
    if name.is_empty() {
        return Err(AppError::BadRequest(
            "Delay profile name is required".to_string(),
        ));
    }
    let is_default = existing.is_default;
    let tags = if is_default {
        Vec::new()
    } else {
        clean_tags(body.tags)
    };

    let mut active: delay_profiles::ActiveModel = existing.into();
    active.name = Set(name);
    active.priority = Set(body.priority.clamp(1, 1000));
    active.enabled = Set(body.enabled);
    active.preferred_protocol = Set(normalize_dp_protocol(&body.preferred_protocol));
    active.usenet_delay_mins = Set(body.usenet_delay_mins.clamp(0, 10_080));
    active.torrent_delay_mins = Set(body.torrent_delay_mins.clamp(0, 10_080));
    active.fallback_protocol_delay_mins = Set(body.fallback_protocol_delay_mins.clamp(0, 10_080));
    active.min_usenet_age_mins = Set(body.min_usenet_age_mins.clamp(0, 1440));
    active.bypass_if_highest_quality = Set(body.bypass_if_highest_quality);
    active.bypass_if_above_cf_score = Set(body.bypass_if_above_cf_score);
    active.tags_json = Set(serde_json::to_string(&tags).unwrap_or_else(|_| "[]".to_string()));
    active.updated_at = Set(Utc::now().fixed_offset());

    let updated = active
        .update(&state.db)
        .await
        .map_err(|e| AppError::Internal(e.into()))?;
    Ok(Json(DelayProfileView::from(updated)))
}

async fn delete_delay_profile(
    State(state): State<Arc<AppState>>,
    auth: AuthUser,
    Path(id): Path<String>,
) -> Result<StatusCode, AppError> {
    auth.require_permission("system.settings")?;
    let Some(existing) = delay_profiles::Entity::find_by_id(&id)
        .one(&state.db)
        .await
        .map_err(|e| AppError::Internal(e.into()))?
    else {
        return Err(AppError::NotFound);
    };
    if existing.is_default {
        return Err(AppError::BadRequest(
            "Cannot delete the Default delay profile".to_string(),
        ));
    }
    delay_profiles::Entity::delete_by_id(&id)
        .exec(&state.db)
        .await
        .map_err(|e| AppError::Internal(e.into()))?;
    Ok(StatusCode::NO_CONTENT)
}

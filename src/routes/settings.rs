use std::sync::Arc;

use axum::{
    Json, Router,
    extract::State,
    routing::{get, put},
};
use serde::{Deserialize, Serialize};

use crate::{
    auth::{
        audit::{AuditEvent, record_audit},
        extractor::AuthUser,
        forward_auth::{self, ForwardAuthConfig},
        jellyfin::{self, JellyfinConfig},
        oidc::{self, OidcConfig},
        plex::{self, PlexConfig},
    },
    automation::config::{AutomationConfig, load_automation_config, save_automation_config},
    crypto::SecretKeySource,
    db::settings_store::{SETTING_LOCAL_AUTH_ENABLED, get_bool_setting, set_setting},
    error::AppError,
    middleware::proxy::RequestContext,
    routes::AppState,
};

#[derive(Serialize)]
struct GeneralSettingsResponse {
    public_url: Option<String>,
    base_path: String,
    trusted_proxies: Vec<String>,
    frame_ancestors: String,
    config_dir: String,
    database_engine: &'static str,
    secret_key_source: &'static str,
    postgres_key_warning: bool,
    loaded_ca_certs: Vec<String>,
    observed_peer_ip: String,
    matched_trusted_proxy: bool,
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
        .route("/auth/jellyfin", put(update_jellyfin))
        .route("/auth/forward-auth", put(update_forward_auth))
        .route("/automation", get(get_automation).put(update_automation))
}

async fn get_general(
    State(state): State<Arc<AppState>>,
    auth: AuthUser,
    ctx: RequestContext,
) -> Result<Json<GeneralSettingsResponse>, AppError> {
    auth.require_permission("system.settings")?;
    let is_pg = state.config.is_postgres();
    let key_from_file = state.secret_key.source == SecretKeySource::File;
    let proxy = state.proxy_config.snapshot();

    Ok(Json(GeneralSettingsResponse {
        public_url: proxy.public_url.as_ref().map(|u| u.to_string()),
        base_path: proxy.base_path,
        trusted_proxies: proxy.trusted_proxies.iter().map(|n| n.to_string()).collect(),
        frame_ancestors: proxy.frame_ancestors,
        config_dir: state.config.config_dir.display().to_string(),
        database_engine: if is_pg { "postgres" } else { "sqlite" },
        secret_key_source: match state.secret_key.source {
            SecretKeySource::EnvVar => "env",
            SecretKeySource::File => "file",
        },
        postgres_key_warning: is_pg && key_from_file,
        loaded_ca_certs: state.http_client.loaded_cert_files().to_vec(),
        observed_peer_ip: ctx.peer_ip.to_string(),
        matched_trusted_proxy: ctx.is_trusted_proxy,
    }))
}

async fn update_general(
    State(state): State<Arc<AppState>>,
    auth: AuthUser,
    ctx: RequestContext,
    Json(body): Json<UpdateGeneralRequest>,
) -> Result<Json<GeneralSettingsResponse>, AppError> {
    auth.require_permission("system.settings")?;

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

    let is_pg = state.config.is_postgres();
    let key_from_file = state.secret_key.source == SecretKeySource::File;

    let matched_after = updated.is_trusted_proxy(ctx.peer_ip);
    Ok(Json(GeneralSettingsResponse {
        public_url: updated.public_url.as_ref().map(|u| u.to_string()),
        base_path: updated.base_path,
        trusted_proxies: updated
            .trusted_proxies
            .iter()
            .map(|n| n.to_string())
            .collect(),
        frame_ancestors: updated.frame_ancestors,
        config_dir: state.config.config_dir.display().to_string(),
        database_engine: if is_pg { "postgres" } else { "sqlite" },
        secret_key_source: match state.secret_key.source {
            SecretKeySource::EnvVar => "env",
            SecretKeySource::File => "file",
        },
        postgres_key_warning: is_pg && key_from_file,
        loaded_ca_certs: state.http_client.loaded_cert_files().to_vec(),
        observed_peer_ip: ctx.peer_ip.to_string(),
        matched_trusted_proxy: matched_after,
    }))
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
        let (oidc_cfg, _) = oidc::load_config(&state.db, &state.secret_key)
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

        let has_external = oidc_cfg.enabled
            || plex_cfg.enabled
            || jf_cfg.enabled
            || (fa_cfg.enabled && !state.proxy_config.snapshot().trusted_proxies.is_empty());

        if !has_external {
            return Err(AppError::BadRequest(
                "Cannot disable local password login until at least one external provider is enabled."
                    .to_string(),
            ));
        }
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

async fn update_oidc(
    State(state): State<Arc<AppState>>,
    auth: AuthUser,
    ctx: RequestContext,
    Json(body): Json<UpdateOidcRequest>,
) -> Result<Json<serde_json::Value>, AppError> {
    auth.require_permission("system.settings")?;
    let secret = body
        .client_secret
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty());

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

async fn update_jellyfin(
    State(state): State<Arc<AppState>>,
    auth: AuthUser,
    ctx: RequestContext,
    Json(body): Json<JellyfinConfig>,
) -> Result<Json<serde_json::Value>, AppError> {
    auth.require_permission("system.settings")?;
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

async fn get_automation(
    State(state): State<Arc<AppState>>,
    auth: AuthUser,
) -> Result<Json<AutomationConfig>, AppError> {
    auth.require_permission("system.settings")?;
    let cfg = load_automation_config(&state.db, &state.secret_key)
        .await
        .map_err(AppError::Internal)?;
    Ok(Json(cfg))
}

async fn update_automation(
    State(state): State<Arc<AppState>>,
    auth: AuthUser,
    ctx: RequestContext,
    Json(mut body): Json<AutomationConfig>,
) -> Result<Json<AutomationConfig>, AppError> {
    auth.require_permission("system.settings")?;

    // Clamp operational bounds
    body.cdh_interval_secs = body.cdh_interval_secs.clamp(15, 3600);
    body.max_import_retries = body.max_import_retries.clamp(1, 20);
    body.rss_interval_secs = body.rss_interval_secs.clamp(60, 86_400);
    body.sweep_interval_secs = body.sweep_interval_secs.clamp(300, 604_800);
    body.sweep_batch_size = body.sweep_batch_size.clamp(1, 100);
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
            })),
        },
    )
    .await;

    Ok(Json(body))
}

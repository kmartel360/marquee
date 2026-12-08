use std::sync::Arc;

use axum::{
    Json, Router,
    extract::{Path, State},
    http::StatusCode,
    routing::{get, post},
};
use chrono::Utc;
use sea_orm::{ActiveModelTrait, EntityTrait, QueryOrder, Set};
use serde::Deserialize;
use uuid::Uuid;

use crate::{
    auth::extractor::AuthUser,
    db::entities::notification_channels,
    error::{AppError, ErrorEnvelope},
    http_client::reject_cloud_metadata_url,
    notifications::{
        ChannelPublicConfig, ChannelSecretConfig, ChannelType, NotificationChannelView,
        NotificationEvent, NotificationPayload, client,
    },
    routes::AppState,
};

#[derive(Deserialize)]
struct UpsertNotificationRequest {
    name: String,
    /// `discord` | `ntfy` | `gotify` | `pushover` | `telegram` | `webhook`
    channel_type: String,
    #[serde(default = "default_true")]
    enabled: bool,
    #[serde(default)]
    allow_insecure_tls: bool,
    #[serde(default = "default_true")]
    on_grab: bool,
    #[serde(default = "default_true")]
    on_import: bool,
    #[serde(default = "default_true")]
    on_upgrade: bool,
    #[serde(default = "default_true")]
    on_rename: bool,
    #[serde(default)]
    on_delete: bool,
    #[serde(default = "default_true")]
    on_download_failed: bool,
    #[serde(default = "default_true")]
    on_health_issue: bool,
    #[serde(default)]
    config: ChannelPublicConfig,
    #[serde(default)]
    secrets: ChannelSecretConfig,
}

fn default_true() -> bool {
    true
}

#[derive(Deserialize)]
struct TestNotificationRequest {
    #[serde(default)]
    id: Option<String>,
    #[serde(default)]
    channel_type: Option<String>,
    #[serde(default)]
    allow_insecure_tls: Option<bool>,
    #[serde(default)]
    config: Option<ChannelPublicConfig>,
    #[serde(default)]
    secrets: Option<ChannelSecretConfig>,
}

pub fn router() -> Router<Arc<AppState>> {
    Router::new()
        .route("/", get(list_channels).post(create_channel))
        .route(
            "/{id}",
            get(get_channel).put(update_channel).delete(delete_channel),
        )
        .route("/test", post(test_channel))
}

/// List configured notification and outbound webhook channels.
#[utoipa::path(
    get,
    path = "/api/v1/notifications",
    tag = "Notifications",
    security(("BearerAuth" = []), ("ApiKeyAuth" = [])),
    responses(
        (status = 200, description = "Notification channels", body = serde_json::Value),
        (status = 403, description = "Requires system.settings", body = ErrorEnvelope)
    )
)]
pub(crate) async fn list_channels(
    State(state): State<Arc<AppState>>,
    auth: AuthUser,
) -> Result<Json<Vec<NotificationChannelView>>, AppError> {
    auth.require_permission("system.settings")?;
    let rows = notification_channels::Entity::find()
        .order_by_asc(notification_channels::Column::Name)
        .all(&state.db)
        .await
        .map_err(|e| AppError::Internal(e.into()))?;
    Ok(Json(
        rows.into_iter()
            .map(NotificationChannelView::from_model)
            .collect(),
    ))
}

/// Get a single notification or webhook channel by ID.
#[utoipa::path(
    get,
    path = "/api/v1/notifications/{id}",
    tag = "Notifications",
    params(("id" = String, Path, description = "Notification channel UUID")),
    security(("BearerAuth" = []), ("ApiKeyAuth" = [])),
    responses(
        (status = 200, description = "Notification channel details", body = serde_json::Value),
        (status = 404, description = "Not found", body = ErrorEnvelope)
    )
)]
pub(crate) async fn get_channel(
    State(state): State<Arc<AppState>>,
    auth: AuthUser,
    Path(id): Path<String>,
) -> Result<Json<NotificationChannelView>, AppError> {
    auth.require_permission("system.settings")?;
    let row = notification_channels::Entity::find_by_id(&id)
        .one(&state.db)
        .await
        .map_err(|e| AppError::Internal(e.into()))?
        .ok_or(AppError::NotFound)?;
    Ok(Json(NotificationChannelView::from_model(row)))
}

async fn create_channel(
    State(state): State<Arc<AppState>>,
    auth: AuthUser,
    Json(body): Json<UpsertNotificationRequest>,
) -> Result<(StatusCode, Json<NotificationChannelView>), AppError> {
    auth.require_permission("system.settings")?;
    let ct = validate_channel_input(&body.name, &body.channel_type, &body.config, &body.secrets)?;
    validate_channel_required_fields(ct, &body.config, &body.secrets)?;

    let secret_config_enc = if body.secrets.is_empty() {
        None
    } else {
        let raw = serde_json::to_string(&body.secrets).map_err(|e| AppError::Internal(e.into()))?;
        Some(state.secret_key.encrypt(&raw).map_err(AppError::Internal)?)
    };

    let now = Utc::now().fixed_offset();
    let inserted = notification_channels::ActiveModel {
        id: Set(Uuid::new_v4().to_string()),
        name: Set(body.name.trim().to_string()),
        channel_type: Set(ct.as_str().to_string()),
        enabled: Set(body.enabled),
        allow_insecure_tls: Set(body.allow_insecure_tls),
        on_grab: Set(body.on_grab),
        on_import: Set(body.on_import),
        on_upgrade: Set(body.on_upgrade),
        on_rename: Set(body.on_rename),
        on_delete: Set(body.on_delete),
        on_download_failed: Set(body.on_download_failed),
        on_health_issue: Set(body.on_health_issue),
        config_json: Set(
            serde_json::to_string(&body.config).map_err(|e| AppError::Internal(e.into()))?,
        ),
        secret_config_enc: Set(secret_config_enc),
        last_status: Set(None),
        last_error: Set(None),
        last_sent_at: Set(None),
        created_at: Set(now),
        updated_at: Set(now),
    }
    .insert(&state.db)
    .await
    .map_err(|e| {
        tracing::warn!(error = ?e, "failed to create notification channel");
        AppError::BadRequest(
            "Failed to create notification channel (name may already exist)".to_string(),
        )
    })?;

    Ok((
        StatusCode::CREATED,
        Json(NotificationChannelView::from_model(inserted)),
    ))
}

async fn update_channel(
    State(state): State<Arc<AppState>>,
    auth: AuthUser,
    Path(id): Path<String>,
    Json(body): Json<UpsertNotificationRequest>,
) -> Result<Json<NotificationChannelView>, AppError> {
    auth.require_permission("system.settings")?;
    let ct = validate_channel_input(&body.name, &body.channel_type, &body.config, &body.secrets)?;

    let Some(existing) = notification_channels::Entity::find_by_id(&id)
        .one(&state.db)
        .await
        .map_err(|e| AppError::Internal(e.into()))?
    else {
        return Err(AppError::NotFound);
    };

    // Only carry forward existing secrets when keeping the same provider type;
    // switching providers starts fresh so unrelated credentials cannot leak across types.
    let mut merged_secrets: ChannelSecretConfig = if existing.channel_type == ct.as_str() {
        existing
            .secret_config_enc
            .as_deref()
            .and_then(|enc| state.secret_key.decrypt(enc).ok())
            .and_then(|raw| serde_json::from_str(&raw).ok())
            .unwrap_or_default()
    } else {
        ChannelSecretConfig::default()
    };
    merged_secrets.merge_from(&body.secrets);
    validate_channel_required_fields(ct, &body.config, &merged_secrets)?;

    let secret_config_enc = if merged_secrets.is_empty() {
        None
    } else {
        let raw =
            serde_json::to_string(&merged_secrets).map_err(|e| AppError::Internal(e.into()))?;
        Some(state.secret_key.encrypt(&raw).map_err(AppError::Internal)?)
    };

    let mut active: notification_channels::ActiveModel = existing.into();
    active.name = Set(body.name.trim().to_string());
    active.channel_type = Set(ct.as_str().to_string());
    active.enabled = Set(body.enabled);
    active.allow_insecure_tls = Set(body.allow_insecure_tls);
    active.on_grab = Set(body.on_grab);
    active.on_import = Set(body.on_import);
    active.on_upgrade = Set(body.on_upgrade);
    active.on_rename = Set(body.on_rename);
    active.on_delete = Set(body.on_delete);
    active.on_download_failed = Set(body.on_download_failed);
    active.on_health_issue = Set(body.on_health_issue);
    active.config_json =
        Set(serde_json::to_string(&body.config).map_err(|e| AppError::Internal(e.into()))?);
    active.secret_config_enc = Set(secret_config_enc);
    active.updated_at = Set(Utc::now().fixed_offset());

    let updated = active.update(&state.db).await.map_err(|e| {
        tracing::warn!(error = ?e, channel_id = %id, "failed to update notification channel");
        AppError::BadRequest("Failed to update notification channel".to_string())
    })?;

    Ok(Json(NotificationChannelView::from_model(updated)))
}

async fn delete_channel(
    State(state): State<Arc<AppState>>,
    auth: AuthUser,
    Path(id): Path<String>,
) -> Result<StatusCode, AppError> {
    auth.require_permission("system.settings")?;
    let res = notification_channels::Entity::delete_by_id(&id)
        .exec(&state.db)
        .await
        .map_err(|e| AppError::Internal(e.into()))?;
    if res.rows_affected == 0 {
        return Err(AppError::NotFound);
    }
    Ok(StatusCode::NO_CONTENT)
}

async fn test_channel(
    State(state): State<Arc<AppState>>,
    auth: AuthUser,
    Json(body): Json<TestNotificationRequest>,
) -> Result<Json<serde_json::Value>, AppError> {
    auth.require_permission("system.settings")?;

    let (existing_opt, ct, pub_cfg, sec_cfg, allow_insecure_tls) =
        if let Some(id) = body.id.as_deref().filter(|s| !s.is_empty()) {
            let Some(existing) = notification_channels::Entity::find_by_id(id)
                .one(&state.db)
                .await
                .map_err(|e| AppError::Internal(e.into()))?
            else {
                return Err(AppError::NotFound);
            };
            let ct = body
                .channel_type
                .as_deref()
                .unwrap_or(&existing.channel_type);
            let ct = ChannelType::parse(ct).ok_or_else(|| {
                AppError::BadRequest("Unsupported notification channel type".to_string())
            })?;
            let is_unsaved_override = body.channel_type.is_some()
                || body.config.is_some()
                || body.secrets.is_some()
                || body.allow_insecure_tls.is_some();
            let existing_pub: ChannelPublicConfig =
                serde_json::from_str(&existing.config_json).unwrap_or_default();
            let pub_cfg = body.config.unwrap_or_else(|| existing_pub.clone());
            let url_origin_matches = match (
                pub_cfg.url.as_deref().map(str::trim).filter(|s| !s.is_empty()),
                existing_pub.url.as_deref().map(str::trim).filter(|s| !s.is_empty()),
            ) {
                (None, None) => true,
                (Some(a), Some(b)) => crate::http_client::same_url_origin(a, b),
                _ => false,
            };
            let mut sec_cfg: ChannelSecretConfig =
                if existing.channel_type == ct.as_str() && url_origin_matches {
                    existing
                        .secret_config_enc
                        .as_deref()
                        .and_then(|enc| state.secret_key.decrypt(enc).ok())
                        .and_then(|raw| serde_json::from_str(&raw).ok())
                        .unwrap_or_default()
                } else {
                    ChannelSecretConfig::default()
                };
            if let Some(incoming) = body.secrets {
                sec_cfg.merge_from(&incoming);
            }
            let insecure = body
                .allow_insecure_tls
                .unwrap_or(existing.allow_insecure_tls);
            let persist_target = if is_unsaved_override { None } else { Some(existing) };
            (persist_target, ct, pub_cfg, sec_cfg, insecure)
        } else {
            let ct = body
                .channel_type
                .as_deref()
                .and_then(ChannelType::parse)
                .ok_or_else(|| {
                    AppError::BadRequest("Notification channel type is required".to_string())
                })?;
            (
                None,
                ct,
                body.config.unwrap_or_default(),
                body.secrets.unwrap_or_default(),
                body.allow_insecure_tls.unwrap_or(false),
            )
        };

    let payload = NotificationPayload::new(
        NotificationEvent::Test,
        "Marquee Test Notification",
        "Your Marquee notification channel is configured and working.",
        Some(serde_json::json!({ "source": "settings_test" })),
    );

    let res = client::send_notification(
        &state.http_client,
        ct,
        &pub_cfg,
        &sec_cfg,
        allow_insecure_tls,
        &payload,
    )
    .await;

    if let Some(existing) = existing_opt {
        let now = Utc::now().fixed_offset();
        let mut active: notification_channels::ActiveModel = existing.into();
        active.last_sent_at = Set(Some(now));
        active.updated_at = Set(now);
        match &res {
            Ok(()) => {
                active.last_status = Set(Some("ok".to_string()));
                active.last_error = Set(None);
            }
            Err(err) => {
                active.last_status = Set(Some("error".to_string()));
                active.last_error = Set(Some(err.to_string().chars().take(500).collect()));
            }
        }
        let _ = active.update(&state.db).await;
    }

    res.map_err(|e| AppError::BadRequest(e.to_string()))?;
    Ok(Json(serde_json::json!({ "sent": true })))
}

fn validate_channel_input(
    name: &str,
    channel_type: &str,
    pub_cfg: &ChannelPublicConfig,
    sec_cfg: &ChannelSecretConfig,
) -> Result<ChannelType, AppError> {
    if name.trim().is_empty() {
        return Err(AppError::BadRequest("Channel name is required".to_string()));
    }
    let ct = ChannelType::parse(channel_type).ok_or_else(|| {
        AppError::BadRequest(
            "Channel type must be discord, ntfy, gotify, pushover, telegram, or webhook"
                .to_string(),
        )
    })?;
    if let Some(url) = pub_cfg.url.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        reject_cloud_metadata_url(url).map_err(|e| AppError::BadRequest(e.to_string()))?;
    }
    if let Some(url) = sec_cfg
        .webhook_url
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        reject_cloud_metadata_url(url).map_err(|e| AppError::BadRequest(e.to_string()))?;
    }
    Ok(ct)
}

fn validate_channel_required_fields(
    ct: ChannelType,
    pub_cfg: &ChannelPublicConfig,
    sec_cfg: &ChannelSecretConfig,
) -> Result<(), AppError> {
    let has_non_empty = |v: &Option<String>| v.as_deref().is_some_and(|s| !s.trim().is_empty());
    match ct {
        ChannelType::Discord => {
            if !has_non_empty(&sec_cfg.webhook_url) {
                return Err(AppError::BadRequest(
                    "Discord Webhook URL is required".to_string(),
                ));
            }
        }
        ChannelType::Ntfy => {
            if !has_non_empty(&pub_cfg.url) {
                return Err(AppError::BadRequest("ntfy Topic URL is required".to_string()));
            }
        }
        ChannelType::Gotify => {
            if !has_non_empty(&pub_cfg.url) {
                return Err(AppError::BadRequest(
                    "Gotify Server URL is required".to_string(),
                ));
            }
            if !has_non_empty(&sec_cfg.token) {
                return Err(AppError::BadRequest(
                    "Gotify Application Token is required".to_string(),
                ));
            }
        }
        ChannelType::Pushover => {
            if !has_non_empty(&sec_cfg.token) || !has_non_empty(&sec_cfg.user_key) {
                return Err(AppError::BadRequest(
                    "Pushover API Token and User Key are required".to_string(),
                ));
            }
        }
        ChannelType::Telegram => {
            if !has_non_empty(&sec_cfg.token) || !has_non_empty(&pub_cfg.chat_id) {
                return Err(AppError::BadRequest(
                    "Telegram Bot Token and Chat ID are required".to_string(),
                ));
            }
        }
        ChannelType::Webhook => {
            if !has_non_empty(&pub_cfg.url) {
                return Err(AppError::BadRequest(
                    "Webhook Target URL is required".to_string(),
                ));
            }
        }
    }
    Ok(())
}

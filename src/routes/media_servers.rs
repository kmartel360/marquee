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
    auth::{extractor::AuthUser, plex::PlexPinResponse},
    db::entities::media_servers,
    error::{AppError, ErrorEnvelope},
    http_client::reject_cloud_metadata_url,
    media_servers::{
        MediaServerEvent, MediaServerRefreshResult, MediaServerTestResult, MediaServerType,
        MediaServerView, PathMapping, client,
        plex_discovery::{self, PlexDiscoveryPollResponse},
        refresh_all_enabled_servers, refresh_single_server,
    },
    routes::AppState,
};

#[derive(Deserialize)]
struct UpsertMediaServerRequest {
    name: String,
    /// `plex` | `jellyfin` | `emby`
    server_type: String,
    base_url: String,
    #[serde(default)]
    api_token: Option<String>,
    #[serde(default)]
    plex_discovery_token: Option<String>,
    #[serde(default)]
    plex_machine_id: Option<String>,
    #[serde(default)]
    allow_insecure_tls: bool,
    #[serde(default = "default_true")]
    enabled: bool,
    #[serde(default = "default_true")]
    notify_on_import: bool,
    #[serde(default = "default_true")]
    notify_on_upgrade: bool,
    #[serde(default = "default_true")]
    notify_on_rename: bool,
    #[serde(default = "default_true")]
    notify_on_delete: bool,
    #[serde(default)]
    path_mappings: Vec<PathMapping>,
}

fn default_true() -> bool {
    true
}

#[derive(Deserialize)]
struct TestMediaServerRequest {
    #[serde(default)]
    id: Option<String>,
    #[serde(default)]
    server_type: Option<String>,
    #[serde(default)]
    base_url: Option<String>,
    #[serde(default)]
    api_token: Option<String>,
    #[serde(default)]
    plex_discovery_token: Option<String>,
    #[serde(default)]
    plex_machine_id: Option<String>,
    #[serde(default)]
    allow_insecure_tls: Option<bool>,
}

#[derive(Deserialize, Default)]
struct RefreshMediaServerRequest {
    #[serde(default)]
    path: Option<String>,
    #[serde(default)]
    is_upgrade: bool,
    #[serde(default)]
    event: Option<MediaServerEvent>,
}

pub fn router() -> Router<Arc<AppState>> {
    Router::new()
        .route("/", get(list_media_servers).post(create_media_server))
        .route("/refresh-all", post(trigger_refresh_all))
        .route(
            "/{id}",
            get(get_media_server)
                .put(update_media_server)
                .delete(delete_media_server),
        )
        .route("/{id}/refresh", post(trigger_refresh))
        .route("/test", post(test_media_server))
        .route("/plex/pin", post(create_plex_discovery_pin))
        .route("/plex/pin/{pin_id}", get(poll_plex_discovery_pin))
}

async fn create_plex_discovery_pin(
    State(state): State<Arc<AppState>>,
    auth: AuthUser,
) -> Result<Json<PlexPinResponse>, AppError> {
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

async fn poll_plex_discovery_pin(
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

async fn resolve_incoming_token(
    state: &AppState,
    user_id: &str,
    manual_token: Option<&str>,
    plex_discovery_token: Option<&str>,
    plex_machine_id: Option<&str>,
) -> Result<Option<String>, AppError> {
    if let Some(raw) = manual_token.map(str::trim).filter(|s| !s.is_empty()) {
        return Ok(Some(raw.to_string()));
    }
    if let Some(dt) = plex_discovery_token.map(str::trim).filter(|s| !s.is_empty()) {
        let resolved = state
            .plex_discovery
            .resolve_token(user_id, dt, plex_machine_id)
            .await
            .ok_or_else(|| {
                AppError::BadRequest(
                    "Plex sign-in session expired. Please sign in with Plex again.".to_string(),
                )
            })?;
        return Ok(Some(resolved));
    }
    Ok(None)
}

/// List configured media server connections (Plex, Jellyfin, Emby).
#[utoipa::path(
    get,
    path = "/api/v1/media-servers",
    tag = "Media Servers",
    security(("BearerAuth" = []), ("ApiKeyAuth" = [])),
    responses(
        (status = 200, description = "Media server connections", body = serde_json::Value),
        (status = 403, description = "Requires system.settings", body = ErrorEnvelope)
    )
)]
pub(crate) async fn list_media_servers(
    State(state): State<Arc<AppState>>,
    auth: AuthUser,
) -> Result<Json<Vec<MediaServerView>>, AppError> {
    auth.require_permission("system.settings")?;
    let rows = media_servers::Entity::find()
        .order_by_asc(media_servers::Column::Name)
        .all(&state.db)
        .await
        .map_err(|e| AppError::Internal(e.into()))?;
    Ok(Json(
        rows.into_iter().map(MediaServerView::from_model).collect(),
    ))
}

/// Get a single media server connection by ID.
#[utoipa::path(
    get,
    path = "/api/v1/media-servers/{id}",
    tag = "Media Servers",
    params(("id" = String, Path, description = "Media server UUID")),
    security(("BearerAuth" = []), ("ApiKeyAuth" = [])),
    responses(
        (status = 200, description = "Media server details", body = serde_json::Value),
        (status = 404, description = "Not found", body = ErrorEnvelope)
    )
)]
pub(crate) async fn get_media_server(
    State(state): State<Arc<AppState>>,
    auth: AuthUser,
    Path(id): Path<String>,
) -> Result<Json<MediaServerView>, AppError> {
    auth.require_permission("system.settings")?;
    let row = media_servers::Entity::find_by_id(&id)
        .one(&state.db)
        .await
        .map_err(|e| AppError::Internal(e.into()))?
        .ok_or(AppError::NotFound)?;
    Ok(Json(MediaServerView::from_model(row)))
}

async fn create_media_server(
    State(state): State<Arc<AppState>>,
    auth: AuthUser,
    Json(body): Json<UpsertMediaServerRequest>,
) -> Result<(StatusCode, Json<MediaServerView>), AppError> {
    auth.require_permission("system.settings")?;
    let server_type = validate_input(&body)?;

    let resolved_token = resolve_incoming_token(
        &state,
        &auth.user.id,
        body.api_token.as_deref(),
        body.plex_discovery_token.as_deref(),
        body.plex_machine_id.as_deref(),
    )
    .await?;

    let api_token_enc = match resolved_token {
        Some(raw) => Some(state.secret_key.encrypt(&raw).map_err(AppError::Internal)?),
        None => {
            return Err(AppError::BadRequest(
                "An API token (or Plex sign-in) is required to add a media server".to_string(),
            ));
        }
    };

    let clean_mappings: Vec<PathMapping> = body
        .path_mappings
        .into_iter()
        .filter(|m| !m.local_prefix.trim().is_empty() && !m.remote_prefix.trim().is_empty())
        .collect();

    let now = Utc::now().fixed_offset();
    let inserted = media_servers::ActiveModel {
        id: Set(Uuid::new_v4().to_string()),
        name: Set(body.name.trim().to_string()),
        server_type: Set(server_type.as_str().to_string()),
        base_url: Set(body.base_url.trim().trim_end_matches('/').to_string()),
        api_token_enc: Set(api_token_enc),
        allow_insecure_tls: Set(body.allow_insecure_tls),
        enabled: Set(body.enabled),
        notify_on_import: Set(body.notify_on_import),
        notify_on_upgrade: Set(body.notify_on_upgrade),
        notify_on_rename: Set(body.notify_on_rename),
        notify_on_delete: Set(body.notify_on_delete),
        path_mappings_json: Set(
            serde_json::to_string(&clean_mappings).map_err(|e| AppError::Internal(e.into()))?,
        ),
        server_name: Set(None),
        server_version: Set(None),
        last_status: Set(None),
        last_error: Set(None),
        last_synced_at: Set(None),
        created_at: Set(now),
        updated_at: Set(now),
    }
    .insert(&state.db)
    .await
    .map_err(|e| {
        tracing::warn!(error = ?e, "failed to create media server");
        AppError::BadRequest(
            "Failed to create media server (name may already exist)".to_string(),
        )
    })?;

    Ok((StatusCode::CREATED, Json(MediaServerView::from_model(inserted))))
}

async fn update_media_server(
    State(state): State<Arc<AppState>>,
    auth: AuthUser,
    Path(id): Path<String>,
    Json(body): Json<UpsertMediaServerRequest>,
) -> Result<Json<MediaServerView>, AppError> {
    auth.require_permission("system.settings")?;
    let server_type = validate_input(&body)?;

    let Some(existing) = media_servers::Entity::find_by_id(&id)
        .one(&state.db)
        .await
        .map_err(|e| AppError::Internal(e.into()))?
    else {
        return Err(AppError::NotFound);
    };

    let clean_mappings: Vec<PathMapping> = body
        .path_mappings
        .into_iter()
        .filter(|m| !m.local_prefix.trim().is_empty() && !m.remote_prefix.trim().is_empty())
        .collect();

    let resolved_token = resolve_incoming_token(
        &state,
        &auth.user.id,
        body.api_token.as_deref(),
        body.plex_discovery_token.as_deref(),
        body.plex_machine_id.as_deref(),
    )
    .await?;

    let normalized_url = body.base_url.trim().trim_end_matches('/').to_string();
    let type_changed = existing.server_type != server_type.as_str();
    let url_changed = existing.base_url != normalized_url;
    let mut active: media_servers::ActiveModel = existing.into();
    active.name = Set(body.name.trim().to_string());
    active.server_type = Set(server_type.as_str().to_string());
    active.base_url = Set(normalized_url);
    if let Some(raw) = resolved_token {
        active.api_token_enc = Set(Some(
            state.secret_key.encrypt(&raw).map_err(AppError::Internal)?,
        ));
    } else if type_changed {
        return Err(AppError::BadRequest(
            "A new API token is required when changing media server type".to_string(),
        ));
    }
    if type_changed || url_changed {
        active.server_name = Set(None);
        active.server_version = Set(None);
        active.last_status = Set(None);
        active.last_error = Set(None);
    }
    active.allow_insecure_tls = Set(body.allow_insecure_tls);
    active.enabled = Set(body.enabled);
    active.notify_on_import = Set(body.notify_on_import);
    active.notify_on_upgrade = Set(body.notify_on_upgrade);
    active.notify_on_rename = Set(body.notify_on_rename);
    active.notify_on_delete = Set(body.notify_on_delete);
    active.path_mappings_json = Set(
        serde_json::to_string(&clean_mappings).map_err(|e| AppError::Internal(e.into()))?,
    );
    active.updated_at = Set(Utc::now().fixed_offset());

    let updated = active.update(&state.db).await.map_err(|e| {
        tracing::warn!(error = ?e, media_server_id = %id, "failed to update media server");
        AppError::BadRequest("Failed to update media server".to_string())
    })?;

    Ok(Json(MediaServerView::from_model(updated)))
}

async fn delete_media_server(
    State(state): State<Arc<AppState>>,
    auth: AuthUser,
    Path(id): Path<String>,
) -> Result<StatusCode, AppError> {
    auth.require_permission("system.settings")?;
    let res = media_servers::Entity::delete_by_id(&id)
        .exec(&state.db)
        .await
        .map_err(|e| AppError::Internal(e.into()))?;
    if res.rows_affected == 0 {
        return Err(AppError::NotFound);
    }
    Ok(StatusCode::NO_CONTENT)
}

async fn test_media_server(
    State(state): State<Arc<AppState>>,
    auth: AuthUser,
    Json(body): Json<TestMediaServerRequest>,
) -> Result<Json<MediaServerTestResult>, AppError> {
    auth.require_permission("system.settings")?;

    let (existing_opt, server_type, base_url, api_token, allow_insecure_tls) =
        if let Some(id) = body.id.as_deref().filter(|s| !s.is_empty()) {
            let Some(existing) = media_servers::Entity::find_by_id(id)
                .one(&state.db)
                .await
                .map_err(|e| AppError::Internal(e.into()))?
            else {
                return Err(AppError::NotFound);
            };
            let st_raw = body
                .server_type
                .as_deref()
                .unwrap_or(&existing.server_type);
            let st = MediaServerType::parse(st_raw).ok_or_else(|| {
                AppError::BadRequest("Server type must be plex, jellyfin, or emby".to_string())
            })?;
            let url = body
                .base_url
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .unwrap_or(&existing.base_url)
                .to_string();
            let resolved_incoming = resolve_incoming_token(
                &state,
                &auth.user.id,
                body.api_token.as_deref(),
                body.plex_discovery_token.as_deref(),
                body.plex_machine_id.as_deref(),
            )
            .await?;
            let normalized_url = url.trim_end_matches('/').to_string();
            let origin_matches =
                crate::http_client::same_url_origin(&normalized_url, &existing.base_url);
            let token = match resolved_incoming {
                Some(raw) => raw,
                None if existing.server_type == st.as_str() && origin_matches => existing
                    .api_token_enc
                    .as_deref()
                    .and_then(|enc| state.secret_key.decrypt(enc).ok())
                    .unwrap_or_default(),
                None => String::new(),
            };
            let insecure = body.allow_insecure_tls.unwrap_or(existing.allow_insecure_tls);
            let is_unsaved_override = st.as_str() != existing.server_type
                || normalized_url != existing.base_url
                || body.api_token.as_deref().is_some_and(|s| !s.trim().is_empty())
                || body
                    .plex_discovery_token
                    .as_deref()
                    .is_some_and(|s| !s.trim().is_empty())
                || insecure != existing.allow_insecure_tls;
            let persist_target = if is_unsaved_override {
                None
            } else {
                Some(existing)
            };
            (persist_target, st, normalized_url, token, insecure)
        } else {
            let st = body
                .server_type
                .as_deref()
                .and_then(MediaServerType::parse)
                .ok_or_else(|| {
                    AppError::BadRequest("Server type must be plex, jellyfin, or emby".to_string())
                })?;
            let url = body
                .base_url
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .ok_or_else(|| AppError::BadRequest("Server URL is required".to_string()))?
                .to_string();
            let token = resolve_incoming_token(
                &state,
                &auth.user.id,
                body.api_token.as_deref(),
                body.plex_discovery_token.as_deref(),
                body.plex_machine_id.as_deref(),
            )
            .await?
            .unwrap_or_default();
            let insecure = body.allow_insecure_tls.unwrap_or(false);
            (None, st, url, token, insecure)
        };

    reject_cloud_metadata_url(&base_url).map_err(|e| AppError::BadRequest(e.to_string()))?;

    let result = match client::test_connection(
        &state.http_client,
        server_type,
        &base_url,
        &api_token,
        allow_insecure_tls,
    )
    .await
    {
        Ok(res) => res,
        Err(e) => {
            if let Some(existing) = existing_opt {
                let msg: String = e.to_string().chars().take(500).collect();
                let mut active: media_servers::ActiveModel = existing.into();
                active.last_status = Set(Some("error".to_string()));
                active.last_error = Set(Some(msg));
                active.updated_at = Set(Utc::now().fixed_offset());
                let _ = active.update(&state.db).await;
            }
            return Err(AppError::BadRequest(e.to_string()));
        }
    };

    if let Some(existing) = existing_opt {
        let mut active: media_servers::ActiveModel = existing.into();
        active.server_name = Set(Some(result.server_name.clone()));
        active.server_version = Set(Some(result.server_version.clone()));
        active.last_status = Set(Some("ok".to_string()));
        active.last_error = Set(None);
        active.updated_at = Set(Utc::now().fixed_offset());
        let _ = active.update(&state.db).await;
    }

    Ok(Json(result))
}

async fn trigger_refresh(
    State(state): State<Arc<AppState>>,
    auth: AuthUser,
    Path(id): Path<String>,
    body: Option<Json<RefreshMediaServerRequest>>,
) -> Result<Json<MediaServerRefreshResult>, AppError> {
    if !auth.has_permission("system.settings") {
        auth.require_permission("library.manage")?;
    }

    let Some(server) = media_servers::Entity::find_by_id(&id)
        .one(&state.db)
        .await
        .map_err(|e| AppError::Internal(e.into()))?
    else {
        return Err(AppError::NotFound);
    };

    let req = body.map(|Json(b)| b).unwrap_or_default();
    let event = req.event.unwrap_or(if req.is_upgrade {
        MediaServerEvent::Upgrade
    } else {
        MediaServerEvent::Import
    });
    let outcome = refresh_single_server(
        &state.db,
        &state.secret_key,
        &state.http_client,
        &server,
        req.path.as_deref(),
        event,
    )
    .await
    .map_err(|e| AppError::BadRequest(e.to_string()))?;

    Ok(Json(outcome))
}

async fn trigger_refresh_all(
    State(state): State<Arc<AppState>>,
    auth: AuthUser,
) -> Result<Json<Vec<MediaServerRefreshResult>>, AppError> {
    if !auth.has_permission("system.settings") {
        auth.require_permission("library.manage")?;
    }

    let outcomes =
        refresh_all_enabled_servers(&state.db, &state.secret_key, &state.http_client).await;
    Ok(Json(outcomes))
}

fn validate_input(body: &UpsertMediaServerRequest) -> Result<MediaServerType, AppError> {
    if body.name.trim().is_empty() {
        return Err(AppError::BadRequest("Media server name is required".to_string()));
    }
    let st = MediaServerType::parse(&body.server_type).ok_or_else(|| {
        AppError::BadRequest("Server type must be 'plex', 'jellyfin', or 'emby'".to_string())
    })?;
    reject_cloud_metadata_url(body.base_url.trim())
        .map_err(|e| AppError::BadRequest(e.to_string()))?;
    Ok(st)
}

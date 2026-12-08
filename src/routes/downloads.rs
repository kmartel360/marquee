use std::collections::HashMap;
use std::sync::Arc;

use axum::{
    Json, Router,
    extract::{Path, Query, State},
    http::StatusCode,
    routing::{delete, get, post},
};
use chrono::{DateTime, Utc};
use sea_orm::{ActiveModelTrait, ColumnTrait, EntityTrait, QueryFilter, QueryOrder, QuerySelect, Set};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::{
    auth::extractor::AuthUser,
    db::entities::{
        activity_history, download_blocklist, download_clients, episodes, media_files, media_items,
        pending_delayed_grabs, quality_profiles, remote_path_mappings, tracked_downloads,
        version_targets,
    },
    downloads::{
        ClientConnection, ClientTestResult, ClientType, DownloadClientView,
        manager::{
            AggregatedQueueResponse, GrabReleaseRequest, GrabReleaseResponse,
            connection_from_model, fetch_all_queues, grab_release, remove_queue_item,
            test_connection,
        },
    },
    error::{AppError, ErrorEnvelope},
    events::AppEvent,
    library::{
        importer::{ImportFileRequest, ImportFileResult, ImportMode, import_downloaded_file},
        media_management,
    },
    media_servers::notify_media_servers_on_import,
    notifications::{NotificationEvent, NotificationPayload, dispatch_notification},
    routes::AppState,
};

#[derive(Deserialize)]
struct UpsertClientRequest {
    name: String,
    /// `qbittorrent` | `transmission` | `deluge` | `sabnzbd` | `nzbget`
    client_type: String,
    base_url: String,
    #[serde(default)]
    username: Option<String>,
    /// Password (qBit/Transmission/Deluge/NZBGet) or API key (SABnzbd)
    #[serde(default)]
    secret: Option<String>,
    #[serde(default = "default_cat_movies")]
    category_movies: String,
    #[serde(default = "default_cat_tv")]
    category_tv: String,
    #[serde(default = "default_cat_anime")]
    category_anime: String,
    #[serde(default)]
    tags: Option<Vec<String>>,
    #[serde(default = "default_priority")]
    priority: i32,
    #[serde(default = "default_true")]
    enabled: bool,
    #[serde(default)]
    remove_completed: Option<bool>,
    #[serde(default)]
    remove_failed: Option<bool>,
    #[serde(default)]
    add_paused: bool,
    #[serde(default)]
    ignore_tls_errors: bool,
    #[serde(default)]
    seed_relocate_path: Option<String>,
}

fn default_cat_movies() -> String {
    "marquee-movies".to_string()
}

fn default_cat_tv() -> String {
    "marquee-tv".to_string()
}

fn default_cat_anime() -> String {
    "marquee-anime".to_string()
}

fn default_priority() -> i32 {
    1
}

fn default_true() -> bool {
    true
}

#[derive(Deserialize)]
struct TestClientRequest {
    #[serde(default)]
    id: Option<String>,
    #[serde(default)]
    client_type: Option<String>,
    #[serde(default)]
    base_url: Option<String>,
    #[serde(default)]
    username: Option<String>,
    #[serde(default)]
    secret: Option<String>,
    #[serde(default)]
    ignore_tls_errors: bool,
    #[serde(default)]
    seed_relocate_path: Option<String>,
}

#[derive(Deserialize)]
struct CreateMappingRequest {
    host: String,
    remote_path: String,
    local_path: String,
}

#[derive(Deserialize)]
struct RemoveQueueQuery {
    #[serde(default)]
    delete_files: bool,
    #[serde(default)]
    blocklist: bool,
    #[serde(default)]
    release_title: Option<String>,
    #[serde(default)]
    reason: Option<String>,
}

pub fn router() -> Router<Arc<AppState>> {
    Router::new()
        .route("/clients", get(list_clients).post(create_client))
        .route(
            "/clients/{id}",
            get(get_client).put(update_client).delete(delete_client),
        )
        .route("/clients/test", post(test_client))
        .route("/mappings", get(list_mappings).post(create_mapping))
        .route("/mappings/{id}", delete(delete_mapping))
        .route("/queue", get(get_queue))
        .route("/queue/{client_id}/{external_id}", delete(delete_queue_item))
        .route("/grab", post(grab))
        .route("/tracked", get(list_tracked))
        .route("/tracked/{id}/candidates", get(list_tracked_manual_import_candidates))
        .route("/tracked/{id}/retry-import", post(retry_tracked_import))
        .route("/tracked/{id}/manual-import", post(manual_import_tracked))
        .route("/tracked/{id}/dismiss", post(dismiss_tracked_download))
        .route("/delayed", get(list_delayed_grabs))
        .route("/delayed/{id}/grab-now", post(grab_delayed_now))
        .route("/delayed/{id}", delete(cancel_delayed_grab))
        .route("/history", get(list_history))
        .route("/blocklist", get(list_blocklist))
        .route("/blocklist/{id}", delete(delete_blocklist_entry))
}

/// List configured download clients.
#[utoipa::path(
    get,
    path = "/api/v1/downloads/clients",
    tag = "Downloads",
    security(("BearerAuth" = []), ("ApiKeyAuth" = [])),
    responses(
        (status = 200, description = "Configured download clients", body = serde_json::Value),
        (status = 403, description = "Requires queue.view", body = ErrorEnvelope)
    )
)]
pub(crate) async fn list_clients(
    State(state): State<Arc<AppState>>,
    auth: AuthUser,
) -> Result<Json<Vec<DownloadClientView>>, AppError> {
    auth.require_permission("queue.view")?;
    let can_manage = auth.has_permission("system.settings");
    let rows = download_clients::Entity::find()
        .order_by_asc(download_clients::Column::Priority)
        .order_by_asc(download_clients::Column::Name)
        .all(&state.db)
        .await
        .map_err(|e| AppError::Internal(e.into()))?;
    Ok(Json(
        rows.into_iter()
            .map(|m| {
                let v = DownloadClientView::from_model(m);
                if can_manage { v } else { v.redacted() }
            })
            .collect(),
    ))
}

/// Get a single download client by ID.
#[utoipa::path(
    get,
    path = "/api/v1/downloads/clients/{id}",
    tag = "Downloads",
    params(("id" = String, Path, description = "Download client UUID")),
    security(("BearerAuth" = []), ("ApiKeyAuth" = [])),
    responses(
        (status = 200, description = "Download client details", body = serde_json::Value),
        (status = 404, description = "Not found", body = ErrorEnvelope)
    )
)]
pub(crate) async fn get_client(
    State(state): State<Arc<AppState>>,
    auth: AuthUser,
    Path(id): Path<String>,
) -> Result<Json<DownloadClientView>, AppError> {
    auth.require_permission("queue.view")?;
    let can_manage = auth.has_permission("system.settings");
    let row = download_clients::Entity::find_by_id(&id)
        .one(&state.db)
        .await
        .map_err(|e| AppError::Internal(e.into()))?
        .ok_or(AppError::NotFound)?;
    let v = DownloadClientView::from_model(row);
    Ok(Json(if can_manage { v } else { v.redacted() }))
}

async fn create_client(
    State(state): State<Arc<AppState>>,
    auth: AuthUser,
    Json(body): Json<UpsertClientRequest>,
) -> Result<(StatusCode, Json<DownloadClientView>), AppError> {
    auth.require_permission("system.settings")?;
    let client_type = validate_client_input(&state.db, &body, &state.config.config_dir).await?;

    let secret_enc = match body.secret.as_deref().filter(|s| !s.is_empty()) {
        Some(raw) => Some(state.secret_key.encrypt(raw).map_err(AppError::Internal)?),
        None => None,
    };

    let now = Utc::now().fixed_offset();
    let inserted = download_clients::ActiveModel {
        id: Set(Uuid::new_v4().to_string()),
        name: Set(body.name.trim().to_string()),
        client_type: Set(client_type.as_str().to_string()),
        protocol: Set(client_type.protocol().to_string()),
        base_url: Set(body.base_url.trim().trim_end_matches('/').to_string()),
        username: Set(body
            .username
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string)),
        secret_enc: Set(secret_enc),
        category_movies: Set(body.category_movies.trim().to_string()),
        category_tv: Set(body.category_tv.trim().to_string()),
        category_anime: Set(body.category_anime.trim().to_string()),
        tags_json: Set(
            serde_json::to_string(&crate::downloads::normalize_client_tags(
                body.tags.as_deref().unwrap_or(&[]),
            ))
            .map_err(|e| AppError::Internal(e.into()))?,
        ),
        priority: Set(body.priority.clamp(1, 50)),
        enabled: Set(body.enabled),
        remove_completed: Set(body.remove_completed.unwrap_or(true)),
        remove_failed: Set(body.remove_failed.unwrap_or(true)),
        add_paused: Set(body.add_paused),
        ignore_tls_errors: Set(body.ignore_tls_errors),
        seed_relocate_path: Set(body
            .seed_relocate_path
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string)),
        last_error: Set(None),
        last_checked_at: Set(None),
        created_at: Set(now),
        updated_at: Set(now),
    }
    .insert(&state.db)
    .await
    .map_err(|e| AppError::BadRequest(format!("Failed to create download client: {e}")))?;

    Ok((
        StatusCode::CREATED,
        Json(DownloadClientView::from_model(inserted)),
    ))
}

async fn update_client(
    State(state): State<Arc<AppState>>,
    auth: AuthUser,
    Path(id): Path<String>,
    Json(body): Json<UpsertClientRequest>,
) -> Result<Json<DownloadClientView>, AppError> {
    auth.require_permission("system.settings")?;
    let client_type = validate_client_input(&state.db, &body, &state.config.config_dir).await?;

    let Some(existing) = download_clients::Entity::find_by_id(&id)
        .one(&state.db)
        .await
        .map_err(|e| AppError::Internal(e.into()))?
    else {
        return Err(AppError::NotFound);
    };

    if existing.client_type != client_type.as_str() {
        return Err(AppError::BadRequest(
            "Download client type cannot be changed after creation".to_string(),
        ));
    }

    let mut active: download_clients::ActiveModel = existing.into();
    active.name = Set(body.name.trim().to_string());
    active.client_type = Set(client_type.as_str().to_string());
    active.protocol = Set(client_type.protocol().to_string());
    active.base_url = Set(body.base_url.trim().trim_end_matches('/').to_string());
    active.username = Set(body
        .username
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string));
    if let Some(raw) = body.secret.as_deref() {
        if raw.is_empty() {
            active.secret_enc = Set(None);
        } else {
            active.secret_enc = Set(Some(
                state.secret_key.encrypt(raw).map_err(AppError::Internal)?,
            ));
        }
    }
    active.category_movies = Set(body.category_movies.trim().to_string());
    active.category_tv = Set(body.category_tv.trim().to_string());
    active.category_anime = Set(body.category_anime.trim().to_string());
    if let Some(tags) = &body.tags {
        let clean = crate::downloads::normalize_client_tags(tags);
        active.tags_json =
            Set(serde_json::to_string(&clean).map_err(|e| AppError::Internal(e.into()))?);
    }
    active.priority = Set(body.priority.clamp(1, 50));
    active.enabled = Set(body.enabled);
    if let Some(rc) = body.remove_completed {
        active.remove_completed = Set(rc);
    }
    if let Some(rf) = body.remove_failed {
        active.remove_failed = Set(rf);
    }
    active.add_paused = Set(body.add_paused);
    active.ignore_tls_errors = Set(body.ignore_tls_errors);
    active.seed_relocate_path = Set(body
        .seed_relocate_path
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string));
    active.updated_at = Set(Utc::now().fixed_offset());

    let updated = active
        .update(&state.db)
        .await
        .map_err(|e| AppError::BadRequest(format!("Failed to update download client: {e}")))?;

    Ok(Json(DownloadClientView::from_model(updated)))
}

async fn delete_client(
    State(state): State<Arc<AppState>>,
    auth: AuthUser,
    Path(id): Path<String>,
) -> Result<StatusCode, AppError> {
    auth.require_permission("system.settings")?;
    let res = download_clients::Entity::delete_by_id(&id)
        .exec(&state.db)
        .await
        .map_err(|e| AppError::Internal(e.into()))?;
    if res.rows_affected == 0 {
        return Err(AppError::NotFound);
    }
    Ok(StatusCode::NO_CONTENT)
}

async fn test_client(
    State(state): State<Arc<AppState>>,
    auth: AuthUser,
    Json(body): Json<TestClientRequest>,
) -> Result<Json<ClientTestResult>, AppError> {
    auth.require_permission("system.settings")?;

    let conn = if let Some(id) = body.id.as_deref().filter(|s| !s.is_empty()) {
        let Some(row) = download_clients::Entity::find_by_id(id)
            .one(&state.db)
            .await
            .map_err(|e| AppError::Internal(e.into()))?
        else {
            return Err(AppError::NotFound);
        };
        let mut saved = connection_from_model(&row, &state.secret_key).map_err(AppError::Internal)?;
        // Allow testing edited form fields while still falling back to the saved encrypted secret,
        // but disallow changing client_type on an existing client.
        if let Some(ct) = body.client_type.as_deref().and_then(ClientType::parse)
            && ct.as_str() != row.client_type
        {
            return Err(AppError::BadRequest(
                "Download client type cannot be changed after creation".to_string(),
            ));
        }
        let mut origin_changed = false;
        if let Some(url) = body.base_url.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
            if !saved.client_type.is_blackhole()
                && !crate::http_client::same_url_origin(url, &saved.base_url)
            {
                origin_changed = true;
            }
            saved.base_url = url.to_string();
        }
        if let Some(u) = body.username {
            let trimmed = u.trim();
            saved.username = if trimmed.is_empty() {
                None
            } else {
                Some(trimmed.to_string())
            };
        }
        if let Some(sec) = body.secret.as_deref().filter(|s| !s.is_empty()) {
            saved.secret = Some(sec.to_string());
        } else if origin_changed {
            saved.secret = None;
        }
        if body.base_url.is_some() || body.client_type.is_some() {
            saved.ignore_tls_errors = body.ignore_tls_errors;
        }
        if let Some(cp) = body.seed_relocate_path {
            let trimmed = cp.trim();
            saved.completed_path = (!trimmed.is_empty()).then(|| trimmed.to_string());
        }
        saved
    } else {
        let ct = body
            .client_type
            .as_deref()
            .and_then(ClientType::parse)
            .ok_or_else(|| {
                AppError::BadRequest(
                    "client_type must be qbittorrent, transmission, deluge, rtorrent, torrent_blackhole, sabnzbd, nzbget, or usenet_blackhole"
                        .to_string(),
                )
            })?;
        let url = body
            .base_url
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .ok_or_else(|| AppError::BadRequest("base_url is required".to_string()))?;
        ClientConnection {
            client_type: ct,
            base_url: url.to_string(),
            username: body.username,
            secret: body.secret,
            ignore_tls_errors: body.ignore_tls_errors,
            completed_path: body
                .seed_relocate_path
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_string),
        }
    };

    if conn.client_type.is_blackhole() {
        crate::routes::media_management::validate_import_source_path(
            &conn.base_url,
            &state.config.config_dir,
        )?;
        if let Some(ref cp) = conn.completed_path {
            crate::routes::media_management::validate_import_source_path(
                cp,
                &state.config.config_dir,
            )?;
        }
    } else {
        crate::http_client::reject_cloud_metadata_url(&conn.base_url)
            .map_err(|e| AppError::BadRequest(e.to_string()))?;
    }

    let result = test_connection(&state.http_client, &conn)
        .await
        .map_err(|e| AppError::BadRequest(e.to_string()))?;

    Ok(Json(result))
}

async fn list_mappings(
    State(state): State<Arc<AppState>>,
    auth: AuthUser,
) -> Result<Json<Vec<remote_path_mappings::Model>>, AppError> {
    auth.require_permission("system.settings")?;
    let rows = remote_path_mappings::Entity::find()
        .order_by_asc(remote_path_mappings::Column::Host)
        .all(&state.db)
        .await
        .map_err(|e| AppError::Internal(e.into()))?;
    Ok(Json(rows))
}

async fn create_mapping(
    State(state): State<Arc<AppState>>,
    auth: AuthUser,
    Json(body): Json<CreateMappingRequest>,
) -> Result<(StatusCode, Json<remote_path_mappings::Model>), AppError> {
    auth.require_permission("system.settings")?;
    if body.host.trim().is_empty()
        || body.remote_path.trim().is_empty()
        || body.local_path.trim().is_empty()
    {
        return Err(AppError::BadRequest(
            "host, remote_path, and local_path are required".to_string(),
        ));
    }

    let now = Utc::now().fixed_offset();
    let inserted = remote_path_mappings::ActiveModel {
        id: Set(Uuid::new_v4().to_string()),
        host: Set(body.host.trim().to_string()),
        remote_path: Set(body.remote_path.trim().to_string()),
        local_path: Set(body.local_path.trim().to_string()),
        created_at: Set(now),
        updated_at: Set(now),
    }
    .insert(&state.db)
    .await
    .map_err(|e| AppError::Internal(e.into()))?;

    Ok((StatusCode::CREATED, Json(inserted)))
}

async fn delete_mapping(
    State(state): State<Arc<AppState>>,
    auth: AuthUser,
    Path(id): Path<String>,
) -> Result<StatusCode, AppError> {
    auth.require_permission("system.settings")?;
    let res = remote_path_mappings::Entity::delete_by_id(&id)
        .exec(&state.db)
        .await
        .map_err(|e| AppError::Internal(e.into()))?;
    if res.rows_affected == 0 {
        return Err(AppError::NotFound);
    }
    Ok(StatusCode::NO_CONTENT)
}

/// Aggregated live download queue across all enabled download clients.
#[utoipa::path(
    get,
    path = "/api/v1/downloads/queue",
    tag = "Downloads",
    security(("BearerAuth" = []), ("ApiKeyAuth" = [])),
    responses(
        (status = 200, description = "Aggregated download queue", body = serde_json::Value),
        (status = 403, description = "Requires queue.view", body = ErrorEnvelope)
    )
)]
pub(crate) async fn get_queue(
    State(state): State<Arc<AppState>>,
    auth: AuthUser,
) -> Result<Json<AggregatedQueueResponse>, AppError> {
    auth.require_permission("queue.view")?;
    let resp = fetch_all_queues(&state.db, &state.secret_key, &state.http_client)
        .await
        .map_err(AppError::Internal)?;
    Ok(Json(resp))
}

async fn grab(
    State(state): State<Arc<AppState>>,
    auth: AuthUser,
    Json(mut body): Json<GrabReleaseRequest>,
) -> Result<(StatusCode, Json<GrabReleaseResponse>), AppError> {
    auth.require_permission("queue.manage")?;

    // Resolve opaque release_token so raw unredacted indexer download URLs are used server-side.
    if let Some(token) = body.release_token.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        if let Some(target) = state.release_tokens.resolve(token).await {
            body.download_url = target.raw_download_url;
            // Always honor the token's authoritative protocol and indexer_id so callers cannot
            // misroute a release to a mismatched download client or bypass indexer seed limits.
            body.protocol = target.protocol;
            if body.title.trim().is_empty() {
                body.title = target.title;
            }
            body.indexer_id = Some(target.indexer_id);
        } else if body.download_url.trim().is_empty() || body.download_url.contains("REDACTED") {
            return Err(AppError::BadRequest(
                "Release token expired. Please run the search again.".to_string(),
            ));
        }
    }

    let res = grab_release(
        &state.db,
        &state.secret_key,
        &state.http_client,
        Some(&state.events),
        body,
    )
    .await
    .map_err(|e| AppError::BadRequest(e.to_string()))?;

    Ok((StatusCode::CREATED, Json(res)))
}

async fn delete_queue_item(
    State(state): State<Arc<AppState>>,
    auth: AuthUser,
    Path((client_id, external_id)): Path<(String, String)>,
    Query(q): Query<RemoveQueueQuery>,
) -> Result<StatusCode, AppError> {
    auth.require_permission("queue.manage")?;
    if q.delete_files
        && crate::library::media_management::is_read_only_effective(
            &state.db,
            &state.secret_key,
            state.config.read_only_mode,
        )
        .await
    {
        return Err(AppError::Forbidden(
            "Read-Only Safe Mode is enabled: deleting download files from disk is blocked."
                .to_string(),
        ));
    }
    remove_queue_item(
        &state.db,
        &state.secret_key,
        &state.http_client,
        &client_id,
        &external_id,
        q.delete_files,
        q.blocklist,
        q.release_title,
        q.reason,
    )
    .await
    .map_err(|e| AppError::BadRequest(e.to_string()))?;
    state.events.publish(AppEvent::QueueUpdated);
    Ok(StatusCode::NO_CONTENT)
}

/// List blocklisted releases.
#[utoipa::path(
    get,
    path = "/api/v1/downloads/blocklist",
    tag = "Downloads",
    security(("BearerAuth" = []), ("ApiKeyAuth" = [])),
    responses(
        (status = 200, description = "Blocklisted releases", body = serde_json::Value),
        (status = 403, description = "Requires queue.view", body = ErrorEnvelope)
    )
)]
pub(crate) async fn list_blocklist(
    State(state): State<Arc<AppState>>,
    auth: AuthUser,
) -> Result<Json<Vec<download_blocklist::Model>>, AppError> {
    auth.require_permission("queue.view")?;
    let rows = download_blocklist::Entity::find()
        .order_by_desc(download_blocklist::Column::CreatedAt)
        .all(&state.db)
        .await
        .map_err(|e| AppError::Internal(e.into()))?;
    Ok(Json(rows))
}

async fn delete_blocklist_entry(
    State(state): State<Arc<AppState>>,
    auth: AuthUser,
    Path(id): Path<String>,
) -> Result<StatusCode, AppError> {
    auth.require_permission("queue.manage")?;
    let res = download_blocklist::Entity::delete_by_id(&id)
        .exec(&state.db)
        .await
        .map_err(|e| AppError::Internal(e.into()))?;
    if res.rows_affected == 0 {
        return Err(AppError::NotFound);
    }
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Deserialize)]
struct TrackedQuery {
    #[serde(default)]
    state: Option<String>,
}

#[derive(Serialize)]
struct TrackedDownloadView {
    id: String,
    client_id: String,
    client_name: Option<String>,
    external_id: Option<String>,
    protocol: String,
    category: Option<String>,
    release_title: String,
    indexer_id: Option<String>,
    indexer_name: Option<String>,
    media_item_id: Option<String>,
    media_title: Option<String>,
    version_target_id: Option<String>,
    episode_ids: Vec<String>,
    quality: Option<String>,
    custom_format_score: Option<i32>,
    size_bytes: Option<i64>,
    state: String,
    status_message: Option<String>,
    retry_count: i32,
    fallback_triggered: bool,
    grabbed_at: DateTime<Utc>,
    imported_at: Option<DateTime<Utc>>,
    updated_at: DateTime<Utc>,
}

#[derive(Deserialize)]
struct ManualImportTrackedRequest {
    source_path: String,
    version_target_id: String,
    #[serde(default)]
    episode_id: Option<String>,
    #[serde(default)]
    mode: Option<ImportMode>,
}

#[derive(Deserialize)]
pub(crate) struct HistoryQuery {
    #[serde(default)]
    event_type: Option<String>,
    #[serde(default)]
    limit: Option<u64>,
}

#[derive(Serialize)]
pub(crate) struct ActivityHistoryView {
    id: String,
    event_type: String,
    media_item_id: Option<String>,
    media_title: Option<String>,
    version_target_id: Option<String>,
    episode_id: Option<String>,
    tracked_download_id: Option<String>,
    source_title: String,
    quality: Option<String>,
    custom_format_score: Option<i32>,
    protocol: Option<String>,
    indexer_name: Option<String>,
    download_client_name: Option<String>,
    details: serde_json::Value,
    created_at: DateTime<Utc>,
}

async fn list_tracked(
    State(state): State<Arc<AppState>>,
    auth: AuthUser,
    Query(q): Query<TrackedQuery>,
) -> Result<Json<Vec<TrackedDownloadView>>, AppError> {
    auth.require_permission("queue.view")?;

    let mut query =
        tracked_downloads::Entity::find().order_by_desc(tracked_downloads::Column::UpdatedAt);
    if let Some(st) = q.state.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        query = query.filter(tracked_downloads::Column::State.eq(st));
    }

    let rows = query
        .limit(200)
        .all(&state.db)
        .await
        .map_err(|e| AppError::Internal(e.into()))?;

    let clients_map: HashMap<String, String> = download_clients::Entity::find()
        .all(&state.db)
        .await
        .unwrap_or_default()
        .into_iter()
        .map(|c| (c.id, c.name))
        .collect();

    let media_ids: Vec<String> = rows
        .iter()
        .filter_map(|r| r.media_item_id.clone())
        .collect();
    let media_map: HashMap<String, String> = if media_ids.is_empty() {
        HashMap::new()
    } else {
        media_items::Entity::find()
            .filter(media_items::Column::Id.is_in(media_ids))
            .all(&state.db)
            .await
            .unwrap_or_default()
            .into_iter()
            .map(|m| (m.id, m.title))
            .collect()
    };

    let out = rows
        .into_iter()
        .map(|r| {
            let client_name = clients_map.get(&r.client_id).cloned();
            let media_title = r
                .media_item_id
                .as_deref()
                .and_then(|id| media_map.get(id).cloned());
            let episode_ids: Vec<String> =
                serde_json::from_str(&r.episode_ids_json).unwrap_or_default();
            TrackedDownloadView {
                id: r.id,
                client_id: r.client_id,
                client_name,
                external_id: r.external_id,
                protocol: r.protocol,
                category: r.category,
                release_title: r.release_title,
                indexer_id: r.indexer_id,
                indexer_name: r.indexer_name,
                media_item_id: r.media_item_id,
                media_title,
                version_target_id: r.version_target_id,
                episode_ids,
                quality: r.quality,
                custom_format_score: r.custom_format_score,
                size_bytes: r.size_bytes,
                state: r.state,
                status_message: r.status_message,
                retry_count: r.retry_count,
                fallback_triggered: r.fallback_triggered,
                grabbed_at: r.grabbed_at.with_timezone(&Utc),
                imported_at: r.imported_at.map(|d| d.with_timezone(&Utc)),
                updated_at: r.updated_at.with_timezone(&Utc),
            }
        })
        .collect();

    Ok(Json(out))
}

#[derive(Serialize)]
struct ManualImportFileCandidate {
    path: String,
    filename: String,
    size_bytes: u64,
}

#[derive(Serialize)]
struct ManualImportEpisodeOption {
    id: String,
    season_number: i32,
    episode_number: i32,
    title: Option<String>,
}

#[derive(Serialize)]
struct ManualImportCandidatesResponse {
    media_item_id: Option<String>,
    media_title: Option<String>,
    media_type: Option<String>,
    version_target_id: Option<String>,
    target_label: Option<String>,
    default_source_path: Option<String>,
    candidate_files: Vec<ManualImportFileCandidate>,
    episodes: Vec<ManualImportEpisodeOption>,
}

async fn list_tracked_manual_import_candidates(
    State(state): State<Arc<AppState>>,
    auth: AuthUser,
    Path(id): Path<String>,
) -> Result<Json<ManualImportCandidatesResponse>, AppError> {
    auth.require_permission("queue.manage")?;

    let Some(tracked) = tracked_downloads::Entity::find_by_id(&id)
        .one(&state.db)
        .await
        .map_err(|e| AppError::Internal(e.into()))?
    else {
        return Err(AppError::NotFound);
    };

    let item = if let Some(mid) = tracked.media_item_id.as_deref() {
        media_items::Entity::find_by_id(mid)
            .one(&state.db)
            .await
            .unwrap_or(None)
    } else {
        None
    };

    let target = if let Some(vtid) = tracked.version_target_id.as_deref() {
        version_targets::Entity::find_by_id(vtid)
            .one(&state.db)
            .await
            .unwrap_or(None)
    } else {
        None
    };

    let profile_name = if let Some(pid) = target.as_ref().and_then(|t| t.quality_profile_id.as_deref()) {
        quality_profiles::Entity::find_by_id(pid)
            .one(&state.db)
            .await
            .ok()
            .flatten()
            .map(|p| p.name)
    } else {
        None
    };

    let media_title = item.as_ref().map(|m| match m.year {
        Some(y) => format!("{} ({y})", m.title),
        None => m.title.clone(),
    });
    let media_type = item.as_ref().map(|m| m.media_type.clone());
    let target_label = match (&media_title, &profile_name) {
        (Some(title), Some(prof)) => Some(format!("{title} · {prof}")),
        (Some(title), None) => Some(title.clone()),
        (None, Some(prof)) => Some(prof.clone()),
        (None, None) => None,
    };

    let episode_options: Vec<ManualImportEpisodeOption> =
        if let Some(m) = item.as_ref()
            && matches!(m.media_type.as_str(), "tv" | "anime")
        {
            episodes::Entity::find()
                .filter(episodes::Column::MediaItemId.eq(&m.id))
                .order_by_asc(episodes::Column::SeasonNumber)
                .order_by_asc(episodes::Column::EpisodeNumber)
                .all(&state.db)
                .await
                .unwrap_or_default()
                .into_iter()
                .map(|ep| ManualImportEpisodeOption {
                    id: ep.id,
                    season_number: ep.season_number,
                    episode_number: ep.episode_number,
                    title: ep.title,
                })
                .collect()
        } else {
            Vec::new()
        };

    // Resolve the download's current mapped path from the live client queue when available.
    let mut default_source_path: Option<String> = None;
    if let Ok(queue) = fetch_all_queues(&state.db, &state.secret_key, &state.http_client).await
        && let Some(q_item) = queue.items.iter().find(|qi| {
            qi.client_id == tracked.client_id
                && tracked
                    .external_id
                    .as_deref()
                    .is_some_and(|eid| qi.external_id.eq_ignore_ascii_case(eid))
        })
    {
        default_source_path = q_item
            .mapped_output_path
            .clone()
            .or_else(|| q_item.remote_output_path.clone());
    }

    let config_dir = state.config.config_dir.clone();
    let scan_path = default_source_path.clone();
    let candidate_files = tokio::task::spawn_blocking(move || -> Vec<ManualImportFileCandidate> {
        let Some(raw) = scan_path.as_deref().map(str::trim).filter(|s| !s.is_empty()) else {
            return Vec::new();
        };
        if crate::routes::media_management::validate_import_source_path(raw, &config_dir).is_err() {
            return Vec::new();
        }
        let p = std::path::Path::new(raw);
        let is_video = |path: &std::path::Path| {
            path.extension()
                .and_then(|e| e.to_str())
                .is_some_and(|ext| {
                    matches!(
                        ext.to_ascii_lowercase().as_str(),
                        "mkv" | "mp4" | "avi" | "mov" | "m4v" | "ts" | "webm" | "wmv"
                    )
                })
        };
        let mut out = Vec::new();
        if p.is_file() && is_video(p) {
            let size = std::fs::metadata(p).map(|m| m.len()).unwrap_or(0);
            let filename = p
                .file_name()
                .map(|n| n.to_string_lossy().to_string())
                .unwrap_or_else(|| raw.to_string());
            out.push(ManualImportFileCandidate {
                path: p.to_string_lossy().to_string(),
                filename,
                size_bytes: size,
            });
            return out;
        }
        if p.is_dir() {
            let mut stack = vec![p.to_path_buf()];
            let mut visited = 0usize;
            while let Some(dir) = stack.pop() {
                if visited >= 200 {
                    break;
                }
                visited += 1;
                let Ok(entries) = std::fs::read_dir(&dir) else {
                    continue;
                };
                for entry in entries.flatten() {
                    let ep = entry.path();
                    let Ok(lmeta) = std::fs::symlink_metadata(&ep) else {
                        continue;
                    };
                    if lmeta.file_type().is_symlink() {
                        continue;
                    }
                    if lmeta.is_dir() {
                        stack.push(ep);
                    } else if lmeta.is_file() && is_video(&ep) {
                        let filename = ep
                            .strip_prefix(p)
                            .unwrap_or(&ep)
                            .to_string_lossy()
                            .replace('\\', "/");
                        out.push(ManualImportFileCandidate {
                            path: ep.to_string_lossy().to_string(),
                            filename,
                            size_bytes: lmeta.len(),
                        });
                    }
                }
            }
            out.sort_by_key(|b| std::cmp::Reverse(b.size_bytes));
        }
        out
    })
    .await
    .unwrap_or_default();

    if candidate_files.len() == 1 {
        default_source_path = Some(candidate_files[0].path.clone());
    }

    Ok(Json(ManualImportCandidatesResponse {
        media_item_id: tracked.media_item_id,
        media_title,
        media_type,
        version_target_id: tracked.version_target_id,
        target_label,
        default_source_path,
        candidate_files,
        episodes: episode_options,
    }))
}

async fn dismiss_tracked_download(
    State(state): State<Arc<AppState>>,
    auth: AuthUser,
    Path(id): Path<String>,
) -> Result<StatusCode, AppError> {
    auth.require_permission("queue.manage")?;

    let Some(existing) = tracked_downloads::Entity::find_by_id(&id)
        .one(&state.db)
        .await
        .map_err(|e| AppError::Internal(e.into()))?
    else {
        return Err(AppError::NotFound);
    };

    if !matches!(existing.state.as_str(), "needs_manual_import" | "failed") {
        return Err(AppError::BadRequest(format!(
            "Cannot dismiss download in state '{}'",
            existing.state
        )));
    }

    let mut active: tracked_downloads::ActiveModel = existing.into();
    active.state = Set("removed".to_string());
    active.status_message = Set(Some("Dismissed by user".to_string()));
    active.updated_at = Set(Utc::now().fixed_offset());
    active
        .update(&state.db)
        .await
        .map_err(|e| AppError::Internal(e.into()))?;

    state.events.publish(AppEvent::QueueUpdated);
    Ok(StatusCode::NO_CONTENT)
}

async fn retry_tracked_import(
    State(state): State<Arc<AppState>>,
    auth: AuthUser,
    Path(id): Path<String>,
) -> Result<Json<serde_json::Value>, AppError> {
    auth.require_permission("queue.manage")?;

    let Some(existing) = tracked_downloads::Entity::find_by_id(&id)
        .one(&state.db)
        .await
        .map_err(|e| AppError::Internal(e.into()))?
    else {
        return Err(AppError::NotFound);
    };

    if !matches!(
        existing.state.as_str(),
        "needs_manual_import" | "failed" | "importing" | "relocating" | "downloading"
    ) {
        return Err(AppError::BadRequest(format!(
            "Cannot retry import for download in state '{}'",
            existing.state
        )));
    }

    let mut active: tracked_downloads::ActiveModel = existing.into();
    active.state = Set("downloading".to_string());
    active.retry_count = Set(0);
    active.status_message = Set(None);
    active.updated_at = Set(Utc::now().fixed_offset());
    active
        .update(&state.db)
        .await
        .map_err(|e| AppError::Internal(e.into()))?;

    let task = state
        .tasks
        .run_now("completed_download_handling")
        .await
        .map_err(AppError::Internal)?;

    Ok(Json(serde_json::json!({
        "retried": true,
        "task_status": task.status,
        "message": task.last_message,
    })))
}

async fn manual_import_tracked(
    State(state): State<Arc<AppState>>,
    auth: AuthUser,
    Path(id): Path<String>,
    Json(body): Json<ManualImportTrackedRequest>,
) -> Result<Json<ImportFileResult>, AppError> {
    auth.require_permission("queue.manage")?;
    if media_management::is_read_only_effective(
        &state.db,
        &state.secret_key,
        state.config.read_only_mode,
    )
    .await
    {
        return Err(AppError::Forbidden(
            "Read-Only Safe Mode is enabled: importing files onto disk is blocked.".to_string(),
        ));
    }
    crate::routes::media_management::validate_import_source_path(
        &body.source_path,
        &state.config.config_dir,
    )?;

    let Some(tracked) = tracked_downloads::Entity::find_by_id(&id)
        .one(&state.db)
        .await
        .map_err(|e| AppError::Internal(e.into()))?
    else {
        return Err(AppError::NotFound);
    };

    let target = version_targets::Entity::find_by_id(&body.version_target_id)
        .one(&state.db)
        .await
        .map_err(|e| AppError::Internal(e.into()))?
        .ok_or_else(|| AppError::BadRequest("Version target not found".to_string()))?;

    let mut existing_q = media_files::Entity::find()
        .filter(media_files::Column::VersionTargetId.eq(&target.id));
    existing_q = match body.episode_id.as_deref() {
        Some(ep_id) => existing_q.filter(media_files::Column::EpisodeId.eq(ep_id)),
        None => existing_q.filter(media_files::Column::EpisodeId.is_null()),
    };
    let is_upgrade = existing_q
        .one(&state.db)
        .await
        .map_err(|e| AppError::Internal(e.into()))?
        .is_some();

    let mm_cfg = media_management::load_config(&state.db, &state.secret_key)
        .await
        .unwrap_or_default();
    let default_mode = if tracked.protocol == "torrent" {
        if mm_cfg.use_hardlinks {
            ImportMode::HardlinkOrCopy
        } else {
            ImportMode::Copy
        }
    } else {
        ImportMode::Move
    };

    let result = import_downloaded_file(
        &state.db,
        &mm_cfg,
        &ImportFileRequest {
            source_path: body.source_path,
            version_target_id: target.id.clone(),
            episode_id: body.episode_id.clone(),
            mode: Some(body.mode.unwrap_or(default_mode)),
            release_title: (!tracked.release_title.trim().is_empty())
                .then(|| tracked.release_title.clone()),
        },
    )
    .await
    .map_err(|e| AppError::BadRequest(e.to_string()))?;

    let client_row = download_clients::Entity::find_by_id(&tracked.client_id)
        .one(&state.db)
        .await
        .ok()
        .flatten();
    let client_name = client_row.as_ref().map(|c| c.name.clone());
    let client_remove_completed = client_row.as_ref().is_some_and(|c| c.remove_completed);

    let now = Utc::now().fixed_offset();
    let next_state = if tracked.protocol == "torrent"
        && tracked.external_id.is_some()
        && client_remove_completed
    {
        "imported_seeding"
    } else {
        "imported"
    };

    let mut active: tracked_downloads::ActiveModel = tracked.clone().into();
    active.media_item_id = Set(Some(target.media_item_id.clone()));
    active.version_target_id = Set(Some(target.id.clone()));
    active.state = Set(next_state.to_string());
    active.status_message = Set(Some("Manually imported".to_string()));
    active.imported_at = Set(Some(now));
    active.updated_at = Set(now);
    active
        .update(&state.db)
        .await
        .map_err(|e| AppError::Internal(e.into()))?;

    let event_type = if is_upgrade { "upgraded" } else { "imported" };
    let _ = activity_history::ActiveModel {
        id: Set(Uuid::new_v4().to_string()),
        event_type: Set(event_type.to_string()),
        media_item_id: Set(Some(target.media_item_id.clone())),
        version_target_id: Set(Some(target.id.clone())),
        episode_id: Set(body.episode_id),
        tracked_download_id: Set(Some(tracked.id.clone())),
        source_title: Set(tracked.release_title.clone()),
        quality: Set(tracked.quality.clone()),
        custom_format_score: Set(tracked.custom_format_score),
        protocol: Set(Some(tracked.protocol.clone())),
        indexer_name: Set(tracked.indexer_name.clone()),
        download_client_name: Set(client_name),
        details_json: Set(serde_json::json!({
            "source_path": result.source_path,
            "destination_path": result.destination_path,
            "relative_path": result.relative_path,
            "transfer_method": result.transfer_method,
            "manual_import": true,
            "is_upgrade": is_upgrade,
        })
        .to_string()),
        created_at: Set(now),
    }
    .insert(&state.db)
    .await;

    let ms_state = state.clone();
    let ms_dest = result.destination_path.clone();
    let cs_protocol = tracked.protocol.clone();
    let cs_external_id = tracked.external_id.clone();
    let cs_source_path = result.source_path.clone();
    tokio::spawn(async move {
        notify_media_servers_on_import(
            &ms_state.db,
            &ms_state.secret_key,
            &ms_state.http_client,
            Some(&ms_dest),
            is_upgrade,
        )
        .await;
        if cs_protocol == "torrent"
            && let Ok(auto_cfg) =
                crate::automation::config::load_automation_config(&ms_state.db, &ms_state.secret_key)
                    .await
            && let Some(cs_url) = auto_cfg
                .cross_seed_webhook_url
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
        {
            crate::automation::cdh::dispatch_cross_seed_webhook(
                &ms_state.db,
                &ms_state.secret_key,
                &ms_state.http_client,
                cs_url,
                cs_external_id.as_deref().unwrap_or(""),
                &cs_source_path,
            )
            .await;
        }
    });

    let notif_event = if is_upgrade {
        NotificationEvent::Upgrade
    } else {
        NotificationEvent::Import
    };
    let payload = NotificationPayload::new(
        notif_event,
        format!("Manually Imported: {}", tracked.release_title),
        format!("Imported to {}", result.relative_path),
        Some(serde_json::json!({
            "tracked_download_id": tracked.id,
            "destination_path": result.destination_path,
            "transfer_method": result.transfer_method,
        })),
    );
    let notif_state = state.clone();
    tokio::spawn(async move {
        dispatch_notification(
            &notif_state.db,
            &notif_state.secret_key,
            &notif_state.http_client,
            payload,
        )
        .await;
    });

    state.events.publish(AppEvent::MediaUpdated {
        media_item_id: target.media_item_id.clone(),
        reason: event_type.to_string(),
    });
    state.events.publish(AppEvent::QueueUpdated);

    Ok(Json(result))
}

/// Recent grab, import, upgrade, and failure activity history.
#[utoipa::path(
    get,
    path = "/api/v1/downloads/history",
    tag = "Downloads",
    security(("BearerAuth" = []), ("ApiKeyAuth" = [])),
    responses(
        (status = 200, description = "Activity history entries", body = serde_json::Value),
        (status = 403, description = "Requires queue.view", body = ErrorEnvelope)
    )
)]
pub(crate) async fn list_history(
    State(state): State<Arc<AppState>>,
    auth: AuthUser,
    Query(q): Query<HistoryQuery>,
) -> Result<Json<Vec<ActivityHistoryView>>, AppError> {
    auth.require_permission("queue.view")?;

    let limit = q.limit.unwrap_or(100).clamp(1, 500);
    let mut query =
        activity_history::Entity::find().order_by_desc(activity_history::Column::CreatedAt);
    if let Some(et) = q
        .event_type
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        query = query.filter(activity_history::Column::EventType.eq(et));
    }

    let rows = query
        .limit(limit)
        .all(&state.db)
        .await
        .map_err(|e| AppError::Internal(e.into()))?;

    let media_ids: Vec<String> = rows
        .iter()
        .filter_map(|r| r.media_item_id.clone())
        .collect();
    let media_map: HashMap<String, String> = if media_ids.is_empty() {
        HashMap::new()
    } else {
        media_items::Entity::find()
            .filter(media_items::Column::Id.is_in(media_ids))
            .all(&state.db)
            .await
            .unwrap_or_default()
            .into_iter()
            .map(|m| (m.id, m.title))
            .collect()
    };

    let out = rows
        .into_iter()
        .map(|r| {
            let media_title = r
                .media_item_id
                .as_deref()
                .and_then(|id| media_map.get(id).cloned());
            let live_media_item_id = media_title.as_ref().and_then(|_| r.media_item_id.clone());
            let details: serde_json::Value =
                serde_json::from_str(&r.details_json).unwrap_or_else(|_| serde_json::json!({}));
            ActivityHistoryView {
                id: r.id,
                event_type: r.event_type,
                media_item_id: live_media_item_id,
                media_title,
                version_target_id: r.version_target_id,
                episode_id: r.episode_id,
                tracked_download_id: r.tracked_download_id,
                source_title: r.source_title,
                quality: r.quality,
                custom_format_score: r.custom_format_score,
                protocol: r.protocol,
                indexer_name: r.indexer_name,
                download_client_name: r.download_client_name,
                details,
                created_at: r.created_at.with_timezone(&Utc),
            }
        })
        .collect();

    Ok(Json(out))
}

#[derive(Serialize)]
struct PendingDelayedGrabView {
    id: String,
    delay_profile_id: Option<String>,
    media_item_id: String,
    media_title: Option<String>,
    version_target_id: String,
    episode_ids: Vec<String>,
    indexer_name: Option<String>,
    protocol: String,
    release_title: String,
    quality: Option<String>,
    custom_format_score: Option<i32>,
    size_bytes: Option<i64>,
    reason: String,
    published_at: DateTime<Utc>,
    grab_after_at: DateTime<Utc>,
    state: String,
    created_at: DateTime<Utc>,
}

async fn list_delayed_grabs(
    State(state): State<Arc<AppState>>,
    auth: AuthUser,
) -> Result<Json<Vec<PendingDelayedGrabView>>, AppError> {
    auth.require_permission("queue.view")?;
    let rows = pending_delayed_grabs::Entity::find()
        .filter(pending_delayed_grabs::Column::State.eq("pending"))
        .order_by_asc(pending_delayed_grabs::Column::GrabAfterAt)
        .limit(100)
        .all(&state.db)
        .await
        .map_err(|e| AppError::Internal(e.into()))?;

    let media_ids: Vec<String> = rows.iter().map(|r| r.media_item_id.clone()).collect();
    let media_map: HashMap<String, String> = if media_ids.is_empty() {
        HashMap::new()
    } else {
        media_items::Entity::find()
            .filter(media_items::Column::Id.is_in(media_ids))
            .all(&state.db)
            .await
            .unwrap_or_default()
            .into_iter()
            .map(|m| (m.id, m.title))
            .collect()
    };

    let out = rows
        .into_iter()
        .map(|r| {
            let media_title = media_map.get(&r.media_item_id).cloned();
            let episode_ids: Vec<String> =
                serde_json::from_str(&r.episode_ids_json).unwrap_or_default();
            PendingDelayedGrabView {
                id: r.id,
                delay_profile_id: r.delay_profile_id,
                media_item_id: r.media_item_id,
                media_title,
                version_target_id: r.version_target_id,
                episode_ids,
                indexer_name: r.indexer_name,
                protocol: r.protocol,
                release_title: r.release_title,
                quality: r.quality,
                custom_format_score: r.custom_format_score,
                size_bytes: r.size_bytes,
                reason: r.reason,
                published_at: r.published_at.with_timezone(&Utc),
                grab_after_at: r.grab_after_at.with_timezone(&Utc),
                state: r.state,
                created_at: r.created_at.with_timezone(&Utc),
            }
        })
        .collect();

    Ok(Json(out))
}

async fn grab_delayed_now(
    State(state): State<Arc<AppState>>,
    auth: AuthUser,
    Path(id): Path<String>,
) -> Result<Json<GrabReleaseResponse>, AppError> {
    auth.require_permission("queue.manage")?;
    let Some(row) = pending_delayed_grabs::Entity::find_by_id(&id)
        .one(&state.db)
        .await
        .map_err(|e| AppError::Internal(e.into()))?
    else {
        return Err(AppError::NotFound);
    };
    if row.state != "pending" {
        return Err(AppError::BadRequest(format!(
            "Delayed grab is no longer pending (current state: {})",
            row.state
        )));
    }

    // Atomically claim the row so concurrent requests or the 60s delay tick cannot double-grab.
    let claimed = pending_delayed_grabs::Entity::update_many()
        .col_expr(
            pending_delayed_grabs::Column::State,
            sea_orm::sea_query::Expr::value("grabbing"),
        )
        .col_expr(
            pending_delayed_grabs::Column::UpdatedAt,
            sea_orm::sea_query::Expr::value(Utc::now().fixed_offset()),
        )
        .filter(pending_delayed_grabs::Column::Id.eq(&id))
        .filter(pending_delayed_grabs::Column::State.eq("pending"))
        .exec(&state.db)
        .await
        .map_err(|e| AppError::Internal(e.into()))?;
    if claimed.rows_affected != 1 {
        return Err(AppError::BadRequest(
            "Delayed grab is already being processed or is no longer pending".to_string(),
        ));
    }

    let raw_url = match state.secret_key.decrypt(&row.download_url_enc) {
        Ok(u) => u,
        Err(e) => {
            let _ = pending_delayed_grabs::Entity::update_many()
                .col_expr(
                    pending_delayed_grabs::Column::State,
                    sea_orm::sea_query::Expr::value("pending"),
                )
                .filter(pending_delayed_grabs::Column::Id.eq(&id))
                .exec(&state.db)
                .await;
            return Err(AppError::Internal(e));
        }
    };
    let episode_ids: Vec<String> =
        serde_json::from_str(&row.episode_ids_json).unwrap_or_default();
    let media_type = media_items::Entity::find_by_id(&row.media_item_id)
        .one(&state.db)
        .await
        .ok()
        .flatten()
        .map(|m| m.media_type)
        .unwrap_or_else(|| "movies".to_string());

    let res = match grab_release(
        &state.db,
        &state.secret_key,
        &state.http_client,
        Some(&state.events),
        GrabReleaseRequest {
            protocol: row.protocol.clone(),
            release_token: None,
            download_url: raw_url,
            title: row.release_title.clone(),
            media_type: Some(media_type),
            client_id: None,
            media_item_id: Some(row.media_item_id.clone()),
            version_target_id: Some(row.version_target_id.clone()),
            episode_ids,
            indexer_id: row.indexer_id.clone(),
            indexer_name: row.indexer_name.clone(),
            quality: row.quality.clone(),
            custom_format_score: row.custom_format_score,
            size_bytes: row.size_bytes,
        },
    )
    .await
    {
        Ok(r) => r,
        Err(e) => {
            // Revert to pending so the user can fix client config and retry.
            let _ = pending_delayed_grabs::Entity::update_many()
                .col_expr(
                    pending_delayed_grabs::Column::State,
                    sea_orm::sea_query::Expr::value("pending"),
                )
                .col_expr(
                    pending_delayed_grabs::Column::UpdatedAt,
                    sea_orm::sea_query::Expr::value(Utc::now().fixed_offset()),
                )
                .filter(pending_delayed_grabs::Column::Id.eq(&id))
                .exec(&state.db)
                .await;
            return Err(AppError::BadRequest(e.to_string()));
        }
    };

    let vt_id = row.version_target_id.clone();
    let ep_json = row.episode_ids_json.clone();
    let mut active: pending_delayed_grabs::ActiveModel = row.into();
    active.state = Set("grabbed".to_string());
    active.updated_at = Set(Utc::now().fixed_offset());
    let _ = active.update(&state.db).await;

    let _ = crate::automation::delay::supersede_pending_for_slot(&state.db, &vt_id, &ep_json).await;

    Ok(Json(res))
}

async fn cancel_delayed_grab(
    State(state): State<Arc<AppState>>,
    auth: AuthUser,
    Path(id): Path<String>,
) -> Result<StatusCode, AppError> {
    auth.require_permission("queue.manage")?;
    let Some(row) = pending_delayed_grabs::Entity::find_by_id(&id)
        .one(&state.db)
        .await
        .map_err(|e| AppError::Internal(e.into()))?
    else {
        return Err(AppError::NotFound);
    };
    let mut active: pending_delayed_grabs::ActiveModel = row.into();
    active.state = Set("cancelled".to_string());
    active.updated_at = Set(Utc::now().fixed_offset());
    active
        .update(&state.db)
        .await
        .map_err(|e| AppError::Internal(e.into()))?;
    state.events.publish(AppEvent::QueueUpdated);
    Ok(StatusCode::NO_CONTENT)
}

async fn validate_client_input(
    db: &sea_orm::DatabaseConnection,
    body: &UpsertClientRequest,
    config_dir: &std::path::Path,
) -> Result<ClientType, AppError> {
    if body.name.trim().is_empty() {
        return Err(AppError::BadRequest(
            "Download client name is required".to_string(),
        ));
    }
    let ct = ClientType::parse(&body.client_type).ok_or_else(|| {
        AppError::BadRequest(
            "client_type must be qbittorrent, transmission, deluge, rtorrent, torrent_blackhole, sabnzbd, nzbget, or usenet_blackhole".to_string(),
        )
    })?;
    let url = body.base_url.trim();
    if ct.is_blackhole() {
        crate::routes::media_management::validate_import_source_path(url, config_dir)?;
        crate::routes::media_management::ensure_path_not_overlapping_root_folders(
            db,
            url,
            "Blackhole watch folder",
        )
        .await?;
        if let Some(cp) = body
            .seed_relocate_path
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            crate::routes::media_management::validate_import_source_path(cp, config_dir)?;
            crate::routes::media_management::ensure_path_not_overlapping_root_folders(
                db,
                cp,
                "Blackhole completed folder",
            )
            .await?;
        }
    } else {
        if !(url.starts_with("http://") || url.starts_with("https://")) {
            return Err(AppError::BadRequest(
                "Base URL must start with http:// or https://".to_string(),
            ));
        }
        crate::http_client::reject_cloud_metadata_url(url)
            .map_err(|e| AppError::BadRequest(e.to_string()))?;
    }
    Ok(ct)
}

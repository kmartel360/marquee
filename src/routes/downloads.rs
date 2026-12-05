use std::sync::Arc;

use axum::{
    Json, Router,
    extract::{Path, Query, State},
    http::StatusCode,
    routing::{delete, get, post, put},
};
use chrono::Utc;
use sea_orm::{ActiveModelTrait, EntityTrait, QueryOrder, Set};
use serde::Deserialize;
use uuid::Uuid;

use crate::{
    auth::extractor::AuthUser,
    db::entities::{download_blocklist, download_clients, remote_path_mappings},
    downloads::{
        ClientConnection, ClientTestResult, ClientType, DownloadClientView,
        manager::{
            AggregatedQueueResponse, GrabReleaseRequest, GrabReleaseResponse,
            connection_from_model, fetch_all_queues, grab_release, remove_queue_item,
            test_connection,
        },
    },
    error::AppError,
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
    tags: Vec<String>,
    #[serde(default = "default_priority")]
    priority: i32,
    #[serde(default = "default_true")]
    enabled: bool,
    #[serde(default = "default_true")]
    remove_completed: bool,
    #[serde(default = "default_true")]
    remove_failed: bool,
    #[serde(default)]
    add_paused: bool,
    #[serde(default)]
    ignore_tls_errors: bool,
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
        .route("/clients/{id}", put(update_client).delete(delete_client))
        .route("/clients/test", post(test_client))
        .route("/mappings", get(list_mappings).post(create_mapping))
        .route("/mappings/{id}", delete(delete_mapping))
        .route("/queue", get(get_queue))
        .route("/queue/{client_id}/{external_id}", delete(delete_queue_item))
        .route("/grab", post(grab))
        .route("/blocklist", get(list_blocklist))
        .route("/blocklist/{id}", delete(delete_blocklist_entry))
}

async fn list_clients(
    State(state): State<Arc<AppState>>,
    auth: AuthUser,
) -> Result<Json<Vec<DownloadClientView>>, AppError> {
    auth.require_permission("queue.view")?;
    let rows = download_clients::Entity::find()
        .order_by_asc(download_clients::Column::Priority)
        .order_by_asc(download_clients::Column::Name)
        .all(&state.db)
        .await
        .map_err(|e| AppError::Internal(e.into()))?;
    Ok(Json(
        rows.into_iter()
            .map(DownloadClientView::from_model)
            .collect(),
    ))
}

async fn create_client(
    State(state): State<Arc<AppState>>,
    auth: AuthUser,
    Json(body): Json<UpsertClientRequest>,
) -> Result<(StatusCode, Json<DownloadClientView>), AppError> {
    auth.require_permission("system.settings")?;
    let client_type = validate_client_input(&body)?;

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
            serde_json::to_string(&body.tags).map_err(|e| AppError::Internal(e.into()))?
        ),
        priority: Set(body.priority.clamp(1, 50)),
        enabled: Set(body.enabled),
        remove_completed: Set(body.remove_completed),
        remove_failed: Set(body.remove_failed),
        add_paused: Set(body.add_paused),
        ignore_tls_errors: Set(body.ignore_tls_errors),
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
    let client_type = validate_client_input(&body)?;

    let Some(existing) = download_clients::Entity::find_by_id(&id)
        .one(&state.db)
        .await
        .map_err(|e| AppError::Internal(e.into()))?
    else {
        return Err(AppError::NotFound);
    };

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
    if let Some(raw) = body.secret.as_deref().filter(|s| !s.is_empty()) {
        active.secret_enc = Set(Some(
            state.secret_key.encrypt(raw).map_err(AppError::Internal)?,
        ));
    }
    active.category_movies = Set(body.category_movies.trim().to_string());
    active.category_tv = Set(body.category_tv.trim().to_string());
    active.category_anime = Set(body.category_anime.trim().to_string());
    active.tags_json =
        Set(serde_json::to_string(&body.tags).map_err(|e| AppError::Internal(e.into()))?);
    active.priority = Set(body.priority.clamp(1, 50));
    active.enabled = Set(body.enabled);
    active.remove_completed = Set(body.remove_completed);
    active.remove_failed = Set(body.remove_failed);
    active.add_paused = Set(body.add_paused);
    active.ignore_tls_errors = Set(body.ignore_tls_errors);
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
        connection_from_model(&row, &state.secret_key).map_err(AppError::Internal)?
    } else {
        let ct = body
            .client_type
            .as_deref()
            .and_then(ClientType::parse)
            .ok_or_else(|| {
                AppError::BadRequest(
                    "client_type must be qbittorrent, transmission, deluge, sabnzbd, or nzbget"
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
        }
    };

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

async fn get_queue(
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
            if body.protocol.trim().is_empty() {
                body.protocol = target.protocol;
            }
            if body.title.trim().is_empty() {
                body.title = target.title;
            }
        } else if body.download_url.trim().is_empty() || body.download_url.contains("REDACTED") {
            return Err(AppError::BadRequest(
                "Release token expired. Please run the search again.".to_string(),
            ));
        }
    }

    let release_title = body.title.clone();
    let res = grab_release(&state.db, &state.secret_key, &state.http_client, body)
        .await
        .map_err(|e| AppError::BadRequest(e.to_string()))?;

    let db = state.db.clone();
    let secret_key = state.secret_key.clone();
    let http = state.http_client.clone();
    let client_name = res.client_name.clone();
    tokio::spawn(async move {
        let payload = crate::notifications::NotificationPayload::new(
            crate::notifications::NotificationEvent::Grab,
            format!("Grabbed: {release_title}"),
            format!("Sent release to {client_name}."),
            Some(serde_json::json!({
                "title": release_title,
                "client_name": client_name,
            })),
        );
        crate::notifications::dispatch_notification(&db, &secret_key, &http, payload).await;
    });

    Ok((StatusCode::CREATED, Json(res)))
}

async fn delete_queue_item(
    State(state): State<Arc<AppState>>,
    auth: AuthUser,
    Path((client_id, external_id)): Path<(String, String)>,
    Query(q): Query<RemoveQueueQuery>,
) -> Result<StatusCode, AppError> {
    auth.require_permission("queue.manage")?;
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
    Ok(StatusCode::NO_CONTENT)
}

async fn list_blocklist(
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

fn validate_client_input(body: &UpsertClientRequest) -> Result<ClientType, AppError> {
    if body.name.trim().is_empty() {
        return Err(AppError::BadRequest(
            "Download client name is required".to_string(),
        ));
    }
    let ct = ClientType::parse(&body.client_type).ok_or_else(|| {
        AppError::BadRequest(
            "client_type must be qbittorrent, transmission, deluge, sabnzbd, or nzbget".to_string(),
        )
    })?;
    let url = body.base_url.trim();
    if !(url.starts_with("http://") || url.starts_with("https://")) {
        return Err(AppError::BadRequest(
            "Base URL must start with http:// or https://".to_string(),
        ));
    }
    Ok(ct)
}

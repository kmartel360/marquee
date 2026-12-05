use std::sync::Arc;

use axum::{
    Json, Router,
    extract::{Path, Query, State},
    http::StatusCode,
    routing::{delete, get, post},
};
use chrono::Utc;
use sea_orm::{
    ActiveModelTrait, ColumnTrait, EntityTrait, QueryFilter, QueryOrder, Set, TransactionTrait,
};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::{
    auth::extractor::AuthUser,
    db::entities::{libraries, media_files, media_items, root_folders, version_targets},
    error::AppError,
    library::{
        MediaType,
        fs::{PathHealth, inspect_path},
        scanner::{self, ScanSummary},
        tmdb,
    },
    routes::AppState,
};

#[derive(Serialize)]
struct RootFolderView {
    id: String,
    path: String,
    is_default: bool,
    health: PathHealth,
}

#[derive(Serialize)]
struct LibraryView {
    id: String,
    name: String,
    media_type: String,
    default_tier: String,
    enabled: bool,
    root_folders: Vec<RootFolderView>,
}

#[derive(Deserialize)]
struct CreateLibraryRequest {
    name: String,
    media_type: String,
    #[serde(default = "default_tier")]
    default_tier: String,
    #[serde(default)]
    root_paths: Vec<String>,
}

fn default_tier() -> String {
    "1080p".to_string()
}

#[derive(Deserialize)]
struct AddRootFolderRequest {
    path: String,
    #[serde(default)]
    is_default: bool,
}

#[derive(Serialize)]
struct MetadataSettingsView {
    tmdb_configured: bool,
}

#[derive(Deserialize)]
struct SaveMetadataSettingsRequest {
    tmdb_api_key: String,
}

#[derive(Deserialize)]
struct TestTmdbRequest {
    api_key: String,
}

#[derive(Deserialize)]
struct LibraryItemsQuery {
    library_id: Option<String>,
    media_type: Option<String>,
    q: Option<String>,
}

#[derive(Serialize)]
struct MediaFileView {
    id: String,
    relative_path: String,
    size_bytes: i64,
    resolution: Option<String>,
    video_codec: Option<String>,
    hdr_format: Option<String>,
    audio_codec: Option<String>,
    audio_channels: Option<String>,
    release_group: Option<String>,
    quality_source: Option<String>,
}

#[derive(Serialize)]
struct VersionTargetView {
    id: String,
    library_id: String,
    label: String,
    folder_path: String,
    monitored: bool,
    edition: Option<String>,
    files: Vec<MediaFileView>,
}

#[derive(Serialize)]
struct MediaItemView {
    id: String,
    media_type: String,
    tmdb_id: Option<i32>,
    title: String,
    year: Option<i32>,
    overview: Option<String>,
    poster_url: Option<String>,
    backdrop_url: Option<String>,
    status: String,
    versions: Vec<VersionTargetView>,
}

pub fn libraries_router() -> Router<Arc<AppState>> {
    Router::new()
        .route("/", get(list_libraries).post(create_library))
        .route("/scan-all", post(scan_all_libraries))
        .route("/{id}", delete(delete_library))
        .route("/{id}/root-folders", post(add_root_folder))
        .route("/{id}/root-folders/{rf_id}", delete(delete_root_folder))
        .route("/{id}/scan", post(scan_single_library))
}

pub fn library_items_router() -> Router<Arc<AppState>> {
    Router::new()
        .route("/items", get(list_media_items))
        .route("/items/{id}", get(get_media_item))
}

pub fn metadata_router() -> Router<Arc<AppState>> {
    Router::new()
        .route("/", get(get_metadata_settings).put(save_metadata_settings))
        .route("/tmdb/test", post(test_tmdb_key))
}

async fn list_libraries(
    State(state): State<Arc<AppState>>,
    auth: AuthUser,
) -> Result<Json<Vec<LibraryView>>, AppError> {
    auth.require_permission("library.view")?;

    let libs = libraries::Entity::find()
        .order_by_asc(libraries::Column::Name)
        .all(&state.db)
        .await
        .map_err(|e| AppError::Internal(e.into()))?;

    let mut views = Vec::with_capacity(libs.len());
    for lib in libs {
        let rfs = root_folders::Entity::find()
            .filter(root_folders::Column::LibraryId.eq(&lib.id))
            .all(&state.db)
            .await
            .map_err(|e| AppError::Internal(e.into()))?;

        views.push(LibraryView {
            id: lib.id,
            name: lib.name,
            media_type: lib.media_type,
            default_tier: lib.default_tier,
            enabled: lib.enabled,
            root_folders: rfs
                .into_iter()
                .map(|rf| {
                    let health = inspect_path(&rf.path);
                    RootFolderView {
                        id: rf.id,
                        path: rf.path,
                        is_default: rf.is_default,
                        health,
                    }
                })
                .collect(),
        });
    }

    Ok(Json(views))
}

async fn create_library(
    State(state): State<Arc<AppState>>,
    auth: AuthUser,
    Json(body): Json<CreateLibraryRequest>,
) -> Result<(StatusCode, Json<LibraryView>), AppError> {
    auth.require_permission("system.settings")?;

    let name = body.name.trim().to_string();
    if name.is_empty() || name.len() > 128 {
        return Err(AppError::BadRequest(
            "Library name must be between 1 and 128 characters".to_string(),
        ));
    }

    let media_type = MediaType::parse(&body.media_type).ok_or_else(|| {
        AppError::BadRequest(
            "media_type must be one of: movies, tv, anime, music, audiobooks, books".to_string(),
        )
    })?;

    let now = Utc::now().fixed_offset();
    let lib_id = Uuid::new_v4().to_string();

    let txn = state
        .db
        .begin()
        .await
        .map_err(|e| AppError::Internal(e.into()))?;

    let created = libraries::ActiveModel {
        id: Set(lib_id.clone()),
        name: Set(name),
        media_type: Set(media_type.as_str().to_string()),
        default_tier: Set(body.default_tier.trim().to_string()),
        enabled: Set(true),
        created_at: Set(now),
        updated_at: Set(now),
    }
    .insert(&txn)
    .await
    .map_err(|e| AppError::Internal(e.into()))?;

    let mut rf_views = Vec::new();
    for (idx, raw_path) in body.root_paths.iter().enumerate() {
        let p = raw_path.trim().to_string();
        if p.is_empty() {
            continue;
        }
        let rf = root_folders::ActiveModel {
            id: Set(Uuid::new_v4().to_string()),
            library_id: Set(lib_id.clone()),
            path: Set(p.clone()),
            is_default: Set(idx == 0),
            created_at: Set(now),
        }
        .insert(&txn)
        .await
        .map_err(|e| AppError::Conflict(format!("Root folder '{p}' could not be added: {e}")))?;

        let health = inspect_path(&rf.path);
        rf_views.push(RootFolderView {
            id: rf.id,
            path: rf.path,
            is_default: rf.is_default,
            health,
        });
    }

    txn.commit()
        .await
        .map_err(|e| AppError::Internal(e.into()))?;

    Ok((
        StatusCode::CREATED,
        Json(LibraryView {
            id: created.id,
            name: created.name,
            media_type: created.media_type,
            default_tier: created.default_tier,
            enabled: created.enabled,
            root_folders: rf_views,
        }),
    ))
}

async fn delete_library(
    State(state): State<Arc<AppState>>,
    auth: AuthUser,
    Path(id): Path<String>,
) -> Result<StatusCode, AppError> {
    auth.require_permission("system.settings")?;
    let res = libraries::Entity::delete_by_id(&id)
        .exec(&state.db)
        .await
        .map_err(|e| AppError::Internal(e.into()))?;
    if res.rows_affected == 0 {
        return Err(AppError::NotFound);
    }
    Ok(StatusCode::NO_CONTENT)
}

async fn add_root_folder(
    State(state): State<Arc<AppState>>,
    auth: AuthUser,
    Path(library_id): Path<String>,
    Json(body): Json<AddRootFolderRequest>,
) -> Result<(StatusCode, Json<RootFolderView>), AppError> {
    auth.require_permission("system.settings")?;

    if libraries::Entity::find_by_id(&library_id)
        .one(&state.db)
        .await
        .map_err(|e| AppError::Internal(e.into()))?
        .is_none()
    {
        return Err(AppError::NotFound);
    }

    let path = body.path.trim().to_string();
    if path.is_empty() {
        return Err(AppError::BadRequest("Root folder path is required".to_string()));
    }

    let rf = root_folders::ActiveModel {
        id: Set(Uuid::new_v4().to_string()),
        library_id: Set(library_id),
        path: Set(path.clone()),
        is_default: Set(body.is_default),
        created_at: Set(Utc::now().fixed_offset()),
    }
    .insert(&state.db)
    .await
    .map_err(|e| AppError::Conflict(format!("Root folder '{path}' already exists or failed: {e}")))?;

    let health = inspect_path(&rf.path);
    Ok((
        StatusCode::CREATED,
        Json(RootFolderView {
            id: rf.id,
            path: rf.path,
            is_default: rf.is_default,
            health,
        }),
    ))
}

async fn delete_root_folder(
    State(state): State<Arc<AppState>>,
    auth: AuthUser,
    Path((_library_id, rf_id)): Path<(String, String)>,
) -> Result<StatusCode, AppError> {
    auth.require_permission("system.settings")?;
    let res = root_folders::Entity::delete_by_id(&rf_id)
        .exec(&state.db)
        .await
        .map_err(|e| AppError::Internal(e.into()))?;
    if res.rows_affected == 0 {
        return Err(AppError::NotFound);
    }
    Ok(StatusCode::NO_CONTENT)
}

async fn scan_single_library(
    State(state): State<Arc<AppState>>,
    auth: AuthUser,
    Path(id): Path<String>,
) -> Result<Json<ScanSummary>, AppError> {
    auth.require_permission("library.manage")?;
    let Some(lib) = libraries::Entity::find_by_id(&id)
        .one(&state.db)
        .await
        .map_err(|e| AppError::Internal(e.into()))?
    else {
        return Err(AppError::NotFound);
    };

    let summary = scanner::scan_library(&state.db, &state.secret_key, &state.http_client, &lib)
        .await
        .map_err(AppError::Internal)?;
    Ok(Json(summary))
}

async fn scan_all_libraries(
    State(state): State<Arc<AppState>>,
    auth: AuthUser,
) -> Result<Json<ScanSummary>, AppError> {
    auth.require_permission("library.manage")?;
    let libs = libraries::Entity::find()
        .filter(libraries::Column::Enabled.eq(true))
        .all(&state.db)
        .await
        .map_err(|e| AppError::Internal(e.into()))?;

    let mut total = ScanSummary::default();
    for lib in libs {
        let s = scanner::scan_library(&state.db, &state.secret_key, &state.http_client, &lib)
            .await
            .map_err(AppError::Internal)?;
        total.libraries_scanned += s.libraries_scanned;
        total.items_discovered += s.items_discovered;
        total.files_indexed += s.files_indexed;
        total.tmdb_enriched += s.tmdb_enriched;
    }
    Ok(Json(total))
}

async fn get_metadata_settings(
    State(state): State<Arc<AppState>>,
    auth: AuthUser,
) -> Result<Json<MetadataSettingsView>, AppError> {
    auth.require_permission("system.settings")?;
    let key = tmdb::load_api_key(&state.db, &state.secret_key)
        .await
        .map_err(AppError::Internal)?;
    Ok(Json(MetadataSettingsView {
        tmdb_configured: key.is_some(),
    }))
}

async fn save_metadata_settings(
    State(state): State<Arc<AppState>>,
    auth: AuthUser,
    Json(body): Json<SaveMetadataSettingsRequest>,
) -> Result<Json<MetadataSettingsView>, AppError> {
    auth.require_permission("system.settings")?;
    tmdb::save_api_key(&state.db, &state.secret_key, &body.tmdb_api_key)
        .await
        .map_err(AppError::Internal)?;
    Ok(Json(MetadataSettingsView {
        tmdb_configured: !body.tmdb_api_key.trim().is_empty(),
    }))
}

async fn test_tmdb_key(
    State(state): State<Arc<AppState>>,
    auth: AuthUser,
    Json(body): Json<TestTmdbRequest>,
) -> Result<Json<serde_json::Value>, AppError> {
    auth.require_permission("system.settings")?;
    let base = tmdb::load_base_url(&state.db, &state.secret_key).await;
    tmdb::test_api_key(&state.http_client, &base, &body.api_key)
        .await
        .map_err(|e| AppError::BadRequest(e.to_string()))?;
    Ok(Json(serde_json::json!({ "ok": true })))
}

async fn list_media_items(
    State(state): State<Arc<AppState>>,
    auth: AuthUser,
    Query(query): Query<LibraryItemsQuery>,
) -> Result<Json<Vec<MediaItemView>>, AppError> {
    auth.require_permission("library.view")?;

    let mut items_query = media_items::Entity::find().order_by_asc(media_items::Column::SortTitle);
    if let Some(mt) = query.media_type.as_deref().filter(|s| !s.is_empty()) {
        items_query = items_query.filter(media_items::Column::MediaType.eq(mt));
    }

    let items = items_query
        .all(&state.db)
        .await
        .map_err(|e| AppError::Internal(e.into()))?;

    let search = query
        .q
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_lowercase);

    let mut out = Vec::new();
    for item in items {
        if let Some(q) = &search
            && !item.title.to_lowercase().contains(q)
        {
            continue;
        }

        let versions = load_versions_for_item(&state, &item.id).await?;
        if let Some(lib_id) = query.library_id.as_deref().filter(|s| !s.is_empty())
            && !versions.iter().any(|v| v.library_id == lib_id)
        {
            continue;
        }

        out.push(MediaItemView {
            id: item.id,
            media_type: item.media_type,
            tmdb_id: item.tmdb_id,
            title: item.title,
            year: item.year,
            overview: item.overview,
            poster_url: item.poster_url,
            backdrop_url: item.backdrop_url,
            status: item.status,
            versions,
        });
    }

    Ok(Json(out))
}

async fn get_media_item(
    State(state): State<Arc<AppState>>,
    auth: AuthUser,
    Path(id): Path<String>,
) -> Result<Json<MediaItemView>, AppError> {
    auth.require_permission("library.view")?;
    let Some(item) = media_items::Entity::find_by_id(&id)
        .one(&state.db)
        .await
        .map_err(|e| AppError::Internal(e.into()))?
    else {
        return Err(AppError::NotFound);
    };

    let versions = load_versions_for_item(&state, &item.id).await?;
    Ok(Json(MediaItemView {
        id: item.id,
        media_type: item.media_type,
        tmdb_id: item.tmdb_id,
        title: item.title,
        year: item.year,
        overview: item.overview,
        poster_url: item.poster_url,
        backdrop_url: item.backdrop_url,
        status: item.status,
        versions,
    }))
}

async fn load_versions_for_item(
    state: &AppState,
    media_item_id: &str,
) -> Result<Vec<VersionTargetView>, AppError> {
    let targets = version_targets::Entity::find()
        .filter(version_targets::Column::MediaItemId.eq(media_item_id))
        .all(&state.db)
        .await
        .map_err(|e| AppError::Internal(e.into()))?;

    let mut out = Vec::with_capacity(targets.len());
    for t in targets {
        let files = media_files::Entity::find()
            .filter(media_files::Column::VersionTargetId.eq(&t.id))
            .all(&state.db)
            .await
            .map_err(|e| AppError::Internal(e.into()))?;

        out.push(VersionTargetView {
            id: t.id,
            library_id: t.library_id,
            label: t.label,
            folder_path: t.folder_path,
            monitored: t.monitored,
            edition: t.edition,
            files: files
                .into_iter()
                .map(|f| MediaFileView {
                    id: f.id,
                    relative_path: f.relative_path,
                    size_bytes: f.size_bytes,
                    resolution: f.resolution,
                    video_codec: f.video_codec,
                    hdr_format: f.hdr_format,
                    audio_codec: f.audio_codec,
                    audio_channels: f.audio_channels,
                    release_group: f.release_group,
                    quality_source: f.quality_source,
                })
                .collect(),
        });
    }
    Ok(out)
}

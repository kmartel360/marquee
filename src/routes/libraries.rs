use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use axum::{
    Json, Router,
    extract::{Path, Query, State},
    http::StatusCode,
    response::IntoResponse,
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
    db::entities::{
        episodes, libraries, media_files, media_items, root_folders, seasons, version_targets,
    },
    error::AppError,
    events::{AppEvent, ScanJobStatus},
    library::{
        MediaType,
        fs::{PathHealth, inspect_path},
        parser::make_sort_title,
        scanner::{self, ScanProgressCtx, ScanSummary},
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

#[derive(Deserialize)]
struct ScanQuery {
    #[serde(default)]
    background: bool,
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
struct TmdbSearchQuery {
    media_type: String,
    q: String,
    year: Option<i32>,
}

#[derive(Deserialize)]
struct UnifiedSearchQuery {
    q: String,
    media_type: Option<String>,
    limit: Option<usize>,
}

#[derive(Serialize)]
struct DiscoverSearchItem {
    tmdb_id: i32,
    media_type: String,
    title: String,
    year: Option<i32>,
    overview: Option<String>,
    poster_url: Option<String>,
    backdrop_url: Option<String>,
    vote_average: Option<f64>,
    library_item_id: Option<String>,
}

#[derive(Serialize)]
struct UnifiedSearchResponse {
    query: String,
    tmdb_configured: bool,
    tmdb_error: Option<String>,
    library: Vec<MediaItemView>,
    discover: Vec<DiscoverSearchItem>,
}

#[derive(Deserialize)]
struct AddMediaItemRequest {
    media_type: String,
    tmdb_id: i32,
    /// One or more library IDs to create Version Targets for (e.g. Movies 1080p + 4K Movies).
    library_ids: Vec<String>,
}

#[derive(Deserialize)]
struct FixMatchRequest {
    tmdb_id: i32,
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
    episode_id: Option<String>,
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
struct EpisodeView {
    id: String,
    season_number: i32,
    episode_number: i32,
    absolute_number: Option<i32>,
    title: Option<String>,
    overview: Option<String>,
    air_date: Option<String>,
    runtime_mins: Option<i32>,
    has_file: bool,
}

#[derive(Serialize)]
struct SeasonView {
    id: String,
    season_number: i32,
    name: Option<String>,
    overview: Option<String>,
    poster_url: Option<String>,
    air_date: Option<String>,
    episodes: Vec<EpisodeView>,
}

#[derive(Serialize)]
struct MediaItemView {
    id: String,
    media_type: String,
    tmdb_id: Option<i32>,
    tvdb_id: Option<i32>,
    imdb_id: Option<String>,
    title: String,
    year: Option<i32>,
    overview: Option<String>,
    poster_url: Option<String>,
    backdrop_url: Option<String>,
    runtime_mins: Option<i32>,
    genres: Vec<String>,
    content_rating: Option<String>,
    status: String,
    versions: Vec<VersionTargetView>,
    seasons: Vec<SeasonView>,
}

pub fn libraries_router() -> Router<Arc<AppState>> {
    Router::new()
        .route("/", get(list_libraries).post(create_library))
        .route("/scan-all", post(scan_all_libraries))
        .route("/scan/status", get(list_scan_jobs))
        .route("/{id}", delete(delete_library))
        .route("/{id}/root-folders", post(add_root_folder))
        .route("/{id}/root-folders/{rf_id}", delete(delete_root_folder))
        .route("/{id}/scan", post(scan_single_library))
}

pub fn library_items_router() -> Router<Arc<AppState>> {
    Router::new()
        .route("/search", get(unified_search))
        .route("/tmdb/search", get(search_tmdb))
        .route("/items", get(list_media_items).post(add_media_item))
        .route("/items/{id}", get(get_media_item))
        .route("/items/{id}/match", post(fix_match_media_item))
}

pub fn metadata_router() -> Router<Arc<AppState>> {
    Router::new()
        .route("/", get(get_metadata_settings).put(save_metadata_settings))
        .route("/tmdb/test", post(test_tmdb_key))
}

async fn list_scan_jobs(
    State(state): State<Arc<AppState>>,
    auth: AuthUser,
) -> Result<Json<Vec<ScanJobStatus>>, AppError> {
    auth.require_permission("library.view")?;
    Ok(Json(state.scan_jobs.list().await))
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
        return Err(AppError::BadRequest(
            "Root folder path is required".to_string(),
        ));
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
    .map_err(|e| {
        AppError::Conflict(format!("Root folder '{path}' already exists or failed: {e}"))
    })?;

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
    Query(query): Query<ScanQuery>,
) -> Result<impl IntoResponse, AppError> {
    auth.require_permission("library.manage")?;
    let Some(lib) = libraries::Entity::find_by_id(&id)
        .one(&state.db)
        .await
        .map_err(|e| AppError::Internal(e.into()))?
    else {
        return Err(AppError::NotFound);
    };

    let job_id = Uuid::new_v4().simple().to_string()[..12].to_string();
    state
        .scan_jobs
        .start(job_id.clone(), Some(lib.id.clone()), lib.name.clone())
        .await;
    state.events.publish(AppEvent::ScanStarted {
        job_id: job_id.clone(),
        library_id: Some(lib.id.clone()),
        library_name: lib.name.clone(),
    });

    let progress = ScanProgressCtx {
        job_id: job_id.clone(),
        events: state.events.clone(),
        jobs: state.scan_jobs.clone(),
    };

    if query.background {
        let state_bg = state.clone();
        let job_bg = job_id.clone();
        tokio::spawn(async move {
            match scanner::scan_library(
                &state_bg.db,
                &state_bg.secret_key,
                &state_bg.http_client,
                &lib,
                Some(&progress),
            )
            .await
            {
                Ok(summary) => {
                    state_bg.scan_jobs.complete(&job_bg, summary.clone()).await;
                    state_bg.events.publish(AppEvent::ScanCompleted {
                        job_id: job_bg,
                        library_id: Some(lib.id),
                        library_name: lib.name,
                        summary,
                    });
                }
                Err(err) => {
                    let msg = err.to_string();
                    state_bg.scan_jobs.fail(&job_bg, msg.clone()).await;
                    state_bg.events.publish(AppEvent::ScanFailed {
                        job_id: job_bg,
                        library_id: Some(lib.id),
                        library_name: lib.name,
                        error: msg,
                    });
                }
            }
        });

        return Ok((
            StatusCode::ACCEPTED,
            Json(serde_json::json!({ "job_id": job_id, "status": "running" })),
        )
            .into_response());
    }

    let summary = scanner::scan_library(
        &state.db,
        &state.secret_key,
        &state.http_client,
        &lib,
        Some(&progress),
    )
    .await
    .map_err(AppError::Internal)?;

    state.scan_jobs.complete(&job_id, summary.clone()).await;
    state.events.publish(AppEvent::ScanCompleted {
        job_id,
        library_id: Some(lib.id),
        library_name: lib.name,
        summary: summary.clone(),
    });

    Ok((StatusCode::OK, Json(summary)).into_response())
}

async fn scan_all_libraries(
    State(state): State<Arc<AppState>>,
    auth: AuthUser,
    Query(query): Query<ScanQuery>,
) -> Result<impl IntoResponse, AppError> {
    auth.require_permission("library.manage")?;
    let libs = libraries::Entity::find()
        .filter(libraries::Column::Enabled.eq(true))
        .all(&state.db)
        .await
        .map_err(|e| AppError::Internal(e.into()))?;

    let job_id = Uuid::new_v4().simple().to_string()[..12].to_string();
    state
        .scan_jobs
        .start(job_id.clone(), None, "All Libraries".to_string())
        .await;
    state.events.publish(AppEvent::ScanStarted {
        job_id: job_id.clone(),
        library_id: None,
        library_name: "All Libraries".to_string(),
    });

    let progress = ScanProgressCtx {
        job_id: job_id.clone(),
        events: state.events.clone(),
        jobs: state.scan_jobs.clone(),
    };

    if query.background {
        let state_bg = state.clone();
        let job_bg = job_id.clone();
        tokio::spawn(async move {
            let mut total = ScanSummary::default();
            for lib in libs {
                match scanner::scan_library(
                    &state_bg.db,
                    &state_bg.secret_key,
                    &state_bg.http_client,
                    &lib,
                    Some(&progress),
                )
                .await
                {
                    Ok(s) => {
                        total.libraries_scanned += s.libraries_scanned;
                        total.items_discovered += s.items_discovered;
                        total.files_indexed += s.files_indexed;
                        total.tmdb_enriched += s.tmdb_enriched;
                    }
                    Err(err) => {
                        let msg = err.to_string();
                        state_bg.scan_jobs.fail(&job_bg, msg.clone()).await;
                        state_bg.events.publish(AppEvent::ScanFailed {
                            job_id: job_bg,
                            library_id: Some(lib.id),
                            library_name: lib.name,
                            error: msg,
                        });
                        return;
                    }
                }
            }
            state_bg.scan_jobs.complete(&job_bg, total.clone()).await;
            state_bg.events.publish(AppEvent::ScanCompleted {
                job_id: job_bg,
                library_id: None,
                library_name: "All Libraries".to_string(),
                summary: total,
            });
        });

        return Ok((
            StatusCode::ACCEPTED,
            Json(serde_json::json!({ "job_id": job_id, "status": "running" })),
        )
            .into_response());
    }

    let mut total = ScanSummary::default();
    for lib in libs {
        let s = scanner::scan_library(
            &state.db,
            &state.secret_key,
            &state.http_client,
            &lib,
            Some(&progress),
        )
        .await
        .map_err(AppError::Internal)?;
        total.libraries_scanned += s.libraries_scanned;
        total.items_discovered += s.items_discovered;
        total.files_indexed += s.files_indexed;
        total.tmdb_enriched += s.tmdb_enriched;
    }

    state.scan_jobs.complete(&job_id, total.clone()).await;
    state.events.publish(AppEvent::ScanCompleted {
        job_id,
        library_id: None,
        library_name: "All Libraries".to_string(),
        summary: total.clone(),
    });

    Ok((StatusCode::OK, Json(total)).into_response())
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

async fn search_tmdb(
    State(state): State<Arc<AppState>>,
    auth: AuthUser,
    Query(query): Query<TmdbSearchQuery>,
) -> Result<Json<Vec<tmdb::TmdbSearchResult>>, AppError> {
    auth.require_permission("library.view")?;
    let Some(api_key) = tmdb::load_api_key(&state.db, &state.secret_key)
        .await
        .map_err(AppError::Internal)?
    else {
        return Err(AppError::BadRequest(
            "TMDB API key is not configured. Add one in Settings → Libraries.".to_string(),
        ));
    };

    let q = query.q.trim();
    if q.is_empty() {
        return Ok(Json(Vec::new()));
    }

    let base = tmdb::load_base_url(&state.db, &state.secret_key).await;
    let mt = MediaType::parse(&query.media_type).unwrap_or(MediaType::Movies);
    let results = match mt {
        MediaType::Movies => tmdb::search_movie(&state.http_client, &base, &api_key, q, query.year)
            .await
            .map_err(|e| AppError::ServiceUnavailable(e.to_string()))?,
        _ => tmdb::search_tv(&state.http_client, &base, &api_key, q, query.year)
            .await
            .map_err(|e| AppError::ServiceUnavailable(e.to_string()))?,
    };

    Ok(Json(results))
}

async fn unified_search(
    State(state): State<Arc<AppState>>,
    auth: AuthUser,
    Query(query): Query<UnifiedSearchQuery>,
) -> Result<Json<UnifiedSearchResponse>, AppError> {
    auth.require_permission("library.view")?;

    let q = query.q.trim().to_string();
    let limit = query.limit.unwrap_or(20).clamp(1, 50);
    let media_filter = query
        .media_type
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty() && !s.eq_ignore_ascii_case("all"))
        .map(str::to_lowercase);

    let api_key = tmdb::load_api_key(&state.db, &state.secret_key)
        .await
        .map_err(AppError::Internal)?;
    let tmdb_configured = api_key.is_some();

    if q.is_empty() {
        return Ok(Json(UnifiedSearchResponse {
            query: q,
            tmdb_configured,
            tmdb_error: None,
            library: Vec::new(),
            discover: Vec::new(),
        }));
    }

    let all_items = media_items::Entity::find()
        .order_by_asc(media_items::Column::SortTitle)
        .all(&state.db)
        .await
        .map_err(|e| AppError::Internal(e.into()))?;

    // Build lookup for matching TMDB results to existing local library items.
    // Anime items use TMDB TV IDs, so map both "tv" and "anime" under "tv".
    let mut tmdb_to_local: HashMap<(&'static str, i32), String> = HashMap::new();
    for item in &all_items {
        if let Some(tid) = item.tmdb_id {
            let key_type = if item.media_type == "movies" {
                "movies"
            } else {
                "tv"
            };
            tmdb_to_local
                .entry((key_type, tid))
                .or_insert_with(|| item.id.clone());
        }
    }

    let q_lower = q.to_lowercase();
    let mut library_views = Vec::new();
    for item in all_items {
        if let Some(ref mt) = media_filter
            && item.media_type != *mt
        {
            continue;
        }
        if !item.title.to_lowercase().contains(&q_lower) {
            continue;
        }
        library_views.push(build_media_item_view(&state, item, false).await?);
        if library_views.len() >= limit {
            break;
        }
    }

    let mut discover = Vec::new();
    let mut tmdb_error = None;

    if let Some(key) = api_key {
        let base = tmdb::load_base_url(&state.db, &state.secret_key).await;
        let tmdb_res: anyhow::Result<Vec<tmdb::TmdbMultiSearchResult>> =
            match media_filter.as_deref() {
                Some("movies") => tmdb::search_movie(&state.http_client, &base, &key, &q, None)
                    .await
                    .map(|list| {
                        list.into_iter()
                            .map(|r| tmdb::TmdbMultiSearchResult {
                                tmdb_id: r.tmdb_id,
                                media_type: "movies".to_string(),
                                title: r.title,
                                year: r.year,
                                overview: r.overview,
                                poster_url: r.poster_url,
                                backdrop_url: r.backdrop_url,
                                vote_average: r.vote_average,
                            })
                            .collect()
                    }),
                Some("tv") | Some("anime") => {
                    tmdb::search_tv(&state.http_client, &base, &key, &q, None)
                        .await
                        .map(|list| {
                            list.into_iter()
                                .map(|r| tmdb::TmdbMultiSearchResult {
                                    tmdb_id: r.tmdb_id,
                                    media_type: "tv".to_string(),
                                    title: r.title,
                                    year: r.year,
                                    overview: r.overview,
                                    poster_url: r.poster_url,
                                    backdrop_url: r.backdrop_url,
                                    vote_average: r.vote_average,
                                })
                                .collect()
                        })
                }
                _ => tmdb::search_multi(&state.http_client, &base, &key, &q).await,
            };

        match tmdb_res {
            Ok(results) => {
                discover = results
                    .into_iter()
                    .take(limit)
                    .map(|r| {
                        let key_type = if r.media_type == "movies" {
                            "movies"
                        } else {
                            "tv"
                        };
                        let library_item_id = tmdb_to_local.get(&(key_type, r.tmdb_id)).cloned();
                        DiscoverSearchItem {
                            tmdb_id: r.tmdb_id,
                            media_type: r.media_type,
                            title: r.title,
                            year: r.year,
                            overview: r.overview,
                            poster_url: r.poster_url,
                            backdrop_url: r.backdrop_url,
                            vote_average: r.vote_average,
                            library_item_id,
                        }
                    })
                    .collect();
            }
            Err(err) => {
                tracing::warn!(error = %err, "TMDB unified search failed");
                tmdb_error = Some(err.to_string());
            }
        }
    }

    Ok(Json(UnifiedSearchResponse {
        query: q,
        tmdb_configured,
        tmdb_error,
        library: library_views,
        discover,
    }))
}

async fn add_media_item(
    State(state): State<Arc<AppState>>,
    auth: AuthUser,
    Json(body): Json<AddMediaItemRequest>,
) -> Result<(StatusCode, Json<MediaItemView>), AppError> {
    auth.require_permission("library.manage")?;
    let media_type = MediaType::parse(&body.media_type)
        .filter(|m| m.is_video())
        .ok_or_else(|| AppError::BadRequest("media_type must be movies, tv, or anime".to_string()))?;

    let Some(api_key) = tmdb::load_api_key(&state.db, &state.secret_key)
        .await
        .map_err(AppError::Internal)?
    else {
        return Err(AppError::BadRequest(
            "TMDB API key is required to add titles by TMDB ID".to_string(),
        ));
    };
    let tmdb_base = tmdb::load_base_url(&state.db, &state.secret_key).await;

    let type_str = media_type.as_str();
    let now = Utc::now().fixed_offset();

    // Reuse existing unified media_item if already present.
    let item_id = match media_items::Entity::find()
        .filter(media_items::Column::MediaType.eq(type_str))
        .filter(media_items::Column::TmdbId.eq(body.tmdb_id))
        .one(&state.db)
        .await
        .map_err(|e| AppError::Internal(e.into()))?
    {
        Some(existing) => existing.id,
        None => {
            let id = Uuid::new_v4().to_string();
            media_items::ActiveModel {
                id: Set(id.clone()),
                media_type: Set(type_str.to_string()),
                tmdb_id: Set(Some(body.tmdb_id)),
                tvdb_id: Set(None),
                imdb_id: Set(None),
                title: Set(format!("TMDB #{}", body.tmdb_id)),
                sort_title: Set(format!("tmdb {}", body.tmdb_id)),
                year: Set(None),
                overview: Set(None),
                status: Set("unknown".to_string()),
                poster_url: Set(None),
                backdrop_url: Set(None),
                runtime_mins: Set(None),
                genres: Set(None),
                content_rating: Set(None),
                created_at: Set(now),
                updated_at: Set(now),
            }
            .insert(&state.db)
            .await
            .map_err(|e| AppError::Internal(e.into()))?;
            id
        }
    };

    // Enrich deep metadata + seasons/episodes from TMDB.
    match media_type {
        MediaType::Movies => {
            scanner::enrich_movie_details(
                &state.db,
                &state.http_client,
                &tmdb_base,
                &api_key,
                &item_id,
                body.tmdb_id,
            )
            .await
            .map_err(|e| AppError::ServiceUnavailable(format!("TMDB movie lookup failed: {e}")))?;
        }
        _ => {
            scanner::enrich_tv_details_and_seasons(
                &state.db,
                &state.http_client,
                &tmdb_base,
                &api_key,
                &item_id,
                body.tmdb_id,
            )
            .await
            .map_err(|e| AppError::ServiceUnavailable(format!("TMDB TV lookup failed: {e}")))?;
        }
    }

    let item = media_items::Entity::find_by_id(&item_id)
        .one(&state.db)
        .await
        .map_err(|e| AppError::Internal(e.into()))?
        .ok_or(AppError::NotFound)?;

    // Create requested Version Targets (one per selected library).
    for lib_id in &body.library_ids {
        let Some(lib) = libraries::Entity::find_by_id(lib_id)
            .one(&state.db)
            .await
            .map_err(|e| AppError::Internal(e.into()))?
        else {
            continue;
        };
        let Some(rf) = root_folders::Entity::find()
            .filter(root_folders::Column::LibraryId.eq(&lib.id))
            .one(&state.db)
            .await
            .map_err(|e| AppError::Internal(e.into()))?
        else {
            continue;
        };

        let existing_vt = version_targets::Entity::find()
            .filter(version_targets::Column::MediaItemId.eq(&item.id))
            .filter(version_targets::Column::LibraryId.eq(&lib.id))
            .one(&state.db)
            .await
            .map_err(|e| AppError::Internal(e.into()))?;

        if existing_vt.is_none() {
            let folder_name = match item.year {
                Some(y) => format!("{} ({y})", item.title),
                None => item.title.clone(),
            };
            let folder_path = format!("{}/{}", rf.path.trim_end_matches('/'), folder_name);
            version_targets::ActiveModel {
                id: Set(Uuid::new_v4().to_string()),
                media_item_id: Set(item.id.clone()),
                library_id: Set(lib.id),
                root_folder_id: Set(rf.id),
                label: Set(lib.default_tier),
                folder_path: Set(folder_path),
                quality_profile_id: Set(None),
                monitored: Set(true),
                monitor_preset: Set("all".to_string()),
                edition: Set(None),
                created_at: Set(now),
                updated_at: Set(now),
            }
            .insert(&state.db)
            .await
            .map_err(|e| AppError::Internal(e.into()))?;
        }
    }

    let view = build_media_item_view(&state, item, true).await?;
    Ok((StatusCode::CREATED, Json(view)))
}

async fn fix_match_media_item(
    State(state): State<Arc<AppState>>,
    auth: AuthUser,
    Path(id): Path<String>,
    Json(body): Json<FixMatchRequest>,
) -> Result<Json<MediaItemView>, AppError> {
    auth.require_permission("library.manage")?;

    let Some(item) = media_items::Entity::find_by_id(&id)
        .one(&state.db)
        .await
        .map_err(|e| AppError::Internal(e.into()))?
    else {
        return Err(AppError::NotFound);
    };

    let Some(api_key) = tmdb::load_api_key(&state.db, &state.secret_key)
        .await
        .map_err(AppError::Internal)?
    else {
        return Err(AppError::BadRequest(
            "TMDB API key is required for Fix Match".to_string(),
        ));
    };
    let tmdb_base = tmdb::load_base_url(&state.db, &state.secret_key).await;

    let mt = MediaType::parse(&item.media_type).unwrap_or(MediaType::Movies);
    match mt {
        MediaType::Movies => {
            scanner::enrich_movie_details(
                &state.db,
                &state.http_client,
                &tmdb_base,
                &api_key,
                &item.id,
                body.tmdb_id,
            )
            .await
            .map_err(|e| AppError::ServiceUnavailable(format!("TMDB movie lookup failed: {e}")))?;
        }
        _ => {
            scanner::enrich_tv_details_and_seasons(
                &state.db,
                &state.http_client,
                &tmdb_base,
                &api_key,
                &item.id,
                body.tmdb_id,
            )
            .await
            .map_err(|e| AppError::ServiceUnavailable(format!("TMDB TV lookup failed: {e}")))?;
        }
    }

    let refreshed = media_items::Entity::find_by_id(&id)
        .one(&state.db)
        .await
        .map_err(|e| AppError::Internal(e.into()))?
        .ok_or(AppError::NotFound)?;

    let _ = make_sort_title(&refreshed.title);
    Ok(Json(build_media_item_view(&state, refreshed, true).await?))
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

        let view = build_media_item_view(&state, item, false).await?;
        if let Some(lib_id) = query.library_id.as_deref().filter(|s| !s.is_empty())
            && !view.versions.iter().any(|v| v.library_id == lib_id)
        {
            continue;
        }
        out.push(view);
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

    Ok(Json(build_media_item_view(&state, item, true).await?))
}

async fn build_media_item_view(
    state: &AppState,
    item: media_items::Model,
    include_seasons: bool,
) -> Result<MediaItemView, AppError> {
    let targets = version_targets::Entity::find()
        .filter(version_targets::Column::MediaItemId.eq(&item.id))
        .all(&state.db)
        .await
        .map_err(|e| AppError::Internal(e.into()))?;

    let mut versions = Vec::with_capacity(targets.len());
    let mut owned_episode_ids: HashSet<String> = HashSet::new();

    for t in targets {
        let files = media_files::Entity::find()
            .filter(media_files::Column::VersionTargetId.eq(&t.id))
            .all(&state.db)
            .await
            .map_err(|e| AppError::Internal(e.into()))?;

        let mut file_views = Vec::with_capacity(files.len());
        for f in files {
            if let Some(ep_id) = &f.episode_id {
                owned_episode_ids.insert(ep_id.clone());
            }
            file_views.push(MediaFileView {
                id: f.id,
                episode_id: f.episode_id,
                relative_path: f.relative_path,
                size_bytes: f.size_bytes,
                resolution: f.resolution,
                video_codec: f.video_codec,
                hdr_format: f.hdr_format,
                audio_codec: f.audio_codec,
                audio_channels: f.audio_channels,
                release_group: f.release_group,
                quality_source: f.quality_source,
            });
        }

        versions.push(VersionTargetView {
            id: t.id,
            library_id: t.library_id,
            label: t.label,
            folder_path: t.folder_path,
            monitored: t.monitored,
            edition: t.edition,
            files: file_views,
        });
    }

    let mut season_views = Vec::new();
    if include_seasons {
        let season_rows = seasons::Entity::find()
            .filter(seasons::Column::MediaItemId.eq(&item.id))
            .order_by_asc(seasons::Column::SeasonNumber)
            .all(&state.db)
            .await
            .map_err(|e| AppError::Internal(e.into()))?;

        for s in season_rows {
            let ep_rows = episodes::Entity::find()
                .filter(episodes::Column::SeasonId.eq(&s.id))
                .order_by_asc(episodes::Column::EpisodeNumber)
                .all(&state.db)
                .await
                .map_err(|e| AppError::Internal(e.into()))?;

            season_views.push(SeasonView {
                id: s.id,
                season_number: s.season_number,
                name: s.name,
                overview: s.overview,
                poster_url: s.poster_url,
                air_date: s.air_date,
                episodes: ep_rows
                    .into_iter()
                    .map(|e| {
                        let has_file = owned_episode_ids.contains(&e.id);
                        EpisodeView {
                            id: e.id,
                            season_number: e.season_number,
                            episode_number: e.episode_number,
                            absolute_number: e.absolute_number,
                            title: e.title,
                            overview: e.overview,
                            air_date: e.air_date,
                            runtime_mins: e.runtime_mins,
                            has_file,
                        }
                    })
                    .collect(),
            });
        }
    }

    let genres: Vec<String> = item
        .genres
        .as_deref()
        .and_then(|s| serde_json::from_str(s).ok())
        .unwrap_or_default();

    Ok(MediaItemView {
        id: item.id,
        media_type: item.media_type,
        tmdb_id: item.tmdb_id,
        tvdb_id: item.tvdb_id,
        imdb_id: item.imdb_id,
        title: item.title,
        year: item.year,
        overview: item.overview,
        poster_url: item.poster_url,
        backdrop_url: item.backdrop_url,
        runtime_mins: item.runtime_mins,
        genres,
        content_rating: item.content_rating,
        status: item.status,
        versions,
        seasons: season_views,
    })
}

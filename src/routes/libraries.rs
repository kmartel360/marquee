use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::Path as FsPath;
use std::sync::{Arc, OnceLock};
use std::time::Duration;

use axum::{
    Json, Router,
    extract::{Path, Query, State},
    http::StatusCode,
    response::IntoResponse,
    routing::{get, patch, post, put},
};
use chrono::Utc;
use sea_orm::{
    ActiveModelTrait, ColumnTrait, EntityTrait, ExprTrait, PaginatorTrait, QueryFilter,
    QueryOrder, QuerySelect, Set, TransactionTrait,
};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::{
    auth::extractor::AuthUser,
    db::entities::{
        activity_history, custom_formats, download_blocklist, episodes, import_exclusions,
        libraries, media_files, media_items, pending_delayed_grabs, quality_profiles,
        root_folders, seasons, tracked_downloads, version_target_episodes, version_targets,
        virtual_libraries,
    },
    error::AppError,
    events::{AppEvent, ScanJobStatus},
    indexers::search::{InteractiveSearchRequest, run_automatic_search},
    library::{
        MediaType,
        fs::{PathHealth, inspect_path_async, normalize_root_path},
        importer::recycle_or_remove,
        lifecycle::{
            VirtualLibraryRules, apply_monitor_preset_to_target,
            compute_target_cutoff_met_with_formats, derive_version_label,
            ensure_cutoff_met_populated, extract_audio_languages,
            init_new_episodes_for_target, language_aliases, normalize_min_availability,
            normalize_monitor_preset, normalize_series_type, normalize_tags, parse_tags_json,
            prune_orphaned_media_items, render_target_folder_path, resolve_quality_profile_id,
        },
        media_management::load_config as load_media_management_config,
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
    default_quality_profile_id: Option<String>,
    default_quality_profile_name: Option<String>,
    scan_quality_profile_mode: String,
    scan_quality_profile_id: Option<String>,
    scan_quality_profile_name: Option<String>,
    default_monitor_preset: String,
    default_minimum_availability: String,
    default_use_season_folders: bool,
    monitor_on_scan: bool,
    default_tags: Vec<String>,
    enabled: bool,
    item_count: usize,
    total_size_bytes: i64,
    root_folders: Vec<RootFolderView>,
}

#[derive(Deserialize)]
struct CreateLibraryRequest {
    name: String,
    media_type: String,
    #[serde(default = "default_tier")]
    default_tier: String,
    #[serde(default)]
    default_quality_profile_id: Option<String>,
    #[serde(default)]
    scan_quality_profile_mode: Option<String>,
    #[serde(default)]
    scan_quality_profile_id: Option<String>,
    #[serde(default)]
    default_monitor_preset: Option<String>,
    #[serde(default)]
    default_minimum_availability: Option<String>,
    #[serde(default = "default_true")]
    default_use_season_folders: bool,
    #[serde(default)]
    monitor_on_scan: bool,
    #[serde(default)]
    default_tags: Vec<String>,
    #[serde(default)]
    root_paths: Vec<String>,
}

#[derive(Deserialize)]
struct UpdateLibraryRequest {
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    default_tier: Option<String>,
    #[serde(default)]
    default_quality_profile_id: Option<String>,
    #[serde(default)]
    scan_quality_profile_mode: Option<String>,
    #[serde(default)]
    scan_quality_profile_id: Option<String>,
    #[serde(default)]
    default_monitor_preset: Option<String>,
    #[serde(default)]
    default_minimum_availability: Option<String>,
    #[serde(default)]
    default_use_season_folders: Option<bool>,
    #[serde(default)]
    monitor_on_scan: Option<bool>,
    #[serde(default)]
    default_tags: Option<Vec<String>>,
    #[serde(default)]
    enabled: Option<bool>,
}

fn default_true() -> bool {
    true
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
struct UpdateRootFolderRequest {
    #[serde(default)]
    is_default: Option<bool>,
}

#[derive(Deserialize)]
struct ScanQuery {
    #[serde(default)]
    background: bool,
    #[serde(default)]
    monitor_new: Option<bool>,
}

#[derive(Serialize)]
struct MetadataSettingsView {
    tmdb_configured: bool,
    tmdb_key_source: Option<&'static str>,
    tmdb_language: String,
    tmdb_region: String,
    tmdb_include_adult: bool,
    tmdb_base_url: String,
    tvmaze_enabled: bool,
    tvdb_configured: bool,
    tvdb_pin_configured: bool,
    tvdb_base_url: String,
}

#[derive(Deserialize)]
struct SaveMetadataSettingsRequest {
    #[serde(default)]
    tmdb_api_key: Option<String>,
    #[serde(default)]
    tmdb_language: Option<String>,
    #[serde(default)]
    tmdb_region: Option<String>,
    #[serde(default)]
    tmdb_include_adult: Option<bool>,
    #[serde(default)]
    tmdb_base_url: Option<String>,
    #[serde(default)]
    tvmaze_enabled: Option<bool>,
    #[serde(default)]
    tvdb_api_key: Option<String>,
    #[serde(default)]
    tvdb_pin: Option<String>,
    #[serde(default)]
    tvdb_base_url: Option<String>,
}

#[derive(Deserialize)]
struct TestTvdbRequest {
    #[serde(default)]
    api_key: String,
    #[serde(default)]
    pin: Option<String>,
    #[serde(default)]
    base_url: Option<String>,
}

#[derive(Deserialize)]
struct TestTmdbRequest {
    #[serde(default)]
    api_key: String,
    #[serde(default)]
    base_url: Option<String>,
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

#[derive(Deserialize, Clone)]
struct AddVersionTargetInput {
    library_id: String,
    #[serde(default)]
    root_folder_id: Option<String>,
    #[serde(default)]
    quality_profile_id: Option<String>,
    #[serde(default)]
    label: Option<String>,
    #[serde(default)]
    monitored: Option<bool>,
    #[serde(default)]
    monitor_preset: Option<String>,
    #[serde(default)]
    edition: Option<String>,
    #[serde(default)]
    minimum_availability: Option<String>,
    #[serde(default)]
    tags: Vec<String>,
}

#[derive(Deserialize)]
struct AddMediaItemRequest {
    media_type: String,
    tmdb_id: i32,
    /// Legacy simple library IDs (still supported; converted into default targets).
    #[serde(default)]
    library_ids: Vec<String>,
    /// Structured per-version target definitions (preferred).
    #[serde(default)]
    targets: Vec<AddVersionTargetInput>,
    #[serde(default)]
    minimum_availability: Option<String>,
    #[serde(default)]
    series_type: Option<String>,
    #[serde(default)]
    use_season_folders: Option<bool>,
    #[serde(default)]
    tags: Vec<String>,
    #[serde(default)]
    search_on_add: bool,
    #[serde(default)]
    ignore_exclusion: bool,
}

#[derive(Deserialize)]
struct UpdateMediaItemRequest {
    #[serde(default)]
    minimum_availability: Option<String>,
    #[serde(default)]
    series_type: Option<String>,
    #[serde(default)]
    use_season_folders: Option<bool>,
    #[serde(default)]
    tags: Option<Vec<String>>,
}

#[derive(Deserialize)]
struct DeleteMediaQuery {
    #[serde(default)]
    delete_files: bool,
    #[serde(default)]
    add_exclusion: bool,
}

#[derive(Deserialize)]
struct UpdateVersionTargetRequest {
    #[serde(default)]
    label: Option<String>,
    #[serde(default)]
    quality_profile_id: Option<String>,
    #[serde(default)]
    clear_quality_profile: bool,
    #[serde(default)]
    root_folder_id: Option<String>,
    #[serde(default)]
    monitored: Option<bool>,
    #[serde(default)]
    monitor_preset: Option<String>,
    #[serde(default)]
    apply_preset: bool,
    #[serde(default)]
    edition: Option<String>,
    #[serde(default)]
    clear_edition: bool,
    #[serde(default)]
    minimum_availability: Option<String>,
    #[serde(default)]
    clear_minimum_availability: bool,
    #[serde(default)]
    tags: Option<Vec<String>>,
}

#[derive(Deserialize)]
struct UpdateTargetMonitoringRequest {
    #[serde(default)]
    preset: Option<String>,
    #[serde(default)]
    season_number: Option<i32>,
    #[serde(default)]
    episode_ids: Option<Vec<String>>,
    #[serde(default)]
    monitored: Option<bool>,
}

#[derive(Deserialize)]
struct FixMatchRequest {
    tmdb_id: i32,
}

#[derive(Serialize)]
struct VirtualLibraryView {
    id: String,
    name: String,
    media_type: String,
    rules: VirtualLibraryRules,
    enabled: bool,
}

#[derive(Deserialize)]
struct UpsertVirtualLibraryRequest {
    name: String,
    #[serde(default = "default_any_media")]
    media_type: String,
    #[serde(default)]
    rules: VirtualLibraryRules,
    #[serde(default = "default_true")]
    enabled: bool,
}

#[derive(Deserialize)]
struct ListVirtualLibrariesQuery {
    #[serde(default)]
    enabled_only: bool,
}

fn default_any_media() -> String {
    "any".to_string()
}

#[derive(Deserialize)]
struct LibraryItemsQuery {
    library_id: Option<String>,
    virtual_library_id: Option<String>,
    media_type: Option<String>,
    q: Option<String>,
    tmdb_id: Option<i32>,
    tvdb_id: Option<i32>,
    imdb_id: Option<String>,
    tag: Option<String>,
    monitored: Option<bool>,
    has_file: Option<bool>,
    sort: Option<String>,
    order: Option<String>,
    page: Option<usize>,
    page_size: Option<usize>,
    /// When `true`, omit per-file arrays (`files: []`) and send lightweight summary fields
    /// (`file_count`, `best_resolution`, `best_hdr`) for fast large-library grid rendering.
    compact: Option<bool>,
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
    quality_tier: Option<String>,
    custom_format_score: Option<i32>,
    edition: Option<String>,
    original_filename: Option<String>,
    audio_languages: Vec<String>,
}

#[derive(Serialize)]
struct VersionTargetView {
    id: String,
    library_id: String,
    root_folder_id: String,
    label: String,
    folder_path: String,
    quality_profile_id: Option<String>,
    quality_profile_name: Option<String>,
    monitored: bool,
    monitor_preset: String,
    edition: Option<String>,
    minimum_availability: Option<String>,
    tags: Vec<String>,
    cutoff_met: bool,
    total_size_bytes: i64,
    file_count: usize,
    best_resolution: Option<String>,
    best_hdr: Option<String>,
    files: Vec<MediaFileView>,
}

#[derive(Serialize)]
struct EpisodeVersionStatus {
    version_target_id: String,
    label: String,
    monitored: bool,
    has_file: bool,
    quality_tier: Option<String>,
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
    air_timestamp: Option<String>,
    runtime_mins: Option<i32>,
    has_file: bool,
    version_status: Vec<EpisodeVersionStatus>,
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
    #[serde(skip_serializing_if = "Option::is_none")]
    tmdb_id: Option<i32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    tvdb_id: Option<i32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    imdb_id: Option<String>,
    title: String,
    sort_title: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    year: Option<i32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    overview: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    poster_url: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    backdrop_url: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    runtime_mins: Option<i32>,
    genres: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    content_rating: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    original_language: Option<String>,
    status: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    in_cinemas_date: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    digital_release_date: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    physical_release_date: Option<String>,
    minimum_availability: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    collection_tmdb_id: Option<i32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    collection_name: Option<String>,
    series_type: String,
    use_season_folders: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    broadcast_type: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    network_name: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    tvmaze_id: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    anilist_id: Option<i32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    anidb_id: Option<i32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    mal_id: Option<i32>,
    episode_ordering: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    tmdb_episode_group_id: Option<String>,
    aliases: Vec<String>,
    tags: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    last_metadata_sync_at: Option<String>,
    created_at: String,
    season_count: usize,
    episode_count: usize,
    available_episode_count: usize,
    versions: Vec<VersionTargetView>,
    seasons: Vec<SeasonView>,
    /// Populated on detail views (`GET /api/v1/library/items/{id}`) when a Recycle Bin path is configured.
    #[serde(skip_serializing_if = "Option::is_none")]
    recycle_bin_path: Option<String>,
}

pub fn libraries_router() -> Router<Arc<AppState>> {
    Router::new()
        .route("/", get(list_libraries).post(create_library))
        .route("/virtual", get(list_virtual_libraries).post(create_virtual_library))
        .route(
            "/virtual/{id}",
            patch(update_virtual_library).delete(delete_virtual_library),
        )
        .route("/scan-all", post(scan_all_libraries))
        .route("/scan/status", get(list_scan_jobs))
        .route("/{id}", patch(update_library).delete(delete_library))
        .route("/{id}/root-folders", post(add_root_folder))
        .route(
            "/{id}/root-folders/{rf_id}",
            patch(update_root_folder).delete(delete_root_folder),
        )
        .route("/{id}/scan", post(scan_single_library))
}

pub fn library_items_router() -> Router<Arc<AppState>> {
    Router::new()
        .route("/search", get(unified_search))
        .route("/tmdb/search", get(search_tmdb))
        .route("/unmatched", get(list_unmatched_media))
        .route("/browse", get(crate::routes::library_browse::browse_library_items))
        .route("/items", get(list_media_items).post(add_media_item))
        .route("/items/bulk-edit", post(bulk_edit_media_items))
        .route(
            "/items/{id}",
            get(get_media_item)
                .patch(update_media_item)
                .delete(delete_media_item),
        )
        .route("/items/{id}/match", post(fix_match_media_item))
        .route("/items/{id}/refresh", post(refresh_media_item))
        .route("/items/{id}/rescan", post(rescan_media_item))
        .route("/items/{id}/episode-groups", get(list_media_episode_groups))
        .route("/items/{id}/episode-ordering", post(update_media_episode_ordering))
        .route("/items/{id}/anime-enrich", post(enrich_media_anime))
        .route("/items/{id}/anime-relations", get(get_media_anime_relations))
        .route("/items/{id}/seadex", get(get_media_seadex))
        .route("/items/{id}/versions", post(add_version_target))
        .route(
            "/items/{id}/versions/{vt_id}",
            patch(update_version_target).delete(delete_version_target),
        )
        .route(
            "/items/{id}/versions/{vt_id}/monitoring",
            put(update_target_monitoring),
        )
        .route(
            "/items/{id}/files/{file_id}",
            patch(update_media_file).delete(delete_media_file),
        )
}

pub fn metadata_router() -> Router<Arc<AppState>> {
    Router::new()
        .route("/", get(get_metadata_settings).put(save_metadata_settings))
        .route("/tmdb/test", post(test_tmdb_key))
        .route("/tvmaze/test", post(test_tvmaze))
        .route("/tvdb/test", post(test_tvdb_key))
        .route("/anime/sync-mappings", post(sync_anime_mappings))
}

async fn list_scan_jobs(
    State(state): State<Arc<AppState>>,
    auth: AuthUser,
) -> Result<Json<Vec<ScanJobStatus>>, AppError> {
    auth.require_permission("library.view")?;
    Ok(Json(state.scan_jobs.list().await))
}

static LIBRARIES_LIST_CACHE: OnceLock<moka::future::Cache<String, Arc<Vec<LibraryView>>>> =
    OnceLock::new();

fn libraries_cache() -> &'static moka::future::Cache<String, Arc<Vec<LibraryView>>> {
    LIBRARIES_LIST_CACHE.get_or_init(|| {
        moka::future::Cache::builder()
            .max_capacity(32)
            .time_to_live(Duration::from_secs(30))
            .build()
    })
}

pub fn invalidate_libraries_cache() {
    if let Some(cache) = LIBRARIES_LIST_CACHE.get() {
        cache.invalidate_all();
    }
}

async fn list_libraries(
    State(state): State<Arc<AppState>>,
    auth: AuthUser,
) -> Result<Json<Arc<Vec<LibraryView>>>, AppError> {
    auth.require_permission("library.view")?;

    let cache_key = state
        .config
        .database_url
        .clone()
        .unwrap_or_else(|| state.config.config_dir.display().to_string());
    if let Some(cached) = libraries_cache().get(&cache_key).await {
        return Ok(Json(cached));
    }

    let libs = libraries::Entity::find()
        .order_by_asc(libraries::Column::Name)
        .all(&state.db)
        .await
        .map_err(|e| AppError::Internal(e.into()))?;

    let profiles = quality_profiles::Entity::find()
        .all(&state.db)
        .await
        .map_err(|e| AppError::Internal(e.into()))?;
    let profile_names: HashMap<String, String> =
        profiles.iter().map(|p| (p.id.clone(), p.name.clone())).collect();

    let all_targets: Vec<(String, String, String)> = version_targets::Entity::find()
        .select_only()
        .column(version_targets::Column::Id)
        .column(version_targets::Column::LibraryId)
        .column(version_targets::Column::MediaItemId)
        .into_tuple()
        .all(&state.db)
        .await
        .map_err(|e| AppError::Internal(e.into()))?;
    let all_files: Vec<(String, i64)> = media_files::Entity::find()
        .select_only()
        .column(media_files::Column::VersionTargetId)
        .column(media_files::Column::SizeBytes)
        .into_tuple()
        .all(&state.db)
        .await
        .map_err(|e| AppError::Internal(e.into()))?;

    let mut target_lib_map: HashMap<String, String> = HashMap::with_capacity(all_targets.len());
    let mut lib_item_sets: HashMap<String, HashSet<String>> = HashMap::new();
    for (vt_id, lib_id, item_id) in all_targets {
        target_lib_map.insert(vt_id, lib_id.clone());
        lib_item_sets.entry(lib_id).or_default().insert(item_id);
    }
    let mut lib_sizes: HashMap<String, i64> = HashMap::new();
    for (vt_id, size_bytes) in all_files {
        if let Some(lib_id) = target_lib_map.get(&vt_id) {
            *lib_sizes.entry(lib_id.clone()).or_insert(0) += size_bytes;
        }
    }

    let mut views = Vec::with_capacity(libs.len());
    for lib in libs {
        let rfs = root_folders::Entity::find()
            .filter(root_folders::Column::LibraryId.eq(&lib.id))
            .all(&state.db)
            .await
            .map_err(|e| AppError::Internal(e.into()))?;

        let resolved_pid = lib
            .default_quality_profile_id
            .clone()
            .filter(|id| profile_names.contains_key(id));
        let resolved_pname = resolved_pid
            .as_ref()
            .and_then(|id| profile_names.get(id).cloned());
        let resolved_scan_pid = lib
            .scan_quality_profile_id
            .clone()
            .filter(|id| profile_names.contains_key(id));
        let resolved_scan_pname = resolved_scan_pid
            .as_ref()
            .and_then(|id| profile_names.get(id).cloned());
        let item_count = lib_item_sets.get(&lib.id).map(HashSet::len).unwrap_or(0);
        let total_size_bytes = lib_sizes.get(&lib.id).copied().unwrap_or(0);
        let default_tags = parse_tags_json(&lib.default_tags_json);

        let mut rf_views = Vec::with_capacity(rfs.len());
        for rf in rfs {
            let health = inspect_path_async(rf.path.clone()).await;
            rf_views.push(RootFolderView {
                id: rf.id,
                path: rf.path,
                is_default: rf.is_default,
                health,
            });
        }

        views.push(LibraryView {
            id: lib.id,
            name: lib.name,
            media_type: lib.media_type,
            default_tier: lib.default_tier,
            default_quality_profile_id: resolved_pid,
            default_quality_profile_name: resolved_pname,
            scan_quality_profile_mode: lib.scan_quality_profile_mode,
            scan_quality_profile_id: resolved_scan_pid,
            scan_quality_profile_name: resolved_scan_pname,
            default_monitor_preset: lib.default_monitor_preset,
            default_minimum_availability: lib.default_minimum_availability,
            default_use_season_folders: lib.default_use_season_folders,
            monitor_on_scan: lib.monitor_on_scan,
            default_tags,
            enabled: lib.enabled,
            item_count,
            total_size_bytes,
            root_folders: rf_views,
        });
    }

    let shared = Arc::new(views);
    libraries_cache().insert(cache_key, Arc::clone(&shared)).await;
    Ok(Json(shared))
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

    let tier = body.default_tier.trim().to_string();
    let tier = if tier.is_empty() {
        "1080p".to_string()
    } else {
        tier
    };

    let profiles = quality_profiles::Entity::find()
        .all(&state.db)
        .await
        .map_err(|e| AppError::Internal(e.into()))?;

    let default_profile_id = match body
        .default_quality_profile_id
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        Some(pid) => {
            if !profiles.iter().any(|p| p.id == pid) {
                return Err(AppError::BadRequest(
                    "Selected default_quality_profile_id does not exist".to_string(),
                ));
            }
            Some(pid.to_string())
        }
        None => None,
    };
    let default_profile_name = default_profile_id
        .as_ref()
        .and_then(|id| profiles.iter().find(|p| p.id == *id).map(|p| p.name.clone()));

    let default_monitor_preset =
        normalize_monitor_preset(body.default_monitor_preset.as_deref(), "all");
    let default_minimum_availability =
        normalize_min_availability(body.default_minimum_availability.as_deref(), "released");
    let default_tags = normalize_tags(&body.default_tags);
    let default_tags_json = serde_json::to_string(&default_tags).unwrap_or_else(|_| "[]".to_string());

    let now = Utc::now().fixed_offset();
    let lib_id = Uuid::new_v4().to_string();

    let txn = state
        .db
        .begin()
        .await
        .map_err(|e| AppError::Internal(e.into()))?;

    let scan_profile_mode = match body
        .scan_quality_profile_mode
        .as_deref()
        .map(str::trim)
        .map(str::to_ascii_lowercase)
        .as_deref()
    {
        Some("profile") => "profile".to_string(),
        Some("match") => "match".to_string(),
        _ => "none".to_string(),
    };
    let (scan_profile_id, scan_profile_name) = if scan_profile_mode == "profile" {
        match body
            .scan_quality_profile_id
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            Some(pid) => {
                let found = profiles.iter().find(|p| p.id == pid).ok_or_else(|| {
                    AppError::BadRequest("Selected scan_quality_profile_id does not exist".to_string())
                })?;
                (Some(found.id.clone()), Some(found.name.clone()))
            }
            None => (default_profile_id.clone(), default_profile_name.clone()),
        }
    } else {
        (None, None)
    };

    let created = libraries::ActiveModel {
        id: Set(lib_id.clone()),
        name: Set(name),
        media_type: Set(media_type.as_str().to_string()),
        default_tier: Set(tier),
        default_quality_profile_id: Set(default_profile_id),
        scan_quality_profile_mode: Set(scan_profile_mode),
        scan_quality_profile_id: Set(scan_profile_id),
        default_monitor_preset: Set(default_monitor_preset),
        default_minimum_availability: Set(default_minimum_availability),
        default_use_season_folders: Set(body.default_use_season_folders),
        monitor_on_scan: Set(body.monitor_on_scan),
        default_tags_json: Set(default_tags_json),
        enabled: Set(true),
        created_at: Set(now),
        updated_at: Set(now),
    }
    .insert(&txn)
    .await
    .map_err(|e| AppError::Internal(e.into()))?;

    let mut rf_views = Vec::new();
    let mut seen_paths = HashSet::new();
    for raw_path in &body.root_paths {
        let p = normalize_root_path(raw_path);
        if p.is_empty() || !seen_paths.insert(p.clone()) {
            continue;
        }
        crate::routes::media_management::ensure_root_not_overlapping_recycle_bin(
            &state.db,
            &state.secret_key,
            &p,
        )
        .await?;
        crate::routes::media_management::ensure_root_not_overlapping_blackhole(&state.db, &p)
            .await?;
        let rf = root_folders::ActiveModel {
            id: Set(Uuid::new_v4().to_string()),
            library_id: Set(lib_id.clone()),
            path: Set(p.clone()),
            is_default: Set(rf_views.is_empty()),
            created_at: Set(now),
        }
        .insert(&txn)
        .await
        .map_err(|e| AppError::Conflict(format!("Root folder '{p}' could not be added: {e}")))?;

        let health = inspect_path_async(rf.path.clone()).await;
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

    if media_type == MediaType::Anime
        && let Err(e) =
            crate::quality::ensure_anime_simple_defaults(&state.db, &state.secret_key).await
    {
        tracing::warn!(error = ?e, "failed to seed default anime simple quality profiles");
    }

    invalidate_libraries_cache();
    Ok((
        StatusCode::CREATED,
        Json(LibraryView {
            id: created.id,
            name: created.name,
            media_type: created.media_type,
            default_tier: created.default_tier,
            default_quality_profile_id: created.default_quality_profile_id,
            default_quality_profile_name: default_profile_name,
            scan_quality_profile_mode: created.scan_quality_profile_mode,
            scan_quality_profile_id: created.scan_quality_profile_id,
            scan_quality_profile_name: scan_profile_name,
            default_monitor_preset: created.default_monitor_preset,
            default_minimum_availability: created.default_minimum_availability,
            default_use_season_folders: created.default_use_season_folders,
            monitor_on_scan: created.monitor_on_scan,
            default_tags,
            enabled: created.enabled,
            item_count: 0,
            total_size_bytes: 0,
            root_folders: rf_views,
        }),
    ))
}

async fn update_library(
    State(state): State<Arc<AppState>>,
    auth: AuthUser,
    Path(id): Path<String>,
    Json(body): Json<UpdateLibraryRequest>,
) -> Result<Json<LibraryView>, AppError> {
    auth.require_permission("system.settings")?;

    let Some(existing) = libraries::Entity::find_by_id(&id)
        .one(&state.db)
        .await
        .map_err(|e| AppError::Internal(e.into()))?
    else {
        return Err(AppError::NotFound);
    };

    let profiles = quality_profiles::Entity::find()
        .all(&state.db)
        .await
        .map_err(|e| AppError::Internal(e.into()))?;

    let mut active: libraries::ActiveModel = existing.clone().into();
    if let Some(name) = body.name.as_deref().map(str::trim) {
        if name.is_empty() || name.len() > 128 {
            return Err(AppError::BadRequest(
                "Library name must be between 1 and 128 characters".to_string(),
            ));
        }
        active.name = Set(name.to_string());
    }
    if let Some(tier) = body.default_tier.as_deref().map(str::trim)
        && !tier.is_empty()
    {
        active.default_tier = Set(tier.to_string());
    }
    if let Some(pid) = body.default_quality_profile_id.as_deref().map(str::trim) {
        if pid.is_empty() {
            active.default_quality_profile_id = Set(None);
        } else {
            if !profiles.iter().any(|p| p.id == pid) {
                return Err(AppError::BadRequest(
                    "Selected default_quality_profile_id does not exist".to_string(),
                ));
            }
            active.default_quality_profile_id = Set(Some(pid.to_string()));
        }
    }
    if let Some(mode) = body.scan_quality_profile_mode.as_deref().map(str::trim) {
        let normalized = match mode.to_ascii_lowercase().as_str() {
            "profile" => "profile",
            "match" => "match",
            _ => "none",
        };
        active.scan_quality_profile_mode = Set(normalized.to_string());
        if normalized != "profile" {
            active.scan_quality_profile_id = Set(None);
        }
    }
    if let Some(pid) = body.scan_quality_profile_id.as_deref().map(str::trim) {
        if pid.is_empty() {
            active.scan_quality_profile_id = Set(None);
        } else {
            if !profiles.iter().any(|p| p.id == pid) {
                return Err(AppError::BadRequest(
                    "Selected scan_quality_profile_id does not exist".to_string(),
                ));
            }
            active.scan_quality_profile_id = Set(Some(pid.to_string()));
        }
    }
    if let Some(preset) = body.default_monitor_preset.as_deref() {
        active.default_monitor_preset = Set(normalize_monitor_preset(Some(preset), "all"));
    }
    if let Some(avail) = body.default_minimum_availability.as_deref() {
        active.default_minimum_availability =
            Set(normalize_min_availability(Some(avail), "released"));
    }
    if let Some(sf) = body.default_use_season_folders {
        active.default_use_season_folders = Set(sf);
    }
    if let Some(mos) = body.monitor_on_scan {
        active.monitor_on_scan = Set(mos);
    }
    if let Some(tags) = body.default_tags {
        let cleaned = normalize_tags(&tags);
        active.default_tags_json =
            Set(serde_json::to_string(&cleaned).unwrap_or_else(|_| "[]".to_string()));
    }
    if let Some(enabled) = body.enabled {
        active.enabled = Set(enabled);
    }
    active.updated_at = Set(Utc::now().fixed_offset());

    let updated = active
        .update(&state.db)
        .await
        .map_err(|e| AppError::Internal(e.into()))?;

    let rfs = root_folders::Entity::find()
        .filter(root_folders::Column::LibraryId.eq(&updated.id))
        .all(&state.db)
        .await
        .map_err(|e| AppError::Internal(e.into()))?;

    let resolved_pid = updated
        .default_quality_profile_id
        .clone()
        .filter(|pid| profiles.iter().any(|p| p.id == *pid));
    let resolved_pname = resolved_pid
        .as_ref()
        .and_then(|pid| profiles.iter().find(|p| p.id == *pid).map(|p| p.name.clone()));
    let resolved_scan_pid = updated
        .scan_quality_profile_id
        .clone()
        .filter(|pid| profiles.iter().any(|p| p.id == *pid));
    let resolved_scan_pname = resolved_scan_pid
        .as_ref()
        .and_then(|pid| profiles.iter().find(|p| p.id == *pid).map(|p| p.name.clone()));

    let lib_targets = version_targets::Entity::find()
        .filter(version_targets::Column::LibraryId.eq(&updated.id))
        .all(&state.db)
        .await
        .map_err(|e| AppError::Internal(e.into()))?;
    let item_count = lib_targets
        .iter()
        .map(|t| t.media_item_id.as_str())
        .collect::<HashSet<_>>()
        .len();
    let target_ids: Vec<String> = lib_targets.iter().map(|t| t.id.clone()).collect();
    let mut total_size_bytes: i64 = 0;
    for chunk in target_ids.chunks(500) {
        let batch_sum: i64 = media_files::Entity::find()
            .filter(media_files::Column::VersionTargetId.is_in(chunk.to_vec()))
            .all(&state.db)
            .await
            .map_err(|e| AppError::Internal(e.into()))?
            .iter()
            .map(|f| f.size_bytes)
            .sum();
        total_size_bytes += batch_sum;
    }
    let default_tags = parse_tags_json(&updated.default_tags_json);

    let mut rf_views = Vec::with_capacity(rfs.len());
    for rf in rfs {
        let health = inspect_path_async(rf.path.clone()).await;
        rf_views.push(RootFolderView {
            id: rf.id,
            path: rf.path,
            is_default: rf.is_default,
            health,
        });
    }

    invalidate_libraries_cache();
    Ok(Json(LibraryView {
        id: updated.id,
        name: updated.name,
        media_type: updated.media_type,
        default_tier: updated.default_tier,
        default_quality_profile_id: resolved_pid,
        default_quality_profile_name: resolved_pname,
        scan_quality_profile_mode: updated.scan_quality_profile_mode,
        scan_quality_profile_id: resolved_scan_pid,
        scan_quality_profile_name: resolved_scan_pname,
        default_monitor_preset: updated.default_monitor_preset,
        default_minimum_availability: updated.default_minimum_availability,
        default_use_season_folders: updated.default_use_season_folders,
        monitor_on_scan: updated.monitor_on_scan,
        default_tags,
        enabled: updated.enabled,
        item_count,
        total_size_bytes,
        root_folders: rf_views,
    }))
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
    scanner::remove_library_scan_lock(&id);
    let _ = prune_orphaned_media_items(&state.db).await;
    invalidate_libraries_cache();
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

    let path = normalize_root_path(&body.path);
    if path.is_empty() {
        return Err(AppError::BadRequest(
            "Root folder path is required".to_string(),
        ));
    }
    crate::routes::media_management::ensure_root_not_overlapping_recycle_bin(
        &state.db,
        &state.secret_key,
        &path,
    )
    .await?;
    crate::routes::media_management::ensure_root_not_overlapping_blackhole(&state.db, &path)
        .await?;

    let txn = state
        .db
        .begin()
        .await
        .map_err(|e| AppError::Internal(e.into()))?;

    let existing_folders = root_folders::Entity::find()
        .filter(root_folders::Column::LibraryId.eq(&library_id))
        .all(&txn)
        .await
        .map_err(|e| AppError::Internal(e.into()))?;
    let is_default = body.is_default || existing_folders.is_empty();
    if is_default && !existing_folders.is_empty() {
        root_folders::Entity::update_many()
            .col_expr(
                root_folders::Column::IsDefault,
                sea_orm::sea_query::Expr::value(false),
            )
            .filter(root_folders::Column::LibraryId.eq(&library_id))
            .exec(&txn)
            .await
            .map_err(|e| AppError::Internal(e.into()))?;
    }

    let rf = root_folders::ActiveModel {
        id: Set(Uuid::new_v4().to_string()),
        library_id: Set(library_id),
        path: Set(path.clone()),
        is_default: Set(is_default),
        created_at: Set(Utc::now().fixed_offset()),
    }
    .insert(&txn)
    .await
    .map_err(|e| {
        AppError::Conflict(format!("Root folder '{path}' already exists or failed: {e}"))
    })?;

    txn.commit()
        .await
        .map_err(|e| AppError::Internal(e.into()))?;

    let health = inspect_path_async(rf.path.clone()).await;
    invalidate_libraries_cache();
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

async fn update_root_folder(
    State(state): State<Arc<AppState>>,
    auth: AuthUser,
    Path((library_id, rf_id)): Path<(String, String)>,
    Json(body): Json<UpdateRootFolderRequest>,
) -> Result<Json<RootFolderView>, AppError> {
    auth.require_permission("system.settings")?;
    let Some(existing) = root_folders::Entity::find_by_id(&rf_id)
        .filter(root_folders::Column::LibraryId.eq(&library_id))
        .one(&state.db)
        .await
        .map_err(|e| AppError::Internal(e.into()))?
    else {
        return Err(AppError::NotFound);
    };

    let updated = if body.is_default == Some(true) {
        let txn = state
            .db
            .begin()
            .await
            .map_err(|e| AppError::Internal(e.into()))?;
        root_folders::Entity::update_many()
            .col_expr(
                root_folders::Column::IsDefault,
                sea_orm::sea_query::Expr::value(false),
            )
            .filter(root_folders::Column::LibraryId.eq(&library_id))
            .exec(&txn)
            .await
            .map_err(|e| AppError::Internal(e.into()))?;
        let mut active: root_folders::ActiveModel = existing.into();
        active.is_default = Set(true);
        let row = active
            .update(&txn)
            .await
            .map_err(|e| AppError::Internal(e.into()))?;
        txn.commit()
            .await
            .map_err(|e| AppError::Internal(e.into()))?;
        row
    } else {
        existing
    };

    let health = inspect_path_async(updated.path.clone()).await;
    invalidate_libraries_cache();
    Ok(Json(RootFolderView {
        id: updated.id,
        path: updated.path,
        is_default: updated.is_default,
        health,
    }))
}

async fn delete_root_folder(
    State(state): State<Arc<AppState>>,
    auth: AuthUser,
    Path((library_id, rf_id)): Path<(String, String)>,
) -> Result<StatusCode, AppError> {
    auth.require_permission("system.settings")?;
    let Some(existing) = root_folders::Entity::find_by_id(&rf_id)
        .filter(root_folders::Column::LibraryId.eq(&library_id))
        .one(&state.db)
        .await
        .map_err(|e| AppError::Internal(e.into()))?
    else {
        return Err(AppError::NotFound);
    };
    let was_default = existing.is_default;

    root_folders::Entity::delete_many()
        .filter(root_folders::Column::Id.eq(&rf_id))
        .filter(root_folders::Column::LibraryId.eq(&library_id))
        .exec(&state.db)
        .await
        .map_err(|e| AppError::Internal(e.into()))?;

    if was_default
        && let Some(next_default) = root_folders::Entity::find()
            .filter(root_folders::Column::LibraryId.eq(&library_id))
            .order_by_asc(root_folders::Column::CreatedAt)
            .one(&state.db)
            .await
            .map_err(|e| AppError::Internal(e.into()))?
    {
        let mut active: root_folders::ActiveModel = next_default.into();
        active.is_default = Set(true);
        let _ = active.update(&state.db).await;
    }

    let _ = prune_orphaned_media_items(&state.db).await;
    invalidate_libraries_cache();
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

    if query.background
        && let Some(existing_job_id) = state.scan_jobs.active_job_for_library(&lib.id).await
    {
        return Ok((
            StatusCode::ACCEPTED,
            Json(serde_json::json!({
                "job_id": existing_job_id,
                "status": "running",
                "deduplicated": true
            })),
        )
            .into_response());
    }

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

    let monitor_new = query.monitor_new.unwrap_or(lib.monitor_on_scan);

    if query.background {
        let state_bg = state.clone();
        let job_bg = job_id.clone();
        let lib_id_guard = lib.id.clone();
        let lib_name_guard = lib.name.clone();
        let handle = tokio::spawn(async move {
            match scanner::scan_library(
                &state_bg.db,
                &state_bg.secret_key,
                &state_bg.http_client,
                &lib,
                Some(&progress),
                monitor_new,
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
                    tracing::error!(library = %lib.name, error = %msg, "background library scan failed");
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
        let state_mon = state.clone();
        let job_mon = job_id.clone();
        tokio::spawn(async move {
            if let Err(join_err) = handle.await {
                let msg = format!("Background scan task terminated unexpectedly: {join_err}");
                tracing::error!(library = %lib_name_guard, error = %msg, "background library scan panicked");
                state_mon.scan_jobs.fail(&job_mon, msg.clone()).await;
                state_mon.events.publish(AppEvent::ScanFailed {
                    job_id: job_mon,
                    library_id: Some(lib_id_guard),
                    library_name: lib_name_guard,
                    error: msg,
                });
            }
        });

        return Ok((
            StatusCode::ACCEPTED,
            Json(serde_json::json!({ "job_id": job_id, "status": "running" })),
        )
            .into_response());
    }

    let summary = match scanner::scan_library(
        &state.db,
        &state.secret_key,
        &state.http_client,
        &lib,
        Some(&progress),
        monitor_new,
    )
    .await
    {
        Ok(s) => s,
        Err(err) => {
            let msg = err.to_string();
            state.scan_jobs.fail(&job_id, msg.clone()).await;
            state.events.publish(AppEvent::ScanFailed {
                job_id,
                library_id: Some(lib.id),
                library_name: lib.name,
                error: msg,
            });
            return Err(AppError::Internal(err));
        }
    };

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

    if query.background
        && let Some(existing_job_id) = state.scan_jobs.active_job_for_all().await
    {
        return Ok((
            StatusCode::ACCEPTED,
            Json(serde_json::json!({
                "job_id": existing_job_id,
                "status": "running",
                "deduplicated": true
            })),
        )
            .into_response());
    }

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
        let monitor_override = query.monitor_new;
        let handle = tokio::spawn(async move {
            let mut total = ScanSummary::default();
            let mut errors: Vec<String> = Vec::new();
            for lib in libs {
                let monitor_new = monitor_override.unwrap_or(lib.monitor_on_scan);
                match scanner::scan_library(
                    &state_bg.db,
                    &state_bg.secret_key,
                    &state_bg.http_client,
                    &lib,
                    Some(&progress),
                    monitor_new,
                )
                .await
                {
                    Ok(s) => {
                        total.libraries_scanned += s.libraries_scanned;
                        total.items_discovered += s.items_discovered;
                        total.files_indexed += s.files_indexed;
                        total.files_pruned += s.files_pruned;
                        total.tmdb_enriched += s.tmdb_enriched;
                        total.unmatched_count += s.unmatched_count;
                    }
                    Err(err) => {
                        tracing::error!(library = %lib.name, error = %err, "library scan failed during scan-all");
                        errors.push(format!("{}: {err}", lib.name));
                    }
                }
            }
            if errors.is_empty() {
                state_bg.scan_jobs.complete(&job_bg, total.clone()).await;
                state_bg.events.publish(AppEvent::ScanCompleted {
                    job_id: job_bg,
                    library_id: None,
                    library_name: "All Libraries".to_string(),
                    summary: total,
                });
            } else {
                let msg = errors.join("; ");
                tracing::error!(error = %msg, "background scan-all failed");
                state_bg.scan_jobs.fail(&job_bg, msg.clone()).await;
                state_bg.events.publish(AppEvent::ScanFailed {
                    job_id: job_bg,
                    library_id: None,
                    library_name: "All Libraries".to_string(),
                    error: msg,
                });
            }
        });
        let state_mon = state.clone();
        let job_mon = job_id.clone();
        tokio::spawn(async move {
            if let Err(join_err) = handle.await {
                let msg = format!("Background scan-all task terminated unexpectedly: {join_err}");
                tracing::error!(error = %msg, "background scan-all panicked");
                state_mon.scan_jobs.fail(&job_mon, msg.clone()).await;
                state_mon.events.publish(AppEvent::ScanFailed {
                    job_id: job_mon,
                    library_id: None,
                    library_name: "All Libraries".to_string(),
                    error: msg,
                });
            }
        });

        return Ok((
            StatusCode::ACCEPTED,
            Json(serde_json::json!({ "job_id": job_id, "status": "running" })),
        )
            .into_response());
    }

    let mut total = ScanSummary::default();
    let mut errors: Vec<String> = Vec::new();
    for lib in libs {
        let monitor_new = query.monitor_new.unwrap_or(lib.monitor_on_scan);
        match scanner::scan_library(
            &state.db,
            &state.secret_key,
            &state.http_client,
            &lib,
            Some(&progress),
            monitor_new,
        )
        .await
        {
            Ok(s) => {
                total.libraries_scanned += s.libraries_scanned;
                total.items_discovered += s.items_discovered;
                total.files_indexed += s.files_indexed;
                total.files_pruned += s.files_pruned;
                total.tmdb_enriched += s.tmdb_enriched;
                total.unmatched_count += s.unmatched_count;
            }
            Err(err) => {
                tracing::error!(library = %lib.name, error = %err, "library scan failed during scan-all");
                errors.push(format!("{}: {err}", lib.name));
            }
        }
    }

    if !errors.is_empty() {
        let msg = errors.join("; ");
        state.scan_jobs.fail(&job_id, msg.clone()).await;
        state.events.publish(AppEvent::ScanFailed {
            job_id,
            library_id: None,
            library_name: "All Libraries".to_string(),
            error: msg.clone(),
        });
        return Err(AppError::Internal(anyhow::anyhow!(msg)));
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

async fn build_metadata_settings_view(state: &AppState) -> Result<MetadataSettingsView, AppError> {
    let (key, source) = tmdb::load_api_key_with_source(&state.db, &state.secret_key)
        .await
        .map_err(AppError::Internal)?;
    let prefs = tmdb::load_preferences(&state.db, &state.secret_key)
        .await
        .map_err(AppError::Internal)?;
    let custom_base = tmdb::load_custom_base_url(&state.db, &state.secret_key)
        .await
        .unwrap_or_default();
    let tvmaze_enabled = crate::library::tvmaze::load_enabled(&state.db, &state.secret_key).await;
    let tvdb_key = crate::library::tvdb::load_api_key(&state.db, &state.secret_key)
        .await
        .map_err(AppError::Internal)?;
    let tvdb_pin = crate::library::tvdb::load_pin(&state.db, &state.secret_key)
        .await
        .map_err(AppError::Internal)?;
    let tvdb_custom_base = crate::library::tvdb::load_custom_base_url(&state.db, &state.secret_key)
        .await
        .unwrap_or_default();

    Ok(MetadataSettingsView {
        tmdb_configured: key.is_some(),
        tmdb_key_source: source,
        tmdb_language: prefs.language,
        tmdb_region: prefs.region,
        tmdb_include_adult: prefs.include_adult,
        tmdb_base_url: custom_base,
        tvmaze_enabled,
        tvdb_configured: tvdb_key.is_some(),
        tvdb_pin_configured: tvdb_pin.is_some(),
        tvdb_base_url: tvdb_custom_base,
    })
}

async fn get_metadata_settings(
    State(state): State<Arc<AppState>>,
    auth: AuthUser,
) -> Result<Json<MetadataSettingsView>, AppError> {
    auth.require_permission("system.settings")?;
    Ok(Json(build_metadata_settings_view(&state).await?))
}

async fn save_metadata_settings(
    State(state): State<Arc<AppState>>,
    auth: AuthUser,
    Json(body): Json<SaveMetadataSettingsRequest>,
) -> Result<Json<MetadataSettingsView>, AppError> {
    auth.require_permission("system.settings")?;
    if let Some(ref key) = body.tmdb_api_key {
        tmdb::save_api_key(&state.db, &state.secret_key, key)
            .await
            .map_err(AppError::Internal)?;
    }
    if let Some(ref base_url) = body.tmdb_base_url {
        tmdb::save_base_url(&state.db, &state.secret_key, base_url)
            .await
            .map_err(|e| AppError::BadRequest(e.to_string()))?;
    }
    tmdb::save_preferences(
        &state.db,
        &state.secret_key,
        body.tmdb_language.as_deref(),
        body.tmdb_region.as_deref(),
        body.tmdb_include_adult,
    )
    .await
    .map_err(AppError::Internal)?;
    if let Some(tvmaze_enabled) = body.tvmaze_enabled {
        crate::library::tvmaze::save_enabled(&state.db, &state.secret_key, tvmaze_enabled)
            .await
            .map_err(AppError::Internal)?;
    }
    if let Some(ref tvdb_key) = body.tvdb_api_key {
        crate::library::tvdb::save_api_key(&state.db, &state.secret_key, tvdb_key)
            .await
            .map_err(AppError::Internal)?;
    }
    if let Some(ref tvdb_pin) = body.tvdb_pin {
        crate::library::tvdb::save_pin(&state.db, &state.secret_key, tvdb_pin)
            .await
            .map_err(AppError::Internal)?;
    }
    if let Some(ref tvdb_base) = body.tvdb_base_url {
        crate::library::tvdb::save_base_url(&state.db, &state.secret_key, tvdb_base)
            .await
            .map_err(|e| AppError::BadRequest(e.to_string()))?;
    }

    crate::auth::audit::record_audit(
        &state.db,
        crate::auth::audit::AuditEvent {
            user_id: Some(&auth.user.id),
            event_type: "settings.metadata.updated",
            provider: Some("metadata"),
            ip_address: None,
            user_agent: None,
            details: None,
        },
    )
    .await;

    Ok(Json(build_metadata_settings_view(&state).await?))
}

async fn test_tmdb_key(
    State(state): State<Arc<AppState>>,
    auth: AuthUser,
    Json(body): Json<TestTmdbRequest>,
) -> Result<Json<tmdb::TmdbTestOutcome>, AppError> {
    auth.require_permission("system.settings")?;
    let stored_base = tmdb::load_base_url(&state.db, &state.secret_key).await;
    let base = match body
        .base_url
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        Some(custom) => custom.to_string(),
        None => stored_base.clone(),
    };
    let key = if !body.api_key.trim().is_empty() {
        body.api_key.trim().to_string()
    } else {
        if !crate::http_client::same_url_origin(&base, &stored_base) {
            return Err(AppError::BadRequest(
                "Provide a TMDB API key explicitly when testing a different base URL".to_string(),
            ));
        }
        tmdb::load_api_key(&state.db, &state.secret_key)
            .await
            .map_err(AppError::Internal)?
            .ok_or_else(|| AppError::BadRequest("TMDB API key is not configured".to_string()))?
    };
    let outcome = tmdb::test_api_key(&state.http_client, &base, &key)
        .await
        .map_err(|e| AppError::BadRequest(e.to_string()))?;
    Ok(Json(outcome))
}

async fn test_tvmaze(
    State(state): State<Arc<AppState>>,
    auth: AuthUser,
) -> Result<Json<serde_json::Value>, AppError> {
    auth.require_permission("system.settings")?;
    let latency_ms = crate::library::tvmaze::test_connection(&state.http_client, None)
        .await
        .map_err(|e| AppError::BadRequest(e.to_string()))?;
    Ok(Json(serde_json::json!({
        "ok": true,
        "latency_ms": latency_ms
    })))
}

async fn test_tvdb_key(
    State(state): State<Arc<AppState>>,
    auth: AuthUser,
    Json(body): Json<TestTvdbRequest>,
) -> Result<Json<crate::library::tvdb::TvdbTestOutcome>, AppError> {
    auth.require_permission("system.settings")?;
    let key = if !body.api_key.trim().is_empty() {
        body.api_key.trim().to_string()
    } else {
        crate::library::tvdb::load_api_key(&state.db, &state.secret_key)
            .await
            .map_err(AppError::Internal)?
            .ok_or_else(|| AppError::BadRequest("TVDB API key is not configured".to_string()))?
    };
    let pin = match body.pin.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        Some(p) => Some(p.to_string()),
        None => crate::library::tvdb::load_pin(&state.db, &state.secret_key)
            .await
            .map_err(AppError::Internal)?,
    };
    let base = match body
        .base_url
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        Some(custom) => custom.to_string(),
        None => crate::library::tvdb::load_base_url(&state.db, &state.secret_key).await,
    };
    let outcome = crate::library::tvdb::test_connection(
        &state.http_client,
        &base,
        &key,
        pin.as_deref(),
    )
    .await
    .map_err(|e| AppError::BadRequest(e.to_string()))?;
    Ok(Json(outcome))
}

/// Parses a TMDB ID from a search query.
/// Returns `(tmdb_id, is_explicit)` where `is_explicit` is true for prefixed/URL inputs
/// (`tmdb:101`, `tmdb#101`, `#101`, `https://www.themoviedb.org/movie/101-leon`) and false
/// for a bare positive integer (`101`, `1917`) so numeric movie titles still get text results.
fn parse_tmdb_id_query(raw: &str) -> Option<(i32, bool)> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }

    // Bare positive integer (e.g. "101" or "1917")
    if trimmed.chars().all(|c| c.is_ascii_digit()) {
        return trimmed.parse::<i32>().ok().filter(|&id| id > 0).map(|id| (id, false));
    }

    // Leading "#101"
    if let Some(rest) = trimmed.strip_prefix('#') {
        let rest = rest.trim();
        if !rest.is_empty() && rest.chars().all(|c| c.is_ascii_digit()) {
            return rest.parse::<i32>().ok().filter(|&id| id > 0).map(|id| (id, true));
        }
    }

    // "tmdb:101", "tmdb#101", "tmdb #101", "tmdb 101", "tmdb-101"
    let lower = trimmed.to_ascii_lowercase();
    if let Some(rest) = lower.strip_prefix("tmdb") {
        let rest = rest.trim_start_matches(|c: char| c.is_ascii_whitespace() || matches!(c, ':' | '#' | '-'));
        if !rest.is_empty() && rest.chars().all(|c| c.is_ascii_digit()) {
            return rest.parse::<i32>().ok().filter(|&id| id > 0).map(|id| (id, true));
        }
    }

    // TMDB URL: "https://www.themoviedb.org/movie/101-leon-the-professional" or "/tv/1396"
    if let Some(domain_idx) = lower.find("themoviedb.org/") {
        let after = &lower[domain_idx + "themoviedb.org/".len()..];
        let seg = after
            .strip_prefix("movie/")
            .or_else(|| after.strip_prefix("tv/"));
        if let Some(rest) = seg {
            let digits: String = rest.chars().take_while(|c| c.is_ascii_digit()).collect();
            if !digits.is_empty() {
                return digits.parse::<i32>().ok().filter(|&id| id > 0).map(|id| (id, true));
            }
        }
    }

    None
}

async fn lookup_tmdb_result_by_id(
    http: &crate::http_client::HttpClientFactory,
    base: &str,
    api_key: &str,
    mt: MediaType,
    tmdb_id: i32,
    prefs: &tmdb::TmdbPreferences,
) -> Option<tmdb::TmdbSearchResult> {
    match mt {
        MediaType::Movies => tmdb::movie_details_with_prefs(http, base, api_key, tmdb_id, prefs)
            .await
            .ok()
            .map(|d| tmdb::TmdbSearchResult {
                tmdb_id: d.tmdb_id,
                title: d.title,
                year: d.year,
                overview: d.overview,
                poster_url: d.poster_url,
                backdrop_url: d.backdrop_url,
                vote_average: None,
            }),
        _ => tmdb::tv_details_with_prefs(http, base, api_key, tmdb_id, prefs)
            .await
            .ok()
            .map(|d| tmdb::TmdbSearchResult {
                tmdb_id: d.tmdb_id,
                title: d.title,
                year: d.year,
                overview: d.overview,
                poster_url: d.poster_url,
                backdrop_url: d.backdrop_url,
                vote_average: None,
            }),
    }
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
            "TMDB API key is not configured. Add one in Settings → Metadata Providers.".to_string(),
        ));
    };

    let q = query.q.trim();
    if q.is_empty() {
        return Ok(Json(Vec::new()));
    }

    let base = tmdb::load_base_url(&state.db, &state.secret_key).await;
    let prefs = tmdb::load_preferences(&state.db, &state.secret_key)
        .await
        .unwrap_or_default();
    let mt = MediaType::parse(&query.media_type).unwrap_or(MediaType::Movies);

    if let Some((tmdb_id, is_explicit)) = parse_tmdb_id_query(q) {
        let exact =
            lookup_tmdb_result_by_id(&state.http_client, &base, &api_key, mt, tmdb_id, &prefs)
                .await;
        if is_explicit {
            return Ok(Json(exact.into_iter().collect()));
        }

        // Bare numeric query (e.g. "101" or "1917"): surface exact TMDB ID first,
        // and still include text-search hits in case the user is searching for a numeric title.
        let text_results = match mt {
            MediaType::Movies => tmdb::search_movie_with_prefs(
                &state.http_client,
                &base,
                &api_key,
                q,
                query.year,
                &prefs,
            )
            .await
            .unwrap_or_default(),
            _ => tmdb::search_tv_with_prefs(
                &state.http_client,
                &base,
                &api_key,
                q,
                query.year,
                &prefs,
            )
            .await
            .unwrap_or_default(),
        };

        let mut combined = Vec::with_capacity(text_results.len() + usize::from(exact.is_some()));
        if let Some(hit) = exact {
            let exact_id = hit.tmdb_id;
            combined.push(hit);
            combined.extend(text_results.into_iter().filter(|r| r.tmdb_id != exact_id));
        } else {
            combined = text_results;
        }
        return Ok(Json(combined));
    }

    let results = match mt {
        MediaType::Movies => {
            tmdb::search_movie_with_prefs(&state.http_client, &base, &api_key, q, query.year, &prefs)
                .await
                .map_err(|e| AppError::ServiceUnavailable(e.to_string()))?
        }
        _ => tmdb::search_tv_with_prefs(&state.http_client, &base, &api_key, q, query.year, &prefs)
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

    let q_lower = q.to_lowercase();
    let escaped_q = q_lower
        .replace('\\', "\\\\")
        .replace('%', "\\%")
        .replace('_', "\\_");
    let like_pattern = format!("%{escaped_q}%");

    let mut local_q = media_items::Entity::find()
        .filter(
            sea_orm::sea_query::Expr::expr(sea_orm::sea_query::Func::lower(
                sea_orm::sea_query::Expr::col(media_items::Column::Title),
            ))
            .like(like_pattern),
        )
        .order_by_asc(media_items::Column::SortTitle)
        .limit(limit as u64);
    if let Some(ref mt) = media_filter {
        local_q = local_q.filter(media_items::Column::MediaType.eq(mt.as_str()));
    }
    let matched_items = local_q
        .all(&state.db)
        .await
        .map_err(|e| AppError::Internal(e.into()))?;

    let mut library_views = Vec::with_capacity(matched_items.len());
    for item in matched_items {
        library_views.push(build_media_item_view(&state, item, false).await?);
    }

    // Build lightweight TMDB -> local item lookup only when TMDB discovery is active.
    let mut tmdb_to_local: HashMap<(&'static str, i32), String> = HashMap::new();
    if tmdb_configured {
        let tmdb_rows: Vec<(String, String, Option<i32>)> = media_items::Entity::find()
            .select_only()
            .column(media_items::Column::Id)
            .column(media_items::Column::MediaType)
            .column(media_items::Column::TmdbId)
            .filter(media_items::Column::TmdbId.is_not_null())
            .into_tuple()
            .all(&state.db)
            .await
            .map_err(|e| AppError::Internal(e.into()))?;
        for (id, media_type, tmdb_id) in tmdb_rows {
            if let Some(tid) = tmdb_id {
                let key_type = if media_type == "movies" {
                    "movies"
                } else {
                    "tv"
                };
                tmdb_to_local.entry((key_type, tid)).or_insert(id);
            }
        }
    }

    let mut discover = Vec::new();
    let mut tmdb_error = None;

    if let Some(key) = api_key {
        let base = tmdb::load_base_url(&state.db, &state.secret_key).await;
        let prefs = tmdb::load_preferences(&state.db, &state.secret_key)
            .await
            .unwrap_or_default();
        let tmdb_res: anyhow::Result<Vec<tmdb::TmdbMultiSearchResult>> =
            match media_filter.as_deref() {
                Some("movies") => tmdb::search_movie_with_prefs(
                    &state.http_client,
                    &base,
                    &key,
                    &q,
                    None,
                    &prefs,
                )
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
                    tmdb::search_tv_with_prefs(&state.http_client, &base, &key, &q, None, &prefs)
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
                _ => {
                    tmdb::search_multi_with_prefs(&state.http_client, &base, &key, &q, &prefs).await
                }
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

async fn resolve_target_root_folder(
    db: &sea_orm::DatabaseConnection,
    lib: &libraries::Model,
    requested_rf_id: Option<&str>,
) -> Result<root_folders::Model, AppError> {
    let rfs = root_folders::Entity::find()
        .filter(root_folders::Column::LibraryId.eq(&lib.id))
        .all(db)
        .await
        .map_err(|e| AppError::Internal(e.into()))?;

    if let Some(rf_id) = requested_rf_id.map(str::trim).filter(|s| !s.is_empty()) {
        return rfs.into_iter().find(|r| r.id == rf_id).ok_or_else(|| {
            AppError::BadRequest(format!(
                "Root folder '{rf_id}' was not found in library '{}'",
                lib.name
            ))
        });
    }

    rfs.iter()
        .find(|r| r.is_default)
        .cloned()
        .or_else(|| rfs.into_iter().next())
        .ok_or_else(|| {
            AppError::BadRequest(format!(
                "Library '{}' has no root folder configured. Add a root folder in Settings → Libraries first.",
                lib.name
            ))
        })
}

fn normalized_edition_key(edition: Option<&str>) -> String {
    edition
        .map(str::trim)
        .unwrap_or("")
        .to_ascii_lowercase()
}

async fn create_version_target_for_item(
    state: &AppState,
    item: &media_items::Model,
    input: &AddVersionTargetInput,
) -> Result<(version_targets::Model, bool), AppError> {
    let Some(lib) = libraries::Entity::find_by_id(&input.library_id)
        .one(&state.db)
        .await
        .map_err(|e| AppError::Internal(e.into()))?
    else {
        return Err(AppError::BadRequest(format!(
            "Target library '{}' was not found",
            input.library_id
        )));
    };

    if !lib.enabled {
        return Err(AppError::BadRequest(format!(
            "Library '{}' is currently disabled",
            lib.name
        )));
    }

    if lib.media_type != item.media_type {
        return Err(AppError::BadRequest(format!(
            "Library '{}' is for '{}', not '{}'",
            lib.name, lib.media_type, item.media_type
        )));
    }

    let rf = resolve_target_root_folder(&state.db, &lib, input.root_folder_id.as_deref()).await?;

    if let Some(explicit_pid) = input
        .quality_profile_id
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        let exists = quality_profiles::Entity::find_by_id(explicit_pid)
            .one(&state.db)
            .await
            .map_err(|e| AppError::Internal(e.into()))?;
        if exists.is_none() {
            return Err(AppError::BadRequest(format!(
                "Quality profile '{explicit_pid}' does not exist"
            )));
        }
    }

    let quality_profile_id = resolve_quality_profile_id(
        &state.db,
        input.quality_profile_id.as_deref(),
        &lib,
    )
    .await
    .map_err(AppError::Internal)?;

    let edition = input
        .edition
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string);

    // Check for duplicate target: same (media_item, library, root_folder, quality_profile, edition)
    let existing_targets = version_targets::Entity::find()
        .filter(version_targets::Column::MediaItemId.eq(&item.id))
        .filter(version_targets::Column::LibraryId.eq(&lib.id))
        .all(&state.db)
        .await
        .map_err(|e| AppError::Internal(e.into()))?;

    let edition_key = normalized_edition_key(edition.as_deref());
    if let Some(dup) = existing_targets.into_iter().find(|t| {
        t.root_folder_id == rf.id
            && t.quality_profile_id == quality_profile_id
            && normalized_edition_key(t.edition.as_deref()) == edition_key
    }) {
        return Ok((dup, false));
    }

    let profile_name = match quality_profile_id.as_deref() {
        Some(pid) => quality_profiles::Entity::find_by_id(pid)
            .one(&state.db)
            .await
            .ok()
            .flatten()
            .map(|p| p.name),
        None => None,
    };

    let label = input
        .label
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .unwrap_or_else(|| derive_version_label(profile_name.as_deref(), None, &lib.name));

    let folder_path = render_target_folder_path(
        &state.db,
        &state.secret_key,
        &rf.path,
        item,
        edition.as_deref(),
    )
    .await;

    let monitored = input.monitored.unwrap_or(true);
    let monitor_preset = normalize_monitor_preset(
        input.monitor_preset.as_deref(),
        &lib.default_monitor_preset,
    );
    let min_avail = input
        .minimum_availability
        .as_deref()
        .map(|v| normalize_min_availability(Some(v), &lib.default_minimum_availability));
    let mut merged_tags = parse_tags_json(&lib.default_tags_json);
    merged_tags.extend(input.tags.iter().cloned());
    let tags = normalize_tags(&merged_tags);
    let tags_json = serde_json::to_string(&tags).unwrap_or_else(|_| "[]".to_string());
    let now = Utc::now().fixed_offset();

    let created = version_targets::ActiveModel {
        id: Set(Uuid::new_v4().to_string()),
        media_item_id: Set(item.id.clone()),
        library_id: Set(lib.id),
        root_folder_id: Set(rf.id),
        label: Set(label),
        folder_path: Set(folder_path),
        quality_profile_id: Set(quality_profile_id),
        monitored: Set(monitored),
        monitor_preset: Set(monitor_preset.clone()),
        edition: Set(edition),
        minimum_availability: Set(min_avail),
        tags_json: Set(tags_json),
        cutoff_met: Set(None),
        created_at: Set(now),
        updated_at: Set(now),
    }
    .insert(&state.db)
    .await
    .map_err(|e| AppError::Internal(e.into()))?;

    if item.media_type != "movies"
        && let Err(err) =
            apply_monitor_preset_to_target(&state.db, &item.id, &created.id, &monitor_preset).await
    {
        tracing::warn!(
            media_item_id = %item.id,
            version_target_id = %created.id,
            error = %err,
            "failed to apply monitor preset on version target creation"
        );
    }

    if let Ok(mm_cfg) = load_media_management_config(&state.db, &state.secret_key).await
        && mm_cfg.create_empty_folders
    {
        let target_dir = std::path::PathBuf::from(&created.folder_path);
        let _ = tokio::task::spawn_blocking(move || {
            if let Err(err) = std::fs::create_dir_all(&target_dir) {
                tracing::warn!(path = %target_dir.display(), error = %err, "failed to create empty media folder");
            } else {
                crate::library::importer::apply_permissions(&target_dir, &mm_cfg, true);
            }
        })
        .await;
    }

    Ok((created, true))
}

async fn add_media_item(
    State(state): State<Arc<AppState>>,
    auth: AuthUser,
    Json(body): Json<AddMediaItemRequest>,
) -> Result<(StatusCode, Json<MediaItemView>), AppError> {
    auth.require_permission("library.manage")?;
    if body.search_on_add {
        auth.require_permission("queue.manage")?;
    }
    if body.tmdb_id <= 0 {
        return Err(AppError::BadRequest(
            "tmdb_id must be a positive integer".to_string(),
        ));
    }
    let media_type = MediaType::parse(&body.media_type)
        .filter(|m| m.is_video())
        .ok_or_else(|| AppError::BadRequest("media_type must be movies, tv, or anime".to_string()))?;

    // Check Import Exclusion list before adding a new title, but defer deletion until
    // all validations and TMDB lookup succeed.
    let exclusion_to_remove: Option<String> = if let Some(excl) = import_exclusions::Entity::find()
        .filter(import_exclusions::Column::MediaType.eq(media_type.as_str()))
        .filter(import_exclusions::Column::TmdbId.eq(body.tmdb_id))
        .one(&state.db)
        .await
        .map_err(|e| AppError::Internal(e.into()))?
    {
        if body.ignore_exclusion {
            Some(excl.id)
        } else {
            return Err(AppError::Conflict(format!(
                "'{}' (TMDB #{}) is on your Import Exclusion list. Remove it in Settings → Media Management → Import Exclusions before re-adding.",
                excl.title, excl.tmdb_id
            )));
        }
    } else {
        None
    };

    let target_inputs: Vec<AddVersionTargetInput> = if !body.targets.is_empty() {
        body.targets.clone()
    } else {
        body.library_ids
            .iter()
            .map(|lib_id| AddVersionTargetInput {
                library_id: lib_id.clone(),
                root_folder_id: None,
                quality_profile_id: None,
                label: None,
                monitored: Some(true),
                monitor_preset: None,
                edition: None,
                minimum_availability: None,
                tags: Vec::new(),
            })
            .collect()
    };

    if target_inputs.is_empty() {
        return Err(AppError::BadRequest(
            "Select at least one target library to add this title.".to_string(),
        ));
    }

    // Validate libraries, root folders, and explicit quality profiles BEFORE calling TMDB
    // or mutating the database.
    let mut first_lib: Option<libraries::Model> = None;
    for t in &target_inputs {
        let Some(lib) = libraries::Entity::find_by_id(&t.library_id)
            .one(&state.db)
            .await
            .map_err(|e| AppError::Internal(e.into()))?
        else {
            return Err(AppError::BadRequest(format!(
                "Library '{}' not found",
                t.library_id
            )));
        };
        if !lib.enabled {
            return Err(AppError::BadRequest(format!(
                "Library '{}' is currently disabled",
                lib.name
            )));
        }
        if lib.media_type != media_type.as_str() {
            return Err(AppError::BadRequest(format!(
                "Library '{}' is configured for '{}', not '{}'",
                lib.name,
                lib.media_type,
                media_type.as_str()
            )));
        }
        let _ = resolve_target_root_folder(&state.db, &lib, t.root_folder_id.as_deref()).await?;
        if let Some(explicit_pid) = t
            .quality_profile_id
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            let exists = quality_profiles::Entity::find_by_id(explicit_pid)
                .one(&state.db)
                .await
                .map_err(|e| AppError::Internal(e.into()))?;
            if exists.is_none() {
                return Err(AppError::BadRequest(format!(
                    "Quality profile '{explicit_pid}' does not exist"
                )));
            }
        }
        if first_lib.is_none() {
            first_lib = Some(lib);
        }
    }

    let Some(api_key) = tmdb::load_api_key(&state.db, &state.secret_key)
        .await
        .map_err(AppError::Internal)?
    else {
        return Err(AppError::BadRequest(
            "TMDB API key is required to add titles. Configure one in Settings → Metadata Providers."
                .to_string(),
        ));
    };
    let tmdb_base = tmdb::load_base_url(&state.db, &state.secret_key).await;
    let tmdb_prefs = tmdb::load_preferences(&state.db, &state.secret_key)
        .await
        .unwrap_or_default();

    let type_str = media_type.as_str();
    let now = Utc::now().fixed_offset();
    let default_min_avail = first_lib
        .as_ref()
        .map(|l| l.default_minimum_availability.as_str())
        .unwrap_or("released");
    let min_avail = normalize_min_availability(body.minimum_availability.as_deref(), default_min_avail);
    let series_type = normalize_series_type(body.series_type.as_deref(), media_type);
    let use_season_folders = body.use_season_folders.unwrap_or_else(|| {
        first_lib
            .as_ref()
            .map(|l| l.default_use_season_folders)
            .unwrap_or(true)
    });
    let mut merged_item_tags = first_lib
        .as_ref()
        .map(|l| parse_tags_json(&l.default_tags_json))
        .unwrap_or_default();
    merged_item_tags.extend(body.tags.iter().cloned());
    let tags = normalize_tags(&merged_item_tags);
    let tags_json = serde_json::to_string(&tags).unwrap_or_else(|_| "[]".to_string());

    // Reuse existing unified media_item if already present.
    let (item_id, newly_created_item) = match media_items::Entity::find()
        .filter(media_items::Column::MediaType.eq(type_str))
        .filter(media_items::Column::TmdbId.eq(body.tmdb_id))
        .one(&state.db)
        .await
        .map_err(|e| AppError::Internal(e.into()))?
    {
        Some(existing) => {
            let id = existing.id.clone();
            if !tags.is_empty()
                || body.minimum_availability.is_some()
                || body.series_type.is_some()
                || body.use_season_folders.is_some()
            {
                let mut combined_tags = parse_tags_json(&existing.tags_json);
                combined_tags.extend(tags.iter().cloned());
                let combined_tags_json = serde_json::to_string(&normalize_tags(&combined_tags))
                    .unwrap_or_else(|_| "[]".to_string());

                let mut active: media_items::ActiveModel = existing.into();
                if body.minimum_availability.is_some() {
                    active.minimum_availability = Set(min_avail.clone());
                }
                if body.series_type.is_some() {
                    active.series_type = Set(series_type.clone());
                }
                if let Some(sf) = body.use_season_folders {
                    active.use_season_folders = Set(sf);
                }
                if !tags.is_empty() {
                    active.tags_json = Set(combined_tags_json);
                }
                active.updated_at = Set(now);
                active
                    .update(&state.db)
                    .await
                    .map_err(|e| AppError::Internal(e.into()))?;
            }
            (id, false)
        }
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
                original_language: Set(None),
                in_cinemas_date: Set(None),
                digital_release_date: Set(None),
                physical_release_date: Set(None),
                minimum_availability: Set(min_avail),
                collection_tmdb_id: Set(None),
                collection_name: Set(None),
                series_type: Set(series_type),
                use_season_folders: Set(use_season_folders),
                broadcast_type: Set(None),
                network_name: Set(None),
                tvmaze_id: Set(None),
                anilist_id: Set(None),
                anidb_id: Set(None),
                mal_id: Set(None),
                episode_ordering: Set(crate::library::anime::ORDERING_TMDB_AIRED.to_string()),
                tmdb_episode_group_id: Set(None),
                aliases_json: Set("[]".to_string()),
                tags_json: Set(tags_json),
                last_metadata_sync_at: Set(None),
                created_at: Set(now),
                updated_at: Set(now),
            }
            .insert(&state.db)
            .await
            .map_err(|e| AppError::Internal(e.into()))?;
            (id, true)
        }
    };

    // Fast inline metadata enrichment (1 TMDB call; never hits the 30s timeout).
    // If TMDB fails for a newly inserted placeholder row, delete the placeholder so we never
    // leave an orphaned `"TMDB #..."` row behind.
    let enrich_res: Result<Vec<(String, i32)>, AppError> = match media_type {
        MediaType::Movies => scanner::enrich_movie_details_with_prefs(
            &state.db,
            &state.http_client,
            &tmdb_base,
            &api_key,
            &item_id,
            body.tmdb_id,
            &tmdb_prefs,
        )
        .await
        .map(|()| Vec::new())
        .map_err(|e| AppError::ServiceUnavailable(format!("TMDB movie lookup failed: {e}"))),
        _ => scanner::enrich_tv_details_summary_with_prefs(
            &state.db,
            &state.http_client,
            &tmdb_base,
            &api_key,
            &item_id,
            body.tmdb_id,
            &tmdb_prefs,
        )
        .await
        .map_err(|e| AppError::ServiceUnavailable(format!("TMDB TV lookup failed: {e}"))),
    };

    let tv_seasons_to_enrich = match enrich_res {
        Ok(seasons) => seasons,
        Err(err) => {
            if newly_created_item {
                let _ = media_items::Entity::delete_by_id(&item_id)
                    .exec(&state.db)
                    .await;
            }
            return Err(err);
        }
    };

    // Now that all validations and TMDB lookup succeeded, remove the bypassed exclusion if any.
    if let Some(excl_id) = exclusion_to_remove {
        let _ = import_exclusions::Entity::delete_by_id(&excl_id)
            .exec(&state.db)
            .await;
    }

    let item = media_items::Entity::find_by_id(&item_id)
        .one(&state.db)
        .await
        .map_err(|e| AppError::Internal(e.into()))?
        .ok_or(AppError::NotFound)?;

    let mut newly_created_target_ids: HashSet<String> = HashSet::new();
    let mut created_targets = Vec::with_capacity(target_inputs.len());
    for target_in in &target_inputs {
        let (vt, was_created) = create_version_target_for_item(&state, &item, target_in).await?;
        if was_created {
            newly_created_target_ids.insert(vt.id.clone());
            created_targets.push(vt);
        }
    }

    // For TV/Anime, fetch all season episodes + TVMaze airstamps + apply monitor presets in the
    // background so adding a 20+ season show returns immediately and streams completion via SSE.
    if !matches!(media_type, MediaType::Movies) {
        let state_bg = state.clone();
        let item_id_bg = item.id.clone();
        let tmdb_id_bg = body.tmdb_id;
        let tmdb_base_bg = tmdb_base.clone();
        let api_key_bg = api_key.clone();
        let tmdb_prefs_bg = tmdb_prefs.clone();
        let search_on_add_bg = body.search_on_add;
        tokio::spawn(async move {
            if let Err(err) = scanner::enrich_tv_episodes_for_seasons_with_prefs(
                &state_bg.db,
                &state_bg.http_client,
                &tmdb_base_bg,
                &api_key_bg,
                &item_id_bg,
                tmdb_id_bg,
                &tv_seasons_to_enrich,
                &tmdb_prefs_bg,
            )
            .await
            {
                tracing::warn!(error = %err, media_item_id = %item_id_bg, "background episode enrichment failed");
            }

            // Re-query live item & version targets from DB so concurrent edits/deletions
            // aren't overwritten by stale snapshots.
            if media_items::Entity::find_by_id(&item_id_bg)
                .one(&state_bg.db)
                .await
                .ok()
                .flatten()
                .is_none()
            {
                return;
            }
            let live_targets = version_targets::Entity::find()
                .filter(version_targets::Column::MediaItemId.eq(&item_id_bg))
                .all(&state_bg.db)
                .await
                .unwrap_or_default();

            let mut targets_for_search = Vec::new();
            for t in live_targets {
                if newly_created_target_ids.contains(&t.id) {
                    if let Err(err) = apply_monitor_preset_to_target(
                        &state_bg.db,
                        &item_id_bg,
                        &t.id,
                        &t.monitor_preset,
                    )
                    .await
                    {
                        tracing::warn!(
                            media_item_id = %item_id_bg,
                            version_target_id = %t.id,
                            error = %err,
                            "failed to apply monitor preset after episode enrichment"
                        );
                    }
                    targets_for_search.push(t);
                }
            }
            state_bg.events.publish(AppEvent::MediaUpdated {
                media_item_id: item_id_bg.clone(),
                reason: "episodes_synced".to_string(),
            });
            if search_on_add_bg && !targets_for_search.is_empty() {
                run_search_on_add(state_bg, item_id_bg, false, targets_for_search).await;
            }
        });
    } else if body.search_on_add && !created_targets.is_empty() {
        let state_bg = state.clone();
        let item_id_bg = item.id.clone();
        tokio::spawn(async move {
            run_search_on_add(state_bg, item_id_bg, true, created_targets).await;
        });
    }

    let view = build_media_item_view(&state, item, true).await?;
    Ok((StatusCode::CREATED, Json(view)))
}

const MAX_SEARCH_ON_ADD_REQUESTS: usize = 25;

pub(crate) async fn run_search_on_add(
    state: Arc<AppState>,
    item_id: String,
    is_movie: bool,
    targets: Vec<version_targets::Model>,
) {
    let Some(live_item) = media_items::Entity::find_by_id(&item_id)
        .one(&state.db)
        .await
        .ok()
        .flatten()
    else {
        tracing::info!(
            media_item_id = %item_id,
            "search_on_add skipped: media item no longer exists"
        );
        return;
    };

    let monitored_targets: Vec<version_targets::Model> =
        targets.into_iter().filter(|t| t.monitored).collect();
    if monitored_targets.is_empty() {
        tracing::info!(
            media_item_id = %item_id,
            "search_on_add skipped: no monitored version targets"
        );
        return;
    }

    let mut searched = 0usize;
    let mut grabbed = 0usize;
    let today = Utc::now().format("%Y-%m-%d").to_string();

    if is_movie {
        for (idx, target) in monitored_targets.iter().enumerate() {
            if searched >= MAX_SEARCH_ON_ADD_REQUESTS {
                break;
            }
            if !crate::automation::movie_is_available(
                &live_item,
                target.minimum_availability.as_deref(),
                &today,
            ) {
                tracing::info!(
                    media_item_id = %item_id,
                    version_target_id = %target.id,
                    minimum_availability = target.minimum_availability.as_deref().unwrap_or(&live_item.minimum_availability),
                    "search_on_add skipped movie target: minimum_availability not yet met"
                );
                continue;
            }
            let req = InteractiveSearchRequest {
                query: None,
                media_item_id: Some(item_id.clone()),
                version_target_id: Some(target.id.clone()),
                episode_ids: Vec::new(),
                search_type: Some("movie".to_string()),
                season: None,
                episode: None,
                quality_profile_id: target.quality_profile_id.clone(),
                edition: target.edition.clone(),
                categories: Vec::new(),
                limit: Some(50),
            };
            searched += 1;
            match run_automatic_search(
                &state.db,
                &state.secret_key,
                &state.http_client,
                &state.release_tokens,
                Some(&state.events),
                req,
            )
            .await
            {
                Ok(resp) => {
                    if resp.grabbed.is_some() {
                        grabbed += 1;
                    }
                }
                Err(err) => {
                    tracing::warn!(
                        media_item_id = %item_id,
                        version_target_id = %target.id,
                        error = %err,
                        "search_on_add movie search failed"
                    );
                }
            }
            if idx + 1 < monitored_targets.len() {
                tokio::time::sleep(std::time::Duration::from_millis(250)).await;
            }
        }
    } else {
        let ep_rows = episodes::Entity::find()
            .filter(episodes::Column::MediaItemId.eq(&item_id))
            .all(&state.db)
            .await
            .unwrap_or_default();

        if ep_rows.is_empty() {
            for (idx, target) in monitored_targets.iter().enumerate() {
                if searched >= MAX_SEARCH_ON_ADD_REQUESTS {
                    break;
                }
                if target.monitor_preset == "none" {
                    continue;
                }
                let req = InteractiveSearchRequest {
                    query: None,
                    media_item_id: Some(item_id.clone()),
                    version_target_id: Some(target.id.clone()),
                    episode_ids: Vec::new(),
                    search_type: Some("tvsearch".to_string()),
                    season: None,
                    episode: None,
                    quality_profile_id: target.quality_profile_id.clone(),
                    edition: target.edition.clone(),
                    categories: Vec::new(),
                    limit: Some(50),
                };
                searched += 1;
                match run_automatic_search(
                    &state.db,
                    &state.secret_key,
                    &state.http_client,
                    &state.release_tokens,
                    Some(&state.events),
                    req,
                )
                .await
                {
                    Ok(resp) => {
                        if resp.grabbed.is_some() {
                            grabbed += 1;
                        }
                    }
                    Err(err) => {
                        tracing::warn!(
                            media_item_id = %item_id,
                            version_target_id = %target.id,
                            error = %err,
                            "search_on_add tv fallback search failed"
                        );
                    }
                }
                if idx + 1 < monitored_targets.len() {
                    tokio::time::sleep(std::time::Duration::from_millis(250)).await;
                }
            }
        } else {
            let today = Utc::now().format("%Y-%m-%d").to_string();

            for target in &monitored_targets {
                if searched >= MAX_SEARCH_ON_ADD_REQUESTS {
                    break;
                }
                let monitored_ep_ids: HashSet<String> = version_target_episodes::Entity::find()
                    .filter(version_target_episodes::Column::VersionTargetId.eq(&target.id))
                    .filter(version_target_episodes::Column::Monitored.eq(true))
                    .all(&state.db)
                    .await
                    .unwrap_or_default()
                    .into_iter()
                    .map(|r| r.episode_id)
                    .collect();

                if monitored_ep_ids.is_empty() {
                    continue;
                }

                let owned_ep_ids: HashSet<String> = media_files::Entity::find()
                    .filter(media_files::Column::VersionTargetId.eq(&target.id))
                    .all(&state.db)
                    .await
                    .unwrap_or_default()
                    .into_iter()
                    .filter_map(|f| f.episode_id)
                    .collect();

                let mut missing_by_season: BTreeMap<i32, Vec<&episodes::Model>> = BTreeMap::new();
                for ep in &ep_rows {
                    if ep.season_number <= 0
                        || !monitored_ep_ids.contains(&ep.id)
                        || owned_ep_ids.contains(&ep.id)
                    {
                        continue;
                    }
                    let is_aired = ep
                        .air_date
                        .as_deref()
                        .is_some_and(|d| !d.is_empty() && d <= today.as_str());
                    if is_aired {
                        missing_by_season.entry(ep.season_number).or_default().push(ep);
                    }
                }

                for (season_num, mut season_eps) in missing_by_season {
                    if searched >= MAX_SEARCH_ON_ADD_REQUESTS {
                        break;
                    }
                    season_eps.sort_by_key(|e| e.episode_number);

                    if season_eps.len() == 1 {
                        let ep = season_eps[0];
                        let req = InteractiveSearchRequest {
                            query: None,
                            media_item_id: Some(item_id.clone()),
                            version_target_id: Some(target.id.clone()),
                            episode_ids: vec![ep.id.clone()],
                            search_type: Some("tvsearch".to_string()),
                            season: Some(season_num),
                            episode: Some(ep.episode_number),
                            quality_profile_id: target.quality_profile_id.clone(),
                            edition: target.edition.clone(),
                            categories: Vec::new(),
                            limit: Some(50),
                        };
                        searched += 1;
                        match run_automatic_search(
                            &state.db,
                            &state.secret_key,
                            &state.http_client,
                            &state.release_tokens,
                            Some(&state.events),
                            req,
                        )
                        .await
                        {
                            Ok(resp) => {
                                if resp.grabbed.is_some() {
                                    grabbed += 1;
                                }
                            }
                            Err(err) => {
                                tracing::warn!(
                                    media_item_id = %item_id,
                                    version_target_id = %target.id,
                                    season = season_num,
                                    episode = ep.episode_number,
                                    error = %err,
                                    "search_on_add episode search failed"
                                );
                            }
                        }
                        tokio::time::sleep(std::time::Duration::from_millis(250)).await;
                        continue;
                    }

                    // Try a season pack first when multiple episodes in the season are missing.
                    let season_ep_ids: Vec<String> =
                        season_eps.iter().map(|e| e.id.clone()).collect();
                    let pack_req = InteractiveSearchRequest {
                        query: None,
                        media_item_id: Some(item_id.clone()),
                        version_target_id: Some(target.id.clone()),
                        episode_ids: season_ep_ids,
                        search_type: Some("tvsearch".to_string()),
                        season: Some(season_num),
                        episode: None,
                        quality_profile_id: target.quality_profile_id.clone(),
                        edition: target.edition.clone(),
                        categories: Vec::new(),
                        limit: Some(50),
                    };
                    searched += 1;
                    let pack_grabbed = match run_automatic_search(
                        &state.db,
                        &state.secret_key,
                        &state.http_client,
                        &state.release_tokens,
                        Some(&state.events),
                        pack_req,
                    )
                    .await
                    {
                        Ok(resp) => {
                            if resp.grabbed.is_none() {
                                tracing::debug!(
                                    media_item_id = %item_id,
                                    season = season_num,
                                    total_found = resp.total_found,
                                    accepted = resp.accepted_count,
                                    message = %resp.message,
                                    "search_on_add season pack search did not grab"
                                );
                            }
                            resp.grabbed.is_some()
                        }
                        Err(err) => {
                            tracing::warn!(
                                media_item_id = %item_id,
                                version_target_id = %target.id,
                                season = season_num,
                                error = %err,
                                "search_on_add season search failed"
                            );
                            false
                        }
                    };
                    tokio::time::sleep(std::time::Duration::from_millis(250)).await;

                    if pack_grabbed {
                        grabbed += 1;
                        continue;
                    }

                    // Fall back to individual missing episodes in this season.
                    for ep in season_eps {
                        if searched >= MAX_SEARCH_ON_ADD_REQUESTS {
                            break;
                        }
                        let ep_req = InteractiveSearchRequest {
                            query: None,
                            media_item_id: Some(item_id.clone()),
                            version_target_id: Some(target.id.clone()),
                            episode_ids: vec![ep.id.clone()],
                            search_type: Some("tvsearch".to_string()),
                            season: Some(season_num),
                            episode: Some(ep.episode_number),
                            quality_profile_id: target.quality_profile_id.clone(),
                            edition: target.edition.clone(),
                            categories: Vec::new(),
                            limit: Some(50),
                        };
                        searched += 1;
                        match run_automatic_search(
                            &state.db,
                            &state.secret_key,
                            &state.http_client,
                            &state.release_tokens,
                            Some(&state.events),
                            ep_req,
                        )
                        .await
                        {
                            Ok(resp) => {
                                if resp.grabbed.is_some() {
                                    grabbed += 1;
                                } else {
                                    tracing::debug!(
                                        media_item_id = %item_id,
                                        season = season_num,
                                        episode = ep.episode_number,
                                        total_found = resp.total_found,
                                        accepted = resp.accepted_count,
                                        message = %resp.message,
                                        "search_on_add episode search did not grab"
                                    );
                                }
                            }
                            Err(err) => {
                                tracing::warn!(
                                    media_item_id = %item_id,
                                    version_target_id = %target.id,
                                    season = season_num,
                                    episode = ep.episode_number,
                                    error = %err,
                                    "search_on_add episode search failed"
                                );
                            }
                        }
                        tokio::time::sleep(std::time::Duration::from_millis(250)).await;
                    }
                }
            }
        }
    }

    tracing::info!(
        media_item_id = %item_id,
        searched,
        grabbed,
        "search_on_add completed"
    );
}

async fn update_media_item(
    State(state): State<Arc<AppState>>,
    auth: AuthUser,
    Path(id): Path<String>,
    Json(body): Json<UpdateMediaItemRequest>,
) -> Result<Json<MediaItemView>, AppError> {
    auth.require_permission("library.manage")?;

    let Some(existing) = media_items::Entity::find_by_id(&id)
        .one(&state.db)
        .await
        .map_err(|e| AppError::Internal(e.into()))?
    else {
        return Err(AppError::NotFound);
    };

    let mt = MediaType::parse(&existing.media_type).unwrap_or(MediaType::Movies);
    let mut active: media_items::ActiveModel = existing.into();

    if let Some(avail) = body.minimum_availability.as_deref() {
        active.minimum_availability = Set(normalize_min_availability(Some(avail), "released"));
    }
    if let Some(st) = body.series_type.as_deref() {
        active.series_type = Set(normalize_series_type(Some(st), mt));
    }
    if let Some(sf) = body.use_season_folders {
        active.use_season_folders = Set(sf);
    }
    if let Some(tags) = body.tags.as_deref() {
        let cleaned = normalize_tags(tags);
        active.tags_json = Set(serde_json::to_string(&cleaned).unwrap_or_else(|_| "[]".to_string()));
    }
    active.updated_at = Set(Utc::now().fixed_offset());

    let updated = active
        .update(&state.db)
        .await
        .map_err(|e| AppError::Internal(e.into()))?;

    Ok(Json(build_media_item_view(&state, updated, true).await?))
}

async fn delete_media_item(
    State(state): State<Arc<AppState>>,
    auth: AuthUser,
    Path(id): Path<String>,
    Query(query): Query<DeleteMediaQuery>,
) -> Result<StatusCode, AppError> {
    auth.require_permission("library.delete")?;

    let Some(item) = media_items::Entity::find_by_id(&id)
        .one(&state.db)
        .await
        .map_err(|e| AppError::Internal(e.into()))?
    else {
        return Err(AppError::NotFound);
    };

    let mut deleted_paths: Vec<String> = Vec::new();
    if query.delete_files {
        if crate::library::media_management::is_read_only_effective(
            &state.db,
            &state.secret_key,
            state.config.read_only_mode,
        )
        .await
        {
            return Err(AppError::Forbidden(
                "Read-Only Safe Mode is enabled: deleting files on disk is blocked.".to_string(),
            ));
        }
        let targets = version_targets::Entity::find()
            .filter(version_targets::Column::MediaItemId.eq(&item.id))
            .all(&state.db)
            .await
            .map_err(|e| AppError::Internal(e.into()))?;
        let deleting_ids: Vec<String> = targets.iter().map(|t| t.id.clone()).collect();
        for t in &targets {
            if let Ok(Some(rf)) = root_folders::Entity::find_by_id(&t.root_folder_id)
                .one(&state.db)
                .await
            {
                let p = if !t.folder_path.trim().is_empty() {
                    FsPath::new(&rf.path).join(&t.folder_path)
                } else {
                    FsPath::new(&rf.path).to_path_buf()
                };
                deleted_paths.push(p.to_string_lossy().into_owned());
            }
            delete_target_files_on_disk(&state.db, &state.secret_key, t, &deleting_ids).await;
        }
    }

    if query.add_exclusion
        && let Some(tmdb_id) = item.tmdb_id
    {
        let exists = import_exclusions::Entity::find()
            .filter(import_exclusions::Column::MediaType.eq(&item.media_type))
            .filter(import_exclusions::Column::TmdbId.eq(tmdb_id))
            .one(&state.db)
            .await
            .map_err(|e| AppError::Internal(e.into()))?;
        if exists.is_none() {
            let _ = import_exclusions::ActiveModel {
                id: Set(Uuid::new_v4().to_string()),
                media_type: Set(item.media_type.clone()),
                tmdb_id: Set(tmdb_id),
                title: Set(item.title.clone()),
                year: Set(item.year),
                created_at: Set(Utc::now().fixed_offset()),
            }
            .insert(&state.db)
            .await;
        }
    }

    media_items::Entity::delete_by_id(&item.id)
        .exec(&state.db)
        .await
        .map_err(|e| AppError::Internal(e.into()))?;

    if query.delete_files {
        let db = state.db.clone();
        let secret_key = state.secret_key.clone();
        let http = state.http_client.clone();
        let item_title = item.title.clone();
        tokio::spawn(async move {
            if deleted_paths.is_empty() {
                crate::media_servers::notify_media_servers_on_event(
                    &db,
                    &secret_key,
                    &http,
                    None,
                    crate::media_servers::MediaServerEvent::Delete,
                )
                .await;
            } else {
                for p in deleted_paths {
                    crate::media_servers::notify_media_servers_on_event(
                        &db,
                        &secret_key,
                        &http,
                        Some(&p),
                        crate::media_servers::MediaServerEvent::Delete,
                    )
                    .await;
                }
            }
            let payload = crate::notifications::NotificationPayload::new(
                crate::notifications::NotificationEvent::Delete,
                format!("Media Deleted: {item_title}"),
                format!("Removed \"{item_title}\" and deleted its media files from disk."),
                Some(serde_json::json!({ "title": item_title })),
            );
            crate::notifications::dispatch_notification(&db, &secret_key, &http, payload).await;
        });
    }

    Ok(StatusCode::NO_CONTENT)
}

pub(crate) async fn delete_target_files_on_disk(
    db: &sea_orm::DatabaseConnection,
    secret_key: &crate::crypto::SecretKey,
    target: &version_targets::Model,
    _deleting_target_ids: &[String],
) {
    let Ok(Some(rf)) = root_folders::Entity::find_by_id(&target.root_folder_id)
        .one(db)
        .await
    else {
        return;
    };
    let mm_cfg = crate::library::media_management::load_config(db, secret_key)
        .await
        .unwrap_or_default();
    let files = media_files::Entity::find()
        .filter(media_files::Column::VersionTargetId.eq(&target.id))
        .all(db)
        .await
        .unwrap_or_default();

    let rf_path = rf.path.clone();
    let folder_path = target.folder_path.clone();
    let rel_paths: Vec<String> = files.into_iter().map(|f| f.relative_path).collect();

    // Perform all filesystem checks, recycling/removal (including matching sidecars),
    // and empty-parent cleanup in `spawn_blocking`. Never run `remove_dir_all` so we
    // never destroy unindexed files or bypass the recycle bin.
    let _ = tokio::task::spawn_blocking(move || {
        let Ok(root) = std::fs::canonicalize(&rf_path) else {
            return;
        };

        let is_safe_rel = |p: &FsPath| -> bool {
            let mut has_normal = false;
            !p.is_absolute()
                && p.components().all(|c| match c {
                    std::path::Component::Normal(_) => {
                        has_normal = true;
                        true
                    }
                    std::path::Component::CurDir => true,
                    _ => false,
                })
                && has_normal
        };

        let mut deleted_file_parents: Vec<std::path::PathBuf> = Vec::new();
        for rel in rel_paths {
            let rel_path = FsPath::new(&rel);
            if !is_safe_rel(rel_path) {
                continue;
            }
            let full = root.join(rel_path);
            let Ok(meta) = std::fs::symlink_metadata(&full) else {
                continue;
            };
            if meta.file_type().is_dir() {
                continue;
            }
            if meta.file_type().is_symlink() {
                if let Some(parent) = full.parent()
                    && let Ok(parent_canon) = std::fs::canonicalize(parent)
                    && parent_canon.starts_with(&root)
                {
                    deleted_file_parents.push(parent_canon);
                    let _ = std::fs::remove_file(&full);
                }
                continue;
            }
            if let Ok(target_canon) = std::fs::canonicalize(&full)
                && target_canon.starts_with(&root)
                && target_canon != root
                && target_canon.is_file()
            {
                if let Some(parent) = target_canon.parent() {
                    deleted_file_parents.push(parent.to_path_buf());
                }
                if !mm_cfg.extra_file_extensions.is_empty() {
                    for (sidecar, _) in crate::library::importer::find_matching_sidecars(
                        &target_canon,
                        &mm_cfg.extra_file_extensions,
                    ) {
                        if let Ok(sc_meta) = std::fs::symlink_metadata(&sidecar)
                            && sc_meta.file_type().is_symlink()
                        {
                            let _ = std::fs::remove_file(&sidecar);
                        } else if let Ok(sc_canon) = std::fs::canonicalize(&sidecar)
                            && sc_canon.starts_with(&root)
                            && sc_canon != root
                            && sc_canon.is_file()
                        {
                            let _ = crate::library::importer::recycle_or_remove(&sc_canon, &mm_cfg);
                        }
                    }
                }
                let _ = crate::library::importer::recycle_or_remove(&target_canon, &mm_cfg);
            }
        }

        if !mm_cfg.delete_empty_folders {
            return;
        }

        let folder_rel = FsPath::new(folder_path.trim());
        if !folder_path.trim().is_empty()
            && is_safe_rel(folder_rel)
            && let Ok(folder_canon) = std::fs::canonicalize(root.join(folder_rel))
            && folder_canon != root
            && folder_canon.starts_with(&root)
        {
            deleted_file_parents.push(folder_canon);
        }

        for start in deleted_file_parents {
            crate::library::importer::cleanup_empty_parents(&start, &root);
        }
    })
    .await;
}

async fn refresh_media_item(
    State(state): State<Arc<AppState>>,
    auth: AuthUser,
    Path(id): Path<String>,
) -> Result<Json<MediaItemView>, AppError> {
    auth.require_permission("library.manage")?;

    let Some(item) = media_items::Entity::find_by_id(&id)
        .one(&state.db)
        .await
        .map_err(|e| AppError::Internal(e.into()))?
    else {
        return Err(AppError::NotFound);
    };

    let Some(tmdb_id) = item.tmdb_id else {
        return Err(AppError::BadRequest(
            "This title has no TMDB ID yet. Use Fix Match first.".to_string(),
        ));
    };

    let Some(api_key) = tmdb::load_api_key(&state.db, &state.secret_key)
        .await
        .map_err(AppError::Internal)?
    else {
        return Err(AppError::BadRequest(
            "TMDB API key is not configured.".to_string(),
        ));
    };
    let tmdb_base = tmdb::load_base_url(&state.db, &state.secret_key).await;
    let tmdb_prefs = tmdb::load_preferences(&state.db, &state.secret_key)
        .await
        .unwrap_or_default();

    let mt = MediaType::parse(&item.media_type).unwrap_or(MediaType::Movies);
    match mt {
        MediaType::Movies => {
            scanner::enrich_movie_details_with_prefs(
                &state.db,
                &state.http_client,
                &tmdb_base,
                &api_key,
                &item.id,
                tmdb_id,
                &tmdb_prefs,
            )
            .await
            .map_err(|e| AppError::ServiceUnavailable(format!("TMDB refresh failed: {e}")))?;
        }
        _ => {
            let seasons_list = scanner::enrich_tv_details_summary_with_prefs(
                &state.db,
                &state.http_client,
                &tmdb_base,
                &api_key,
                &item.id,
                tmdb_id,
                &tmdb_prefs,
            )
            .await
            .map_err(|e| AppError::ServiceUnavailable(format!("TMDB refresh failed: {e}")))?;

            let state_bg = state.clone();
            let item_id_bg = item.id.clone();
            tokio::spawn(async move {
                if let Err(err) = scanner::enrich_tv_episodes_for_seasons_with_prefs(
                    &state_bg.db,
                    &state_bg.http_client,
                    &tmdb_base,
                    &api_key,
                    &item_id_bg,
                    tmdb_id,
                    &seasons_list,
                    &tmdb_prefs,
                )
                .await
                {
                    tracing::warn!(error = %err, media_item_id = %item_id_bg, "background episode refresh failed");
                }
                let live_targets = version_targets::Entity::find()
                    .filter(version_targets::Column::MediaItemId.eq(&item_id_bg))
                    .all(&state_bg.db)
                    .await
                    .unwrap_or_default();
                for t in live_targets {
                    if let Err(err) = init_new_episodes_for_target(
                        &state_bg.db,
                        &item_id_bg,
                        &t.id,
                        &t.monitor_preset,
                    )
                    .await
                    {
                        tracing::warn!(
                            media_item_id = %item_id_bg,
                            version_target_id = %t.id,
                            error = %err,
                            "failed to initialize new episodes after refresh"
                        );
                    }
                }
                state_bg.events.publish(AppEvent::MediaUpdated {
                    media_item_id: item_id_bg,
                    reason: "refreshed".to_string(),
                });
            });
        }
    }

    let refreshed = media_items::Entity::find_by_id(&id)
        .one(&state.db)
        .await
        .map_err(|e| AppError::Internal(e.into()))?
        .ok_or(AppError::NotFound)?;

    Ok(Json(build_media_item_view(&state, refreshed, true).await?))
}

#[derive(Serialize)]
struct RescanMediaItemResponse {
    item: MediaItemView,
    summary: scanner::RescanItemSummary,
}

async fn rescan_media_item(
    State(state): State<Arc<AppState>>,
    auth: AuthUser,
    Path(id): Path<String>,
) -> Result<Json<RescanMediaItemResponse>, AppError> {
    auth.require_permission("library.manage")?;

    let Some(item) = media_items::Entity::find_by_id(&id)
        .one(&state.db)
        .await
        .map_err(|e| AppError::Internal(e.into()))?
    else {
        return Err(AppError::NotFound);
    };

    let summary = scanner::rescan_media_item(&state.db, &state.secret_key, &item.id)
        .await
        .map_err(AppError::Internal)?;

    state.events.publish(AppEvent::MediaUpdated {
        media_item_id: item.id.clone(),
        reason: "rescanned".to_string(),
    });

    let refreshed = media_items::Entity::find_by_id(&id)
        .one(&state.db)
        .await
        .map_err(|e| AppError::Internal(e.into()))?
        .ok_or(AppError::NotFound)?;

    let view = build_media_item_view(&state, refreshed, true).await?;
    Ok(Json(RescanMediaItemResponse {
        item: view,
        summary,
    }))
}

async fn add_version_target(
    State(state): State<Arc<AppState>>,
    auth: AuthUser,
    Path(id): Path<String>,
    Json(body): Json<AddVersionTargetInput>,
) -> Result<(StatusCode, Json<MediaItemView>), AppError> {
    auth.require_permission("library.manage")?;

    let Some(item) = media_items::Entity::find_by_id(&id)
        .one(&state.db)
        .await
        .map_err(|e| AppError::Internal(e.into()))?
    else {
        return Err(AppError::NotFound);
    };

    let (_vt, was_created) = create_version_target_for_item(&state, &item, &body).await?;
    let view = build_media_item_view(&state, item, true).await?;
    let status = if was_created {
        StatusCode::CREATED
    } else {
        StatusCode::OK
    };
    Ok((status, Json(view)))
}

async fn update_version_target(
    State(state): State<Arc<AppState>>,
    auth: AuthUser,
    Path((item_id, vt_id)): Path<(String, String)>,
    Json(body): Json<UpdateVersionTargetRequest>,
) -> Result<Json<MediaItemView>, AppError> {
    auth.require_permission("library.manage")?;

    let Some(item) = media_items::Entity::find_by_id(&item_id)
        .one(&state.db)
        .await
        .map_err(|e| AppError::Internal(e.into()))?
    else {
        return Err(AppError::NotFound);
    };

    let Some(target) = version_targets::Entity::find_by_id(&vt_id)
        .filter(version_targets::Column::MediaItemId.eq(&item_id))
        .one(&state.db)
        .await
        .map_err(|e| AppError::Internal(e.into()))?
    else {
        return Err(AppError::NotFound);
    };

    let mut active: version_targets::ActiveModel = target.clone().into();
    let mut new_preset: Option<String> = None;

    if let Some(label) = body.label.as_deref().map(str::trim)
        && !label.is_empty()
    {
        active.label = Set(label.to_string());
    }
    if body.clear_quality_profile {
        active.quality_profile_id = Set(None);
        active.cutoff_met = Set(None);
    } else if let Some(pid) = body.quality_profile_id.as_deref().map(str::trim) {
        if pid.is_empty() {
            active.quality_profile_id = Set(None);
            active.cutoff_met = Set(None);
        } else {
            let exists = quality_profiles::Entity::find_by_id(pid)
                .one(&state.db)
                .await
                .map_err(|e| AppError::Internal(e.into()))?;
            if exists.is_none() {
                return Err(AppError::BadRequest(
                    "Quality profile does not exist".to_string(),
                ));
            }
            active.quality_profile_id = Set(Some(pid.to_string()));
            active.cutoff_met = Set(None);
        }
    }
    let mut effective_rf_id = target.root_folder_id.clone();
    let mut needs_folder_rerender = false;
    if let Some(rf_id) = body.root_folder_id.as_deref().map(str::trim)
        && !rf_id.is_empty()
    {
        let Some(rf) = root_folders::Entity::find_by_id(rf_id)
            .filter(root_folders::Column::LibraryId.eq(&target.library_id))
            .one(&state.db)
            .await
            .map_err(|e| AppError::Internal(e.into()))?
        else {
            return Err(AppError::BadRequest(
                "Root folder not found in target library".to_string(),
            ));
        };
        if rf.id != target.root_folder_id {
            let has_indexed_files = media_files::Entity::find()
                .filter(media_files::Column::VersionTargetId.eq(&target.id))
                .one(&state.db)
                .await
                .map_err(|e| AppError::Internal(e.into()))?
                .is_some();
            if has_indexed_files {
                return Err(AppError::BadRequest(
                    "Cannot change root folder while files are indexed on disk; move or delete existing files first."
                        .to_string(),
                ));
            }
        }
        effective_rf_id = rf.id.clone();
        active.root_folder_id = Set(rf.id);
        needs_folder_rerender = true;
    }
    if let Some(monitored) = body.monitored {
        active.monitored = Set(monitored);
    }
    if let Some(preset) = body.monitor_preset.as_deref() {
        let normalized = normalize_monitor_preset(Some(preset), "all");
        if body.monitored.is_none() && normalized != "none" && !target.monitored {
            active.monitored = Set(true);
        }
        active.monitor_preset = Set(normalized.clone());
        new_preset = Some(normalized);
    }
    let effective_edition: Option<String> = if body.clear_edition {
        active.edition = Set(None);
        needs_folder_rerender = true;
        None
    } else if let Some(ed) = body.edition.as_deref().map(str::trim) {
        let val = (!ed.is_empty()).then(|| ed.to_string());
        active.edition = Set(val.clone());
        needs_folder_rerender = true;
        val
    } else {
        target.edition.clone()
    };
    if needs_folder_rerender
        && let Some(rf) = root_folders::Entity::find_by_id(&effective_rf_id)
            .one(&state.db)
            .await
            .map_err(|e| AppError::Internal(e.into()))?
    {
        let folder_path = render_target_folder_path(
            &state.db,
            &state.secret_key,
            &rf.path,
            &item,
            effective_edition.as_deref(),
        )
        .await;
        active.folder_path = Set(folder_path);
    }
    if body.clear_minimum_availability {
        active.minimum_availability = Set(None);
    } else if let Some(avail) = body.minimum_availability.as_deref() {
        active.minimum_availability =
            Set(Some(normalize_min_availability(Some(avail), "released")));
    }
    if let Some(tags) = body.tags.as_deref() {
        let cleaned = normalize_tags(tags);
        active.tags_json = Set(serde_json::to_string(&cleaned).unwrap_or_else(|_| "[]".to_string()));
    }
    active.updated_at = Set(Utc::now().fixed_offset());

    let updated = active
        .update(&state.db)
        .await
        .map_err(|e| AppError::Internal(e.into()))?;

    if item.media_type != "movies"
        && (body.apply_preset || new_preset.is_some())
    {
        let preset_to_apply = new_preset.as_deref().unwrap_or(&updated.monitor_preset);
        let _ = apply_monitor_preset_to_target(&state.db, &item.id, &updated.id, preset_to_apply)
            .await;
    }

    crate::routes::calendar::invalidate_calendar_cache();
    crate::routes::system::invalidate_dashboard_cache();
    crate::routes::library_browse::invalidate_browse_cache();

    Ok(Json(build_media_item_view(&state, item, true).await?))
}

async fn delete_version_target(
    State(state): State<Arc<AppState>>,
    auth: AuthUser,
    Path((item_id, vt_id)): Path<(String, String)>,
    Query(query): Query<DeleteMediaQuery>,
) -> Result<impl IntoResponse, AppError> {
    if query.delete_files {
        auth.require_permission("library.delete")?;
    } else {
        auth.require_permission("library.manage")?;
    }

    let Some(item) = media_items::Entity::find_by_id(&item_id)
        .one(&state.db)
        .await
        .map_err(|e| AppError::Internal(e.into()))?
    else {
        return Err(AppError::NotFound);
    };

    let Some(target) = version_targets::Entity::find_by_id(&vt_id)
        .filter(version_targets::Column::MediaItemId.eq(&item_id))
        .one(&state.db)
        .await
        .map_err(|e| AppError::Internal(e.into()))?
    else {
        return Err(AppError::NotFound);
    };

    let mut deleted_path: Option<String> = None;
    if query.delete_files {
        if crate::library::media_management::is_read_only_effective(
            &state.db,
            &state.secret_key,
            state.config.read_only_mode,
        )
        .await
        {
            return Err(AppError::Forbidden(
                "Read-Only Safe Mode is enabled: deleting files on disk is blocked.".to_string(),
            ));
        }
        if let Ok(Some(rf)) = root_folders::Entity::find_by_id(&target.root_folder_id)
            .one(&state.db)
            .await
        {
            let p = if !target.folder_path.trim().is_empty() {
                FsPath::new(&rf.path).join(&target.folder_path)
            } else {
                FsPath::new(&rf.path).to_path_buf()
            };
            deleted_path = Some(p.to_string_lossy().into_owned());
        }
        delete_target_files_on_disk(
            &state.db,
            &state.secret_key,
            &target,
            std::slice::from_ref(&target.id),
        )
        .await;
    }

    version_targets::Entity::delete_by_id(&target.id)
        .exec(&state.db)
        .await
        .map_err(|e| AppError::Internal(e.into()))?;

    if query.delete_files {
        let db = state.db.clone();
        let secret_key = state.secret_key.clone();
        let http = state.http_client.clone();
        let item_title = item.title.clone();
        let target_label = target.label.clone();
        tokio::spawn(async move {
            crate::media_servers::notify_media_servers_on_event(
                &db,
                &secret_key,
                &http,
                deleted_path.as_deref(),
                crate::media_servers::MediaServerEvent::Delete,
            )
            .await;
            let payload = crate::notifications::NotificationPayload::new(
                crate::notifications::NotificationEvent::Delete,
                format!("Version Deleted: {item_title}"),
                format!("Deleted version \"{target_label}\" and its files for \"{item_title}\"."),
                deleted_path.map(|p| serde_json::json!({ "path": p })),
            );
            crate::notifications::dispatch_notification(&db, &secret_key, &http, payload).await;
        });
    }

    let remaining = version_targets::Entity::find()
        .filter(version_targets::Column::MediaItemId.eq(&item.id))
        .all(&state.db)
        .await
        .map_err(|e| AppError::Internal(e.into()))?;

    if remaining.is_empty() {
        if query.add_exclusion
            && let Some(tmdb_id) = item.tmdb_id
        {
            let _ = import_exclusions::Entity::insert(import_exclusions::ActiveModel {
                id: Set(Uuid::new_v4().to_string()),
                media_type: Set(item.media_type.clone()),
                tmdb_id: Set(tmdb_id),
                title: Set(item.title.clone()),
                year: Set(item.year),
                created_at: Set(Utc::now().fixed_offset()),
            })
            .on_conflict(
                sea_orm::sea_query::OnConflict::columns([
                    import_exclusions::Column::MediaType,
                    import_exclusions::Column::TmdbId,
                ])
                .do_nothing()
                .to_owned(),
            )
            .exec(&state.db)
            .await;
        }
        let _ = media_items::Entity::delete_by_id(&item.id)
            .exec(&state.db)
            .await;
        return Ok(StatusCode::NO_CONTENT.into_response());
    }

    Ok((StatusCode::OK, Json(build_media_item_view(&state, item, true).await?)).into_response())
}

#[derive(Deserialize)]
struct UpdateMediaFileRequest {
    #[serde(default)]
    episode_id: Option<String>,
}

async fn update_media_file(
    State(state): State<Arc<AppState>>,
    auth: AuthUser,
    Path((item_id, file_id)): Path<(String, String)>,
    Json(body): Json<UpdateMediaFileRequest>,
) -> Result<Json<MediaItemView>, AppError> {
    auth.require_permission("library.manage")?;

    let Some(item) = media_items::Entity::find_by_id(&item_id)
        .one(&state.db)
        .await
        .map_err(|e| AppError::Internal(e.into()))?
    else {
        return Err(AppError::NotFound);
    };

    let Some(file) = media_files::Entity::find_by_id(&file_id)
        .one(&state.db)
        .await
        .map_err(|e| AppError::Internal(e.into()))?
    else {
        return Err(AppError::NotFound);
    };

    let target = version_targets::Entity::find_by_id(&file.version_target_id)
        .filter(version_targets::Column::MediaItemId.eq(&item.id))
        .one(&state.db)
        .await
        .map_err(|e| AppError::Internal(e.into()))?;
    if target.is_none() {
        return Err(AppError::NotFound);
    }

    let next_episode_id = match body.episode_id.as_deref().map(str::trim) {
        Some("") | None => None,
        Some(ep_id) => {
            let exists = episodes::Entity::find_by_id(ep_id)
                .filter(episodes::Column::MediaItemId.eq(&item.id))
                .one(&state.db)
                .await
                .map_err(|e| AppError::Internal(e.into()))?;
            if exists.is_none() {
                return Err(AppError::BadRequest(
                    "Episode does not belong to this media item".to_string(),
                ));
            }
            Some(ep_id.to_string())
        }
    };

    let mut active: media_files::ActiveModel = file.into();
    active.episode_id = Set(next_episode_id);
    active
        .update(&state.db)
        .await
        .map_err(|e| AppError::Internal(e.into()))?;

    Ok(Json(build_media_item_view(&state, item, true).await?))
}

async fn delete_media_file(
    State(state): State<Arc<AppState>>,
    auth: AuthUser,
    Path((item_id, file_id)): Path<(String, String)>,
) -> Result<Json<MediaItemView>, AppError> {
    auth.require_permission("library.delete")?;
    if crate::library::media_management::is_read_only_effective(
        &state.db,
        &state.secret_key,
        state.config.read_only_mode,
    )
    .await
    {
        return Err(AppError::Forbidden(
            "Read-Only Safe Mode is enabled: deleting files on disk is blocked.".to_string(),
        ));
    }

    let Some(item) = media_items::Entity::find_by_id(&item_id)
        .one(&state.db)
        .await
        .map_err(|e| AppError::Internal(e.into()))?
    else {
        return Err(AppError::NotFound);
    };

    let Some(file) = media_files::Entity::find_by_id(&file_id)
        .one(&state.db)
        .await
        .map_err(|e| AppError::Internal(e.into()))?
    else {
        return Err(AppError::NotFound);
    };

    let Some(target) = version_targets::Entity::find_by_id(&file.version_target_id)
        .filter(version_targets::Column::MediaItemId.eq(&item.id))
        .one(&state.db)
        .await
        .map_err(|e| AppError::Internal(e.into()))?
    else {
        return Err(AppError::NotFound);
    };

    let mm_config = load_media_management_config(&state.db, &state.secret_key)
        .await
        .unwrap_or_default();

    let mut deleted_file_path: Option<String> = None;
    if let Some(rf) = root_folders::Entity::find_by_id(&target.root_folder_id)
        .one(&state.db)
        .await
        .map_err(|e| AppError::Internal(e.into()))?
    {
        let full = FsPath::new(&rf.path).join(&file.relative_path);
        deleted_file_path = Some(full.to_string_lossy().into_owned());
        let rf_path = rf.path.clone();
        let full_owned = full.clone();
        let cfg_clone = mm_config.clone();
        tokio::task::spawn_blocking(move || -> Result<(), AppError> {
            let root_canon =
                std::fs::canonicalize(&rf_path).map_err(|e| AppError::Internal(e.into()))?;
            let lmeta = match std::fs::symlink_metadata(&full_owned) {
                Ok(m) => m,
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
                Err(e) => return Err(AppError::Internal(e.into())),
            };
            if lmeta.file_type().is_dir() {
                return Err(AppError::BadRequest(
                    "Refusing to delete a directory as a media file".to_string(),
                ));
            }
            if lmeta.file_type().is_symlink() {
                let parent_canon = full_owned
                    .parent()
                    .ok_or_else(|| {
                        AppError::BadRequest("File path escapes library root folder".to_string())
                    })
                    .and_then(|p| {
                        std::fs::canonicalize(p).map_err(|e| AppError::Internal(e.into()))
                    })?;
                if !parent_canon.starts_with(&root_canon) {
                    return Err(AppError::BadRequest(
                        "File path escapes library root folder".to_string(),
                    ));
                }
                std::fs::remove_file(&full_owned).map_err(|e| AppError::Internal(e.into()))?;
                if cfg_clone.delete_empty_folders {
                    crate::library::importer::cleanup_empty_parents(&parent_canon, &root_canon);
                }
                return Ok(());
            }
            let target_canon =
                std::fs::canonicalize(&full_owned).map_err(|e| AppError::Internal(e.into()))?;
            if !target_canon.starts_with(&root_canon) || target_canon == root_canon {
                return Err(AppError::BadRequest(
                    "File path escapes library root folder".to_string(),
                ));
            }
            recycle_or_remove(&target_canon, &cfg_clone).map_err(AppError::Internal)?;
            if cfg_clone.delete_empty_folders
                && let Some(parent) = target_canon.parent()
            {
                crate::library::importer::cleanup_empty_parents(parent, &root_canon);
            }
            Ok(())
        })
        .await
        .map_err(|e| AppError::Internal(e.into()))??;
    }

    media_files::Entity::delete_by_id(&file.id)
        .exec(&state.db)
        .await
        .map_err(|e| AppError::Internal(e.into()))?;
    crate::library::lifecycle::invalidate_cutoff_met_for_targets(
        &state.db,
        std::slice::from_ref(&target.id),
    )
    .await;

    if mm_config.unmonitor_deleted_media {
        if let Some(ep_id) = file.episode_id.as_deref() {
            let still_has_file = media_files::Entity::find()
                .filter(media_files::Column::VersionTargetId.eq(&target.id))
                .filter(media_files::Column::EpisodeId.eq(ep_id))
                .one(&state.db)
                .await
                .map_err(|e| AppError::Internal(e.into()))?
                .is_some();
            if !still_has_file {
                let _ = version_target_episodes::Entity::update_many()
                    .col_expr(
                        version_target_episodes::Column::Monitored,
                        sea_orm::sea_query::Expr::value(false),
                    )
                    .filter(version_target_episodes::Column::VersionTargetId.eq(&target.id))
                    .filter(version_target_episodes::Column::EpisodeId.eq(ep_id))
                    .exec(&state.db)
                    .await;
            }
        } else {
            let remaining = media_files::Entity::find()
                .filter(media_files::Column::VersionTargetId.eq(&target.id))
                .one(&state.db)
                .await
                .map_err(|e| AppError::Internal(e.into()))?;
            if remaining.is_none() {
                let mut active: version_targets::ActiveModel = target.into();
                active.monitored = Set(false);
                active.updated_at = Set(Utc::now().fixed_offset());
                let _ = active.update(&state.db).await;
            }
        }
    }

    {
        let db = state.db.clone();
        let secret_key = state.secret_key.clone();
        let http = state.http_client.clone();
        let item_title = item.title.clone();
        let rel_path = file.relative_path.clone();
        tokio::spawn(async move {
            crate::media_servers::notify_media_servers_on_event(
                &db,
                &secret_key,
                &http,
                deleted_file_path.as_deref(),
                crate::media_servers::MediaServerEvent::Delete,
            )
            .await;
            let payload = crate::notifications::NotificationPayload::new(
                crate::notifications::NotificationEvent::Delete,
                format!("File Deleted: {item_title}"),
                format!("Deleted media file for \"{item_title}\"."),
                Some(serde_json::json!({ "relative_path": rel_path })),
            );
            crate::notifications::dispatch_notification(&db, &secret_key, &http, payload).await;
        });
    }

    Ok(Json(build_media_item_view(&state, item, true).await?))
}

async fn update_target_monitoring(
    State(state): State<Arc<AppState>>,
    auth: AuthUser,
    Path((item_id, vt_id)): Path<(String, String)>,
    Json(body): Json<UpdateTargetMonitoringRequest>,
) -> Result<Json<MediaItemView>, AppError> {
    auth.require_permission("library.manage")?;

    let Some(item) = media_items::Entity::find_by_id(&item_id)
        .one(&state.db)
        .await
        .map_err(|e| AppError::Internal(e.into()))?
    else {
        return Err(AppError::NotFound);
    };

    let Some(target) = version_targets::Entity::find_by_id(&vt_id)
        .filter(version_targets::Column::MediaItemId.eq(&item_id))
        .one(&state.db)
        .await
        .map_err(|e| AppError::Internal(e.into()))?
    else {
        return Err(AppError::NotFound);
    };

    if let Some(ep_ids) = body.episode_ids.as_deref()
        && !ep_ids.is_empty()
    {
        let valid_count = episodes::Entity::find()
            .filter(episodes::Column::MediaItemId.eq(&item.id))
            .filter(episodes::Column::Id.is_in(ep_ids.to_vec()))
            .all(&state.db)
            .await
            .map_err(|e| AppError::Internal(e.into()))?
            .len();
        let unique_requested: HashSet<&str> = ep_ids.iter().map(String::as_str).collect();
        if valid_count != unique_requested.len() {
            return Err(AppError::BadRequest(
                "One or more episode_ids do not belong to this media item".to_string(),
            ));
        }
    }

    let mut target_model = target;

    if let Some(preset) = body.preset.as_deref() {
        let normalized = normalize_monitor_preset(Some(preset), "all");
        let mut active: version_targets::ActiveModel = target_model.clone().into();
        active.monitor_preset = Set(normalized.clone());
        if normalized != "none" && !target_model.monitored {
            active.monitored = Set(true);
        }
        active.updated_at = Set(Utc::now().fixed_offset());
        target_model = active
            .update(&state.db)
            .await
            .map_err(|e| AppError::Internal(e.into()))?;

        apply_monitor_preset_to_target(&state.db, &item.id, &target_model.id, &normalized)
            .await
            .map_err(AppError::Internal)?;
    }

    if body.preset.is_none()
        && body.season_number.is_none()
        && body.episode_ids.as_ref().is_none_or(Vec::is_empty)
        && let Some(monitored) = body.monitored
    {
        let mut active: version_targets::ActiveModel = target_model.clone().into();
        active.monitored = Set(monitored);
        active.updated_at = Set(Utc::now().fixed_offset());
        target_model = active
            .update(&state.db)
            .await
            .map_err(|e| AppError::Internal(e.into()))?;
    }

    if (body.season_number.is_some() || body.episode_ids.as_ref().is_some_and(|v| !v.is_empty()))
        && let Some(monitored) = body.monitored
    {
        let txn = state
            .db
            .begin()
            .await
            .map_err(|e| AppError::Internal(e.into()))?;

        let mut newly_monitored_ep_ids: HashSet<String> = HashSet::new();

        if let Some(season_num) = body.season_number {
            let eps = episodes::Entity::find()
                .filter(episodes::Column::MediaItemId.eq(&item.id))
                .filter(episodes::Column::SeasonNumber.eq(season_num))
                .all(&txn)
                .await
                .map_err(|e| AppError::Internal(e.into()))?;

            for ep in eps {
                upsert_target_episode_monitored(&txn, &target_model.id, &ep.id, monitored).await?;
                if monitored {
                    newly_monitored_ep_ids.insert(ep.id);
                }
            }
        }

        if let Some(ep_ids) = body.episode_ids.as_deref() {
            for ep_id in ep_ids {
                upsert_target_episode_monitored(&txn, &target_model.id, ep_id, monitored).await?;
                if monitored {
                    newly_monitored_ep_ids.insert(ep_id.clone());
                }
            }
        }

        if monitored && !target_model.monitored && !newly_monitored_ep_ids.is_empty() {
            backfill_unmonitored_sibling_episodes(
                &txn,
                &item.id,
                &target_model.id,
                &newly_monitored_ep_ids,
            )
            .await?;

            let mut active: version_targets::ActiveModel = target_model.clone().into();
            active.monitored = Set(true);
            active.updated_at = Set(Utc::now().fixed_offset());
            active
                .update(&txn)
                .await
                .map_err(|e| AppError::Internal(e.into()))?;
        }

        txn.commit()
            .await
            .map_err(|e| AppError::Internal(e.into()))?;
    }

    crate::routes::calendar::invalidate_calendar_cache();
    crate::routes::system::invalidate_dashboard_cache();
    crate::routes::library_browse::invalidate_browse_cache();

    Ok(Json(build_media_item_view(&state, item, true).await?))
}

/// Before promoting an unmonitored `version_target` to `monitored = true`, ensure every sibling
/// episode that lacks an explicit `version_target_episodes` row is recorded as `monitored = false`
/// so untouched seasons/episodes never flip to monitored via the default fallback.
pub(crate) async fn backfill_unmonitored_sibling_episodes<C: sea_orm::ConnectionTrait>(
    db: &C,
    media_item_id: &str,
    vt_id: &str,
    newly_monitored_ep_ids: &HashSet<String>,
) -> Result<(), AppError> {
    let all_item_eps = episodes::Entity::find()
        .filter(episodes::Column::MediaItemId.eq(media_item_id))
        .all(db)
        .await
        .map_err(|e| AppError::Internal(e.into()))?;

    let existing_vte_ep_ids: HashSet<String> = version_target_episodes::Entity::find()
        .filter(version_target_episodes::Column::VersionTargetId.eq(vt_id))
        .all(db)
        .await
        .map_err(|e| AppError::Internal(e.into()))?
        .into_iter()
        .map(|row| row.episode_id)
        .collect();

    for ep in all_item_eps {
        if newly_monitored_ep_ids.contains(&ep.id) || existing_vte_ep_ids.contains(&ep.id) {
            continue;
        }
        upsert_target_episode_monitored(db, vt_id, &ep.id, false).await?;
    }

    Ok(())
}

async fn upsert_target_episode_monitored<C: sea_orm::ConnectionTrait>(
    db: &C,
    vt_id: &str,
    ep_id: &str,
    monitored: bool,
) -> Result<(), AppError> {
    version_target_episodes::Entity::insert(version_target_episodes::ActiveModel {
        version_target_id: Set(vt_id.to_string()),
        episode_id: Set(ep_id.to_string()),
        monitored: Set(monitored),
    })
    .on_conflict(
        sea_orm::sea_query::OnConflict::columns([
            version_target_episodes::Column::VersionTargetId,
            version_target_episodes::Column::EpisodeId,
        ])
        .update_column(version_target_episodes::Column::Monitored)
        .to_owned(),
    )
    .exec(db)
    .await
    .map_err(|e| AppError::Internal(e.into()))?;
    Ok(())
}

async fn fix_match_media_item(
    State(state): State<Arc<AppState>>,
    auth: AuthUser,
    Path(id): Path<String>,
    Json(body): Json<FixMatchRequest>,
) -> Result<Json<MediaItemView>, AppError> {
    auth.require_permission("library.manage")?;
    if body.tmdb_id <= 0 {
        return Err(AppError::BadRequest(
            "tmdb_id must be a positive integer".to_string(),
        ));
    }

    let Some(item) = media_items::Entity::find_by_id(&id)
        .one(&state.db)
        .await
        .map_err(|e| AppError::Internal(e.into()))?
    else {
        return Err(AppError::NotFound);
    };

    if let Some(other) = media_items::Entity::find()
        .filter(media_items::Column::MediaType.eq(&item.media_type))
        .filter(media_items::Column::TmdbId.eq(body.tmdb_id))
        .one(&state.db)
        .await
        .map_err(|e| AppError::Internal(e.into()))?
        && other.id != item.id
    {
        return merge_media_item_into_existing(&state, item, other).await;
    }

    let Some(api_key) = tmdb::load_api_key(&state.db, &state.secret_key)
        .await
        .map_err(AppError::Internal)?
    else {
        return Err(AppError::BadRequest(
            "TMDB API key is required for Fix Match".to_string(),
        ));
    };
    let tmdb_base = tmdb::load_base_url(&state.db, &state.secret_key).await;
    let tmdb_prefs = tmdb::load_preferences(&state.db, &state.secret_key)
        .await
        .unwrap_or_default();

    let mt = MediaType::parse(&item.media_type).unwrap_or(MediaType::Movies);
    match mt {
        MediaType::Movies => {
            scanner::enrich_movie_details_with_prefs(
                &state.db,
                &state.http_client,
                &tmdb_base,
                &api_key,
                &item.id,
                body.tmdb_id,
                &tmdb_prefs,
            )
            .await
            .map_err(|e| AppError::ServiceUnavailable(format!("TMDB movie lookup failed: {e}")))?;
        }
        _ => {
            // Verify the new TMDB show exists BEFORE deleting old seasons/episodes so a
            // 404/5xx from TMDB never strips an existing show.
            if item.tmdb_id != Some(body.tmdb_id) {
                tmdb::tv_details_with_prefs(
                    &state.http_client,
                    &tmdb_base,
                    &api_key,
                    body.tmdb_id,
                    &tmdb_prefs,
                )
                .await
                .map_err(|e| AppError::ServiceUnavailable(format!("TMDB TV lookup failed: {e}")))?;

                let _ = episodes::Entity::delete_many()
                    .filter(episodes::Column::MediaItemId.eq(&item.id))
                    .exec(&state.db)
                    .await;
                let _ = seasons::Entity::delete_many()
                    .filter(seasons::Column::MediaItemId.eq(&item.id))
                    .exec(&state.db)
                    .await;
                let mut clear_tvmaze: media_items::ActiveModel = item.clone().into();
                clear_tvmaze.tvmaze_id = Set(None);
                clear_tvmaze.broadcast_type = Set(None);
                clear_tvmaze.network_name = Set(None);
                let _ = clear_tvmaze.update(&state.db).await;
            }
            let seasons_list = scanner::enrich_tv_details_summary_with_prefs(
                &state.db,
                &state.http_client,
                &tmdb_base,
                &api_key,
                &item.id,
                body.tmdb_id,
                &tmdb_prefs,
            )
            .await
            .map_err(|e| AppError::ServiceUnavailable(format!("TMDB TV lookup failed: {e}")))?;

            let state_bg = state.clone();
            let item_id_bg = item.id.clone();
            let tmdb_id_bg = body.tmdb_id;
            tokio::spawn(async move {
                if let Err(err) = scanner::enrich_tv_episodes_for_seasons_with_prefs(
                    &state_bg.db,
                    &state_bg.http_client,
                    &tmdb_base,
                    &api_key,
                    &item_id_bg,
                    tmdb_id_bg,
                    &seasons_list,
                    &tmdb_prefs,
                )
                .await
                {
                    tracing::warn!(error = %err, media_item_id = %item_id_bg, "background fix-match episode sync failed");
                }
                let live_targets = version_targets::Entity::find()
                    .filter(version_targets::Column::MediaItemId.eq(&item_id_bg))
                    .all(&state_bg.db)
                    .await
                    .unwrap_or_default();
                for t in live_targets {
                    if let Err(err) = apply_monitor_preset_to_target(
                        &state_bg.db,
                        &item_id_bg,
                        &t.id,
                        &t.monitor_preset,
                    )
                    .await
                    {
                        tracing::warn!(
                            media_item_id = %item_id_bg,
                            version_target_id = %t.id,
                            error = %err,
                            "failed to apply monitor preset after fix-match"
                        );
                    }
                }
                state_bg.events.publish(AppEvent::MediaUpdated {
                    media_item_id: item_id_bg,
                    reason: "fix_match".to_string(),
                });
            });
        }
    }

    let refreshed = media_items::Entity::find_by_id(&id)
        .one(&state.db)
        .await
        .map_err(|e| AppError::Internal(e.into()))?
        .ok_or(AppError::NotFound)?;

    Ok(Json(build_media_item_view(&state, refreshed, true).await?))
}

fn format_unique_version_label(
    base_label: &str,
    edition_key: &str,
    resolution_hint: Option<&str>,
    used_keys: &HashSet<(String, String)>,
) -> String {
    const MAX_LABEL_CHARS: usize = 64;

    let trim_to_limit = |base: &str, suffix: &str| -> String {
        let suffix_chars = suffix.chars().count();
        let max_base = MAX_LABEL_CHARS.saturating_sub(suffix_chars);
        let truncated_base: String = base.trim().chars().take(max_base).collect();
        format!("{}{}", truncated_base.trim_end(), suffix)
    };

    let base = base_label.trim();
    if !used_keys.contains(&(base.to_ascii_lowercase(), edition_key.to_string())) {
        return trim_to_limit(base, "");
    }

    if let Some(res) = resolution_hint.map(str::trim).filter(|s| !s.is_empty())
        && !base.to_ascii_lowercase().contains(&res.to_ascii_lowercase())
    {
        let candidate = trim_to_limit(base, &format!(" ({res})"));
        if !used_keys.contains(&(candidate.to_ascii_lowercase(), edition_key.to_string())) {
            return candidate;
        }
    }

    for n in 2..=999 {
        let candidate = trim_to_limit(base, &format!(" ({n})"));
        if !used_keys.contains(&(candidate.to_ascii_lowercase(), edition_key.to_string())) {
            return candidate;
        }
    }

    trim_to_limit(base, "")
}

async fn merge_media_item_into_existing(
    state: &Arc<AppState>,
    source: media_items::Model,
    target: media_items::Model,
) -> Result<Json<MediaItemView>, AppError> {
    let now = Utc::now().fixed_offset();
    let is_series = source.media_type != "movies";

    let txn = state
        .db
        .begin()
        .await
        .map_err(|e| AppError::Internal(e.into()))?;

    let source_targets = version_targets::Entity::find()
        .filter(version_targets::Column::MediaItemId.eq(&source.id))
        .all(&txn)
        .await
        .map_err(|e| AppError::Internal(e.into()))?;

    let target_targets = version_targets::Entity::find()
        .filter(version_targets::Column::MediaItemId.eq(&target.id))
        .all(&txn)
        .await
        .map_err(|e| AppError::Internal(e.into()))?;

    // For TV / Anime, remap episode_id on source's media_files to target's episodes
    // by (season_number, episode_number) before deleting source's episodes.
    let target_ep_by_num: HashMap<(i32, i32), String> = if is_series {
        episodes::Entity::find()
            .filter(episodes::Column::MediaItemId.eq(&target.id))
            .all(&txn)
            .await
            .map_err(|e| AppError::Internal(e.into()))?
            .into_iter()
            .map(|ep| ((ep.season_number, ep.episode_number), ep.id))
            .collect()
    } else {
        HashMap::new()
    };

    let source_ep_num_by_id: HashMap<String, (i32, i32)> = if is_series {
        episodes::Entity::find()
            .filter(episodes::Column::MediaItemId.eq(&source.id))
            .all(&txn)
            .await
            .map_err(|e| AppError::Internal(e.into()))?
            .into_iter()
            .map(|ep| (ep.id, (ep.season_number, ep.episode_number)))
            .collect()
    } else {
        HashMap::new()
    };

    let mut used_keys: HashSet<(String, String)> = target_targets
        .iter()
        .map(|t| {
            (
                t.label.trim().to_ascii_lowercase(),
                t.edition.as_deref().unwrap_or("").trim().to_ascii_lowercase(),
            )
        })
        .collect();

    let mut moved_targets: Vec<(String, String)> = Vec::new();
    let mut deduped_vt_map: HashMap<String, String> = HashMap::new();

    for src_vt in source_targets {
        let src_ed = src_vt
            .edition
            .as_deref()
            .unwrap_or("")
            .trim()
            .to_ascii_lowercase();

        let src_files = media_files::Entity::find()
            .filter(media_files::Column::VersionTargetId.eq(&src_vt.id))
            .all(&txn)
            .await
            .map_err(|e| AppError::Internal(e.into()))?;

        // Remap episode links for TV/Anime files before moving/merging.
        let mut remapped_files: Vec<media_files::Model> = Vec::with_capacity(src_files.len());
        for f in src_files {
            if is_series && f.episode_id.is_some() {
                let new_ep_id = f
                    .episode_id
                    .as_deref()
                    .and_then(|old_ep_id| source_ep_num_by_id.get(old_ep_id))
                    .and_then(|key| target_ep_by_num.get(key))
                    .cloned();
                let mut active_f: media_files::ActiveModel = f.into();
                active_f.episode_id = Set(new_ep_id);
                let updated = active_f
                    .update(&txn)
                    .await
                    .map_err(|e| AppError::Internal(e.into()))?;
                remapped_files.push(updated);
            } else {
                remapped_files.push(f);
            }
        }

        let matching_existing = target_targets.iter().find(|t| {
            t.library_id == src_vt.library_id
                && t.root_folder_id == src_vt.root_folder_id
                && t.folder_path == src_vt.folder_path
                && t.edition.as_deref().unwrap_or("").trim().to_ascii_lowercase() == src_ed
                && t.quality_profile_id == src_vt.quality_profile_id
        });

        if let Some(existing_vt) = matching_existing {
            let existing_paths: HashSet<String> = media_files::Entity::find()
                .filter(media_files::Column::VersionTargetId.eq(&existing_vt.id))
                .all(&txn)
                .await
                .map_err(|e| AppError::Internal(e.into()))?
                .into_iter()
                .map(|f| f.relative_path)
                .collect();

            for f in remapped_files {
                if existing_paths.contains(&f.relative_path) {
                    media_files::Entity::delete_by_id(&f.id)
                        .exec(&txn)
                        .await
                        .map_err(|e| AppError::Internal(e.into()))?;
                } else {
                    let mut active_f: media_files::ActiveModel = f.into();
                    active_f.version_target_id = Set(existing_vt.id.clone());
                    active_f
                        .update(&txn)
                        .await
                        .map_err(|e| AppError::Internal(e.into()))?;
                }
            }

            deduped_vt_map.insert(src_vt.id.clone(), existing_vt.id.clone());
            version_targets::Entity::delete_by_id(&src_vt.id)
                .exec(&txn)
                .await
                .map_err(|e| AppError::Internal(e.into()))?;
        } else {
            let res_hint = remapped_files
                .iter()
                .find_map(|f| f.resolution.as_deref().filter(|r| !r.trim().is_empty()));
            let final_label =
                format_unique_version_label(&src_vt.label, &src_ed, res_hint, &used_keys);
            used_keys.insert((final_label.to_ascii_lowercase(), src_ed));

            if is_series {
                version_target_episodes::Entity::delete_many()
                    .filter(version_target_episodes::Column::VersionTargetId.eq(&src_vt.id))
                    .exec(&txn)
                    .await
                    .map_err(|e| AppError::Internal(e.into()))?;
                moved_targets.push((src_vt.id.clone(), src_vt.monitor_preset.clone()));
            }

            let mut active_vt: version_targets::ActiveModel = src_vt.into();
            active_vt.media_item_id = Set(target.id.clone());
            active_vt.label = Set(final_label);
            active_vt.updated_at = Set(now);
            active_vt
                .update(&txn)
                .await
                .map_err(|e| AppError::Internal(e.into()))?;
        }
    }

    // Re-point auxiliary references from `source` to `target`.
    let hist_rows = activity_history::Entity::find()
        .filter(activity_history::Column::MediaItemId.eq(&source.id))
        .all(&txn)
        .await
        .map_err(|e| AppError::Internal(e.into()))?;
    for row in hist_rows {
        let new_vt = row
            .version_target_id
            .as_deref()
            .and_then(|old| deduped_vt_map.get(old).cloned())
            .or_else(|| row.version_target_id.clone());
        let mut active: activity_history::ActiveModel = row.into();
        active.media_item_id = Set(Some(target.id.clone()));
        active.version_target_id = Set(new_vt);
        active
            .update(&txn)
            .await
            .map_err(|e| AppError::Internal(e.into()))?;
    }

    let block_rows = download_blocklist::Entity::find()
        .filter(download_blocklist::Column::MediaItemId.eq(&source.id))
        .all(&txn)
        .await
        .map_err(|e| AppError::Internal(e.into()))?;
    for row in block_rows {
        let mut active: download_blocklist::ActiveModel = row.into();
        active.media_item_id = Set(Some(target.id.clone()));
        active
            .update(&txn)
            .await
            .map_err(|e| AppError::Internal(e.into()))?;
    }

    let dl_rows = tracked_downloads::Entity::find()
        .filter(tracked_downloads::Column::MediaItemId.eq(&source.id))
        .all(&txn)
        .await
        .map_err(|e| AppError::Internal(e.into()))?;
    for row in dl_rows {
        let new_vt = row
            .version_target_id
            .as_deref()
            .and_then(|old| deduped_vt_map.get(old).cloned())
            .or_else(|| row.version_target_id.clone());
        let mut active: tracked_downloads::ActiveModel = row.into();
        active.media_item_id = Set(Some(target.id.clone()));
        active.version_target_id = Set(new_vt);
        active
            .update(&txn)
            .await
            .map_err(|e| AppError::Internal(e.into()))?;
    }

    let delayed_rows = pending_delayed_grabs::Entity::find()
        .filter(pending_delayed_grabs::Column::MediaItemId.eq(&source.id))
        .all(&txn)
        .await
        .map_err(|e| AppError::Internal(e.into()))?;
    for row in delayed_rows {
        let new_vt = deduped_vt_map
            .get(&row.version_target_id)
            .cloned()
            .unwrap_or_else(|| row.version_target_id.clone());
        let mut active: pending_delayed_grabs::ActiveModel = row.into();
        active.media_item_id = Set(target.id.clone());
        active.version_target_id = Set(new_vt);
        active
            .update(&txn)
            .await
            .map_err(|e| AppError::Internal(e.into()))?;
    }

    media_items::Entity::delete_by_id(&source.id)
        .exec(&txn)
        .await
        .map_err(|e| AppError::Internal(e.into()))?;

    txn.commit()
        .await
        .map_err(|e| AppError::Internal(e.into()))?;

    if is_series {
        for (vt_id, preset) in moved_targets {
            if let Err(err) =
                apply_monitor_preset_to_target(&state.db, &target.id, &vt_id, &preset).await
            {
                tracing::warn!(
                    media_item_id = %target.id,
                    version_target_id = %vt_id,
                    error = %err,
                    "failed to apply monitor preset after merge fix-match"
                );
            }
        }
    }

    state.events.publish(AppEvent::MediaUpdated {
        media_item_id: target.id.clone(),
        reason: "fix_match_merge".to_string(),
    });

    let refreshed = media_items::Entity::find_by_id(&target.id)
        .one(&state.db)
        .await
        .map_err(|e| AppError::Internal(e.into()))?
        .ok_or(AppError::NotFound)?;

    Ok(Json(build_media_item_view(state, refreshed, true).await?))
}

async fn list_virtual_libraries(
    State(state): State<Arc<AppState>>,
    auth: AuthUser,
    Query(query): Query<ListVirtualLibrariesQuery>,
) -> Result<Json<Vec<VirtualLibraryView>>, AppError> {
    auth.require_permission("library.view")?;
    let mut finder = virtual_libraries::Entity::find();
    if query.enabled_only {
        finder = finder.filter(virtual_libraries::Column::Enabled.eq(true));
    }
    let rows = finder
        .order_by_asc(virtual_libraries::Column::Name)
        .all(&state.db)
        .await
        .map_err(|e| AppError::Internal(e.into()))?;

    Ok(Json(
        rows.into_iter()
            .map(|r| VirtualLibraryView {
                id: r.id,
                name: r.name,
                media_type: r.media_type,
                rules: serde_json::from_str(&r.rules_json).unwrap_or_default(),
                enabled: r.enabled,
            })
            .collect(),
    ))
}

fn normalize_id_list(ids: &[String]) -> Vec<String> {
    let mut out = Vec::new();
    for raw in ids {
        let trimmed = raw.trim();
        if !trimmed.is_empty() && !out.iter().any(|existing: &String| existing == trimmed) {
            out.push(trimmed.to_string());
        }
    }
    out
}

async fn create_virtual_library(
    State(state): State<Arc<AppState>>,
    auth: AuthUser,
    Json(body): Json<UpsertVirtualLibraryRequest>,
) -> Result<(StatusCode, Json<VirtualLibraryView>), AppError> {
    auth.require_permission("system.settings")?;
    let name = body.name.trim().to_string();
    if name.is_empty() || name.len() > 128 {
        return Err(AppError::BadRequest(
            "Virtual library name must be between 1 and 128 characters".to_string(),
        ));
    }

    let media_type = normalize_virtual_media_type(&body.media_type)?;
    let mut rules = body.rules;
    rules.tags = normalize_tags(&rules.tags);
    rules.library_ids = normalize_id_list(&rules.library_ids);
    let rules_json = serde_json::to_string(&rules).unwrap_or_else(|_| "{}".to_string());
    let now = Utc::now().fixed_offset();

    let created = virtual_libraries::ActiveModel {
        id: Set(Uuid::new_v4().to_string()),
        name: Set(name),
        media_type: Set(media_type),
        rules_json: Set(rules_json),
        enabled: Set(body.enabled),
        created_at: Set(now),
        updated_at: Set(now),
    }
    .insert(&state.db)
    .await
    .map_err(|e| AppError::Internal(e.into()))?;

    Ok((
        StatusCode::CREATED,
        Json(VirtualLibraryView {
            id: created.id,
            name: created.name,
            media_type: created.media_type,
            rules,
            enabled: created.enabled,
        }),
    ))
}

async fn update_virtual_library(
    State(state): State<Arc<AppState>>,
    auth: AuthUser,
    Path(id): Path<String>,
    Json(body): Json<UpsertVirtualLibraryRequest>,
) -> Result<Json<VirtualLibraryView>, AppError> {
    auth.require_permission("system.settings")?;
    let Some(existing) = virtual_libraries::Entity::find_by_id(&id)
        .one(&state.db)
        .await
        .map_err(|e| AppError::Internal(e.into()))?
    else {
        return Err(AppError::NotFound);
    };

    let name = body.name.trim().to_string();
    if name.is_empty() || name.len() > 128 {
        return Err(AppError::BadRequest(
            "Virtual library name must be between 1 and 128 characters".to_string(),
        ));
    }
    let media_type = normalize_virtual_media_type(&body.media_type)?;
    let mut rules = body.rules;
    rules.tags = normalize_tags(&rules.tags);
    rules.library_ids = normalize_id_list(&rules.library_ids);
    let rules_json = serde_json::to_string(&rules).unwrap_or_else(|_| "{}".to_string());

    let mut active: virtual_libraries::ActiveModel = existing.into();
    active.name = Set(name);
    active.media_type = Set(media_type);
    active.rules_json = Set(rules_json);
    active.enabled = Set(body.enabled);
    active.updated_at = Set(Utc::now().fixed_offset());

    let updated = active
        .update(&state.db)
        .await
        .map_err(|e| AppError::Internal(e.into()))?;

    Ok(Json(VirtualLibraryView {
        id: updated.id,
        name: updated.name,
        media_type: updated.media_type,
        rules,
        enabled: updated.enabled,
    }))
}

async fn delete_virtual_library(
    State(state): State<Arc<AppState>>,
    auth: AuthUser,
    Path(id): Path<String>,
) -> Result<StatusCode, AppError> {
    auth.require_permission("system.settings")?;
    let res = virtual_libraries::Entity::delete_by_id(&id)
        .exec(&state.db)
        .await
        .map_err(|e| AppError::Internal(e.into()))?;
    if res.rows_affected == 0 {
        return Err(AppError::NotFound);
    }
    Ok(StatusCode::NO_CONTENT)
}

fn normalize_virtual_media_type(raw: &str) -> Result<String, AppError> {
    let trimmed = raw.trim().to_ascii_lowercase();
    if trimmed.is_empty() || trimmed == "any" || trimmed == "all" {
        return Ok("any".to_string());
    }
    MediaType::parse(&trimmed)
        .map(|m| m.as_str().to_string())
        .ok_or_else(|| {
            AppError::BadRequest(
                "media_type must be any, movies, tv, anime, music, audiobooks, or books".to_string(),
            )
        })
}

fn view_matches_virtual_library(
    view: &MediaItemView,
    vl_media_type: &str,
    rules: &VirtualLibraryRules,
) -> bool {
    if vl_media_type != "any" && view.media_type != vl_media_type {
        return false;
    }

    if !rules.library_ids.is_empty()
        && !view
            .versions
            .iter()
            .any(|v| rules.library_ids.iter().any(|id| id == &v.library_id))
    {
        return false;
    }

    if let Some(res) = rules.resolution.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        let res_l = res.to_ascii_lowercase();
        let has_res = view.versions.iter().any(|v| {
            v.files.iter().any(|f| {
                f.resolution
                    .as_deref()
                    .is_some_and(|r| r.eq_ignore_ascii_case(&res_l))
                    || f.quality_tier
                        .as_deref()
                        .is_some_and(|t| t.to_ascii_lowercase().contains(&res_l))
            }) || v
                .quality_profile_name
                .as_deref()
                .is_some_and(|p| {
                    let pl = p.to_ascii_lowercase();
                    (res_l == "2160p" && (pl.contains("4k") || pl.contains("2160") || pl.contains("ultra-hd")))
                        || (res_l == "1080p" && pl.contains("1080"))
                })
        });
        if !has_res {
            return false;
        }
    }

    if let Some(hdr) = rules.hdr_format.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        let hdr_l = hdr.to_ascii_lowercase();
        let has_hdr = view.versions.iter().any(|v| {
            v.files.iter().any(|f| {
                f.hdr_format.as_deref().is_some_and(|h| {
                    if hdr_l == "any_hdr" {
                        !h.trim().is_empty()
                    } else {
                        h.to_ascii_lowercase().contains(&hdr_l)
                    }
                })
            })
        });
        if !has_hdr {
            return false;
        }
    }

    if let Some(pid) = rules
        .quality_profile_id
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        && !view
            .versions
            .iter()
            .any(|v| v.quality_profile_id.as_deref() == Some(pid))
    {
        return false;
    }

    if let Some(lang) = rules.language.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        let lang_l = lang.to_ascii_lowercase();
        let aliases = language_aliases(&lang_l);
        let matches_token = |candidate: &str| {
            let c = candidate.trim().to_ascii_lowercase();
            c == lang_l || aliases.iter().any(|a| *a == c)
        };
        let orig_match = view
            .original_language
            .as_deref()
            .is_some_and(matches_token);
        let audio_match = view.versions.iter().any(|v| {
            v.files
                .iter()
                .any(|f| f.audio_languages.iter().any(|al| matches_token(al)))
        });
        if !orig_match && !audio_match {
            return false;
        }
    }

    if let Some(genre) = rules.genre.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        let g_l = genre.to_ascii_lowercase();
        if !view
            .genres
            .iter()
            .any(|g| g.to_ascii_lowercase().contains(&g_l))
        {
            return false;
        }
    }

    if let Some(rating) = rules
        .content_rating
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        && !view
            .content_rating
            .as_deref()
            .is_some_and(|r| r.eq_ignore_ascii_case(rating))
    {
        return false;
    }

    if !rules.tags.is_empty() {
        let has_tag = rules.tags.iter().any(|wanted| {
            view.tags.iter().any(|t| t.eq_ignore_ascii_case(wanted))
                || view
                    .versions
                    .iter()
                    .any(|v| v.tags.iter().any(|t| t.eq_ignore_ascii_case(wanted)))
        });
        if !has_tag {
            return false;
        }
    }

    if let Some(st) = rules.status.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        let ok = match st {
            "on_disk" => view.versions.iter().any(|v| !v.files.is_empty()),
            "missing" => view.versions.iter().any(|v| v.files.is_empty()),
            "upgrade_wanted" => view
                .versions
                .iter()
                .any(|v| !v.files.is_empty() && !v.cutoff_met),
            "monitored" => view.versions.iter().any(|v| v.monitored),
            "unmonitored" => view.versions.iter().all(|v| !v.monitored),
            _ => true,
        };
        if !ok {
            return false;
        }
    }

    true
}

fn resolution_rank(res: &str) -> u8 {
    match res.to_ascii_lowercase().as_str() {
        "2160p" | "4k" | "uhd" => 4,
        "1080p" => 3,
        "720p" => 2,
        "576p" | "480p" | "sd" => 1,
        _ => 0,
    }
}

fn pick_best_resolution(files: &[media_files::Model]) -> Option<String> {
    files
        .iter()
        .filter_map(|f| f.resolution.as_deref().filter(|s| !s.is_empty()))
        .max_by_key(|r| resolution_rank(r))
        .map(str::to_string)
}

fn pick_best_hdr(files: &[media_files::Model]) -> Option<String> {
    files
        .iter()
        .filter_map(|f| f.hdr_format.as_deref().filter(|s| !s.is_empty()))
        .next()
        .map(str::to_string)
}

async fn list_media_items(
    State(state): State<Arc<AppState>>,
    auth: AuthUser,
    Query(query): Query<LibraryItemsQuery>,
) -> Result<axum::response::Response, AppError> {
    use axum::response::IntoResponse;

    auth.require_permission("library.view")?;

    let virtual_lib = if let Some(vl_id) = query
        .virtual_library_id
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        let Some(vl) = virtual_libraries::Entity::find_by_id(vl_id)
            .one(&state.db)
            .await
            .map_err(|e| AppError::Internal(e.into()))?
        else {
            return Err(AppError::NotFound);
        };
        if !vl.enabled {
            return Err(AppError::NotFound);
        }
        let rules: VirtualLibraryRules = serde_json::from_str(&vl.rules_json).unwrap_or_default();
        Some((vl.media_type, rules))
    } else {
        None
    };

    let mut items_query = media_items::Entity::find().order_by_asc(media_items::Column::SortTitle);
    if let Some(mt) = query.media_type.as_deref().filter(|s| !s.is_empty()) {
        items_query = items_query.filter(media_items::Column::MediaType.eq(mt));
    } else if let Some((ref vl_mt, _)) = virtual_lib
        && vl_mt != "any"
    {
        items_query = items_query.filter(media_items::Column::MediaType.eq(vl_mt.as_str()));
    }

    if let Some(tmdb_id) = query.tmdb_id {
        items_query = items_query.filter(media_items::Column::TmdbId.eq(tmdb_id));
    }
    if let Some(tvdb_id) = query.tvdb_id {
        items_query = items_query.filter(media_items::Column::TvdbId.eq(tvdb_id));
    }
    if let Some(imdb_id) = query
        .imdb_id
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        items_query = items_query.filter(media_items::Column::ImdbId.eq(imdb_id));
    }

    // Early pre-filter by library_id so viewing a single library (e.g. TV Shows) never loads
    // items, targets, or files from other libraries (e.g. 3,500+ movies).
    let library_id_filter = query
        .library_id
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty());

    let items = if let Some(lib_id) = library_id_filter {
        let lib_targets = version_targets::Entity::find()
            .filter(version_targets::Column::LibraryId.eq(lib_id))
            .all(&state.db)
            .await
            .map_err(|e| AppError::Internal(e.into()))?;
        let unique_ids: Vec<String> = lib_targets
            .into_iter()
            .map(|t| t.media_item_id)
            .collect::<HashSet<_>>()
            .into_iter()
            .collect();
        let mut loaded = Vec::with_capacity(unique_ids.len());
        for chunk in unique_ids.chunks(500) {
            let mut q = items_query
                .clone()
                .filter(media_items::Column::Id.is_in(chunk.to_vec()));
            if let Some(mt) = query.media_type.as_deref().filter(|s| !s.is_empty()) {
                q = q.filter(media_items::Column::MediaType.eq(mt));
            }
            let batch = q
                .all(&state.db)
                .await
                .map_err(|e| AppError::Internal(e.into()))?;
            loaded.extend(batch);
        }
        loaded.sort_by(|a, b| a.sort_title.cmp(&b.sort_title));
        loaded
    } else {
        items_query
            .all(&state.db)
            .await
            .map_err(|e| AppError::Internal(e.into()))?
    };

    let search = query
        .q
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_lowercase);

    let filtered_items: Vec<media_items::Model> = items
        .into_iter()
        .filter(|item| {
            search
                .as_ref()
                .is_none_or(|q| item.title.to_lowercase().contains(q))
        })
        .collect();

    if filtered_items.is_empty() {
        let mut res = Json(Vec::<MediaItemView>::new()).into_response();
        res.headers_mut().insert(
            axum::http::HeaderName::from_static("x-total-count"),
            axum::http::HeaderValue::from_static("0"),
        );
        if query.page.is_some() || query.page_size.is_some() {
            let page = query.page.unwrap_or(1).max(1);
            let page_size = query.page_size.unwrap_or(50).clamp(1, 200);
            if let Ok(v) = axum::http::HeaderValue::from_str(&page.to_string()) {
                res.headers_mut()
                    .insert(axum::http::HeaderName::from_static("x-page"), v);
            }
            if let Ok(v) = axum::http::HeaderValue::from_str(&page_size.to_string()) {
                res.headers_mut()
                    .insert(axum::http::HeaderName::from_static("x-page-size"), v);
            }
            res.headers_mut().insert(
                axum::http::HeaderName::from_static("x-has-more"),
                axum::http::HeaderValue::from_static("false"),
            );
        }
        return Ok(res);
    }

    ensure_cutoff_met_populated(&state.db, &state.secret_key)
        .await
        .map_err(AppError::Internal)?;

    // Batch-load quality profile names, version targets, media files, and episode summaries
    // once for the entire listing instead of N+1 queries.
    let profile_names: HashMap<String, String> = quality_profiles::Entity::find()
        .all(&state.db)
        .await
        .map_err(|e| AppError::Internal(e.into()))?
        .into_iter()
        .map(|p| (p.id, p.name))
        .collect();

    let item_ids: Vec<String> = filtered_items.iter().map(|i| i.id.clone()).collect();
    let mut targets_by_item: HashMap<String, Vec<version_targets::Model>> = HashMap::new();
    let mut all_target_ids: Vec<String> = Vec::new();
    for chunk in item_ids.chunks(500) {
        let rows = version_targets::Entity::find()
            .filter(version_targets::Column::MediaItemId.is_in(chunk.to_vec()))
            .all(&state.db)
            .await
            .map_err(|e| AppError::Internal(e.into()))?;
        for t in rows {
            all_target_ids.push(t.id.clone());
            targets_by_item
                .entry(t.media_item_id.clone())
                .or_default()
                .push(t);
        }
    }

    let mut files_by_target: HashMap<String, Vec<media_files::Model>> = HashMap::new();
    for chunk in all_target_ids.chunks(500) {
        let rows = media_files::Entity::find()
            .filter(media_files::Column::VersionTargetId.is_in(chunk.to_vec()))
            .all(&state.db)
            .await
            .map_err(|e| AppError::Internal(e.into()))?;
        for f in rows {
            files_by_target
                .entry(f.version_target_id.clone())
                .or_default()
                .push(f);
        }
    }

    let non_movie_ids: Vec<String> = filtered_items
        .iter()
        .filter(|i| i.media_type != "movies")
        .map(|i| i.id.clone())
        .collect();
    let mut episodes_by_item: HashMap<String, Vec<(String, i32)>> = HashMap::new();
    for chunk in non_movie_ids.chunks(500) {
        let rows = episodes::Entity::find()
            .filter(episodes::Column::MediaItemId.is_in(chunk.to_vec()))
            .filter(episodes::Column::SeasonNumber.gt(0))
            .all(&state.db)
            .await
            .map_err(|e| AppError::Internal(e.into()))?;
        for e in rows {
            episodes_by_item
                .entry(e.media_item_id)
                .or_default()
                .push((e.id, e.season_number));
        }
    }

    let mut out = Vec::with_capacity(filtered_items.len());
    for item in filtered_items {
        let targets = targets_by_item.remove(&item.id).unwrap_or_default();
        if let Some(lib_id) = query.library_id.as_deref().filter(|s| !s.is_empty())
            && !targets.iter().any(|t| t.library_id == lib_id)
        {
            continue;
        }

        let mut versions = Vec::with_capacity(targets.len());
        let mut owned_episode_ids: HashSet<String> = HashSet::new();
        for t in targets {
            let files = files_by_target.remove(&t.id).unwrap_or_default();
            let quality_profile_name = t
                .quality_profile_id
                .as_ref()
                .and_then(|pid| profile_names.get(pid).cloned());
            let cutoff_met = if files.is_empty() {
                false
            } else {
                t.cutoff_met.unwrap_or(false)
            };
            let total_size_bytes: i64 = files.iter().map(|f| f.size_bytes).sum();
            let file_count = files.len();
            let best_resolution = pick_best_resolution(&files);
            let best_hdr = pick_best_hdr(&files);
            let is_compact = query.compact.unwrap_or(false) && virtual_lib.is_none();

            let mut file_views = if is_compact {
                Vec::new()
            } else {
                Vec::with_capacity(files.len())
            };
            for f in files {
                if let Some(ep_id) = &f.episode_id {
                    owned_episode_ids.insert(ep_id.clone());
                }
                if !is_compact {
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
                        quality_tier: f.quality_tier,
                        custom_format_score: f.custom_format_score,
                        edition: f.edition,
                        original_filename: f.original_filename,
                        audio_languages: extract_audio_languages(f.media_info_json.as_deref()),
                    });
                }
            }

            versions.push(VersionTargetView {
                id: t.id,
                library_id: t.library_id,
                root_folder_id: t.root_folder_id,
                label: t.label,
                folder_path: t.folder_path,
                quality_profile_id: t.quality_profile_id,
                quality_profile_name,
                monitored: t.monitored,
                monitor_preset: t.monitor_preset,
                edition: t.edition,
                minimum_availability: t.minimum_availability,
                tags: parse_tags_json(&t.tags_json),
                cutoff_met,
                total_size_bytes,
                file_count,
                best_resolution,
                best_hdr,
                files: file_views,
            });
        }

        let mut season_count: usize = 0;
        let mut episode_count: usize = 0;
        let mut available_episode_count: usize = 0;
        if let Some(ep_rows) = episodes_by_item.remove(&item.id) {
            let mut distinct_seasons: HashSet<i32> = HashSet::new();
            for (ep_id, s_num) in &ep_rows {
                distinct_seasons.insert(*s_num);
                if owned_episode_ids.contains(ep_id) {
                    available_episode_count += 1;
                }
            }
            season_count = distinct_seasons.len();
            episode_count = ep_rows.len();
        }

        let genres: Vec<String> = item
            .genres
            .as_deref()
            .and_then(|s| serde_json::from_str(s).ok())
            .unwrap_or_default();

        let compact_requested = query.compact.unwrap_or(false);
        let compact_overview = if compact_requested {
            item.overview.map(|s| {
                let mut chars = s.chars();
                let prefix: String = chars.by_ref().take(200).collect();
                if chars.next().is_some() {
                    format!("{prefix}…")
                } else {
                    prefix
                }
            })
        } else {
            item.overview
        };

        let mut view = MediaItemView {
            id: item.id,
            media_type: item.media_type,
            tmdb_id: item.tmdb_id,
            tvdb_id: if compact_requested { None } else { item.tvdb_id },
            imdb_id: if compact_requested { None } else { item.imdb_id },
            title: item.title,
            sort_title: item.sort_title,
            year: item.year,
            overview: compact_overview,
            poster_url: item.poster_url,
            backdrop_url: if compact_requested { None } else { item.backdrop_url },
            runtime_mins: item.runtime_mins,
            genres,
            content_rating: item.content_rating,
            original_language: if compact_requested { None } else { item.original_language },
            status: item.status,
            in_cinemas_date: if compact_requested { None } else { item.in_cinemas_date },
            digital_release_date: if compact_requested { None } else { item.digital_release_date },
            physical_release_date: if compact_requested { None } else { item.physical_release_date },
            minimum_availability: item.minimum_availability,
            collection_tmdb_id: if compact_requested { None } else { item.collection_tmdb_id },
            collection_name: item.collection_name,
            series_type: item.series_type,
            use_season_folders: item.use_season_folders,
            broadcast_type: if compact_requested { None } else { item.broadcast_type },
            network_name: if compact_requested { None } else { item.network_name },
            tvmaze_id: if compact_requested { None } else { item.tvmaze_id },
            anilist_id: if compact_requested { None } else { item.anilist_id },
            anidb_id: if compact_requested { None } else { item.anidb_id },
            mal_id: if compact_requested { None } else { item.mal_id },
            episode_ordering: item.episode_ordering,
            tmdb_episode_group_id: if compact_requested { None } else { item.tmdb_episode_group_id },
            aliases: if compact_requested {
                Vec::new()
            } else {
                crate::library::anime::parse_aliases_json(&item.aliases_json)
            },
            tags: parse_tags_json(&item.tags_json),
            last_metadata_sync_at: if compact_requested {
                None
            } else {
                item.last_metadata_sync_at.map(|d| d.to_rfc3339())
            },
            created_at: item.created_at.to_rfc3339(),
            season_count,
            episode_count,
            available_episode_count,
            versions,
            seasons: Vec::new(),
            recycle_bin_path: None,
        };

        if let Some((ref vl_mt, ref vl_rules)) = virtual_lib
            && !view_matches_virtual_library(&view, vl_mt, vl_rules)
        {
            continue;
        }
        // Strip file arrays after virtual-library matching when compact=true
        if compact_requested {
            for v in &mut view.versions {
                v.files.clear();
                v.folder_path.clear();
            }
        }
        if let Some(tag_filter) = query
            .tag
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            let tag_match = view.tags.iter().any(|t| t.eq_ignore_ascii_case(tag_filter))
                || view
                    .versions
                    .iter()
                    .any(|v| v.tags.iter().any(|t| t.eq_ignore_ascii_case(tag_filter)));
            if !tag_match {
                continue;
            }
        }
        if let Some(wanted_mon) = query.monitored {
            let is_mon = view.versions.iter().any(|v| v.monitored);
            if is_mon != wanted_mon {
                continue;
            }
        }
        if let Some(wanted_file) = query.has_file {
            let item_has_file = view.versions.iter().any(|v| v.file_count > 0);
            if item_has_file != wanted_file {
                continue;
            }
        }
        out.push(view);
    }

    // Optional sorting (honor `order=desc` even when `sort` is omitted)
    if query.sort.as_deref().is_some_and(|s| !s.trim().is_empty())
        || query.order.as_deref().is_some_and(|s| !s.trim().is_empty())
    {
        let sort_key = query.sort.as_deref().map(str::trim).unwrap_or("title");
        let desc = query
            .order
            .as_deref()
            .is_some_and(|o| o.eq_ignore_ascii_case("desc"));
        out.sort_by(|a, b| {
            let ord = match sort_key.to_ascii_lowercase().as_str() {
                "year" => a.year.cmp(&b.year).then_with(|| a.sort_title.cmp(&b.sort_title)),
                "created_at" => {
                    let ta = chrono::DateTime::parse_from_rfc3339(&a.created_at)
                        .map(|d| d.with_timezone(&Utc))
                        .ok();
                    let tb = chrono::DateTime::parse_from_rfc3339(&b.created_at)
                        .map(|d| d.with_timezone(&Utc))
                        .ok();
                    ta.cmp(&tb).then_with(|| a.sort_title.cmp(&b.sort_title))
                }
                _ => a.sort_title.cmp(&b.sort_title),
            };
            if desc { ord.reverse() } else { ord }
        });
    }

    let total = out.len();
    let (sliced, page_meta) = if query.page.is_some() || query.page_size.is_some() {
        let page = query.page.unwrap_or(1).max(1);
        let page_size = query.page_size.unwrap_or(50).clamp(1, 200);
        let start = (page - 1).saturating_mul(page_size);
        let items = if start >= total {
            Vec::new()
        } else {
            out.into_iter().skip(start).take(page_size).collect()
        };
        let has_more = start.saturating_add(page_size) < total;
        (items, Some((page, page_size, has_more)))
    } else {
        (out, None)
    };

    let mut res = Json(sliced).into_response();
    if let Ok(val) = axum::http::HeaderValue::from_str(&total.to_string()) {
        res.headers_mut()
            .insert(axum::http::HeaderName::from_static("x-total-count"), val);
    }
    if let Some((page, page_size, has_more)) = page_meta {
        if let Ok(v) = axum::http::HeaderValue::from_str(&page.to_string()) {
            res.headers_mut()
                .insert(axum::http::HeaderName::from_static("x-page"), v);
        }
        if let Ok(v) = axum::http::HeaderValue::from_str(&page_size.to_string()) {
            res.headers_mut()
                .insert(axum::http::HeaderName::from_static("x-page-size"), v);
        }
        res.headers_mut().insert(
            axum::http::HeaderName::from_static("x-has-more"),
            axum::http::HeaderValue::from_static(if has_more { "true" } else { "false" }),
        );
    }
    Ok(res)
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

    let simple_cfgs =
        crate::quality::simple::load_simple_profile_configs(&state.db, &state.secret_key)
            .await
            .unwrap_or_default();
    let bad_groups = crate::quality::simple::load_bad_groups_feed(&state.db, &state.secret_key)
        .await
        .unwrap_or_default();
    let formats: Vec<crate::quality::CustomFormat> = custom_formats::Entity::find()
        .all(&state.db)
        .await
        .map_err(|e| AppError::Internal(e.into()))?
        .into_iter()
        .map(crate::quality::CustomFormat::from_model)
        .collect();
    let profiles = quality_profiles::Entity::find()
        .all(&state.db)
        .await
        .map_err(|e| AppError::Internal(e.into()))?;
    let profile_map: HashMap<String, crate::quality::QualityProfile> = profiles
        .into_iter()
        .map(|p| {
            let mut qp = crate::quality::QualityProfile::from_model(p);
            let sc = simple_cfgs.get(&qp.id).cloned().unwrap_or_else(|| {
                crate::quality::simple::SimpleProfileConfig::for_profile(
                    &qp.source,
                    !qp.format_scores.is_empty(),
                )
            });
            qp.simple_config = Some(sc);
            (qp.id.clone(), qp)
        })
        .collect();

    let mut versions = Vec::with_capacity(targets.len());
    let mut owned_episode_ids: HashSet<String> = HashSet::new();
    // Map (version_target_id, episode_id) -> quality_tier
    let mut target_ep_files: HashMap<(String, String), Option<String>> = HashMap::new();
    // Map (version_target_id, episode_id) -> monitored
    let mut target_ep_monitored: HashMap<(String, String), bool> = HashMap::new();
    let mut target_meta: Vec<(String, String, bool)> = Vec::with_capacity(targets.len());

    for t in targets {
        let files = media_files::Entity::find()
            .filter(media_files::Column::VersionTargetId.eq(&t.id))
            .all(&state.db)
            .await
            .map_err(|e| AppError::Internal(e.into()))?;

        let profile_ref = t
            .quality_profile_id
            .as_ref()
            .and_then(|pid| profile_map.get(pid));
        let cutoff_met = compute_target_cutoff_met_with_formats(
            profile_ref,
            &files,
            &formats,
            &bad_groups.groups,
            item.original_language.as_deref(),
            item.runtime_mins,
        );
        let total_size_bytes: i64 = files.iter().map(|f| f.size_bytes).sum();

        if include_seasons {
            let vte_rows = version_target_episodes::Entity::find()
                .filter(version_target_episodes::Column::VersionTargetId.eq(&t.id))
                .all(&state.db)
                .await
                .map_err(|e| AppError::Internal(e.into()))?;
            for row in vte_rows {
                target_ep_monitored.insert((row.version_target_id, row.episode_id), row.monitored);
            }
        }

        let mut file_views = Vec::with_capacity(files.len());
        for f in files {
            if let Some(ep_id) = &f.episode_id {
                owned_episode_ids.insert(ep_id.clone());
                target_ep_files.insert((t.id.clone(), ep_id.clone()), f.quality_tier.clone());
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
                quality_tier: f.quality_tier,
                custom_format_score: f.custom_format_score,
                edition: f.edition,
                original_filename: f.original_filename,
                audio_languages: extract_audio_languages(f.media_info_json.as_deref()),
            });
        }

        let file_count = file_views.len();
        let best_resolution = file_views.iter().find_map(|f| f.resolution.clone());
        let best_hdr = file_views.iter().find_map(|f| f.hdr_format.clone());
        target_meta.push((t.id.clone(), t.label.clone(), t.monitored));
        versions.push(VersionTargetView {
            id: t.id,
            library_id: t.library_id,
            root_folder_id: t.root_folder_id,
            label: t.label,
            folder_path: t.folder_path,
            quality_profile_id: t.quality_profile_id,
            quality_profile_name: profile_ref.map(|p| p.name.clone()),
            monitored: t.monitored,
            monitor_preset: t.monitor_preset,
            edition: t.edition,
            minimum_availability: t.minimum_availability,
            tags: parse_tags_json(&t.tags_json),
            cutoff_met,
            total_size_bytes,
            file_count,
            best_resolution,
            best_hdr,
            files: file_views,
        });
    }

    let mut season_views = Vec::new();
    let mut season_count: usize = 0;
    let mut episode_count: usize = 0;
    let mut available_episode_count: usize = 0;
    if include_seasons {
        let season_rows = seasons::Entity::find()
            .filter(seasons::Column::MediaItemId.eq(&item.id))
            .order_by_asc(seasons::Column::SeasonNumber)
            .all(&state.db)
            .await
            .map_err(|e| AppError::Internal(e.into()))?;

        for s in season_rows {
            if s.season_number > 0 {
                season_count += 1;
            }
            let ep_rows = episodes::Entity::find()
                .filter(episodes::Column::SeasonId.eq(&s.id))
                .order_by_asc(episodes::Column::EpisodeNumber)
                .all(&state.db)
                .await
                .map_err(|e| AppError::Internal(e.into()))?;

            if s.season_number > 0 {
                episode_count += ep_rows.len();
                available_episode_count += ep_rows
                    .iter()
                    .filter(|e| owned_episode_ids.contains(&e.id))
                    .count();
            }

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
                        let version_status = target_meta
                            .iter()
                            .map(|(vt_id, vt_label, vt_monitored)| {
                                let key = (vt_id.clone(), e.id.clone());
                                let ep_mon = target_ep_monitored
                                    .get(&key)
                                    .copied()
                                    .unwrap_or(*vt_monitored && e.season_number > 0);
                                let ep_file_tier = target_ep_files.get(&key);
                                EpisodeVersionStatus {
                                    version_target_id: vt_id.clone(),
                                    label: vt_label.clone(),
                                    monitored: ep_mon,
                                    has_file: ep_file_tier.is_some(),
                                    quality_tier: ep_file_tier.cloned().flatten(),
                                }
                            })
                            .collect();
                        EpisodeView {
                            id: e.id,
                            season_number: e.season_number,
                            episode_number: e.episode_number,
                            absolute_number: e.absolute_number,
                            title: e.title,
                            overview: e.overview,
                            air_date: e.air_date,
                            air_timestamp: e.air_timestamp.map(|d| d.to_rfc3339()),
                            runtime_mins: e.runtime_mins,
                            has_file,
                            version_status,
                        }
                    })
                    .collect(),
            });
        }
    } else if item.media_type != "movies" {
        let ep_rows = episodes::Entity::find()
            .filter(episodes::Column::MediaItemId.eq(&item.id))
            .filter(episodes::Column::SeasonNumber.gt(0))
            .all(&state.db)
            .await
            .map_err(|e| AppError::Internal(e.into()))?;
        let mut distinct_seasons: HashSet<i32> = HashSet::new();
        for e in &ep_rows {
            distinct_seasons.insert(e.season_number);
            if owned_episode_ids.contains(&e.id) {
                available_episode_count += 1;
            }
        }
        season_count = distinct_seasons.len();
        episode_count = ep_rows.len();
    }

    let genres: Vec<String> = item
        .genres
        .as_deref()
        .and_then(|s| serde_json::from_str(s).ok())
        .unwrap_or_default();

    let recycle_bin_path = if include_seasons {
        crate::library::media_management::load_config(&state.db, &state.secret_key)
            .await
            .ok()
            .and_then(|cfg| cfg.recycle_bin_path)
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
    } else {
        None
    };

    Ok(MediaItemView {
        id: item.id,
        media_type: item.media_type,
        tmdb_id: item.tmdb_id,
        tvdb_id: item.tvdb_id,
        imdb_id: item.imdb_id,
        title: item.title,
        sort_title: item.sort_title,
        year: item.year,
        overview: item.overview,
        poster_url: item.poster_url,
        backdrop_url: item.backdrop_url,
        runtime_mins: item.runtime_mins,
        genres,
        content_rating: item.content_rating,
        original_language: item.original_language,
        status: item.status,
        in_cinemas_date: item.in_cinemas_date,
        digital_release_date: item.digital_release_date,
        physical_release_date: item.physical_release_date,
        minimum_availability: item.minimum_availability,
        collection_tmdb_id: item.collection_tmdb_id,
        collection_name: item.collection_name,
        series_type: item.series_type,
        use_season_folders: item.use_season_folders,
        broadcast_type: item.broadcast_type,
        network_name: item.network_name,
        tvmaze_id: item.tvmaze_id,
        anilist_id: item.anilist_id,
        anidb_id: item.anidb_id,
        mal_id: item.mal_id,
        episode_ordering: item.episode_ordering,
        tmdb_episode_group_id: item.tmdb_episode_group_id,
        aliases: crate::library::anime::parse_aliases_json(&item.aliases_json),
        tags: parse_tags_json(&item.tags_json),
        last_metadata_sync_at: item.last_metadata_sync_at.map(|d| d.to_rfc3339()),
        created_at: item.created_at.to_rfc3339(),
        season_count,
        episode_count,
        available_episode_count,
        versions,
        seasons: season_views,
        recycle_bin_path,
    })
}

async fn list_media_episode_groups(
    State(state): State<Arc<AppState>>,
    auth: AuthUser,
    Path(id): Path<String>,
) -> Result<Json<Vec<tmdb::TmdbEpisodeGroupSummary>>, AppError> {
    auth.require_permission("library.view")?;
    let Some(item) = media_items::Entity::find_by_id(&id)
        .one(&state.db)
        .await
        .map_err(|e| AppError::Internal(e.into()))?
    else {
        return Err(AppError::NotFound);
    };
    let Some(tmdb_id) = item.tmdb_id else {
        return Ok(Json(Vec::new()));
    };
    let base_url = tmdb::load_base_url(&state.db, &state.secret_key).await;
    let Some(api_key) = tmdb::load_api_key(&state.db, &state.secret_key)
        .await
        .map_err(AppError::Internal)?
    else {
        return Err(AppError::BadRequest(
            "TMDB API key is not configured".to_string(),
        ));
    };
    let groups = tmdb::tv_episode_groups(&state.http_client, &base_url, &api_key, tmdb_id)
        .await
        .map_err(|e| AppError::BadRequest(e.to_string()))?;
    Ok(Json(groups))
}

#[derive(Deserialize)]
struct UpdateEpisodeOrderingRequest {
    episode_ordering: String,
    #[serde(default)]
    tmdb_episode_group_id: Option<String>,
}

async fn update_media_episode_ordering(
    State(state): State<Arc<AppState>>,
    auth: AuthUser,
    Path(id): Path<String>,
    Json(body): Json<UpdateEpisodeOrderingRequest>,
) -> Result<Json<MediaItemView>, AppError> {
    auth.require_permission("library.manage")?;
    let Some(item) = media_items::Entity::find_by_id(&id)
        .one(&state.db)
        .await
        .map_err(|e| AppError::Internal(e.into()))?
    else {
        return Err(AppError::NotFound);
    };

    let ordering = crate::library::anime::normalize_episode_ordering(&body.episode_ordering);
    if ordering == crate::library::anime::ORDERING_TMDB_EPISODE_GROUP {
        let group_id = body
            .tmdb_episode_group_id
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .ok_or_else(|| {
                AppError::BadRequest(
                    "tmdb_episode_group_id is required for tmdb_episode_group ordering".to_string(),
                )
            })?;
        crate::library::anime::apply_tmdb_episode_group(
            &state.db,
            &state.secret_key,
            &state.http_client,
            &id,
            group_id,
        )
        .await
        .map_err(|e| AppError::BadRequest(e.to_string()))?;
    } else {
        let mut am: media_items::ActiveModel = item.into();
        am.episode_ordering = Set(ordering.to_string());
        am.tmdb_episode_group_id = Set(None);
        am.updated_at = Set(Utc::now().fixed_offset());
        am.update(&state.db)
            .await
            .map_err(|e| AppError::Internal(e.into()))?;
    }

    let updated = media_items::Entity::find_by_id(&id)
        .one(&state.db)
        .await
        .map_err(|e| AppError::Internal(e.into()))?
        .ok_or(AppError::NotFound)?;
    let view = build_media_item_view(&state, updated, true).await?;
    Ok(Json(view))
}

async fn enrich_media_anime(
    State(state): State<Arc<AppState>>,
    auth: AuthUser,
    Path(id): Path<String>,
) -> Result<Json<crate::library::anime::AnimeEnrichSummary>, AppError> {
    auth.require_permission("library.manage")?;
    let summary = crate::library::anime::enrich_anime_media_item(
        &state.db,
        &state.secret_key,
        &state.http_client,
        &id,
    )
    .await
    .map_err(|e| AppError::BadRequest(e.to_string()))?;
    Ok(Json(summary))
}

#[derive(Serialize)]
struct MediaAnimeRelationView {
    relation_type: String,
    anilist_id: i32,
    title: String,
    format: Option<String>,
    local_media_item_id: Option<String>,
}

async fn get_media_anime_relations(
    State(state): State<Arc<AppState>>,
    auth: AuthUser,
    Path(id): Path<String>,
) -> Result<Json<Vec<MediaAnimeRelationView>>, AppError> {
    auth.require_permission("library.view")?;
    let Some(item) = media_items::Entity::find_by_id(&id)
        .one(&state.db)
        .await
        .map_err(|e| AppError::Internal(e.into()))?
    else {
        return Err(AppError::NotFound);
    };
    let Some(al_id) = item.anilist_id else {
        return Ok(Json(Vec::new()));
    };
    let anilist_url = crate::library::anime::load_anilist_url(&state.db, &state.secret_key)
        .await
        .map_err(AppError::Internal)?;
    let Some(info) =
        crate::library::anime::fetch_anilist_by_id(&state.http_client, &anilist_url, al_id)
            .await
            .map_err(|e| AppError::BadRequest(e.to_string()))?
    else {
        return Ok(Json(Vec::new()));
    };

    let rel_ids: Vec<i32> = info.relations.iter().map(|r| r.anilist_id).collect();
    let local_by_al: HashMap<i32, String> = if rel_ids.is_empty() {
        HashMap::new()
    } else {
        media_items::Entity::find()
            .filter(media_items::Column::AnilistId.is_in(rel_ids))
            .all(&state.db)
            .await
            .map_err(|e| AppError::Internal(e.into()))?
            .into_iter()
            .filter_map(|m| m.anilist_id.map(|a| (a, m.id)))
            .collect()
    };

    let views = info
        .relations
        .into_iter()
        .map(|r| {
            let local_media_item_id = local_by_al.get(&r.anilist_id).cloned();
            MediaAnimeRelationView {
                relation_type: r.relation_type,
                anilist_id: r.anilist_id,
                title: r.title,
                format: r.format,
                local_media_item_id,
            }
        })
        .collect();

    Ok(Json(views))
}

async fn get_media_seadex(
    State(state): State<Arc<AppState>>,
    auth: AuthUser,
    Path(id): Path<String>,
) -> Result<Json<Option<crate::quality::seadex::SeaDexEntry>>, AppError> {
    auth.require_permission("library.view")?;
    let Some(item) = media_items::Entity::find_by_id(&id)
        .one(&state.db)
        .await
        .map_err(|e| AppError::Internal(e.into()))?
    else {
        return Err(AppError::NotFound);
    };
    let Some(al_id) = item.anilist_id else {
        return Ok(Json(None));
    };
    let entry = crate::quality::seadex::fetch_seadex_entry(
        &state.db,
        &state.secret_key,
        &state.http_client,
        al_id,
    )
    .await
    .map_err(|e| AppError::BadRequest(e.to_string()))?;
    Ok(Json(entry))
}

#[derive(Deserialize, Default)]
struct SyncAnimeMappingsRequest {
    #[serde(default)]
    force: bool,
}

async fn sync_anime_mappings(
    State(state): State<Arc<AppState>>,
    auth: AuthUser,
    body: Option<Json<SyncAnimeMappingsRequest>>,
) -> Result<Json<crate::library::anime::AnimeMappingSyncSummary>, AppError> {
    auth.require_permission("system.settings")?;
    let force = body.map(|Json(b)| b.force).unwrap_or(false);
    let summary = crate::library::anime::sync_fribb_mappings(
        &state.db,
        &state.secret_key,
        &state.http_client,
        force,
    )
    .await
    .map_err(|e| AppError::BadRequest(e.to_string()))?;
    Ok(Json(summary))
}

#[derive(Deserialize, Default)]
struct BulkEditMediaRequest {
    media_item_ids: Vec<String>,
    #[serde(default)]
    library_id: Option<String>,
    #[serde(default)]
    monitored: Option<bool>,
    #[serde(default)]
    quality_profile_id: Option<String>,
    #[serde(default)]
    root_folder_id: Option<String>,
    #[serde(default)]
    minimum_availability: Option<String>,
    /// Season Pass preset (`all`, `future`, `missing`, `existing`, `first_season`, `latest_season`, `pilot`, `none`)
    #[serde(default)]
    monitor_preset: Option<String>,
    /// `"add"` | `"remove"` | `"replace"`
    #[serde(default)]
    tag_mode: Option<String>,
    #[serde(default)]
    tags: Vec<String>,
    #[serde(default)]
    delete: bool,
    #[serde(default)]
    delete_files: bool,
    #[serde(default)]
    add_exclusion: bool,
}

#[derive(Serialize)]
struct BulkEditMediaResponse {
    updated_items: usize,
    updated_targets: usize,
    deleted_items: usize,
}

async fn bulk_edit_media_items(
    State(state): State<Arc<AppState>>,
    auth: AuthUser,
    Json(req): Json<BulkEditMediaRequest>,
) -> Result<Json<BulkEditMediaResponse>, AppError> {
    if req.delete {
        auth.require_permission("library.delete")?;
        if req.delete_files
            && crate::library::media_management::is_read_only_effective(
                &state.db,
                &state.secret_key,
                state.config.read_only_mode,
            )
            .await
        {
            return Err(AppError::Forbidden(
                "Read-Only Safe Mode is enabled: deleting files on disk is blocked.".to_string(),
            ));
        }
    } else {
        auth.require_permission("library.manage")?;
    }

    let ids: Vec<String> = req
        .media_item_ids
        .into_iter()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .collect::<HashSet<_>>()
        .into_iter()
        .collect();
    if ids.is_empty() {
        return Err(AppError::BadRequest(
            "At least one media_item_id is required".to_string(),
        ));
    }

    if let Some(ref qp_id) = req.quality_profile_id
        && !qp_id.trim().is_empty()
        && quality_profiles::Entity::find_by_id(qp_id.trim())
            .one(&state.db)
            .await
            .map_err(|e| AppError::Internal(e.into()))?
            .is_none()
    {
        return Err(AppError::BadRequest(format!(
            "Quality profile '{}' not found",
            qp_id
        )));
    }

    let validated_rf = if let Some(ref rf_id) = req.root_folder_id
        && !rf_id.trim().is_empty()
    {
        let rf = root_folders::Entity::find_by_id(rf_id.trim())
            .one(&state.db)
            .await
            .map_err(|e| AppError::Internal(e.into()))?
            .ok_or_else(|| AppError::BadRequest(format!("Root folder '{}' not found", rf_id)))?;
        Some(rf)
    } else {
        None
    };

    let norm_tags = normalize_tags(&req.tags);
    let tag_mode = req
        .tag_mode
        .as_deref()
        .map(|s| s.trim().to_ascii_lowercase());
    let norm_min_avail = req
        .minimum_availability
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|v| normalize_min_availability(Some(v), "released"));
    let norm_preset = req
        .monitor_preset
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|v| normalize_monitor_preset(Some(v), "all"));

    let now = Utc::now().fixed_offset();
    let mut updated_items = 0usize;
    let mut updated_targets = 0usize;
    let mut deleted_items = 0usize;

    for item_id in ids {
        let Some(item) = media_items::Entity::find_by_id(&item_id)
            .one(&state.db)
            .await
            .map_err(|e| AppError::Internal(e.into()))?
        else {
            continue;
        };

        let mut target_q =
            version_targets::Entity::find().filter(version_targets::Column::MediaItemId.eq(&item_id));
        if let Some(ref lib_id) = req.library_id
            && !lib_id.trim().is_empty()
        {
            target_q = target_q.filter(version_targets::Column::LibraryId.eq(lib_id.trim()));
        }
        let targets = target_q
            .all(&state.db)
            .await
            .map_err(|e| AppError::Internal(e.into()))?;

        if req.delete {
            for vt in &targets {
                if req.delete_files {
                    delete_target_files_on_disk(
                        &state.db,
                        &state.secret_key,
                        vt,
                        std::slice::from_ref(&vt.id),
                    )
                    .await;
                }
                let _ = version_targets::Entity::delete_by_id(&vt.id)
                    .exec(&state.db)
                    .await;
            }
            let remaining = version_targets::Entity::find()
                .filter(version_targets::Column::MediaItemId.eq(&item_id))
                .all(&state.db)
                .await
                .map_err(|e| AppError::Internal(e.into()))?;
            if remaining.is_empty() {
                if req.add_exclusion
                    && let Some(tmdb_id) = item.tmdb_id
                {
                    let exists = import_exclusions::Entity::find()
                        .filter(import_exclusions::Column::MediaType.eq(&item.media_type))
                        .filter(import_exclusions::Column::TmdbId.eq(tmdb_id))
                        .one(&state.db)
                        .await
                        .map_err(|e| AppError::Internal(e.into()))?;
                    if exists.is_none() {
                        let _ = import_exclusions::ActiveModel {
                            id: Set(Uuid::new_v4().to_string()),
                            media_type: Set(item.media_type.clone()),
                            tmdb_id: Set(tmdb_id),
                            title: Set(item.title.clone()),
                            year: Set(item.year),
                            created_at: Set(now),
                        }
                        .insert(&state.db)
                        .await;
                    }
                }
                let _ = media_items::Entity::delete_by_id(&item_id)
                    .exec(&state.db)
                    .await;
                deleted_items += 1;
            }
            continue;
        }

        let mut item_changed = false;
        let mut item_active: media_items::ActiveModel = item.clone().into();
        if let Some(ref mode) = tag_mode {
            let mut cur_tags = parse_tags_json(&item.tags_json);
            match mode.as_str() {
                "add" => {
                    for t in &norm_tags {
                        if !cur_tags.iter().any(|c| c.eq_ignore_ascii_case(t)) {
                            cur_tags.push(t.clone());
                        }
                    }
                }
                "remove" => {
                    cur_tags.retain(|c| !norm_tags.iter().any(|t| t.eq_ignore_ascii_case(c)));
                }
                "replace" => {
                    cur_tags = norm_tags.clone();
                }
                _ => {}
            }
            item_active.tags_json =
                Set(serde_json::to_string(&cur_tags).unwrap_or_else(|_| "[]".to_string()));
            item_changed = true;
        }
        if item.media_type.eq_ignore_ascii_case("movies")
            && let Some(ref min_av) = norm_min_avail
        {
            item_active.minimum_availability = Set(min_av.clone());
            item_changed = true;
        }
        if item_changed {
            item_active.updated_at = Set(now);
            item_active
                .update(&state.db)
                .await
                .map_err(|e| AppError::Internal(e.into()))?;
            updated_items += 1;
        }

        for vt in targets {
            let mut vt_changed = false;
            let mut active: version_targets::ActiveModel = vt.clone().into();
            if let Some(mon) = req.monitored {
                active.monitored = Set(mon);
                vt_changed = true;
            }
            if let Some(ref qp_id) = req.quality_profile_id
                && !qp_id.trim().is_empty()
            {
                active.quality_profile_id = Set(Some(qp_id.trim().to_string()));
                active.cutoff_met = Set(None);
                vt_changed = true;
            }
            if let Some(ref rf) = validated_rf
                && rf.library_id == vt.library_id
            {
                active.root_folder_id = Set(rf.id.clone());
                vt_changed = true;
            }
            if item.media_type.eq_ignore_ascii_case("movies")
                && let Some(ref min_av) = norm_min_avail
            {
                active.minimum_availability = Set(Some(min_av.clone()));
                vt_changed = true;
            }
            if !item.media_type.eq_ignore_ascii_case("movies")
                && let Some(ref preset) = norm_preset
            {
                active.monitor_preset = Set(preset.clone());
                vt_changed = true;
            }
            if vt_changed {
                active.updated_at = Set(now);
                active
                    .update(&state.db)
                    .await
                    .map_err(|e| AppError::Internal(e.into()))?;
                updated_targets += 1;
            }
            if !item.media_type.eq_ignore_ascii_case("movies")
                && let Some(ref preset) = norm_preset
            {
                let _ = apply_monitor_preset_to_target(&state.db, &item_id, &vt.id, preset).await;
            }
        }
    }

    Ok(Json(BulkEditMediaResponse {
        updated_items,
        updated_targets,
        deleted_items,
    }))
}

#[derive(Debug, Deserialize)]
pub(crate) struct UnmatchedQuery {
    library_id: Option<String>,
    count_only: Option<bool>,
}

#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct UnmatchedItemView {
    pub id: String,
    pub title: String,
    pub year: Option<i32>,
    pub media_type: String,
    pub library_id: Option<String>,
    pub library_name: Option<String>,
    pub folder_path: Option<String>,
    pub sample_file: Option<String>,
    pub file_count: usize,
    pub total_size_bytes: i64,
}

#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct UnmatchedFileView {
    pub file_id: String,
    pub media_item_id: String,
    pub media_title: String,
    pub media_year: Option<i32>,
    pub media_type: String,
    pub tmdb_id: Option<i32>,
    pub library_id: String,
    pub library_name: String,
    pub version_target_id: String,
    pub version_label: String,
    pub relative_path: String,
    pub size_bytes: i64,
    pub resolution: Option<String>,
    pub video_codec: Option<String>,
    pub audio_codec: Option<String>,
}

#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct UnmatchedMediaResponse {
    pub unmatched_items: Vec<UnmatchedItemView>,
    pub unmatched_files: Vec<UnmatchedFileView>,
    pub total_count: usize,
}

#[utoipa::path(
    get,
    path = "/api/v1/library/unmatched",
    tag = "Library",
    params(
        ("library_id" = Option<String>, Query, description = "Optional library ID filter")
    ),
    responses(
        (status = 200, description = "Unmatched titles (no TMDB ID) and unmatched TV/anime episode files", body = UnmatchedMediaResponse)
    ),
    security(("BearerAuth" = []), ("ApiKeyAuth" = []))
)]
pub(crate) async fn list_unmatched_media(
    State(state): State<Arc<AppState>>,
    auth: AuthUser,
    Query(query): Query<UnmatchedQuery>,
) -> Result<Json<UnmatchedMediaResponse>, AppError> {
    auth.require_permission("library.view")?;

    let filter_lib_id = query
        .library_id
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty());

    let all_libs = libraries::Entity::find()
        .all(&state.db)
        .await
        .map_err(|e| AppError::Internal(e.into()))?;
    let lib_map: HashMap<String, libraries::Model> =
        all_libs.into_iter().map(|l| (l.id.clone(), l)).collect();

    // Fast path for sidebar badge polling (`?count_only=true`): count via SQL without loading full rows
    if query.count_only.unwrap_or(false) && filter_lib_id.is_none() {
        let unmatched_items_count = media_items::Entity::find()
            .filter(media_items::Column::TmdbId.is_null())
            .count(&state.db)
            .await
            .map_err(|e| AppError::Internal(e.into()))? as usize;

        let non_movie_lib_ids: Vec<String> = lib_map
            .values()
            .filter(|l| !l.media_type.eq_ignore_ascii_case("movies"))
            .map(|l| l.id.clone())
            .collect();

        let mut unmatched_files_count = 0usize;
        if !non_movie_lib_ids.is_empty() {
            let non_movie_vt_ids: Vec<String> = version_targets::Entity::find()
                .filter(version_targets::Column::LibraryId.is_in(non_movie_lib_ids))
                .all(&state.db)
                .await
                .map_err(|e| AppError::Internal(e.into()))?
                .into_iter()
                .map(|t| t.id)
                .collect();
            for chunk in non_movie_vt_ids.chunks(500) {
                let c = media_files::Entity::find()
                    .filter(media_files::Column::VersionTargetId.is_in(chunk.iter().cloned()))
                    .filter(media_files::Column::EpisodeId.is_null())
                    .count(&state.db)
                    .await
                    .map_err(|e| AppError::Internal(e.into()))?;
                unmatched_files_count += c as usize;
            }
        }

        return Ok(Json(UnmatchedMediaResponse {
            unmatched_items: Vec::new(),
            unmatched_files: Vec::new(),
            total_count: unmatched_items_count + unmatched_files_count,
        }));
    }

    // 1. Unmatched titles: media_items with tmdb_id IS NULL
    let raw_unmatched_items = media_items::Entity::find()
        .filter(media_items::Column::TmdbId.is_null())
        .order_by_asc(media_items::Column::SortTitle)
        .all(&state.db)
        .await
        .map_err(|e| AppError::Internal(e.into()))?;

    let mut unmatched_items = Vec::new();
    if !raw_unmatched_items.is_empty() {
        let item_ids: Vec<String> = raw_unmatched_items.iter().map(|i| i.id.clone()).collect();
        let mut item_targets: HashMap<String, Vec<version_targets::Model>> = HashMap::new();
        let mut all_vt_ids: Vec<String> = Vec::new();
        for chunk in item_ids.chunks(500) {
            let vts = version_targets::Entity::find()
                .filter(version_targets::Column::MediaItemId.is_in(chunk.iter().cloned()))
                .all(&state.db)
                .await
                .map_err(|e| AppError::Internal(e.into()))?;
            for vt in vts {
                all_vt_ids.push(vt.id.clone());
                item_targets
                    .entry(vt.media_item_id.clone())
                    .or_default()
                    .push(vt);
            }
        }

        let mut files_by_vt: HashMap<String, Vec<media_files::Model>> = HashMap::new();
        for chunk in all_vt_ids.chunks(500) {
            let files = media_files::Entity::find()
                .filter(media_files::Column::VersionTargetId.is_in(chunk.iter().cloned()))
                .all(&state.db)
                .await
                .map_err(|e| AppError::Internal(e.into()))?;
            for f in files {
                files_by_vt
                    .entry(f.version_target_id.clone())
                    .or_default()
                    .push(f);
            }
        }

        for item in raw_unmatched_items {
            let targets = item_targets.remove(&item.id).unwrap_or_default();
            if let Some(lib_filter) = filter_lib_id
                && !targets.iter().any(|t| t.library_id == lib_filter)
            {
                continue;
            }
            let primary_vt = filter_lib_id
                .and_then(|lf| targets.iter().find(|t| t.library_id == lf))
                .or_else(|| targets.first());
            let library_id = primary_vt.map(|t| t.library_id.clone());
            let library_name = library_id
                .as_deref()
                .and_then(|id| lib_map.get(id))
                .map(|l| l.name.clone());
            let folder_path = primary_vt.map(|t| t.folder_path.clone());

            let mut file_count = 0usize;
            let mut total_size_bytes = 0i64;
            let mut sample_file: Option<String> = None;
            for vt in &targets {
                if let Some(files) = files_by_vt.get(&vt.id) {
                    for f in files {
                        file_count += 1;
                        total_size_bytes += f.size_bytes;
                        if sample_file.is_none() {
                            sample_file = Some(f.relative_path.clone());
                        }
                    }
                }
            }

            unmatched_items.push(UnmatchedItemView {
                id: item.id,
                title: item.title,
                year: item.year,
                media_type: item.media_type,
                library_id,
                library_name,
                folder_path,
                sample_file,
                file_count,
                total_size_bytes,
            });
        }
    }

    // 2. Unmatched episode files: media_files with episode_id IS NULL inside non-movie libraries
    let non_movie_lib_ids: Vec<String> = lib_map
        .values()
        .filter(|l| !l.media_type.eq_ignore_ascii_case("movies"))
        .filter(|l| filter_lib_id.is_none_or(|lf| l.id == lf))
        .map(|l| l.id.clone())
        .collect();

    let mut unmatched_files = Vec::new();
    if !non_movie_lib_ids.is_empty() {
        let non_movie_targets = version_targets::Entity::find()
            .filter(version_targets::Column::LibraryId.is_in(non_movie_lib_ids))
            .all(&state.db)
            .await
            .map_err(|e| AppError::Internal(e.into()))?;

        if !non_movie_targets.is_empty() {
            let vt_map: HashMap<String, version_targets::Model> = non_movie_targets
                .into_iter()
                .map(|t| (t.id.clone(), t))
                .collect();
            let vt_ids: Vec<String> = vt_map.keys().cloned().collect();

            let mut raw_unmatched_files = Vec::new();
            for chunk in vt_ids.chunks(500) {
                let files = media_files::Entity::find()
                    .filter(media_files::Column::VersionTargetId.is_in(chunk.iter().cloned()))
                    .filter(media_files::Column::EpisodeId.is_null())
                    .all(&state.db)
                    .await
                    .map_err(|e| AppError::Internal(e.into()))?;
                raw_unmatched_files.extend(files);
            }

            if !raw_unmatched_files.is_empty() {
                let parent_item_ids: Vec<String> = raw_unmatched_files
                    .iter()
                    .filter_map(|f| vt_map.get(&f.version_target_id))
                    .map(|vt| vt.media_item_id.clone())
                    .collect::<HashSet<_>>()
                    .into_iter()
                    .collect();

                let mut parent_items: HashMap<String, media_items::Model> = HashMap::new();
                for chunk in parent_item_ids.chunks(500) {
                    let items = media_items::Entity::find()
                        .filter(media_items::Column::Id.is_in(chunk.iter().cloned()))
                        .all(&state.db)
                        .await
                        .map_err(|e| AppError::Internal(e.into()))?;
                    for item in items {
                        parent_items.insert(item.id.clone(), item);
                    }
                }

                for f in raw_unmatched_files {
                    let Some(vt) = vt_map.get(&f.version_target_id) else {
                        continue;
                    };
                    let Some(item) = parent_items.get(&vt.media_item_id) else {
                        continue;
                    };
                    if item.media_type.eq_ignore_ascii_case("movies") {
                        continue;
                    }
                    let library_name = lib_map
                        .get(&vt.library_id)
                        .map(|l| l.name.clone())
                        .unwrap_or_default();

                    unmatched_files.push(UnmatchedFileView {
                        file_id: f.id,
                        media_item_id: item.id.clone(),
                        media_title: item.title.clone(),
                        media_year: item.year,
                        media_type: item.media_type.clone(),
                        tmdb_id: item.tmdb_id,
                        library_id: vt.library_id.clone(),
                        library_name,
                        version_target_id: vt.id.clone(),
                        version_label: vt.label.clone(),
                        relative_path: f.relative_path,
                        size_bytes: f.size_bytes,
                        resolution: f.resolution,
                        video_codec: f.video_codec,
                        audio_codec: f.audio_codec,
                    });
                }

                unmatched_files.sort_by(|a, b| {
                    a.media_title
                        .to_ascii_lowercase()
                        .cmp(&b.media_title.to_ascii_lowercase())
                        .then_with(|| a.relative_path.cmp(&b.relative_path))
                });
            }
        }
    }

    let total_count = unmatched_items.len() + unmatched_files.len();
    Ok(Json(UnmatchedMediaResponse {
        unmatched_items,
        unmatched_files,
        total_count,
    }))
}

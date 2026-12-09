use std::collections::{BTreeSet, HashMap};
use std::sync::Arc;

use axum::{
    Json,
    extract::{Path, Query, State},
    http::StatusCode,
};
use chrono::Utc;
use sea_orm::{ActiveModelTrait, ColumnTrait, EntityTrait, QueryFilter, Set};
use serde::Deserialize;
use serde_json::{Value, json};
use uuid::Uuid;

use crate::{
    db::{
        entities::{
            download_clients, episodes, import_exclusions, indexers, libraries, media_files,
            media_items, quality_profiles, root_folders, version_target_episodes, version_targets,
        },
        settings_store::{get_setting, set_setting},
    },
    error::AppError,
    events::AppEvent,
    indexers::search::{InteractiveSearchRequest, run_automatic_search},
    library::{
        media_management::{
            ColonReplacement, MultiEpisodeStyle, is_read_only_effective,
            load_config as load_mm_config, save_config as save_mm_config,
        },
        scanner, tmdb,
    },
    routes::{
        AppState,
        arr_v3::{ArrAuth, ArrFlavor, uuid_to_arr_id},
        arr_v3_read::tag_to_arr_id,
    },
};

pub const SETTING_ARR_CUSTOM_TAGS: &str = "arr_v3.custom_tags";

pub async fn load_custom_arr_tags(state: &AppState) -> Vec<String> {
    get_setting(&state.db, &state.secret_key, SETTING_ARR_CUSTOM_TAGS)
        .await
        .ok()
        .flatten()
        .and_then(|raw| serde_json::from_str::<Vec<String>>(&raw).ok())
        .unwrap_or_default()
}

async fn resolve_tag_id_map(state: &AppState) -> Result<HashMap<i32, String>, AppError> {
    let mut labels = BTreeSet::new();
    let collect = |raw: &str, set: &mut BTreeSet<String>| {
        if let Ok(vec) = serde_json::from_str::<Vec<String>>(raw) {
            for t in vec {
                let clean = t.trim().to_ascii_lowercase();
                if !clean.is_empty() {
                    set.insert(clean);
                }
            }
        }
    };

    for t in load_custom_arr_tags(state).await {
        let clean = t.trim().to_ascii_lowercase();
        if !clean.is_empty() {
            labels.insert(clean);
        }
    }
    for row in media_items::Entity::find()
        .all(&state.db)
        .await
        .map_err(|e| AppError::Internal(e.into()))?
    {
        collect(&row.tags_json, &mut labels);
    }
    for row in version_targets::Entity::find()
        .all(&state.db)
        .await
        .map_err(|e| AppError::Internal(e.into()))?
    {
        collect(&row.tags_json, &mut labels);
    }
    for row in libraries::Entity::find()
        .all(&state.db)
        .await
        .map_err(|e| AppError::Internal(e.into()))?
    {
        collect(&row.default_tags_json, &mut labels);
    }
    for row in indexers::Entity::find()
        .all(&state.db)
        .await
        .map_err(|e| AppError::Internal(e.into()))?
    {
        collect(&row.tags_json, &mut labels);
    }
    for row in download_clients::Entity::find()
        .all(&state.db)
        .await
        .map_err(|e| AppError::Internal(e.into()))?
    {
        collect(&row.tags_json, &mut labels);
    }

    Ok(labels
        .into_iter()
        .map(|label| (tag_to_arr_id(&label), label))
        .collect())
}

// ============================================================================
// POST /tag
// ============================================================================

#[derive(Deserialize)]
pub struct CreateTagRequest {
    pub label: String,
}

pub async fn create_tag(
    State(state): State<Arc<AppState>>,
    ArrAuth(auth): ArrAuth,
    Json(body): Json<CreateTagRequest>,
) -> Result<(StatusCode, Json<Value>), AppError> {
    if !auth.has_permission("library.manage") {
        auth.require_permission("system.settings")?;
    }
    let clean = body.label.trim().to_ascii_lowercase();
    if clean.is_empty() {
        return Err(AppError::BadRequest("Tag label is required".to_string()));
    }

    let mut existing = load_custom_arr_tags(&state).await;
    if !existing.iter().any(|t| t.eq_ignore_ascii_case(&clean)) {
        existing.push(clean.clone());
        existing.sort();
        let serialized =
            serde_json::to_string(&existing).map_err(|e| AppError::Internal(e.into()))?;
        set_setting(
            &state.db,
            &state.secret_key,
            SETTING_ARR_CUSTOM_TAGS,
            &serialized,
            false,
        )
        .await
        .map_err(AppError::Internal)?;
    }

    Ok((
        StatusCode::CREATED,
        Json(json!({
            "id": tag_to_arr_id(&clean),
            "label": clean,
        })),
    ))
}

// ============================================================================
// GET / PUT /config/naming & GET /config/mediamanagement (Recyclarr)
// ============================================================================

fn colon_to_int(c: ColonReplacement) -> i32 {
    match c {
        ColonReplacement::Delete => 0,
        ColonReplacement::Dash => 1,
        ColonReplacement::SpaceDash => 2,
        ColonReplacement::SpaceDashSpace => 3,
        ColonReplacement::Smart => 4,
    }
}

fn int_to_colon(v: i32) -> ColonReplacement {
    match v {
        0 => ColonReplacement::Delete,
        1 => ColonReplacement::Dash,
        2 => ColonReplacement::SpaceDash,
        3 => ColonReplacement::SpaceDashSpace,
        _ => ColonReplacement::Smart,
    }
}

fn multi_ep_to_int(m: MultiEpisodeStyle) -> i32 {
    match m {
        MultiEpisodeStyle::Extend => 0,
        MultiEpisodeStyle::Duplicate => 1,
        MultiEpisodeStyle::Repeat => 2,
        MultiEpisodeStyle::Scene => 3,
        MultiEpisodeStyle::Range => 4,
        MultiEpisodeStyle::PrefixedRange => 5,
    }
}

fn int_to_multi_ep(v: i32) -> MultiEpisodeStyle {
    match v {
        0 => MultiEpisodeStyle::Extend,
        1 => MultiEpisodeStyle::Duplicate,
        2 => MultiEpisodeStyle::Repeat,
        3 => MultiEpisodeStyle::Scene,
        4 => MultiEpisodeStyle::Range,
        _ => MultiEpisodeStyle::PrefixedRange,
    }
}

fn colon_to_radarr_str(c: ColonReplacement) -> &'static str {
    match c {
        ColonReplacement::Delete => "delete",
        ColonReplacement::Dash => "dash",
        ColonReplacement::SpaceDash => "spaceDash",
        ColonReplacement::SpaceDashSpace => "spaceDashSpace",
        ColonReplacement::Smart => "smart",
    }
}

fn parse_colon_value(val: &Value) -> Option<ColonReplacement> {
    if let Some(i) = val.as_i64() {
        return Some(int_to_colon(i as i32));
    }
    if let Some(s) = val.as_str() {
        return match s.trim().to_ascii_lowercase().as_str() {
            "delete" => Some(ColonReplacement::Delete),
            "dash" => Some(ColonReplacement::Dash),
            "spacedash" | "space-dash" => Some(ColonReplacement::SpaceDash),
            "spacedashspace" | "space-dash-space" => Some(ColonReplacement::SpaceDashSpace),
            "smart" => Some(ColonReplacement::Smart),
            _ => None,
        };
    }
    None
}

fn naming_config_to_arr(
    cfg: &crate::library::media_management::MediaManagementConfig,
    flavor: ArrFlavor,
) -> Value {
    let colon_val = if flavor == ArrFlavor::Radarr {
        json!(colon_to_radarr_str(cfg.colon_replacement))
    } else {
        json!(colon_to_int(cfg.colon_replacement))
    };
    json!({
        "id": 1,
        "renameMovies": cfg.rename_movies,
        "renameEpisodes": cfg.rename_episodes,
        "replaceIllegalCharacters": cfg.replace_illegal_characters,
        "colonReplacementFormat": colon_val,
        "multiEpisodeStyle": multi_ep_to_int(cfg.multi_episode_style),
        "standardMovieFormat": cfg.movie_file_format,
        "movieFolderFormat": cfg.movie_folder_format,
        "standardEpisodeFormat": cfg.standard_episode_format,
        "dailyEpisodeFormat": cfg.daily_episode_format,
        "animeEpisodeFormat": cfg.anime_episode_format,
        "seriesFolderFormat": cfg.series_folder_format,
        "seasonFolderFormat": cfg.season_folder_format,
        "specialsFolderFormat": cfg.specials_folder_format,
    })
}

#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct UpdateNamingRequest {
    #[serde(default)]
    pub rename_movies: Option<bool>,
    #[serde(default)]
    pub rename_episodes: Option<bool>,
    #[serde(default)]
    pub replace_illegal_characters: Option<bool>,
    #[serde(default)]
    pub colon_replacement_format: Option<Value>,
    #[serde(default)]
    pub multi_episode_style: Option<i32>,
    #[serde(default)]
    pub standard_movie_format: Option<String>,
    #[serde(default)]
    pub movie_folder_format: Option<String>,
    #[serde(default)]
    pub standard_episode_format: Option<String>,
    #[serde(default)]
    pub daily_episode_format: Option<String>,
    #[serde(default)]
    pub anime_episode_format: Option<String>,
    #[serde(default)]
    pub series_folder_format: Option<String>,
    #[serde(default)]
    pub season_folder_format: Option<String>,
    #[serde(default)]
    pub specials_folder_format: Option<String>,
}

pub async fn get_naming_config(
    State(state): State<Arc<AppState>>,
    ArrAuth(auth): ArrAuth,
    flavor: ArrFlavor,
) -> Result<Json<Value>, AppError> {
    auth.require_permission("library.view")?;
    let cfg = load_mm_config(&state.db, &state.secret_key)
        .await
        .map_err(AppError::Internal)?;
    Ok(Json(naming_config_to_arr(&cfg, flavor)))
}

pub async fn update_naming_config(
    State(state): State<Arc<AppState>>,
    ArrAuth(auth): ArrAuth,
    flavor: ArrFlavor,
    Json(body): Json<UpdateNamingRequest>,
) -> Result<Json<Value>, AppError> {
    auth.require_permission("system.settings")?;
    let mut cfg = load_mm_config(&state.db, &state.secret_key)
        .await
        .map_err(AppError::Internal)?;

    if let Some(v) = body.rename_movies {
        cfg.rename_movies = v;
    }
    if let Some(v) = body.rename_episodes {
        cfg.rename_episodes = v;
    }
    if let Some(v) = body.replace_illegal_characters {
        cfg.replace_illegal_characters = v;
    }
    if let Some(v) = body.colon_replacement_format.as_ref().and_then(parse_colon_value) {
        cfg.colon_replacement = v;
    }
    if let Some(v) = body.multi_episode_style {
        cfg.multi_episode_style = int_to_multi_ep(v);
    }
    if let Some(v) = body.standard_movie_format.filter(|s| !s.trim().is_empty()) {
        cfg.movie_file_format = v;
    }
    if let Some(v) = body.movie_folder_format.filter(|s| !s.trim().is_empty()) {
        cfg.movie_folder_format = v;
    }
    if let Some(v) = body.standard_episode_format.filter(|s| !s.trim().is_empty()) {
        cfg.standard_episode_format = v;
    }
    if let Some(v) = body.daily_episode_format.filter(|s| !s.trim().is_empty()) {
        cfg.daily_episode_format = v;
    }
    if let Some(v) = body.anime_episode_format.filter(|s| !s.trim().is_empty()) {
        cfg.anime_episode_format = v;
    }
    if let Some(v) = body.series_folder_format.filter(|s| !s.trim().is_empty()) {
        cfg.series_folder_format = v;
    }
    if let Some(v) = body.season_folder_format.filter(|s| !s.trim().is_empty()) {
        cfg.season_folder_format = v;
    }
    if let Some(v) = body.specials_folder_format.filter(|s| !s.trim().is_empty()) {
        cfg.specials_folder_format = v;
    }

    save_mm_config(&state.db, &state.secret_key, &cfg)
        .await
        .map_err(AppError::Internal)?;

    Ok(Json(naming_config_to_arr(&cfg, flavor)))
}

fn media_management_to_arr(cfg: &crate::library::media_management::MediaManagementConfig) -> Value {
    json!({
        "id": 1,
        "autoUnmonitorPreviouslyDownloadedMovies": cfg.unmonitor_deleted_media,
        "autoUnmonitorPreviouslyDownloadedEpisodes": cfg.unmonitor_deleted_media,
        "recycleBin": cfg.recycle_bin_path.clone().unwrap_or_default(),
        "recycleBinCleanupDays": cfg.recycle_bin_cleanup_days,
        "downloadPropersAndRepacks": "doNotPrefer",
        "createEmptyMovieFolders": cfg.create_empty_folders,
        "createEmptySeriesFolders": cfg.create_empty_folders,
        "deleteEmptyFolders": cfg.delete_empty_folders,
        "minimumFreeSpaceWhenImporting": cfg.minimum_free_space_mb,
        "copyUsingHardlinks": cfg.use_hardlinks,
        "importExtraFiles": cfg.import_extra_files,
        "extraFileExtensions": cfg.extra_file_extensions.join(","),
        "enableMediaInfo": cfg.use_ffprobe,
        "setPermissionsLinux": cfg.set_permissions,
        "chmodFolder": cfg.chmod_folder,
    })
}

pub async fn get_media_management_config(
    State(state): State<Arc<AppState>>,
    ArrAuth(auth): ArrAuth,
) -> Result<Json<Value>, AppError> {
    auth.require_permission("library.view")?;
    let cfg = load_mm_config(&state.db, &state.secret_key)
        .await
        .map_err(AppError::Internal)?;
    Ok(Json(media_management_to_arr(&cfg)))
}

#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct UpdateMediaManagementRequest {
    #[serde(default)]
    pub auto_unmonitor_previously_downloaded_movies: Option<bool>,
    #[serde(default)]
    pub auto_unmonitor_previously_downloaded_episodes: Option<bool>,
    #[serde(default)]
    pub recycle_bin: Option<String>,
    #[serde(default)]
    pub recycle_bin_cleanup_days: Option<u32>,
    #[serde(default)]
    pub create_empty_movie_folders: Option<bool>,
    #[serde(default)]
    pub create_empty_series_folders: Option<bool>,
    #[serde(default)]
    pub delete_empty_folders: Option<bool>,
    #[serde(default)]
    pub minimum_free_space_when_importing: Option<u64>,
    #[serde(default)]
    pub copy_using_hardlinks: Option<bool>,
    #[serde(default)]
    pub import_extra_files: Option<bool>,
    #[serde(default)]
    pub extra_file_extensions: Option<String>,
    #[serde(default)]
    pub enable_media_info: Option<bool>,
    #[serde(default)]
    pub set_permissions_linux: Option<bool>,
    #[serde(default)]
    pub chmod_folder: Option<String>,
}

pub async fn update_media_management_config(
    State(state): State<Arc<AppState>>,
    ArrAuth(auth): ArrAuth,
    Json(body): Json<UpdateMediaManagementRequest>,
) -> Result<Json<Value>, AppError> {
    auth.require_permission("system.settings")?;
    let mut cfg = load_mm_config(&state.db, &state.secret_key)
        .await
        .map_err(AppError::Internal)?;

    if let Some(v) = body
        .auto_unmonitor_previously_downloaded_movies
        .or(body.auto_unmonitor_previously_downloaded_episodes)
    {
        cfg.unmonitor_deleted_media = v;
    }
    if let Some(v) = body.recycle_bin {
        let trimmed = v.trim().to_string();
        if !trimmed.is_empty() {
            crate::routes::media_management::validate_recycle_bin_path(
                &state.db,
                &trimmed,
                &state.config.config_dir,
            )
            .await?;
        }
        cfg.recycle_bin_path = if trimmed.is_empty() {
            None
        } else {
            Some(trimmed)
        };
    }
    if let Some(v) = body.recycle_bin_cleanup_days {
        cfg.recycle_bin_cleanup_days = v;
    }
    if let Some(v) = body
        .create_empty_movie_folders
        .or(body.create_empty_series_folders)
    {
        cfg.create_empty_folders = v;
    }
    if let Some(v) = body.delete_empty_folders {
        cfg.delete_empty_folders = v;
    }
    if let Some(v) = body.minimum_free_space_when_importing {
        cfg.minimum_free_space_mb = v;
    }
    if let Some(v) = body.copy_using_hardlinks {
        cfg.use_hardlinks = v;
    }
    if let Some(v) = body.import_extra_files {
        cfg.import_extra_files = v;
    }
    if let Some(v) = body.extra_file_extensions {
        cfg.extra_file_extensions = v
            .split(',')
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .collect();
    }
    if let Some(v) = body.enable_media_info {
        cfg.use_ffprobe = v;
    }
    if let Some(v) = body.set_permissions_linux {
        cfg.set_permissions = v;
    }
    if let Some(v) = body.chmod_folder.filter(|s| !s.trim().is_empty()) {
        cfg.chmod_folder = v;
    }

    save_mm_config(&state.db, &state.secret_key, &cfg)
        .await
        .map_err(AppError::Internal)?;

    Ok(Json(media_management_to_arr(&cfg)))
}

// ============================================================================
// GET /movie/lookup & GET /series/lookup (Seerr / Overseerr / Jellyseerr)
// ============================================================================

#[derive(Deserialize, Default)]
pub struct LookupQuery {
    #[serde(default)]
    pub term: String,
}

pub async fn lookup_movies(
    State(state): State<Arc<AppState>>,
    ArrAuth(auth): ArrAuth,
    Query(query): Query<LookupQuery>,
) -> Result<Json<Value>, AppError> {
    auth.require_permission("library.view")?;
    let term = query.term.trim();
    if term.is_empty() {
        return Ok(Json(Value::Array(Vec::new())));
    }

    // Handle `imdb:<id>` lookup (used by Seerr / Overseerr / Radarr integrations)
    if let Some(raw_imdb) = term.strip_prefix("imdb:").or_else(|| term.strip_prefix("imdbId:")) {
        let clean = raw_imdb.trim();
        let imdb_id = if clean.starts_with("tt") || clean.starts_with("TT") {
            format!("tt{}", &clean[2..])
        } else {
            format!("tt{clean}")
        };
        if let Some(existing) = media_items::Entity::find()
            .filter(media_items::Column::MediaType.eq("movies"))
            .filter(media_items::Column::ImdbId.eq(&imdb_id))
            .one(&state.db)
            .await
            .map_err(|e| AppError::Internal(e.into()))?
        {
            return Ok(Json(Value::Array(vec![json!({
                "title": existing.title,
                "year": existing.year.unwrap_or(0),
                "tmdbId": existing.tmdb_id.unwrap_or(0),
                "imdbId": imdb_id,
                "overview": existing.overview.unwrap_or_default(),
                "status": existing.status,
                "remotePoster": existing.poster_url,
            })])));
        }
        if let Some(api_key) = tmdb::load_api_key(&state.db, &state.secret_key)
            .await
            .map_err(AppError::Internal)?
        {
            let base = tmdb::load_base_url(&state.db, &state.secret_key).await;
            let find_url = format!("{}/find/{imdb_id}?external_source=imdb_id", base.trim_end_matches('/'));
            if let Ok(client) = state.http_client.default_client() {
                let mut req = client.get(&find_url);
                if api_key.len() > 64 {
                    req = req.bearer_auth(&api_key);
                } else {
                    req = req.query(&[("api_key", api_key.as_str())]);
                }
                if let Ok(resp) = req.send().await
                    && resp.status().is_success()
                    && let Ok(val) = resp.json::<Value>().await
                    && let Some(first) = val
                        .get("movie_results")
                        .and_then(Value::as_array)
                        .and_then(|arr| arr.first())
                {
                    let tmdb_id = first.get("id").and_then(Value::as_i64).unwrap_or(0) as i32;
                    let title = first
                        .get("title")
                        .and_then(Value::as_str)
                        .unwrap_or_default();
                    let year = first
                        .get("release_date")
                        .and_then(Value::as_str)
                        .and_then(|d| d.get(..4))
                        .and_then(|y| y.parse::<i32>().ok())
                        .unwrap_or(0);
                    let overview = first
                        .get("overview")
                        .and_then(Value::as_str)
                        .unwrap_or_default();
                    let poster = first
                        .get("poster_path")
                        .and_then(Value::as_str)
                        .map(|p| format!("https://image.tmdb.org/t/p/w500{p}"));
                    return Ok(Json(Value::Array(vec![json!({
                        "title": title,
                        "year": year,
                        "tmdbId": tmdb_id,
                        "imdbId": imdb_id,
                        "overview": overview,
                        "status": "released",
                        "remotePoster": poster,
                    })])));
                }
            }
        }
        return Ok(Json(Value::Array(Vec::new())));
    }

    // Handle `tmdb:<id>` lookup used by Seerr/Overseerr
    if let Some(raw_id) = term.strip_prefix("tmdb:").or_else(|| term.strip_prefix("tmdbId:"))
        && let Ok(tmdb_id) = raw_id.trim().parse::<i32>()
    {
        if let Some(existing) = media_items::Entity::find()
            .filter(media_items::Column::MediaType.eq("movies"))
            .filter(media_items::Column::TmdbId.eq(tmdb_id))
            .one(&state.db)
            .await
            .map_err(|e| AppError::Internal(e.into()))?
        {
            return Ok(Json(Value::Array(vec![json!({
                "title": existing.title,
                "year": existing.year.unwrap_or(0),
                "tmdbId": tmdb_id,
                "imdbId": existing.imdb_id.unwrap_or_default(),
                "overview": existing.overview.unwrap_or_default(),
                "status": existing.status,
                "remotePoster": existing.poster_url,
            })])));
        }
        if let Some(api_key) = tmdb::load_api_key(&state.db, &state.secret_key)
            .await
            .map_err(AppError::Internal)?
        {
            let base = tmdb::load_base_url(&state.db, &state.secret_key).await;
            let prefs = tmdb::load_preferences(&state.db, &state.secret_key)
                .await
                .unwrap_or_default();
            if let Ok(det) =
                tmdb::movie_details_with_prefs(&state.http_client, &base, &api_key, tmdb_id, &prefs)
                    .await
            {
                return Ok(Json(Value::Array(vec![json!({
                    "title": det.title,
                    "year": det.year.unwrap_or(0),
                    "tmdbId": det.tmdb_id,
                    "imdbId": det.imdb_id.unwrap_or_default(),
                    "overview": det.overview.unwrap_or_default(),
                    "status": det.status,
                    "remotePoster": det.poster_url,
                })])));
            }
        }
        return Ok(Json(Value::Array(Vec::new())));
    }

    if let Some(api_key) = tmdb::load_api_key(&state.db, &state.secret_key)
        .await
        .map_err(AppError::Internal)?
    {
        let base = tmdb::load_base_url(&state.db, &state.secret_key).await;
        let prefs = tmdb::load_preferences(&state.db, &state.secret_key)
            .await
            .unwrap_or_default();
        let results =
            tmdb::search_movie_with_prefs(&state.http_client, &base, &api_key, term, None, &prefs)
                .await
                .unwrap_or_default();
        let out: Vec<Value> = results
            .into_iter()
            .map(|r| {
                json!({
                    "title": r.title,
                    "year": r.year.unwrap_or(0),
                    "tmdbId": r.tmdb_id,
                    "overview": r.overview.unwrap_or_default(),
                    "remotePoster": r.poster_url,
                })
            })
            .collect();
        return Ok(Json(Value::Array(out)));
    }

    Ok(Json(Value::Array(Vec::new())))
}

pub async fn lookup_series(
    State(state): State<Arc<AppState>>,
    ArrAuth(auth): ArrAuth,
    Query(query): Query<LookupQuery>,
) -> Result<Json<Value>, AppError> {
    auth.require_permission("library.view")?;
    let term = query.term.trim();
    if term.is_empty() {
        return Ok(Json(Value::Array(Vec::new())));
    }

    if let Some(raw_id) = term.strip_prefix("tvdb:").or_else(|| term.strip_prefix("tvdbId:"))
        && let Ok(tvdb_id) = raw_id.trim().parse::<i32>()
    {
        if let Some(existing) = media_items::Entity::find()
            .filter(media_items::Column::MediaType.is_in(["tv", "anime"]))
            .filter(media_items::Column::TvdbId.eq(tvdb_id))
            .one(&state.db)
            .await
            .map_err(|e| AppError::Internal(e.into()))?
        {
            return Ok(Json(Value::Array(vec![json!({
                "title": existing.title,
                "year": existing.year.unwrap_or(0),
                "tvdbId": tvdb_id,
                "tmdbId": existing.tmdb_id.unwrap_or(0),
                "imdbId": existing.imdb_id.unwrap_or_default(),
                "overview": existing.overview.unwrap_or_default(),
                "status": existing.status,
                "remotePoster": existing.poster_url,
            })])));
        }

        // Not in local DB yet: resolve TVDB ID via TMDB /find/{tvdb_id}?external_source=tvdb_id
        if let Some(api_key) = tmdb::load_api_key(&state.db, &state.secret_key)
            .await
            .map_err(AppError::Internal)?
        {
            let base = tmdb::load_base_url(&state.db, &state.secret_key).await;
            let prefs = tmdb::load_preferences(&state.db, &state.secret_key)
                .await
                .unwrap_or_default();
            if let Ok(Some(found)) =
                tmdb::find_tv_by_tvdb_id(&state.http_client, &base, &api_key, tvdb_id, &prefs).await
            {
                return Ok(Json(Value::Array(vec![json!({
                    "title": found.title,
                    "year": found.year.unwrap_or(0),
                    "tvdbId": tvdb_id,
                    "tmdbId": found.tmdb_id,
                    "overview": found.overview.unwrap_or_default(),
                    "remotePoster": found.poster_url,
                })])));
            }
        }
        return Ok(Json(Value::Array(Vec::new())));
    }

    if let Some(api_key) = tmdb::load_api_key(&state.db, &state.secret_key)
        .await
        .map_err(AppError::Internal)?
    {
        let base = tmdb::load_base_url(&state.db, &state.secret_key).await;
        let prefs = tmdb::load_preferences(&state.db, &state.secret_key)
            .await
            .unwrap_or_default();
        let results =
            tmdb::search_tv_with_prefs(&state.http_client, &base, &api_key, term, None, &prefs)
                .await
                .unwrap_or_default();
        let out: Vec<Value> = results
            .into_iter()
            .map(|r| {
                json!({
                    "title": r.title,
                    "year": r.year.unwrap_or(0),
                    "tmdbId": r.tmdb_id,
                    "tvdbId": 0,
                    "overview": r.overview.unwrap_or_default(),
                    "remotePoster": r.poster_url,
                })
            })
            .collect();
        return Ok(Json(Value::Array(out)));
    }

    Ok(Json(Value::Array(Vec::new())))
}

// ============================================================================
// POST /movie & POST /series (Seerr / Overseerr / Jellyseerr)
// ============================================================================

#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct AddMovieOptions {
    #[serde(default)]
    pub search_for_movie: bool,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ArrAddMovieRequest {
    pub title: String,
    #[serde(default)]
    pub tmdb_id: Option<i32>,
    #[serde(default)]
    pub imdb_id: Option<String>,
    #[serde(default)]
    pub year: Option<i32>,
    #[serde(default)]
    pub quality_profile_id: Option<i32>,
    #[serde(default)]
    pub root_folder_path: Option<String>,
    #[serde(default = "default_true")]
    pub monitored: bool,
    #[serde(default)]
    pub minimum_availability: Option<String>,
    #[serde(default)]
    pub tags: Vec<i32>,
    #[serde(default)]
    pub add_options: AddMovieOptions,
}

#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct AddSeriesOptions {
    #[serde(default)]
    pub search_for_missing_episodes: bool,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ArrAddSeriesRequest {
    pub title: String,
    #[serde(default)]
    pub tvdb_id: Option<i32>,
    #[serde(default)]
    pub tmdb_id: Option<i32>,
    #[serde(default)]
    pub imdb_id: Option<String>,
    #[serde(default)]
    pub year: Option<i32>,
    #[serde(default)]
    pub quality_profile_id: Option<i32>,
    #[serde(default)]
    pub root_folder_path: Option<String>,
    #[serde(default = "default_true")]
    pub monitored: bool,
    #[serde(default = "default_true")]
    pub season_folder: bool,
    #[serde(default)]
    pub series_type: Option<String>,
    #[serde(default)]
    pub tags: Vec<i32>,
    #[serde(default)]
    pub seasons: Vec<ArrSeasonUpdate>,
    #[serde(default)]
    pub add_options: AddSeriesOptions,
}

fn default_true() -> bool {
    true
}

async fn resolve_root_and_library(
    state: &AppState,
    media_types: &[&str],
    root_folder_path: Option<&str>,
) -> Result<(libraries::Model, root_folders::Model), AppError> {
    let libs = libraries::Entity::find()
        .filter(libraries::Column::MediaType.is_in(media_types.iter().copied()))
        .all(&state.db)
        .await
        .map_err(|e| AppError::Internal(e.into()))?;
    let lib_map: HashMap<String, libraries::Model> =
        libs.into_iter().map(|l| (l.id.clone(), l)).collect();

    let rfs = root_folders::Entity::find()
        .all(&state.db)
        .await
        .map_err(|e| AppError::Internal(e.into()))?;

    let target_norm = root_folder_path
        .map(|s| s.trim().replace('\\', "/").trim_end_matches('/').to_ascii_lowercase())
        .filter(|s| !s.is_empty());

    if let Some(ref wanted) = target_norm {
        for rf in &rfs {
            let norm = rf.path.trim().replace('\\', "/").trim_end_matches('/').to_ascii_lowercase();
            if norm == *wanted
                && let Some(lib) = lib_map.get(&rf.library_id)
            {
                return Ok((lib.clone(), rf.clone()));
            }
        }
        return Err(AppError::BadRequest(format!(
            "Root folder '{}' was not found",
            root_folder_path.unwrap_or_default()
        )));
    }

    for rf in rfs {
        if let Some(lib) = lib_map.get(&rf.library_id) {
            return Ok((lib.clone(), rf));
        }
    }

    Err(AppError::BadRequest(
        "No matching library root folder is configured in Marquee".to_string(),
    ))
}

async fn resolve_quality_profile_uuid(
    state: &AppState,
    arr_qp_id: Option<i32>,
    lib: &libraries::Model,
) -> Result<Option<String>, AppError> {
    if let Some(wanted) = arr_qp_id.filter(|&id| id > 0) {
        let profiles = quality_profiles::Entity::find()
            .all(&state.db)
            .await
            .map_err(|e| AppError::Internal(e.into()))?;
        if let Some(found) = profiles.into_iter().find(|p| uuid_to_arr_id(&p.id) == wanted) {
            return Ok(Some(found.id));
        }
    }
    Ok(lib.default_quality_profile_id.clone())
}

fn merge_library_and_arr_tags(
    lib: &libraries::Model,
    arr_tag_ids: &[i32],
    tag_map: &HashMap<i32, String>,
) -> Vec<String> {
    let mut set = BTreeSet::new();
    if let Ok(lib_tags) = serde_json::from_str::<Vec<String>>(&lib.default_tags_json) {
        for t in lib_tags {
            let clean = t.trim().to_ascii_lowercase();
            if !clean.is_empty() {
                set.insert(clean);
            }
        }
    }
    for tid in arr_tag_ids {
        if let Some(label) = tag_map.get(tid) {
            set.insert(label.clone());
        }
    }
    set.into_iter().collect()
}

pub async fn add_movie(
    State(state): State<Arc<AppState>>,
    ArrAuth(auth): ArrAuth,
    Json(body): Json<ArrAddMovieRequest>,
) -> Result<(StatusCode, Json<Value>), AppError> {
    auth.require_permission("library.manage")?;
    if body.title.trim().is_empty() {
        return Err(AppError::BadRequest("Movie title is required".to_string()));
    }

    let (lib, rf) =
        resolve_root_and_library(&state, &["movies"], body.root_folder_path.as_deref()).await?;
    let qp_id = resolve_quality_profile_uuid(&state, body.quality_profile_id, &lib).await?;
    let tag_map = resolve_tag_id_map(&state).await?;
    let merged_tags = merge_library_and_arr_tags(&lib, &body.tags, &tag_map);
    let tags_json = serde_json::to_string(&merged_tags).map_err(|e| AppError::Internal(e.into()))?;

    let now = Utc::now().fixed_offset();
    let min_avail = body
        .minimum_availability
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or(&lib.default_minimum_availability)
        .to_string();

    // Find existing media_item by tmdb_id or create new
    let item = if let Some(tid) = body.tmdb_id.filter(|&id| id > 0)
        && let Some(existing) = media_items::Entity::find()
            .filter(media_items::Column::MediaType.eq("movies"))
            .filter(media_items::Column::TmdbId.eq(tid))
            .one(&state.db)
            .await
            .map_err(|e| AppError::Internal(e.into()))?
    {
        existing
    } else {
        let clean_title = body.title.trim().to_string();
        media_items::ActiveModel {
            id: Set(Uuid::new_v4().to_string()),
            media_type: Set("movies".to_string()),
            tmdb_id: Set(body.tmdb_id.filter(|&id| id > 0)),
            tvdb_id: Set(None),
            imdb_id: Set(body.imdb_id.filter(|s| !s.trim().is_empty())),
            title: Set(clean_title.clone()),
            sort_title: Set(clean_title.to_ascii_lowercase()),
            year: Set(body.year.filter(|&y| y > 0)),
            overview: Set(None),
            status: Set("announced".to_string()),
            poster_url: Set(None),
            backdrop_url: Set(None),
            runtime_mins: Set(None),
            genres: Set(None),
            content_rating: Set(None),
            original_language: Set(None),
            in_cinemas_date: Set(None),
            digital_release_date: Set(None),
            physical_release_date: Set(None),
            minimum_availability: Set(min_avail.clone()),
            collection_tmdb_id: Set(None),
            collection_name: Set(None),
            series_type: Set("standard".to_string()),
            use_season_folders: Set(true),
            broadcast_type: Set(None),
            network_name: Set(None),
            tvmaze_id: Set(None),
            anilist_id: Set(None),
            anidb_id: Set(None),
            mal_id: Set(None),
            episode_ordering: Set(crate::library::anime::ORDERING_TMDB_AIRED.to_string()),
            tmdb_episode_group_id: Set(None),
            aliases_json: Set("[]".to_string()),
            tags_json: Set(tags_json.clone()),
            last_metadata_sync_at: Set(None),
            created_at: Set(now),
            updated_at: Set(now),
        }
        .insert(&state.db)
        .await
        .map_err(|e| AppError::Internal(e.into()))?
    };

    // Avoid creating duplicate version_targets on retried Seerr requests.
    let existing_vt = version_targets::Entity::find()
        .filter(version_targets::Column::MediaItemId.eq(&item.id))
        .filter(version_targets::Column::LibraryId.eq(&lib.id))
        .one(&state.db)
        .await
        .map_err(|e| AppError::Internal(e.into()))?;

    let (vt, status_code) = if let Some(found_vt) = existing_vt {
        (found_vt, StatusCode::OK)
    } else {
        let mm_cfg = load_mm_config(&state.db, &state.secret_key)
            .await
            .unwrap_or_default();
        let naming_ctx = crate::library::naming::NamingContext {
            title: item.title.clone(),
            year: item.year,
            tmdb_id: item.tmdb_id,
            imdb_id: item.imdb_id.clone(),
            ..Default::default()
        };
        let folder_name = crate::library::naming::render_movie_folder(&mm_cfg, &naming_ctx);
        let inserted = version_targets::ActiveModel {
            id: Set(Uuid::new_v4().to_string()),
            media_item_id: Set(item.id.clone()),
            library_id: Set(lib.id.clone()),
            root_folder_id: Set(rf.id.clone()),
            label: Set(lib.name.clone()),
            folder_path: Set(folder_name),
            quality_profile_id: Set(qp_id.clone()),
            monitored: Set(body.monitored),
            monitor_preset: Set(lib.default_monitor_preset.clone()),
            edition: Set(None),
            minimum_availability: Set(Some(min_avail.clone())),
            tags_json: Set(tags_json),
            cutoff_met: Set(None),
            created_at: Set(now),
            updated_at: Set(now),
        }
        .insert(&state.db)
        .await
        .map_err(|e| AppError::Internal(e.into()))?;
        (inserted, StatusCode::CREATED)
    };

    // Enrich movie metadata (release dates, status, runtime) if TMDB is configured,
    // then trigger automatic search if requested.
    let should_search = body.add_options.search_for_movie && auth.has_permission("queue.manage");
    if item.last_metadata_sync_at.is_none()
        && let Some(tmdb_id) = item.tmdb_id
    {
        spawn_enrich_and_optional_search(
            &state,
            item.id.clone(),
            vt.id.clone(),
            true,
            tmdb_id,
            vt.quality_profile_id.clone(),
            vt.edition.clone(),
            should_search,
        );
    } else if should_search {
        spawn_auto_search(
            &state,
            item.id.clone(),
            vt.id.clone(),
            None,
            None,
            Vec::new(),
            vt.quality_profile_id.clone(),
            vt.edition.clone(),
        );
    }

    let arr_id = uuid_to_arr_id(&vt.id);
    let tag_ids: Vec<i32> = merged_tags.iter().map(|t| tag_to_arr_id(t)).collect();
    Ok((
        status_code,
        Json(json!({
            "id": arr_id,
            "title": item.title,
            "sortTitle": item.sort_title,
            "year": item.year.unwrap_or(0),
            "tmdbId": item.tmdb_id.unwrap_or(0),
            "imdbId": item.imdb_id.unwrap_or_default(),
            "monitored": vt.monitored,
            "minimumAvailability": min_avail,
            "hasFile": false,
            "path": format!("{}/{}", rf.path.trim_end_matches('/'), vt.folder_path),
            "rootFolderPath": rf.path,
            "qualityProfileId": qp_id.as_deref().map(uuid_to_arr_id).unwrap_or(0),
            "tags": tag_ids,
            "added": item.created_at.to_rfc3339(),
        })),
    ))
}

pub async fn add_series(
    State(state): State<Arc<AppState>>,
    ArrAuth(auth): ArrAuth,
    Json(body): Json<ArrAddSeriesRequest>,
) -> Result<(StatusCode, Json<Value>), AppError> {
    auth.require_permission("library.manage")?;
    if body.title.trim().is_empty() {
        return Err(AppError::BadRequest("Series title is required".to_string()));
    }

    let (lib, rf) =
        resolve_root_and_library(&state, &["tv", "anime"], body.root_folder_path.as_deref())
            .await?;
    let qp_id = resolve_quality_profile_uuid(&state, body.quality_profile_id, &lib).await?;
    let tag_map = resolve_tag_id_map(&state).await?;
    let merged_tags = merge_library_and_arr_tags(&lib, &body.tags, &tag_map);
    let tags_json = serde_json::to_string(&merged_tags).map_err(|e| AppError::Internal(e.into()))?;

    let now = Utc::now().fixed_offset();
    let series_type = body
        .series_type
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or(if lib.media_type == "anime" {
            "anime"
        } else {
            "standard"
        })
        .to_string();

    let existing = if let Some(tvdb_id) = body.tvdb_id.filter(|&id| id > 0) {
        media_items::Entity::find()
            .filter(media_items::Column::MediaType.is_in(["tv", "anime"]))
            .filter(media_items::Column::TvdbId.eq(tvdb_id))
            .one(&state.db)
            .await
            .map_err(|e| AppError::Internal(e.into()))?
    } else if let Some(tmdb_id) = body.tmdb_id.filter(|&id| id > 0) {
        media_items::Entity::find()
            .filter(media_items::Column::MediaType.is_in(["tv", "anime"]))
            .filter(media_items::Column::TmdbId.eq(tmdb_id))
            .one(&state.db)
            .await
            .map_err(|e| AppError::Internal(e.into()))?
    } else {
        None
    };

    let item = if let Some(found) = existing {
        found
    } else {
        let clean_title = body.title.trim().to_string();
        media_items::ActiveModel {
            id: Set(Uuid::new_v4().to_string()),
            media_type: Set(lib.media_type.clone()),
            tmdb_id: Set(body.tmdb_id.filter(|&id| id > 0)),
            tvdb_id: Set(body.tvdb_id.filter(|&id| id > 0)),
            imdb_id: Set(body.imdb_id.filter(|s| !s.trim().is_empty())),
            title: Set(clean_title.clone()),
            sort_title: Set(clean_title.to_ascii_lowercase()),
            year: Set(body.year.filter(|&y| y > 0)),
            overview: Set(None),
            status: Set("continuing".to_string()),
            poster_url: Set(None),
            backdrop_url: Set(None),
            runtime_mins: Set(None),
            genres: Set(None),
            content_rating: Set(None),
            original_language: Set(None),
            in_cinemas_date: Set(None),
            digital_release_date: Set(None),
            physical_release_date: Set(None),
            minimum_availability: Set("released".to_string()),
            collection_tmdb_id: Set(None),
            collection_name: Set(None),
            series_type: Set(series_type.clone()),
            use_season_folders: Set(body.season_folder),
            broadcast_type: Set(None),
            network_name: Set(None),
            tvmaze_id: Set(None),
            anilist_id: Set(None),
            anidb_id: Set(None),
            mal_id: Set(None),
            episode_ordering: Set(crate::library::anime::ORDERING_TMDB_AIRED.to_string()),
            tmdb_episode_group_id: Set(None),
            aliases_json: Set("[]".to_string()),
            tags_json: Set(tags_json.clone()),
            last_metadata_sync_at: Set(None),
            created_at: Set(now),
            updated_at: Set(now),
        }
        .insert(&state.db)
        .await
        .map_err(|e| AppError::Internal(e.into()))?
    };

    // Avoid creating duplicate version_targets on retried Seerr requests.
    let existing_vt = version_targets::Entity::find()
        .filter(version_targets::Column::MediaItemId.eq(&item.id))
        .filter(version_targets::Column::LibraryId.eq(&lib.id))
        .one(&state.db)
        .await
        .map_err(|e| AppError::Internal(e.into()))?;

    let (vt, status_code) = if let Some(found_vt) = existing_vt {
        (found_vt, StatusCode::OK)
    } else {
        let mm_cfg = load_mm_config(&state.db, &state.secret_key)
            .await
            .unwrap_or_default();
        let naming_ctx = crate::library::naming::NamingContext {
            title: item.title.clone(),
            year: item.year,
            tmdb_id: item.tmdb_id,
            tvdb_id: item.tvdb_id,
            imdb_id: item.imdb_id.clone(),
            ..Default::default()
        };
        let folder_name = crate::library::naming::render_series_folder(&mm_cfg, &naming_ctx);
        let inserted = version_targets::ActiveModel {
            id: Set(Uuid::new_v4().to_string()),
            media_item_id: Set(item.id.clone()),
            library_id: Set(lib.id.clone()),
            root_folder_id: Set(rf.id.clone()),
            label: Set(lib.name.clone()),
            folder_path: Set(folder_name),
            quality_profile_id: Set(qp_id.clone()),
            monitored: Set(body.monitored),
            monitor_preset: Set(lib.default_monitor_preset.clone()),
            edition: Set(None),
            minimum_availability: Set(None),
            tags_json: Set(tags_json),
            cutoff_met: Set(None),
            created_at: Set(now),
            updated_at: Set(now),
        }
        .insert(&state.db)
        .await
        .map_err(|e| AppError::Internal(e.into()))?;
        (inserted, StatusCode::CREATED)
    };

    if !body.seasons.is_empty() {
        let ep_rows = episodes::Entity::find()
            .filter(episodes::Column::MediaItemId.eq(&item.id))
            .all(&state.db)
            .await
            .map_err(|e| AppError::Internal(e.into()))?;
        let season_map: HashMap<i32, bool> = body
            .seasons
            .iter()
            .map(|s| (s.season_number, s.monitored))
            .collect();
        for ep in ep_rows {
            if let Some(&mon) = season_map.get(&ep.season_number) {
                if let Some(existing_vte) = version_target_episodes::Entity::find()
                    .filter(version_target_episodes::Column::VersionTargetId.eq(&vt.id))
                    .filter(version_target_episodes::Column::EpisodeId.eq(&ep.id))
                    .one(&state.db)
                    .await
                    .map_err(|e| AppError::Internal(e.into()))?
                {
                    let mut active: version_target_episodes::ActiveModel = existing_vte.into();
                    active.monitored = Set(mon);
                    let _ = active.update(&state.db).await;
                } else {
                    let _ = version_target_episodes::ActiveModel {
                        version_target_id: Set(vt.id.clone()),
                        episode_id: Set(ep.id.clone()),
                        monitored: Set(mon),
                    }
                    .insert(&state.db)
                    .await;
                }
            }
        }
    }

    let should_search =
        body.add_options.search_for_missing_episodes && auth.has_permission("queue.manage");
    if item.last_metadata_sync_at.is_none()
        && let Some(tmdb_id) = item.tmdb_id
    {
        spawn_enrich_and_optional_search(
            &state,
            item.id.clone(),
            vt.id.clone(),
            false,
            tmdb_id,
            vt.quality_profile_id.clone(),
            vt.edition.clone(),
            should_search,
        );
    } else if should_search {
        spawn_auto_search(
            &state,
            item.id.clone(),
            vt.id.clone(),
            None,
            None,
            Vec::new(),
            vt.quality_profile_id.clone(),
            vt.edition.clone(),
        );
    }

    let arr_id = uuid_to_arr_id(&vt.id);
    let tag_ids: Vec<i32> = merged_tags.iter().map(|t| tag_to_arr_id(t)).collect();
    Ok((
        status_code,
        Json(json!({
            "id": arr_id,
            "title": item.title,
            "sortTitle": item.sort_title,
            "year": item.year.unwrap_or(0),
            "tvdbId": item.tvdb_id.unwrap_or(0),
            "tmdbId": item.tmdb_id.unwrap_or(0),
            "imdbId": item.imdb_id.unwrap_or_default(),
            "seriesType": item.series_type,
            "seasonFolder": item.use_season_folders,
            "monitored": vt.monitored,
            "path": format!("{}/{}", rf.path.trim_end_matches('/'), vt.folder_path),
            "rootFolderPath": rf.path,
            "qualityProfileId": qp_id.as_deref().map(uuid_to_arr_id).unwrap_or(0),
            "tags": tag_ids,
            "added": item.created_at.to_rfc3339(),
            "seasons": [],
        })),
    ))
}

// ============================================================================
// POST /command (Seerr / Overseerr / Jellyseerr)
// ============================================================================

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ArrCommandRequest {
    pub name: String,
    #[serde(default)]
    pub movie_id: Option<i32>,
    #[serde(default)]
    pub movie_ids: Vec<i32>,
    #[serde(default)]
    pub series_id: Option<i32>,
    #[serde(default)]
    pub season_number: Option<i32>,
    #[serde(default)]
    pub episode_ids: Vec<i32>,
}

#[allow(clippy::too_many_arguments)]
fn spawn_enrich_and_optional_search(
    state: &AppState,
    media_item_id: String,
    version_target_id: String,
    is_movie: bool,
    tmdb_id: i32,
    quality_profile_id: Option<String>,
    edition: Option<String>,
    search_after: bool,
) {
    let db = state.db.clone();
    let secret_key = state.secret_key.clone();
    let http = state.http_client.clone();
    let release_tokens = state.release_tokens.clone();
    let events = state.events.clone();
    tokio::spawn(async move {
        if let Ok(Some(api_key)) = tmdb::load_api_key(&db, &secret_key).await {
            let base = tmdb::load_base_url(&db, &secret_key).await;
            let prefs = tmdb::load_preferences(&db, &secret_key)
                .await
                .unwrap_or_default();
            if is_movie {
                if let Err(err) = crate::library::scanner::enrich_movie_details_with_prefs(
                    &db,
                    &http,
                    &base,
                    &api_key,
                    &media_item_id,
                    tmdb_id,
                    &prefs,
                )
                .await
                {
                    tracing::warn!(error = %err, "Arr v3 movie metadata enrichment failed");
                }
            } else {
                match crate::library::scanner::enrich_tv_details_summary_with_prefs(
                    &db,
                    &http,
                    &base,
                    &api_key,
                    &media_item_id,
                    tmdb_id,
                    &prefs,
                )
                .await
                {
                    Ok(seasons) => {
                        if let Err(err) =
                            crate::library::scanner::enrich_tv_episodes_for_seasons_with_prefs(
                                &db,
                                &http,
                                &base,
                                &api_key,
                                &media_item_id,
                                tmdb_id,
                                &seasons,
                                &prefs,
                            )
                            .await
                        {
                            tracing::warn!(error = %err, "Arr v3 TV episode enrichment failed");
                        }
                    }
                    Err(err) => {
                        tracing::warn!(error = %err, "Arr v3 TV metadata enrichment failed");
                    }
                }
            }
        }
        if search_after {
            let req = InteractiveSearchRequest {
                query: None,
                media_item_id: Some(media_item_id),
                version_target_id: Some(version_target_id),
                episode_ids: Vec::new(),
                search_type: None,
                season: None,
                episode: None,
                quality_profile_id,
                edition,
                categories: Vec::new(),
                limit: None,
            };
            if let Err(err) =
                run_automatic_search(&db, &secret_key, &http, &release_tokens, Some(&events), req)
                    .await
            {
                tracing::debug!(error = %err, "Arr v3 triggered automatic search finished without grab");
            }
        }
    });
}

#[allow(clippy::too_many_arguments)]
fn spawn_auto_search(
    state: &AppState,
    media_item_id: String,
    version_target_id: String,
    season: Option<i32>,
    episode: Option<i32>,
    episode_ids: Vec<String>,
    quality_profile_id: Option<String>,
    edition: Option<String>,
) {
    let db = state.db.clone();
    let secret_key = state.secret_key.clone();
    let http = state.http_client.clone();
    let release_tokens = state.release_tokens.clone();
    let events = state.events.clone();
    tokio::spawn(async move {
        let req = InteractiveSearchRequest {
            query: None,
            media_item_id: Some(media_item_id),
            version_target_id: Some(version_target_id),
            episode_ids,
            search_type: None,
            season,
            episode,
            quality_profile_id,
            edition,
            categories: Vec::new(),
            limit: None,
        };
        if let Err(err) =
            run_automatic_search(&db, &secret_key, &http, &release_tokens, Some(&events), req).await
        {
            tracing::debug!(error = %err, "Arr v3 triggered automatic search finished without grab");
        }
    });
}

pub async fn run_command(
    State(state): State<Arc<AppState>>,
    ArrAuth(auth): ArrAuth,
    _flavor: ArrFlavor,
    Json(body): Json<ArrCommandRequest>,
) -> Result<(StatusCode, Json<Value>), AppError> {
    let cmd_name = body.name.trim();
    if cmd_name.is_empty() {
        return Err(AppError::BadRequest("Command name is required".to_string()));
    }

    let cmd_lower = cmd_name.to_ascii_lowercase();
    let is_rescan_or_refresh = matches!(
        cmd_lower.as_str(),
        "rescanmovie" | "refreshmovie" | "rescanseries" | "refreshseries"
    );
    if cmd_lower == "rsssync" {
        auth.require_permission("system.settings")?;
    } else if is_rescan_or_refresh {
        auth.require_permission("library.manage")?;
    } else {
        auth.require_permission("queue.manage")?;
    }

    let targets = version_targets::Entity::find()
        .all(&state.db)
        .await
        .map_err(|e| AppError::Internal(e.into()))?;

    match cmd_lower.as_str() {
        "moviessearch" => {
            let mut seen = BTreeSet::new();
            for mid in body.movie_ids.iter().copied().filter(|id| seen.insert(*id)).take(50) {
                if let Some(vt) = targets.iter().find(|t| uuid_to_arr_id(&t.id) == mid) {
                    spawn_auto_search(
                        &state,
                        vt.media_item_id.clone(),
                        vt.id.clone(),
                        None,
                        None,
                        Vec::new(),
                        vt.quality_profile_id.clone(),
                        vt.edition.clone(),
                    );
                }
            }
        }
        "seriessearch" | "seasonsearch" => {
            if let Some(sid) = body.series_id
                && let Some(vt) = targets.iter().find(|t| uuid_to_arr_id(&t.id) == sid)
            {
                spawn_auto_search(
                    &state,
                    vt.media_item_id.clone(),
                    vt.id.clone(),
                    body.season_number,
                    None,
                    Vec::new(),
                    vt.quality_profile_id.clone(),
                    vt.edition.clone(),
                );
            }
        }
        "episodesearch" if !body.episode_ids.is_empty() => {
            let capped_ep_ids: BTreeSet<i32> = body.episode_ids.iter().copied().take(50).collect();
            let all_eps = episodes::Entity::find()
                .all(&state.db)
                .await
                .map_err(|e| AppError::Internal(e.into()))?;
            let matched_eps: Vec<episodes::Model> = all_eps
                .into_iter()
                .filter(|e| capped_ep_ids.contains(&uuid_to_arr_id(&e.id)))
                .collect();
            for ep in matched_eps {
                if let Some(vt) = targets.iter().find(|t| t.media_item_id == ep.media_item_id) {
                    spawn_auto_search(
                        &state,
                        vt.media_item_id.clone(),
                        vt.id.clone(),
                        Some(ep.season_number),
                        Some(ep.episode_number),
                        vec![ep.id],
                        vt.quality_profile_id.clone(),
                        vt.edition.clone(),
                    );
                }
            }
        }
        "rescanmovie" | "refreshmovie" => {
            let mut ids: Vec<i32> = body.movie_ids.clone();
            if let Some(mid) = body.movie_id {
                ids.push(mid);
            }
            let mut seen = BTreeSet::new();
            for mid in ids {
                if let Some(vt) = targets.iter().find(|t| uuid_to_arr_id(&t.id) == mid)
                    && seen.insert(vt.media_item_id.clone())
                {
                    let db = state.db.clone();
                    let secret_key = state.secret_key.clone();
                    let events = state.events.clone();
                    let item_id = vt.media_item_id.clone();
                    tokio::spawn(async move {
                        match scanner::rescan_media_item(&db, &secret_key, &item_id).await {
                            Ok(_) => events.publish(AppEvent::MediaUpdated {
                                media_item_id: item_id,
                                reason: "rescanned".to_string(),
                            }),
                            Err(err) => {
                                tracing::warn!(error = %err, "Arr v3 movie rescan failed");
                            }
                        }
                    });
                }
            }
        }
        "rescanseries" | "refreshseries" => {
            if let Some(sid) = body.series_id
                && let Some(vt) = targets.iter().find(|t| uuid_to_arr_id(&t.id) == sid)
            {
                let db = state.db.clone();
                let secret_key = state.secret_key.clone();
                let events = state.events.clone();
                let item_id = vt.media_item_id.clone();
                tokio::spawn(async move {
                    match scanner::rescan_media_item(&db, &secret_key, &item_id).await {
                        Ok(_) => events.publish(AppEvent::MediaUpdated {
                            media_item_id: item_id,
                            reason: "rescanned".to_string(),
                        }),
                        Err(err) => {
                            tracing::warn!(error = %err, "Arr v3 series rescan failed");
                        }
                    }
                });
            }
        }
        "rsssync" => {
            let tasks = state.tasks.clone();
            tokio::spawn(async move {
                let _ = tasks.run_now("rss_sync").await;
            });
        }
        "cutoffunmetmoviessearch" | "cutoffunmetepisodesearch" | "missingepisodesearch" => {
            let tasks = state.tasks.clone();
            tokio::spawn(async move {
                let _ = tasks.run_now("missing_upgrade_sweep").await;
            });
        }
        "backup" => {
            let tasks = state.tasks.clone();
            tokio::spawn(async move {
                let _ = tasks.run_now("config_backup").await;
            });
        }
        "refreshmonitored" => {
            let tasks = state.tasks.clone();
            tokio::spawn(async move {
                let _ = tasks.run_now("metadata_refresh").await;
            });
        }
        _ => {}
    }

    let now = Utc::now().to_rfc3339();
    Ok((
        StatusCode::CREATED,
        Json(json!({
            "id": uuid_to_arr_id(&Uuid::new_v4().to_string()),
            "name": cmd_name,
            "commandName": cmd_name,
            "status": "queued",
            "queued": now,
            "started": now,
            "trigger": "manual",
        })),
    ))
}

pub async fn list_commands(ArrAuth(auth): ArrAuth) -> Result<Json<Value>, AppError> {
    auth.require_permission("library.view")?;
    Ok(Json(Value::Array(Vec::new())))
}

pub async fn get_command(
    ArrAuth(auth): ArrAuth,
    Path(id): Path<i32>,
) -> Result<Json<Value>, AppError> {
    auth.require_permission("library.view")?;
    let now = Utc::now().to_rfc3339();
    Ok(Json(json!({
        "id": id,
        "name": "CompletedCommand",
        "commandName": "CompletedCommand",
        "status": "completed",
        "result": "successful",
        "queued": now,
        "started": now,
        "ended": now,
        "trigger": "manual",
    })))
}

// ============================================================================
// GET/PUT/DELETE /tag/{id}
// ============================================================================

pub async fn get_tag(
    State(state): State<Arc<AppState>>,
    ArrAuth(auth): ArrAuth,
    Path(id): Path<i32>,
) -> Result<Json<Value>, AppError> {
    auth.require_permission("library.view")?;
    let map = resolve_tag_id_map(&state).await?;
    let Some(label) = map.get(&id) else {
        return Err(AppError::NotFound);
    };
    Ok(Json(json!({ "id": id, "label": label })))
}

pub async fn update_tag(
    State(state): State<Arc<AppState>>,
    ArrAuth(auth): ArrAuth,
    Path(id): Path<i32>,
    Json(body): Json<CreateTagRequest>,
) -> Result<Json<Value>, AppError> {
    if !auth.has_permission("library.manage") {
        auth.require_permission("system.settings")?;
    }
    let clean = body.label.trim().to_ascii_lowercase();
    if clean.is_empty() {
        return Err(AppError::BadRequest("Tag label is required".to_string()));
    }
    let mut existing = load_custom_arr_tags(&state).await;
    existing.retain(|t| tag_to_arr_id(t) != id);
    if !existing.iter().any(|t| t.eq_ignore_ascii_case(&clean)) {
        existing.push(clean.clone());
        existing.sort();
    }
    let serialized = serde_json::to_string(&existing).map_err(|e| AppError::Internal(e.into()))?;
    set_setting(
        &state.db,
        &state.secret_key,
        SETTING_ARR_CUSTOM_TAGS,
        &serialized,
        false,
    )
    .await
    .map_err(AppError::Internal)?;

    Ok(Json(json!({ "id": tag_to_arr_id(&clean), "label": clean })))
}

pub async fn delete_tag(
    State(state): State<Arc<AppState>>,
    ArrAuth(auth): ArrAuth,
    Path(id): Path<i32>,
) -> Result<StatusCode, AppError> {
    if !auth.has_permission("library.manage") {
        auth.require_permission("system.settings")?;
    }
    let mut existing = load_custom_arr_tags(&state).await;
    existing.retain(|t| tag_to_arr_id(t) != id);
    let serialized = serde_json::to_string(&existing).map_err(|e| AppError::Internal(e.into()))?;
    set_setting(
        &state.db,
        &state.secret_key,
        SETTING_ARR_CUSTOM_TAGS,
        &serialized,
        false,
    )
    .await
    .map_err(AppError::Internal)?;
    Ok(StatusCode::OK)
}

// ============================================================================
// GET /movie/lookup/tmdb & GET /movie/lookup/imdb (Seerr / Radarr v3)
// ============================================================================

#[derive(Deserialize, Default)]
pub struct TmdbLookupQuery {
    #[serde(rename = "tmdbId", default)]
    pub tmdb_id: Option<i32>,
}

#[derive(Deserialize, Default)]
pub struct ImdbLookupQuery {
    #[serde(rename = "imdbId", default)]
    pub imdb_id: Option<String>,
}

pub async fn lookup_movie_by_tmdb(
    State(state): State<Arc<AppState>>,
    ArrAuth(auth): ArrAuth,
    Query(query): Query<TmdbLookupQuery>,
) -> Result<Json<Value>, AppError> {
    let tid = query
        .tmdb_id
        .ok_or_else(|| AppError::BadRequest("tmdbId query parameter is required".to_string()))?;
    let Json(val) = lookup_movies(
        State(state),
        ArrAuth(auth),
        Query(LookupQuery {
            term: format!("tmdb:{tid}"),
        }),
    )
    .await?;
    let first = val
        .as_array()
        .and_then(|arr| arr.first().cloned())
        .ok_or(AppError::NotFound)?;
    Ok(Json(first))
}

pub async fn lookup_movie_by_imdb(
    State(state): State<Arc<AppState>>,
    ArrAuth(auth): ArrAuth,
    Query(query): Query<ImdbLookupQuery>,
) -> Result<Json<Value>, AppError> {
    let iid = query
        .imdb_id
        .filter(|s| !s.trim().is_empty())
        .ok_or_else(|| AppError::BadRequest("imdbId query parameter is required".to_string()))?;
    let Json(val) = lookup_movies(
        State(state),
        ArrAuth(auth),
        Query(LookupQuery {
            term: format!("imdb:{}", iid.trim()),
        }),
    )
    .await?;
    let first = val
        .as_array()
        .and_then(|arr| arr.first().cloned())
        .ok_or(AppError::NotFound)?;
    Ok(Json(first))
}

// ============================================================================
// PUT/DELETE /movie/{id}, PUT/DELETE /series/{id}, PUT /episode/monitor (Seerr / Profilarr)
// ============================================================================

#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct ArrUpdateMovieRequest {
    #[serde(default)]
    pub id: Option<i32>,
    #[serde(default)]
    pub monitored: Option<bool>,
    #[serde(default)]
    pub quality_profile_id: Option<i32>,
    #[serde(default)]
    pub minimum_availability: Option<String>,
    #[serde(default)]
    pub tags: Option<Vec<i32>>,
}

pub async fn update_movie_from_body(
    state: State<Arc<AppState>>,
    auth: ArrAuth,
    Json(body): Json<ArrUpdateMovieRequest>,
) -> Result<Json<Value>, AppError> {
    let id = body
        .id
        .filter(|&id| id > 0)
        .ok_or_else(|| AppError::BadRequest("Movie id is required in request body".to_string()))?;
    update_movie(state, auth, Path(id), Json(body)).await
}

async fn find_quality_profile_uuid_by_arr_id(
    state: &AppState,
    arr_qp_id: i32,
) -> Result<Option<String>, AppError> {
    let rows = quality_profiles::Entity::find()
        .all(&state.db)
        .await
        .map_err(|e| AppError::Internal(e.into()))?;
    Ok(rows
        .into_iter()
        .find(|p| uuid_to_arr_id(&p.id) == arr_qp_id)
        .map(|p| p.id))
}

pub async fn update_movie(
    State(state): State<Arc<AppState>>,
    ArrAuth(auth): ArrAuth,
    Path(id): Path<i32>,
    Json(body): Json<ArrUpdateMovieRequest>,
) -> Result<Json<Value>, AppError> {
    auth.require_permission("library.manage")?;
    let targets = version_targets::Entity::find()
        .all(&state.db)
        .await
        .map_err(|e| AppError::Internal(e.into()))?;
    let Some(vt) = targets.into_iter().find(|t| uuid_to_arr_id(&t.id) == id) else {
        return Err(AppError::NotFound);
    };
    let item = media_items::Entity::find_by_id(&vt.media_item_id)
        .one(&state.db)
        .await
        .map_err(|e| AppError::Internal(e.into()))?
        .ok_or(AppError::NotFound)?;
    if !item.media_type.eq_ignore_ascii_case("movies") {
        return Err(AppError::NotFound);
    }

    let mut active: version_targets::ActiveModel = vt.clone().into();
    if let Some(m) = body.monitored {
        active.monitored = Set(m);
    }
    if let Some(qp_arr_id) = body.quality_profile_id
        && qp_arr_id > 0
        && let Some(qp_uuid) = find_quality_profile_uuid_by_arr_id(&state, qp_arr_id).await?
    {
        active.quality_profile_id = Set(Some(qp_uuid));
        active.cutoff_met = Set(None);
    }
    if let Some(min_avail) = body.minimum_availability.filter(|s| !s.trim().is_empty()) {
        let normalized =
            crate::library::lifecycle::normalize_min_availability(Some(&min_avail), "released");
        active.minimum_availability = Set(Some(normalized));
    }
    if let Some(tag_ids) = body.tags {
        let tag_map = resolve_tag_id_map(&state).await?;
        let labels: Vec<String> = tag_ids
            .iter()
            .filter_map(|tid| tag_map.get(tid).cloned())
            .collect();
        active.tags_json =
            Set(serde_json::to_string(&labels).map_err(|e| AppError::Internal(e.into()))?);
    }
    active.updated_at = Set(Utc::now().fixed_offset());
    active
        .update(&state.db)
        .await
        .map_err(|e| AppError::Internal(e.into()))?;

    super::arr_v3_read::get_movie(State(state), ArrAuth(auth), Path(id)).await
}

#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct ArrDeleteMediaQuery {
    #[serde(default)]
    pub delete_files: bool,
    #[serde(default)]
    pub add_import_exclusion: bool,
}

async fn delete_arr_version_target(
    state: &AppState,
    auth: &crate::auth::extractor::AuthUser,
    id: i32,
    expect_movie: bool,
    query: ArrDeleteMediaQuery,
) -> Result<StatusCode, AppError> {
    auth.require_permission("library.delete")?;
    let targets = version_targets::Entity::find()
        .all(&state.db)
        .await
        .map_err(|e| AppError::Internal(e.into()))?;
    let Some(vt) = targets.into_iter().find(|t| uuid_to_arr_id(&t.id) == id) else {
        return Err(AppError::NotFound);
    };
    let item = media_items::Entity::find_by_id(&vt.media_item_id)
        .one(&state.db)
        .await
        .map_err(|e| AppError::Internal(e.into()))?
        .ok_or(AppError::NotFound)?;
    let is_movie = item.media_type.eq_ignore_ascii_case("movies");
    if is_movie != expect_movie {
        return Err(AppError::NotFound);
    }

    if query.delete_files {
        if is_read_only_effective(&state.db, &state.secret_key, state.config.read_only_mode).await {
            return Err(AppError::Forbidden(
                "Read-Only Safe Mode is enabled: deleting files on disk is blocked.".to_string(),
            ));
        }
        super::libraries::delete_target_files_on_disk(
            &state.db,
            &state.secret_key,
            &vt,
            std::slice::from_ref(&vt.id),
        )
        .await;
    }

    let media_item_id = vt.media_item_id.clone();
    version_targets::Entity::delete_by_id(vt.id)
        .exec(&state.db)
        .await
        .map_err(|e| AppError::Internal(e.into()))?;

    let remaining = version_targets::Entity::find()
        .filter(version_targets::Column::MediaItemId.eq(&media_item_id))
        .all(&state.db)
        .await
        .map_err(|e| AppError::Internal(e.into()))?;
    if remaining.is_empty() {
        if query.add_import_exclusion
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
                    media_type: Set(item.media_type),
                    tmdb_id: Set(tmdb_id),
                    title: Set(item.title),
                    year: Set(item.year),
                    created_at: Set(Utc::now().fixed_offset()),
                }
                .insert(&state.db)
                .await;
            }
        }
        let _ = media_items::Entity::delete_by_id(&media_item_id)
            .exec(&state.db)
            .await;
    }

    Ok(StatusCode::OK)
}

pub async fn delete_movie(
    State(state): State<Arc<AppState>>,
    ArrAuth(auth): ArrAuth,
    Path(id): Path<i32>,
    Query(query): Query<ArrDeleteMediaQuery>,
) -> Result<StatusCode, AppError> {
    delete_arr_version_target(&state, &auth, id, true, query).await
}

#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct ArrSeasonUpdate {
    pub season_number: i32,
    #[serde(default)]
    pub monitored: bool,
}

#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct ArrUpdateSeriesRequest {
    #[serde(default)]
    pub id: Option<i32>,
    #[serde(default)]
    pub monitored: Option<bool>,
    #[serde(default)]
    pub quality_profile_id: Option<i32>,
    #[serde(default)]
    pub tags: Option<Vec<i32>>,
    #[serde(default)]
    pub seasons: Option<Vec<ArrSeasonUpdate>>,
}

pub async fn update_series_from_body(
    state: State<Arc<AppState>>,
    auth: ArrAuth,
    Json(body): Json<ArrUpdateSeriesRequest>,
) -> Result<Json<Value>, AppError> {
    let id = body
        .id
        .filter(|&id| id > 0)
        .ok_or_else(|| AppError::BadRequest("Series id is required in request body".to_string()))?;
    update_series(state, auth, Path(id), Json(body)).await
}

pub async fn update_series(
    State(state): State<Arc<AppState>>,
    ArrAuth(auth): ArrAuth,
    Path(id): Path<i32>,
    Json(body): Json<ArrUpdateSeriesRequest>,
) -> Result<Json<Value>, AppError> {
    auth.require_permission("library.manage")?;
    let targets = version_targets::Entity::find()
        .all(&state.db)
        .await
        .map_err(|e| AppError::Internal(e.into()))?;
    let Some(vt) = targets.into_iter().find(|t| uuid_to_arr_id(&t.id) == id) else {
        return Err(AppError::NotFound);
    };

    let mut active: version_targets::ActiveModel = vt.clone().into();
    if let Some(m) = body.monitored {
        active.monitored = Set(m);
    }
    if let Some(qp_arr_id) = body.quality_profile_id
        && qp_arr_id > 0
        && let Some(qp_uuid) = find_quality_profile_uuid_by_arr_id(&state, qp_arr_id).await?
    {
        active.quality_profile_id = Set(Some(qp_uuid));
        active.cutoff_met = Set(None);
    }
    if let Some(tag_ids) = body.tags {
        let tag_map = resolve_tag_id_map(&state).await?;
        let labels: Vec<String> = tag_ids
            .iter()
            .filter_map(|tid| tag_map.get(tid).cloned())
            .collect();
        active.tags_json =
            Set(serde_json::to_string(&labels).map_err(|e| AppError::Internal(e.into()))?);
    }
    let now = Utc::now().fixed_offset();
    active.updated_at = Set(now);
    active
        .update(&state.db)
        .await
        .map_err(|e| AppError::Internal(e.into()))?;

    // Apply per-season monitored flags to version_target_episodes (used by Seerr when requesting new seasons).
    if let Some(season_updates) = body.seasons {
        let season_mon: HashMap<i32, bool> = season_updates
            .into_iter()
            .map(|s| (s.season_number, s.monitored))
            .collect();
        let eps = episodes::Entity::find()
            .filter(episodes::Column::MediaItemId.eq(&vt.media_item_id))
            .all(&state.db)
            .await
            .map_err(|e| AppError::Internal(e.into()))?;
        let existing_vte: HashMap<String, version_target_episodes::Model> =
            version_target_episodes::Entity::find()
                .filter(version_target_episodes::Column::VersionTargetId.eq(&vt.id))
                .all(&state.db)
                .await
                .map_err(|e| AppError::Internal(e.into()))?
                .into_iter()
                .map(|row| (row.episode_id.clone(), row))
                .collect();

        for ep in eps {
            let Some(&monitored) = season_mon.get(&ep.season_number) else {
                continue;
            };
            if let Some(row) = existing_vte.get(&ep.id) {
                if row.monitored != monitored {
                    let mut vte_active: version_target_episodes::ActiveModel = row.clone().into();
                    vte_active.monitored = Set(monitored);
                    vte_active
                        .update(&state.db)
                        .await
                        .map_err(|e| AppError::Internal(e.into()))?;
                }
            } else {
                version_target_episodes::ActiveModel {
                    version_target_id: Set(vt.id.clone()),
                    episode_id: Set(ep.id.clone()),
                    monitored: Set(monitored),
                }
                .insert(&state.db)
                .await
                .map_err(|e| AppError::Internal(e.into()))?;
            }
        }
    }

    super::arr_v3_read::get_series(State(state), ArrAuth(auth), Path(id)).await
}

pub async fn delete_series(
    State(state): State<Arc<AppState>>,
    ArrAuth(auth): ArrAuth,
    Path(id): Path<i32>,
    Query(query): Query<ArrDeleteMediaQuery>,
) -> Result<StatusCode, AppError> {
    delete_arr_version_target(&state, &auth, id, false, query).await
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EpisodesMonitoredRequest {
    pub episode_ids: Vec<i32>,
    pub monitored: bool,
}

pub async fn monitor_episodes(
    State(state): State<Arc<AppState>>,
    ArrAuth(auth): ArrAuth,
    Json(body): Json<EpisodesMonitoredRequest>,
) -> Result<Json<Value>, AppError> {
    auth.require_permission("library.manage")?;
    if body.episode_ids.is_empty() {
        return Ok(Json(Value::Array(Vec::new())));
    }
    let all_eps = episodes::Entity::find()
        .all(&state.db)
        .await
        .map_err(|e| AppError::Internal(e.into()))?;
    let matched_eps: Vec<episodes::Model> = all_eps
        .into_iter()
        .filter(|e| body.episode_ids.contains(&uuid_to_arr_id(&e.id)))
        .collect();
    if matched_eps.is_empty() {
        return Ok(Json(Value::Array(Vec::new())));
    }

    let targets = version_targets::Entity::find()
        .all(&state.db)
        .await
        .map_err(|e| AppError::Internal(e.into()))?;
    let existing_vte: HashMap<(String, String), version_target_episodes::Model> =
        version_target_episodes::Entity::find()
            .all(&state.db)
            .await
            .map_err(|e| AppError::Internal(e.into()))?
            .into_iter()
            .map(|r| ((r.version_target_id.clone(), r.episode_id.clone()), r))
            .collect();

    for ep in &matched_eps {
        for vt in targets.iter().filter(|t| t.media_item_id == ep.media_item_id) {
            if let Some(row) = existing_vte.get(&(vt.id.clone(), ep.id.clone())) {
                if row.monitored != body.monitored {
                    let mut active: version_target_episodes::ActiveModel = row.clone().into();
                    active.monitored = Set(body.monitored);
                    active
                        .update(&state.db)
                        .await
                        .map_err(|e| AppError::Internal(e.into()))?;
                }
            } else {
                version_target_episodes::ActiveModel {
                    version_target_id: Set(vt.id.clone()),
                    episode_id: Set(ep.id.clone()),
                    monitored: Set(body.monitored),
                }
                .insert(&state.db)
                .await
                .map_err(|e| AppError::Internal(e.into()))?;
            }
        }
    }

    Ok(Json(Value::Array(Vec::new())))
}

async fn delete_arr_media_file(
    state: &AppState,
    auth: &crate::auth::extractor::AuthUser,
    id: i32,
    expect_episode: bool,
) -> Result<StatusCode, AppError> {
    auth.require_permission("library.delete")?;
    if is_read_only_effective(&state.db, &state.secret_key, state.config.read_only_mode).await {
        return Err(AppError::Forbidden(
            "Read-Only Safe Mode is enabled: deleting files on disk is blocked.".to_string(),
        ));
    }

    let files = media_files::Entity::find()
        .all(&state.db)
        .await
        .map_err(|e| AppError::Internal(e.into()))?;
    let Some(file) = files.into_iter().find(|f| uuid_to_arr_id(&f.id) == id) else {
        return Err(AppError::NotFound);
    };
    if file.episode_id.is_some() != expect_episode {
        return Err(AppError::NotFound);
    }

    if let Ok(Some(target)) = version_targets::Entity::find_by_id(&file.version_target_id)
        .one(&state.db)
        .await
        && let Ok(Some(rf)) = root_folders::Entity::find_by_id(&target.root_folder_id)
            .one(&state.db)
            .await
    {
        let mm_cfg = load_mm_config(&state.db, &state.secret_key)
            .await
            .unwrap_or_default();
        let rf_path = rf.path.clone();
        let rel_str = file.relative_path.clone();
        tokio::task::spawn_blocking(move || -> Result<(), AppError> {
            let rel_path = std::path::Path::new(&rel_str);
            if rel_path.is_absolute()
                || !rel_path.components().all(|c| {
                    matches!(
                        c,
                        std::path::Component::Normal(_) | std::path::Component::CurDir
                    )
                })
            {
                return Err(AppError::BadRequest(
                    "Invalid relative media file path".to_string(),
                ));
            }
            let root_canon =
                std::fs::canonicalize(&rf_path).map_err(|e| AppError::Internal(e.into()))?;
            let full_owned = root_canon.join(rel_path);
            let Ok(meta) = std::fs::symlink_metadata(&full_owned) else {
                return Ok(());
            };
            if meta.file_type().is_symlink() {
                if let Some(parent) = full_owned.parent()
                    && let Ok(parent_canon) = std::fs::canonicalize(parent)
                    && parent_canon.starts_with(&root_canon)
                {
                    let _ = std::fs::remove_file(&full_owned);
                    if mm_cfg.delete_empty_folders {
                        crate::library::importer::cleanup_empty_parents(&parent_canon, &root_canon);
                    }
                }
                return Ok(());
            }
            let target_canon =
                std::fs::canonicalize(&full_owned).map_err(|e| AppError::Internal(e.into()))?;
            if !target_canon.starts_with(&root_canon) {
                return Err(AppError::BadRequest(
                    "File path escapes library root folder".to_string(),
                ));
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
                        && sc_canon.starts_with(&root_canon)
                    {
                        let _ = crate::library::importer::recycle_or_remove(&sc_canon, &mm_cfg);
                    }
                }
            }
            crate::library::importer::recycle_or_remove(&target_canon, &mm_cfg)
                .map_err(AppError::Internal)?;
            if mm_cfg.delete_empty_folders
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
        std::slice::from_ref(&file.version_target_id),
    )
    .await;

    Ok(StatusCode::OK)
}

pub async fn delete_movie_file(
    State(state): State<Arc<AppState>>,
    ArrAuth(auth): ArrAuth,
    Path(id): Path<i32>,
) -> Result<StatusCode, AppError> {
    delete_arr_media_file(&state, &auth, id, false).await
}

pub async fn delete_episode_file(
    State(state): State<Arc<AppState>>,
    ArrAuth(auth): ArrAuth,
    Path(id): Path<i32>,
) -> Result<StatusCode, AppError> {
    delete_arr_media_file(&state, &auth, id, true).await
}

#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct ArrDeleteQueueQuery {
    #[serde(default = "default_true")]
    pub remove_from_client: bool,
    #[serde(default)]
    pub blocklist: bool,
}

pub async fn delete_queue_item(
    State(state): State<Arc<AppState>>,
    ArrAuth(auth): ArrAuth,
    Path(id): Path<i32>,
    Query(query): Query<ArrDeleteQueueQuery>,
) -> Result<StatusCode, AppError> {
    auth.require_permission("queue.manage")?;
    let rows = crate::db::entities::tracked_downloads::Entity::find()
        .all(&state.db)
        .await
        .map_err(|e| AppError::Internal(e.into()))?;
    let Some(td) = rows.into_iter().find(|r| uuid_to_arr_id(&r.id) == id) else {
        return Err(AppError::NotFound);
    };

    if query.remove_from_client
        && let Some(ext_id) = td.external_id.as_deref().filter(|s| !s.trim().is_empty())
    {
        if is_read_only_effective(&state.db, &state.secret_key, state.config.read_only_mode).await {
            return Err(AppError::Forbidden(
                "Read-Only Safe Mode is enabled: removing download files from client is blocked."
                    .to_string(),
            ));
        }
        let _ = crate::downloads::manager::remove_queue_item(
            &state.db,
            &state.secret_key,
            &state.http_client,
            &td.client_id,
            ext_id,
            true,
            query.blocklist,
            Some(td.release_title.clone()),
            Some("Removed via Arr v3 queue API".to_string()),
        )
        .await;
    } else {
        if query.blocklist {
            let now = Utc::now().fixed_offset();
            let _ = crate::db::entities::download_blocklist::ActiveModel {
                id: Set(Uuid::new_v4().to_string()),
                media_item_id: Set(td.media_item_id.clone()),
                indexer_name: Set(td.indexer_name.clone()),
                protocol: Set(td.protocol.clone()),
                release_title: Set(td.release_title.clone()),
                download_id: Set(td.external_id.clone()),
                reason: Set("Blocklisted via Arr v3 queue API".to_string()),
                created_at: Set(now),
            }
            .insert(&state.db)
            .await;
        }
        let mut active: crate::db::entities::tracked_downloads::ActiveModel = td.into();
        active.state = Set("removed".to_string());
        active.updated_at = Set(Utc::now().fixed_offset());
        let _ = active.update(&state.db).await;
    }

    state.events.publish(AppEvent::QueueUpdated);
    Ok(StatusCode::OK)
}

use std::collections::{BTreeSet, HashMap};
use std::path::Path as FsPath;
use std::sync::Arc;

use axum::{
    Json,
    extract::{Path, Query, State},
};
use chrono::{Duration, Utc};
use sea_orm::{ColumnTrait, EntityTrait, QueryFilter, QueryOrder};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::{
    db::entities::{
        activity_history, download_clients, episodes, indexers, libraries, media_files,
        media_items, media_servers, root_folders, seasons, tracked_downloads,
        version_target_episodes, version_targets,
    },
    error::AppError,
    library::fs::inspect_path,
    routes::{
        AppState,
        arr_v3::{ArrAuth, ArrFlavor, canonical_quality_id_pub, uuid_to_arr_id},
    },
};

pub fn tag_to_arr_id(label: &str) -> i32 {
    uuid_to_arr_id(&format!("tag:{}", label.trim().to_ascii_lowercase()))
}

fn parse_string_vec(raw: &str) -> Vec<String> {
    serde_json::from_str::<Vec<String>>(raw).unwrap_or_default()
}

fn flavor_matches_media_type(flavor: ArrFlavor, media_type: &str) -> bool {
    match flavor {
        ArrFlavor::Radarr => media_type.eq_ignore_ascii_case("movies"),
        ArrFlavor::Sonarr => {
            media_type.eq_ignore_ascii_case("tv") || media_type.eq_ignore_ascii_case("anime")
        }
        ArrFlavor::Unified => true,
    }
}

fn join_media_path(root_path: &str, relative: &str) -> String {
    let rel = relative.trim();
    if rel.is_empty() {
        return root_path.to_string();
    }
    FsPath::new(root_path)
        .join(rel)
        .to_string_lossy()
        .replace('\\', "/")
}

fn build_arr_media_info(mf: &media_files::Model) -> Value {
    let parsed: Option<Value> = mf
        .media_info_json
        .as_deref()
        .and_then(|raw| serde_json::from_str(raw).ok());

    let audio_languages = parsed
        .as_ref()
        .and_then(|v| v.get("audio_languages"))
        .and_then(Value::as_array)
        .map(|arr| {
            arr.iter()
                .filter_map(Value::as_str)
                .collect::<Vec<_>>()
                .join("/")
        })
        .unwrap_or_default();

    let subtitles = parsed
        .as_ref()
        .and_then(|v| v.get("subtitle_languages"))
        .and_then(Value::as_array)
        .map(|arr| {
            arr.iter()
                .filter_map(Value::as_str)
                .collect::<Vec<_>>()
                .join("/")
        })
        .unwrap_or_default();

    let resolution = mf.resolution.as_deref().unwrap_or("");
    let video_codec = mf.video_codec.as_deref().unwrap_or("");
    let audio_codec = mf.audio_codec.as_deref().unwrap_or("");

    json!({
        "audioBitrate": 0,
        "audioChannels": mf.audio_channels.as_deref().unwrap_or("2.0"),
        "audioCodec": audio_codec,
        "audioLanguages": audio_languages,
        "audioStreamCount": 1,
        "videoBitDepth": 8,
        "videoBitrate": 0,
        "videoCodec": video_codec,
        "videoDynamicRange": mf.hdr_format.as_deref().unwrap_or(""),
        "videoFps": 23.976,
        "resolution": resolution,
        "runTime": "0:00:00",
        "scanType": "Progressive",
        "subtitles": subtitles,
    })
}

fn build_arr_quality_ref(mf: &media_files::Model) -> Value {
    let tier = mf.quality_tier.as_deref().unwrap_or("Unknown");
    json!({
        "quality": {
            "id": canonical_quality_id_pub(tier),
            "name": tier,
            "source": mf.quality_source.as_deref().unwrap_or("unknown"),
            "resolution": mf.resolution.as_deref().and_then(|r| r.trim_end_matches('p').parse::<i32>().ok()).unwrap_or(0),
        },
        "revision": {
            "version": 1,
            "real": 0,
            "isRepack": false,
        }
    })
}

fn merged_tag_ids(item: &media_items::Model, target: Option<&version_targets::Model>) -> Vec<i32> {
    let mut set = BTreeSet::new();
    for t in parse_string_vec(&item.tags_json) {
        let trimmed = t.trim().to_ascii_lowercase();
        if !trimmed.is_empty() {
            set.insert(trimmed);
        }
    }
    if let Some(vt) = target {
        for t in parse_string_vec(&vt.tags_json) {
            let trimmed = t.trim().to_ascii_lowercase();
            if !trimmed.is_empty() {
                set.insert(trimmed);
            }
        }
    }
    set.into_iter().map(|t| tag_to_arr_id(&t)).collect()
}

// ============================================================================
// GET /rootfolder
// ============================================================================

pub async fn list_root_folders(
    State(state): State<Arc<AppState>>,
    ArrAuth(auth): ArrAuth,
    flavor: ArrFlavor,
) -> Result<Json<Value>, AppError> {
    auth.require_permission("library.view")?;
    let libs = libraries::Entity::find()
        .all(&state.db)
        .await
        .map_err(|e| AppError::Internal(e.into()))?;
    let lib_types: HashMap<String, String> =
        libs.into_iter().map(|l| (l.id, l.media_type)).collect();

    let rfs = root_folders::Entity::find()
        .order_by_asc(root_folders::Column::Path)
        .all(&state.db)
        .await
        .map_err(|e| AppError::Internal(e.into()))?;

    let mut out = Vec::new();
    for rf in rfs {
        let mt = lib_types
            .get(&rf.library_id)
            .map(String::as_str)
            .unwrap_or("movies");
        if !flavor_matches_media_type(flavor, mt) {
            continue;
        }
        let info = inspect_path(&rf.path);
        out.push(json!({
            "id": uuid_to_arr_id(&rf.id),
            "path": rf.path,
            "accessible": info.exists && info.readable,
            "freeSpace": info.free_bytes.unwrap_or(0),
            "unmappedFolders": [],
        }));
    }

    Ok(Json(Value::Array(out)))
}

// ============================================================================
// GET /tag
// ============================================================================

pub async fn list_tags(
    State(state): State<Arc<AppState>>,
    ArrAuth(auth): ArrAuth,
) -> Result<Json<Value>, AppError> {
    auth.require_permission("library.view")?;

    let mut labels = BTreeSet::new();
    let collect = |raw: &str, set: &mut BTreeSet<String>| {
        for t in parse_string_vec(raw) {
            let clean = t.trim().to_ascii_lowercase();
            if !clean.is_empty() {
                set.insert(clean);
            }
        }
    };

    for t in super::arr_v3_write::load_custom_arr_tags(&state).await {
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

    let out: Vec<Value> = labels
        .into_iter()
        .map(|label| {
            json!({
                "id": tag_to_arr_id(&label),
                "label": label,
            })
        })
        .collect();

    Ok(Json(Value::Array(out)))
}

// ============================================================================
// GET /movie & GET /movie/{id}
// ============================================================================

#[derive(Deserialize, Default)]
pub struct MovieListQuery {
    #[serde(rename = "tmdbId", default)]
    pub tmdb_id: Option<i32>,
}

async fn load_arr_movies(state: &AppState, tmdb_filter: Option<i32>) -> Result<Vec<Value>, AppError> {
    let mut item_q = media_items::Entity::find()
        .filter(media_items::Column::MediaType.eq("movies"))
        .order_by_asc(media_items::Column::SortTitle);
    if let Some(tid) = tmdb_filter {
        item_q = item_q.filter(media_items::Column::TmdbId.eq(tid));
    }
    let items = item_q
        .all(&state.db)
        .await
        .map_err(|e| AppError::Internal(e.into()))?;
    if items.is_empty() {
        return Ok(Vec::new());
    }

    let rfs: HashMap<String, root_folders::Model> = root_folders::Entity::find()
        .all(&state.db)
        .await
        .map_err(|e| AppError::Internal(e.into()))?
        .into_iter()
        .map(|r| (r.id.clone(), r))
        .collect();

    let all_targets = version_targets::Entity::find()
        .all(&state.db)
        .await
        .map_err(|e| AppError::Internal(e.into()))?;
    let mut targets_by_item: HashMap<String, Vec<version_targets::Model>> = HashMap::new();
    for vt in all_targets {
        targets_by_item
            .entry(vt.media_item_id.clone())
            .or_default()
            .push(vt);
    }

    let all_files = media_files::Entity::find()
        .all(&state.db)
        .await
        .map_err(|e| AppError::Internal(e.into()))?;
    let mut files_by_target: HashMap<String, Vec<media_files::Model>> = HashMap::new();
    for mf in all_files {
        files_by_target
            .entry(mf.version_target_id.clone())
            .or_default()
            .push(mf);
    }

    let mut out = Vec::new();
    for item in items {
        let targets = targets_by_item.remove(&item.id).unwrap_or_default();
        if targets.is_empty() {
            let arr_id = uuid_to_arr_id(&item.id);
            out.push(build_movie_json(&item, None, None, &[], arr_id));
        } else {
            for vt in targets {
                let arr_id = uuid_to_arr_id(&vt.id);
                let rf = rfs.get(&vt.root_folder_id);
                let files = files_by_target.remove(&vt.id).unwrap_or_default();
                out.push(build_movie_json(&item, Some(&vt), rf, &files, arr_id));
            }
        }
    }

    Ok(out)
}

fn build_movie_json(
    item: &media_items::Model,
    target: Option<&version_targets::Model>,
    rf: Option<&root_folders::Model>,
    files: &[media_files::Model],
    arr_id: i32,
) -> Value {
    let root_path = rf.map(|r| r.path.as_str()).unwrap_or("");
    let folder = target.map(|t| t.folder_path.as_str()).unwrap_or("");
    let full_dir = join_media_path(root_path, folder);
    let primary_file = files.first();
    let size_on_disk: i64 = files.iter().map(|f| f.size_bytes).sum();
    let has_file = primary_file.is_some();

    let movie_file = primary_file.map(|mf| {
        let full_file_path = join_media_path(root_path, &mf.relative_path);
        json!({
            "id": uuid_to_arr_id(&mf.id),
            "movieId": arr_id,
            "relativePath": mf.relative_path,
            "path": full_file_path,
            "size": mf.size_bytes,
            "dateAdded": mf.discovered_at.to_rfc3339(),
            "quality": build_arr_quality_ref(mf),
            "mediaInfo": build_arr_media_info(mf),
            "releaseGroup": mf.release_group.as_deref().unwrap_or(""),
            "edition": mf.edition.as_deref().unwrap_or(""),
        })
    });

    let min_avail = target
        .and_then(|t| t.minimum_availability.as_deref())
        .unwrap_or(&item.minimum_availability);

    let today_str = Utc::now().format("%Y-%m-%d").to_string();
    let is_available = crate::automation::movie_is_available(item, Some(min_avail), &today_str);
    let mut obj = json!({
        "id": arr_id,
        "title": item.title,
        "sortTitle": item.sort_title,
        "year": item.year.unwrap_or(0),
        "tmdbId": item.tmdb_id.unwrap_or(0),
        "imdbId": item.imdb_id.as_deref().unwrap_or(""),
        "overview": item.overview.as_deref().unwrap_or(""),
        "status": item.status,
        "runtime": item.runtime_mins.unwrap_or(0),
        "monitored": target.map(|t| t.monitored).unwrap_or(false),
        "minimumAvailability": min_avail,
        "isAvailable": is_available,
        "hasFile": has_file,
        "sizeOnDisk": size_on_disk,
        "path": full_dir,
        "rootFolderPath": root_path,
        "qualityProfileId": target.and_then(|t| t.quality_profile_id.as_deref()).map(uuid_to_arr_id).unwrap_or(0),
        "tags": merged_tag_ids(item, target),
        "added": item.created_at.to_rfc3339(),
        "inCinemas": item.in_cinemas_date,
        "digitalRelease": item.digital_release_date,
        "physicalRelease": item.physical_release_date,
    });
    if let Some(mf_json) = movie_file {
        obj["movieFile"] = mf_json;
    }
    obj
}

pub async fn list_movies(
    State(state): State<Arc<AppState>>,
    ArrAuth(auth): ArrAuth,
    Query(query): Query<MovieListQuery>,
) -> Result<Json<Value>, AppError> {
    auth.require_permission("library.view")?;
    let movies = load_arr_movies(&state, query.tmdb_id).await?;
    Ok(Json(Value::Array(movies)))
}

pub async fn get_movie(
    State(state): State<Arc<AppState>>,
    ArrAuth(auth): ArrAuth,
    Path(id): Path<i32>,
) -> Result<Json<Value>, AppError> {
    auth.require_permission("library.view")?;
    let movies = load_arr_movies(&state, None).await?;
    let Some(found) = movies
        .into_iter()
        .find(|m| m.get("id").and_then(Value::as_i64) == Some(id as i64))
    else {
        return Err(AppError::NotFound);
    };
    Ok(Json(found))
}

// ============================================================================
// GET /series & GET /series/{id}
// ============================================================================

#[derive(Deserialize, Default)]
pub struct SeriesListQuery {
    #[serde(rename = "tvdbId", default)]
    pub tvdb_id: Option<i32>,
}

async fn load_arr_series(state: &AppState, tvdb_filter: Option<i32>) -> Result<Vec<Value>, AppError> {
    let mut item_q = media_items::Entity::find()
        .filter(media_items::Column::MediaType.is_in(["tv", "anime"]))
        .order_by_asc(media_items::Column::SortTitle);
    if let Some(tid) = tvdb_filter {
        item_q = item_q.filter(media_items::Column::TvdbId.eq(tid));
    }
    let items = item_q
        .all(&state.db)
        .await
        .map_err(|e| AppError::Internal(e.into()))?;
    if items.is_empty() {
        return Ok(Vec::new());
    }

    let rfs: HashMap<String, root_folders::Model> = root_folders::Entity::find()
        .all(&state.db)
        .await
        .map_err(|e| AppError::Internal(e.into()))?
        .into_iter()
        .map(|r| (r.id.clone(), r))
        .collect();

    let all_targets = version_targets::Entity::find()
        .all(&state.db)
        .await
        .map_err(|e| AppError::Internal(e.into()))?;
    let mut targets_by_item: HashMap<String, Vec<version_targets::Model>> = HashMap::new();
    for vt in all_targets {
        targets_by_item
            .entry(vt.media_item_id.clone())
            .or_default()
            .push(vt);
    }

    let all_seasons = seasons::Entity::find()
        .order_by_asc(seasons::Column::SeasonNumber)
        .all(&state.db)
        .await
        .map_err(|e| AppError::Internal(e.into()))?;
    let mut seasons_by_item: HashMap<String, Vec<seasons::Model>> = HashMap::new();
    for s in all_seasons {
        seasons_by_item
            .entry(s.media_item_id.clone())
            .or_default()
            .push(s);
    }

    let all_episodes = episodes::Entity::find()
        .all(&state.db)
        .await
        .map_err(|e| AppError::Internal(e.into()))?;
    let mut episodes_by_item: HashMap<String, Vec<episodes::Model>> = HashMap::new();
    for ep in all_episodes {
        episodes_by_item
            .entry(ep.media_item_id.clone())
            .or_default()
            .push(ep);
    }

    let all_files = media_files::Entity::find()
        .all(&state.db)
        .await
        .map_err(|e| AppError::Internal(e.into()))?;
    let mut files_by_target: HashMap<String, Vec<media_files::Model>> = HashMap::new();
    for mf in all_files {
        files_by_target
            .entry(mf.version_target_id.clone())
            .or_default()
            .push(mf);
    }

    let mut out = Vec::new();
    for item in items {
        let targets = targets_by_item.remove(&item.id).unwrap_or_default();
        let item_seasons = seasons_by_item.remove(&item.id).unwrap_or_default();
        let item_eps = episodes_by_item.remove(&item.id).unwrap_or_default();

        if targets.is_empty() {
            let arr_id = uuid_to_arr_id(&item.id);
            out.push(build_series_json(
                &item,
                None,
                None,
                &item_seasons,
                &item_eps,
                &[],
                arr_id,
            ));
        } else {
            for vt in targets {
                let arr_id = uuid_to_arr_id(&vt.id);
                let rf = rfs.get(&vt.root_folder_id);
                let files = files_by_target.remove(&vt.id).unwrap_or_default();
                out.push(build_series_json(
                    &item,
                    Some(&vt),
                    rf,
                    &item_seasons,
                    &item_eps,
                    &files,
                    arr_id,
                ));
            }
        }
    }

    Ok(out)
}

fn build_series_json(
    item: &media_items::Model,
    target: Option<&version_targets::Model>,
    rf: Option<&root_folders::Model>,
    item_seasons: &[seasons::Model],
    item_eps: &[episodes::Model],
    files: &[media_files::Model],
    arr_id: i32,
) -> Value {
    let root_path = rf.map(|r| r.path.as_str()).unwrap_or("");
    let folder = target.map(|t| t.folder_path.as_str()).unwrap_or("");
    let full_dir = join_media_path(root_path, folder);

    let files_by_ep: HashMap<&str, &media_files::Model> = files
        .iter()
        .filter_map(|f| f.episode_id.as_deref().map(|eid| (eid, f)))
        .collect();

    let total_size: i64 = files.iter().map(|f| f.size_bytes).sum();
    let total_ep_count = item_eps.len();
    let total_file_count = item_eps
        .iter()
        .filter(|e| files_by_ep.contains_key(e.id.as_str()))
        .count();
    let total_pct = if total_ep_count == 0 {
        0.0
    } else {
        (total_file_count as f64 / total_ep_count as f64) * 100.0
    };

    let seasons_json: Vec<Value> = item_seasons
        .iter()
        .map(|s| {
            let s_eps: Vec<&episodes::Model> = item_eps
                .iter()
                .filter(|e| e.season_number == s.season_number)
                .collect();
            let s_total = s_eps.len();
            let s_files: Vec<&media_files::Model> = s_eps
                .iter()
                .filter_map(|e| files_by_ep.get(e.id.as_str()).copied())
                .collect();
            let s_file_count = s_files.len();
            let s_size: i64 = s_files.iter().map(|f| f.size_bytes).sum();
            let s_pct = if s_total == 0 {
                0.0
            } else {
                (s_file_count as f64 / s_total as f64) * 100.0
            };
            json!({
                "seasonNumber": s.season_number,
                "monitored": target.map(|t| t.monitored).unwrap_or(false),
                "statistics": {
                    "episodeFileCount": s_file_count,
                    "episodeCount": s_total,
                    "totalEpisodeCount": s_total,
                    "sizeOnDisk": s_size,
                    "percentOfEpisodes": s_pct,
                }
            })
        })
        .collect();

    json!({
        "id": arr_id,
        "title": item.title,
        "sortTitle": item.sort_title,
        "year": item.year.unwrap_or(0),
        "tvdbId": item.tvdb_id.unwrap_or(0),
        "tmdbId": item.tmdb_id.unwrap_or(0),
        "imdbId": item.imdb_id.as_deref().unwrap_or(""),
        "overview": item.overview.as_deref().unwrap_or(""),
        "status": item.status,
        "seriesType": item.series_type,
        "seasonFolder": item.use_season_folders,
        "monitored": target.map(|t| t.monitored).unwrap_or(false),
        "runtime": item.runtime_mins.unwrap_or(0),
        "network": item.network_name.as_deref().unwrap_or(""),
        "path": full_dir,
        "rootFolderPath": root_path,
        "qualityProfileId": target.and_then(|t| t.quality_profile_id.as_deref()).map(uuid_to_arr_id).unwrap_or(0),
        "tags": merged_tag_ids(item, target),
        "added": item.created_at.to_rfc3339(),
        "seasons": seasons_json,
        "statistics": {
            "seasonCount": item_seasons.len(),
            "episodeFileCount": total_file_count,
            "episodeCount": total_ep_count,
            "totalEpisodeCount": total_ep_count,
            "sizeOnDisk": total_size,
            "percentOfEpisodes": total_pct,
        }
    })
}

pub async fn list_series(
    State(state): State<Arc<AppState>>,
    ArrAuth(auth): ArrAuth,
    Query(query): Query<SeriesListQuery>,
) -> Result<Json<Value>, AppError> {
    auth.require_permission("library.view")?;
    let series = load_arr_series(&state, query.tvdb_id).await?;
    Ok(Json(Value::Array(series)))
}

pub async fn get_series(
    State(state): State<Arc<AppState>>,
    ArrAuth(auth): ArrAuth,
    Path(id): Path<i32>,
) -> Result<Json<Value>, AppError> {
    auth.require_permission("library.view")?;
    let series = load_arr_series(&state, None).await?;
    let Some(found) = series
        .into_iter()
        .find(|s| s.get("id").and_then(Value::as_i64) == Some(id as i64))
    else {
        return Err(AppError::NotFound);
    };
    Ok(Json(found))
}

// ============================================================================
// GET /episode & GET /episodefile (Bazarr)
// ============================================================================

#[derive(Deserialize, Default)]
pub struct EpisodeQuery {
    #[serde(rename = "seriesId", default)]
    pub series_id: Option<i32>,
    #[serde(rename = "seasonNumber", default)]
    pub season_number: Option<i32>,
}

async fn resolve_series_target(
    state: &AppState,
    series_arr_id: i32,
) -> Result<Option<(media_items::Model, Option<version_targets::Model>)>, AppError> {
    let targets = version_targets::Entity::find()
        .all(&state.db)
        .await
        .map_err(|e| AppError::Internal(e.into()))?;
    if let Some(vt) = targets
        .into_iter()
        .find(|t| uuid_to_arr_id(&t.id) == series_arr_id)
        && let Some(item) = media_items::Entity::find_by_id(&vt.media_item_id)
            .one(&state.db)
            .await
            .map_err(|e| AppError::Internal(e.into()))?
    {
        return Ok(Some((item, Some(vt))));
    }

    let items = media_items::Entity::find()
        .filter(media_items::Column::MediaType.is_in(["tv", "anime"]))
        .all(&state.db)
        .await
        .map_err(|e| AppError::Internal(e.into()))?;
    Ok(items
        .into_iter()
        .find(|i| uuid_to_arr_id(&i.id) == series_arr_id)
        .map(|i| (i, None)))
}

pub async fn list_episodes(
    State(state): State<Arc<AppState>>,
    ArrAuth(auth): ArrAuth,
    Query(query): Query<EpisodeQuery>,
) -> Result<Json<Value>, AppError> {
    auth.require_permission("library.view")?;
    let Some(series_arr_id) = query.series_id else {
        return Ok(Json(Value::Array(Vec::new())));
    };
    let Some((item, target_opt)) = resolve_series_target(&state, series_arr_id).await? else {
        return Ok(Json(Value::Array(Vec::new())));
    };

    let mut ep_q = episodes::Entity::find()
        .filter(episodes::Column::MediaItemId.eq(&item.id))
        .order_by_asc(episodes::Column::SeasonNumber)
        .order_by_asc(episodes::Column::EpisodeNumber);
    if let Some(sn) = query.season_number {
        ep_q = ep_q.filter(episodes::Column::SeasonNumber.eq(sn));
    }
    let eps = ep_q
        .all(&state.db)
        .await
        .map_err(|e| AppError::Internal(e.into()))?;

    let mut file_by_ep: HashMap<String, i32> = HashMap::new();
    let mut monitored_by_ep: HashMap<String, bool> = HashMap::new();
    if let Some(ref vt) = target_opt {
        for mf in media_files::Entity::find()
            .filter(media_files::Column::VersionTargetId.eq(&vt.id))
            .all(&state.db)
            .await
            .map_err(|e| AppError::Internal(e.into()))?
        {
            if let Some(eid) = mf.episode_id {
                file_by_ep.insert(eid, uuid_to_arr_id(&mf.id));
            }
        }
        for vte in version_target_episodes::Entity::find()
            .filter(version_target_episodes::Column::VersionTargetId.eq(&vt.id))
            .all(&state.db)
            .await
            .map_err(|e| AppError::Internal(e.into()))?
        {
            monitored_by_ep.insert(vte.episode_id, vte.monitored);
        }
    }

    let default_monitored = target_opt.as_ref().map(|t| t.monitored).unwrap_or(false);
    let out: Vec<Value> = eps
        .into_iter()
        .map(|ep| {
            let ef_id = file_by_ep.get(&ep.id).copied().unwrap_or(0);
            let mon = monitored_by_ep
                .get(&ep.id)
                .copied()
                .unwrap_or(default_monitored);
            json!({
                "id": uuid_to_arr_id(&ep.id),
                "seriesId": series_arr_id,
                "tvdbId": item.tvdb_id.unwrap_or(0),
                "episodeFileId": ef_id,
                "seasonNumber": ep.season_number,
                "episodeNumber": ep.episode_number,
                "absoluteEpisodeNumber": ep.absolute_number,
                "title": ep.title.as_deref().unwrap_or(""),
                "airDate": ep.air_date,
                "airDateUtc": ep.air_timestamp.map(|dt| dt.to_rfc3339()),
                "overview": ep.overview.as_deref().unwrap_or(""),
                "hasFile": ef_id > 0,
                "monitored": mon,
            })
        })
        .collect();

    Ok(Json(Value::Array(out)))
}

#[derive(Deserialize, Default)]
pub struct EpisodeFileQuery {
    #[serde(rename = "seriesId", default)]
    pub series_id: Option<i32>,
}

pub async fn list_episode_files(
    State(state): State<Arc<AppState>>,
    ArrAuth(auth): ArrAuth,
    Query(query): Query<EpisodeFileQuery>,
) -> Result<Json<Value>, AppError> {
    auth.require_permission("library.view")?;
    let Some(series_arr_id) = query.series_id else {
        return Ok(Json(Value::Array(Vec::new())));
    };
    let Some((item, Some(vt))) = resolve_series_target(&state, series_arr_id).await? else {
        return Ok(Json(Value::Array(Vec::new())));
    };

    let root_path = root_folders::Entity::find_by_id(&vt.root_folder_id)
        .one(&state.db)
        .await
        .map_err(|e| AppError::Internal(e.into()))?
        .map(|r| r.path)
        .unwrap_or_default();

    let ep_season: HashMap<String, i32> = episodes::Entity::find()
        .filter(episodes::Column::MediaItemId.eq(&item.id))
        .all(&state.db)
        .await
        .map_err(|e| AppError::Internal(e.into()))?
        .into_iter()
        .map(|e| (e.id, e.season_number))
        .collect();

    let files = media_files::Entity::find()
        .filter(media_files::Column::VersionTargetId.eq(&vt.id))
        .all(&state.db)
        .await
        .map_err(|e| AppError::Internal(e.into()))?;

    let out: Vec<Value> = files
        .into_iter()
        .map(|mf| {
            let sn = mf
                .episode_id
                .as_deref()
                .and_then(|eid| ep_season.get(eid).copied())
                .unwrap_or(1);
            let full_path = join_media_path(&root_path, &mf.relative_path);
            json!({
                "id": uuid_to_arr_id(&mf.id),
                "seriesId": series_arr_id,
                "seasonNumber": sn,
                "relativePath": mf.relative_path,
                "path": full_path,
                "size": mf.size_bytes,
                "dateAdded": mf.discovered_at.to_rfc3339(),
                "quality": build_arr_quality_ref(&mf),
                "mediaInfo": build_arr_media_info(&mf),
                "releaseGroup": mf.release_group.as_deref().unwrap_or(""),
            })
        })
        .collect();

    Ok(Json(Value::Array(out)))
}

pub async fn get_episode_file(
    State(state): State<Arc<AppState>>,
    ArrAuth(auth): ArrAuth,
    Path(id): Path<i32>,
) -> Result<Json<Value>, AppError> {
    auth.require_permission("library.view")?;
    let all_files = media_files::Entity::find()
        .all(&state.db)
        .await
        .map_err(|e| AppError::Internal(e.into()))?;
    let Some(mf) = all_files.into_iter().find(|f| uuid_to_arr_id(&f.id) == id) else {
        return Err(AppError::NotFound);
    };

    let vt = version_targets::Entity::find_by_id(&mf.version_target_id)
        .one(&state.db)
        .await
        .map_err(|e| AppError::Internal(e.into()))?;
    let root_path = match &vt {
        Some(target) => root_folders::Entity::find_by_id(&target.root_folder_id)
            .one(&state.db)
            .await
            .map_err(|e| AppError::Internal(e.into()))?
            .map(|r| r.path)
            .unwrap_or_default(),
        None => String::new(),
    };
    let sn = match mf.episode_id.as_deref() {
        Some(eid) => episodes::Entity::find_by_id(eid)
            .one(&state.db)
            .await
            .map_err(|e| AppError::Internal(e.into()))?
            .map(|e| e.season_number)
            .unwrap_or(1),
        None => 1,
    };

    let full_path = join_media_path(&root_path, &mf.relative_path);
    Ok(Json(json!({
        "id": uuid_to_arr_id(&mf.id),
        "seriesId": vt.as_ref().map(|t| uuid_to_arr_id(&t.id)).unwrap_or(0),
        "seasonNumber": sn,
        "relativePath": mf.relative_path,
        "path": full_path,
        "size": mf.size_bytes,
        "dateAdded": mf.discovered_at.to_rfc3339(),
        "quality": build_arr_quality_ref(&mf),
        "mediaInfo": build_arr_media_info(&mf),
        "releaseGroup": mf.release_group.as_deref().unwrap_or(""),
    })))
}

// ============================================================================
// GET /queue & GET /queue/status (Homepage / Homarr)
// ============================================================================

#[derive(Deserialize, Default)]
pub struct PagedQuery {
    #[serde(default)]
    pub page: Option<usize>,
    #[serde(rename = "pageSize", default)]
    pub page_size: Option<usize>,
}

async fn load_active_queue_rows(
    state: &AppState,
    flavor: ArrFlavor,
) -> Result<Vec<tracked_downloads::Model>, AppError> {
    let rows = tracked_downloads::Entity::find()
        .filter(tracked_downloads::Column::State.is_in([
            "queued",
            "downloading",
            "relocating",
            "importing",
            "needs_manual_import",
            "failed",
        ]))
        .order_by_desc(tracked_downloads::Column::GrabbedAt)
        .all(&state.db)
        .await
        .map_err(|e| AppError::Internal(e.into()))?;

    if flavor == ArrFlavor::Unified {
        return Ok(rows);
    }

    let item_types: HashMap<String, String> = media_items::Entity::find()
        .all(&state.db)
        .await
        .map_err(|e| AppError::Internal(e.into()))?
        .into_iter()
        .map(|i| (i.id, i.media_type))
        .collect();

    Ok(rows
        .into_iter()
        .filter(|r| match r.media_item_id.as_deref() {
            Some(mid) => item_types
                .get(mid)
                .map(|mt| flavor_matches_media_type(flavor, mt))
                .unwrap_or(true),
            None => true,
        })
        .collect())
}

pub async fn list_queue(
    State(state): State<Arc<AppState>>,
    ArrAuth(auth): ArrAuth,
    flavor: ArrFlavor,
    Query(query): Query<PagedQuery>,
) -> Result<Json<Value>, AppError> {
    auth.require_permission("queue.view")?;
    let rows = load_active_queue_rows(&state, flavor).await?;
    let total = rows.len();
    let page = query.page.unwrap_or(1).max(1);
    let page_size = query.page_size.unwrap_or(20).clamp(1, 250);
    let offset = (page - 1).saturating_mul(page_size);

    let clients: HashMap<String, String> = download_clients::Entity::find()
        .all(&state.db)
        .await
        .map_err(|e| AppError::Internal(e.into()))?
        .into_iter()
        .map(|c| (c.id, c.name))
        .collect();

    let records: Vec<Value> = rows
        .into_iter()
        .skip(offset)
        .take(page_size)
        .map(|r| {
            let (status, td_status, td_state) = match r.state.as_str() {
                "failed" => ("failed", "error", "importBlocked"),
                "needs_manual_import" => ("warning", "warning", "importPending"),
                "importing" | "relocating" => ("completed", "ok", "importing"),
                "queued" => ("queued", "ok", "downloading"),
                _ => ("downloading", "ok", "downloading"),
            };
            let messages = r
                .status_message
                .as_deref()
                .filter(|s| !s.trim().is_empty())
                .map(|msg| vec![json!({ "title": r.release_title, "messages": [msg] })])
                .unwrap_or_default();
            json!({
                "id": uuid_to_arr_id(&r.id),
                "title": r.release_title,
                "status": status,
                "trackedDownloadStatus": td_status,
                "trackedDownloadState": td_state,
                "statusMessages": messages,
                "size": r.size_bytes.unwrap_or(0),
                "sizeleft": if matches!(r.state.as_str(), "importing" | "relocating") { 0 } else { r.size_bytes.unwrap_or(0) },
                "protocol": r.protocol,
                "indexer": r.indexer_name.as_deref().unwrap_or(""),
                "downloadClient": clients.get(&r.client_id).map(String::as_str).unwrap_or(""),
                "added": r.grabbed_at.to_rfc3339(),
            })
        })
        .collect();

    Ok(Json(json!({
        "page": page,
        "pageSize": page_size,
        "sortKey": "timeleft",
        "sortDirection": "ascending",
        "totalRecords": total,
        "records": records,
    })))
}

pub async fn queue_status(
    State(state): State<Arc<AppState>>,
    ArrAuth(auth): ArrAuth,
    flavor: ArrFlavor,
) -> Result<Json<Value>, AppError> {
    auth.require_permission("queue.view")?;
    let rows = load_active_queue_rows(&state, flavor).await?;
    let total = rows.len();
    let errors = rows.iter().any(|r| r.state == "failed");
    let warnings = rows.iter().any(|r| r.state == "needs_manual_import");
    Ok(Json(json!({
        "totalCount": total,
        "count": total,
        "unknownCount": 0,
        "errors": errors,
        "warnings": warnings,
        "unknownErrors": false,
        "unknownWarnings": false,
    })))
}

// ============================================================================
// GET /calendar (Homepage / Homarr)
// ============================================================================

#[derive(Deserialize, Default)]
pub struct CalendarQuery {
    #[serde(default)]
    pub start: Option<String>,
    #[serde(default)]
    pub end: Option<String>,
}

fn parse_date_prefix(raw: Option<&str>, fallback: chrono::NaiveDate) -> String {
    raw.and_then(|s| s.trim().get(0..10))
        .and_then(|s| chrono::NaiveDate::parse_from_str(s, "%Y-%m-%d").ok())
        .map(|d| d.format("%Y-%m-%d").to_string())
        .unwrap_or_else(|| fallback.format("%Y-%m-%d").to_string())
}

pub async fn list_calendar(
    State(state): State<Arc<AppState>>,
    ArrAuth(auth): ArrAuth,
    flavor: ArrFlavor,
    Query(query): Query<CalendarQuery>,
) -> Result<Json<Value>, AppError> {
    auth.require_permission("calendar.view")?;
    let today = Utc::now().date_naive();
    let start_str = parse_date_prefix(query.start.as_deref(), today - Duration::days(1));
    let end_str = parse_date_prefix(query.end.as_deref(), today + Duration::days(30));

    if flavor == ArrFlavor::Radarr {
        let movies = load_arr_movies(&state, None).await?;
        let filtered: Vec<Value> = movies
            .into_iter()
            .filter(|m| {
                ["inCinemas", "digitalRelease", "physicalRelease"]
                    .iter()
                    .any(|k| {
                        m.get(*k)
                            .and_then(Value::as_str)
                            .and_then(|d| d.get(0..10))
                            .is_some_and(|d| d >= start_str.as_str() && d <= end_str.as_str())
                    })
            })
            .collect();
        return Ok(Json(Value::Array(filtered)));
    }

    // Sonarr / Unified: episodes airing in the window
    let eps = episodes::Entity::find()
        .filter(episodes::Column::AirDate.gte(&start_str))
        .filter(episodes::Column::AirDate.lte(&end_str))
        .order_by_asc(episodes::Column::AirDate)
        .all(&state.db)
        .await
        .map_err(|e| AppError::Internal(e.into()))?;

    let items: HashMap<String, media_items::Model> = media_items::Entity::find()
        .filter(media_items::Column::MediaType.is_in(["tv", "anime"]))
        .all(&state.db)
        .await
        .map_err(|e| AppError::Internal(e.into()))?
        .into_iter()
        .map(|i| (i.id.clone(), i))
        .collect();

    let mut targets_by_item: HashMap<String, Vec<version_targets::Model>> = HashMap::new();
    for t in version_targets::Entity::find()
        .all(&state.db)
        .await
        .map_err(|e| AppError::Internal(e.into()))?
    {
        targets_by_item
            .entry(t.media_item_id.clone())
            .or_default()
            .push(t);
    }

    let ep_monitored_overrides: HashMap<(String, String), bool> =
        crate::db::entities::version_target_episodes::Entity::find()
            .all(&state.db)
            .await
            .map_err(|e| AppError::Internal(e.into()))?
            .into_iter()
            .map(|r| ((r.version_target_id, r.episode_id), r.monitored))
            .collect();

    let file_keys: BTreeSet<(String, String)> = media_files::Entity::find()
        .all(&state.db)
        .await
        .map_err(|e| AppError::Internal(e.into()))?
        .into_iter()
        .filter_map(|f| f.episode_id.map(|eid| (f.version_target_id, eid)))
        .collect();

    let mut out: Vec<Value> = Vec::new();
    for ep in eps {
        let Some(item) = items.get(&ep.media_item_id) else {
            continue;
        };
        if let Some(tlist) = targets_by_item.get(&item.id)
            && !tlist.is_empty()
        {
            for target in tlist {
                let series_id = uuid_to_arr_id(&target.id);
                let ep_monitored = ep_monitored_overrides
                    .get(&(target.id.clone(), ep.id.clone()))
                    .copied()
                    .unwrap_or(ep.season_number > 0);
                let monitored = target.monitored && ep_monitored;
                let has_file = file_keys.contains(&(target.id.clone(), ep.id.clone()));
                out.push(json!({
                    "id": uuid_to_arr_id(&ep.id),
                    "seriesId": series_id,
                    "tvdbId": item.tvdb_id.unwrap_or(0),
                    "seasonNumber": ep.season_number,
                    "episodeNumber": ep.episode_number,
                    "title": ep.title.as_deref().unwrap_or(""),
                    "airDate": ep.air_date,
                    "airDateUtc": ep.air_timestamp.map(|dt| dt.to_rfc3339()),
                    "hasFile": has_file,
                    "monitored": monitored,
                    "series": {
                        "id": series_id,
                        "title": item.title,
                        "tvdbId": item.tvdb_id.unwrap_or(0),
                    }
                }));
            }
        } else {
            let series_id = uuid_to_arr_id(&item.id);
            out.push(json!({
                "id": uuid_to_arr_id(&ep.id),
                "seriesId": series_id,
                "tvdbId": item.tvdb_id.unwrap_or(0),
                "seasonNumber": ep.season_number,
                "episodeNumber": ep.episode_number,
                "title": ep.title.as_deref().unwrap_or(""),
                "airDate": ep.air_date,
                "airDateUtc": ep.air_timestamp.map(|dt| dt.to_rfc3339()),
                "hasFile": false,
                "monitored": false,
                "series": {
                    "id": series_id,
                    "title": item.title,
                    "tvdbId": item.tvdb_id.unwrap_or(0),
                }
            }));
        }
    }

    Ok(Json(Value::Array(out)))
}

// ============================================================================
// GET /health (Homepage / Homarr)
// ============================================================================

pub async fn list_health(
    State(state): State<Arc<AppState>>,
    ArrAuth(auth): ArrAuth,
) -> Result<Json<Value>, AppError> {
    auth.require_permission("library.view")?;
    let mut issues: Vec<Value> = Vec::new();

    for rf in root_folders::Entity::find()
        .all(&state.db)
        .await
        .map_err(|e| AppError::Internal(e.into()))?
    {
        let info = inspect_path(&rf.path);
        if !info.exists || !info.readable {
            issues.push(json!({
                "source": "RootFolderCheck",
                "type": "error",
                "message": format!("Missing or unreadable root folder: {}", rf.path),
                "wikiUrl": "",
            }));
        }
    }

    for dc in download_clients::Entity::find()
        .filter(download_clients::Column::Enabled.eq(true))
        .all(&state.db)
        .await
        .map_err(|e| AppError::Internal(e.into()))?
    {
        if let Some(err) = dc.last_error.as_deref().filter(|s| !s.trim().is_empty()) {
            issues.push(json!({
                "source": "DownloadClientCheck",
                "type": "error",
                "message": format!("Download client '{}' error: {err}", dc.name),
                "wikiUrl": "",
            }));
        }
    }

    for idx in indexers::Entity::find()
        .filter(indexers::Column::Enabled.eq(true))
        .all(&state.db)
        .await
        .map_err(|e| AppError::Internal(e.into()))?
    {
        if let Some(err) = idx.last_error.as_deref().filter(|s| !s.trim().is_empty()) {
            issues.push(json!({
                "source": "IndexerStatusCheck",
                "type": "warning",
                "message": format!("Indexer '{}' error: {err}", idx.name),
                "wikiUrl": "",
            }));
        }
    }

    for ms in media_servers::Entity::find()
        .filter(media_servers::Column::Enabled.eq(true))
        .all(&state.db)
        .await
        .map_err(|e| AppError::Internal(e.into()))?
    {
        if ms.last_status.as_deref() == Some("error") {
            let err = ms.last_error.as_deref().unwrap_or("Refresh failed");
            issues.push(json!({
                "source": "MediaServerCheck",
                "type": "warning",
                "message": format!("Media server '{}' error: {err}", ms.name),
                "wikiUrl": "",
            }));
        }
    }

    Ok(Json(Value::Array(issues)))
}

// ============================================================================
// GET /history (Bazarr / Dashboards)
// ============================================================================

pub async fn list_history(
    State(state): State<Arc<AppState>>,
    ArrAuth(auth): ArrAuth,
    Query(query): Query<PagedQuery>,
) -> Result<Json<Value>, AppError> {
    use sea_orm::PaginatorTrait;

    auth.require_permission("library.view")?;
    let page = query.page.unwrap_or(1).max(1);
    let page_size = query.page_size.unwrap_or(20).clamp(1, 250);

    let paginator = activity_history::Entity::find()
        .order_by_desc(activity_history::Column::CreatedAt)
        .paginate(&state.db, page_size as u64);
    let total = paginator
        .num_items()
        .await
        .map_err(|e| AppError::Internal(e.into()))? as usize;
    let rows = paginator
        .fetch_page((page - 1) as u64)
        .await
        .map_err(|e| AppError::Internal(e.into()))?;

    let records: Vec<Value> = rows
        .into_iter()
        .map(|h| {
            let arr_event = match h.event_type.as_str() {
                "grabbed" => "grabbed",
                "imported" | "upgraded" => "downloadFolderImported",
                "failed" | "import_failed" => "downloadFailed",
                "deleted" => "movieFileDeleted",
                other => other,
            };
            json!({
                "id": uuid_to_arr_id(&h.id),
                "sourceTitle": h.source_title,
                "eventType": arr_event,
                "date": h.created_at.to_rfc3339(),
                "quality": {
                    "quality": {
                        "id": canonical_quality_id_pub(h.quality.as_deref().unwrap_or("Unknown")),
                        "name": h.quality.as_deref().unwrap_or("Unknown"),
                    }
                },
                "data": {
                    "indexer": h.indexer_name.as_deref().unwrap_or(""),
                    "downloadClient": h.download_client_name.as_deref().unwrap_or(""),
                    "protocol": h.protocol.as_deref().unwrap_or(""),
                }
            })
        })
        .collect();

    Ok(Json(json!({
        "page": page,
        "pageSize": page_size,
        "sortKey": "date",
        "sortDirection": "descending",
        "totalRecords": total,
        "records": records,
    })))
}

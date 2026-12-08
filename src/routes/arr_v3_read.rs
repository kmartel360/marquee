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
        media_items, root_folders, seasons, tracked_downloads,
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

    let audio_langs_vec: Vec<String> = parsed
        .as_ref()
        .and_then(|v| v.get("audio_languages"))
        .and_then(Value::as_array)
        .map(|arr| {
            arr.iter()
                .filter_map(Value::as_str)
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_default();
    let audio_stream_count = audio_langs_vec.len().max(1);
    let video_bit_depth = parsed
        .as_ref()
        .and_then(|v| v.get("video_bit_depth"))
        .and_then(Value::as_u64)
        .unwrap_or(8);
    let runtime_str = parsed
        .as_ref()
        .and_then(|v| v.get("runtime_secs"))
        .and_then(Value::as_u64)
        .map(|secs| format!("{}:{:02}:{:02}", secs / 3600, (secs % 3600) / 60, secs % 60))
        .unwrap_or_else(|| "0:00:00".to_string());

    let resolution = mf.resolution.as_deref().unwrap_or("");
    let video_codec = mf.video_codec.as_deref().unwrap_or("");
    let audio_codec = mf.audio_codec.as_deref().unwrap_or("");
    let audio_channels_num: f64 = mf
        .audio_channels
        .as_deref()
        .and_then(|s| s.trim().parse::<f64>().ok())
        .unwrap_or(2.0);

    json!({
        "audioBitrate": 0,
        "audioChannels": audio_channels_num,
        "audioCodec": audio_codec,
        "audioLanguages": audio_languages,
        "audioStreamCount": audio_stream_count,
        "videoBitDepth": video_bit_depth,
        "videoBitrate": 0,
        "videoCodec": video_codec,
        "videoDynamicRange": mf.hdr_format.as_deref().unwrap_or(""),
        "videoFps": 23.976,
        "resolution": resolution,
        "runTime": runtime_str,
        "scanType": "Progressive",
        "subtitles": subtitles,
    })
}

pub fn build_images_json(poster_url: Option<&str>, backdrop_url: Option<&str>) -> Vec<Value> {
    let mut images = Vec::new();
    if let Some(p) = poster_url.map(str::trim).filter(|s| !s.is_empty()) {
        images.push(json!({
            "coverType": "poster",
            "url": p,
            "remoteUrl": p,
        }));
    }
    if let Some(b) = backdrop_url.map(str::trim).filter(|s| !s.is_empty()) {
        images.push(json!({
            "coverType": "fanart",
            "url": b,
            "remoteUrl": b,
        }));
    }
    images
}

pub fn title_slug(title: &str, year: Option<i32>) -> String {
    let mut slug = String::new();
    let mut last_dash = false;
    for ch in title.chars() {
        if ch.is_ascii_alphanumeric() {
            slug.push(ch.to_ascii_lowercase());
            last_dash = false;
        } else if !last_dash && !slug.is_empty() {
            slug.push('-');
            last_dash = true;
        }
    }
    let slug = slug.trim_end_matches('-');
    match year {
        Some(y) if y > 0 => format!("{slug}-{y}"),
        _ => slug.to_string(),
    }
}

fn default_english_language() -> Value {
    json!({ "id": 1, "name": "English" })
}

fn arr_language_from_code_or_name(raw: &str) -> Value {
    let norm = crate::quality::scorer::normalize_language_code_or_name(raw).unwrap_or("English");
    let id = match norm {
        "English" => 1,
        "French" => 2,
        "Spanish" => 3,
        "German" => 4,
        "Italian" => 5,
        "Danish" => 6,
        "Dutch" => 7,
        "Japanese" => 8,
        "Chinese" => 10,
        "Russian" => 11,
        "Polish" => 12,
        "Vietnamese" => 13,
        "Swedish" => 14,
        "Norwegian" => 15,
        "Finnish" => 16,
        "Turkish" => 17,
        "Portuguese" => 18,
        "Greek" => 20,
        "Korean" => 21,
        "Hungarian" => 22,
        "Hebrew" => 23,
        "Czech" => 25,
        "Hindi" => 26,
        "Thai" => 27,
        "Arabic" => 31,
        "Ukrainian" => 32,
        _ => 1,
    };
    json!({ "id": id, "name": norm })
}

fn build_file_languages_json(mf: &media_files::Model) -> Vec<Value> {
    let mut langs = Vec::new();
    let mut seen = BTreeSet::new();
    if let Some(raw) = mf.media_info_json.as_deref()
        && let Ok(v) = serde_json::from_str::<Value>(raw)
        && let Some(arr) = v.get("audio_languages").and_then(Value::as_array)
    {
        for code in arr.iter().filter_map(Value::as_str) {
            let obj = arr_language_from_code_or_name(code);
            let name = obj["name"].as_str().unwrap_or("English").to_string();
            if seen.insert(name) {
                langs.push(obj);
            }
        }
    }
    if langs.is_empty() {
        let fname = mf.original_filename.as_deref().unwrap_or(&mf.relative_path);
        let parsed = crate::library::parser::parse_release_name(fname);
        for l in parsed.languages {
            let obj = arr_language_from_code_or_name(&l);
            let name = obj["name"].as_str().unwrap_or("English").to_string();
            if seen.insert(name) {
                langs.push(obj);
            }
        }
    }
    if langs.is_empty() {
        langs.push(default_english_language());
    }
    langs
}

fn file_relative_to_folder(relative_path: &str, folder_path: &str) -> String {
    let norm_rel = relative_path.replace('\\', "/");
    let norm_folder = folder_path.replace('\\', "/").trim_matches('/').to_string();
    if !norm_folder.is_empty()
        && let Some(stripped) = norm_rel
            .strip_prefix(&format!("{norm_folder}/"))
    {
        return stripped.to_string();
    }
    norm_rel
}

fn build_movie_file_json(
    mf: &media_files::Model,
    movie_arr_id: i32,
    root_path: &str,
    folder_path: &str,
) -> Value {
    let full_file_path = join_media_path(root_path, &mf.relative_path);
    let rel_in_folder = file_relative_to_folder(&mf.relative_path, folder_path);
    let scene_name = FsPath::new(&mf.relative_path)
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("")
        .to_string();
    json!({
        "id": uuid_to_arr_id(&mf.id),
        "movieId": movie_arr_id,
        "relativePath": rel_in_folder,
        "path": full_file_path,
        "size": mf.size_bytes,
        "dateAdded": mf.discovered_at.to_rfc3339(),
        "sceneName": scene_name,
        "originalFilePath": mf.relative_path,
        "releaseGroup": mf.release_group.as_deref().unwrap_or(""),
        "edition": mf.edition.as_deref().unwrap_or(""),
        "languages": build_file_languages_json(mf),
        "quality": build_arr_quality_ref(mf),
        "customFormats": [],
        "customFormatScore": mf.custom_format_score.unwrap_or(0),
        "qualityCutoffNotMet": false,
        "mediaInfo": build_arr_media_info(mf),
    })
}

fn build_arr_quality_ref(mf: &media_files::Model) -> Value {
    let tier = mf.quality_tier.as_deref().unwrap_or("Unknown");
    let fname = mf.original_filename.as_deref().unwrap_or(&mf.relative_path);
    let rev = crate::library::parser::parse_release_name(fname).revision;
    json!({
        "quality": {
            "id": canonical_quality_id_pub(tier),
            "name": tier,
            "source": mf.quality_source.as_deref().unwrap_or("unknown"),
            "resolution": mf.resolution.as_deref().and_then(|r| r.trim_end_matches('p').parse::<i32>().ok()).unwrap_or(0),
        },
        "revision": {
            "version": rev.version,
            "real": rev.real,
            "isRepack": rev.is_repack,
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

    let movie_file = primary_file.map(|mf| build_movie_file_json(mf, arr_id, root_path, folder));

    let min_avail = target
        .and_then(|t| t.minimum_availability.as_deref())
        .unwrap_or(&item.minimum_availability);

    let today_str = Utc::now().format("%Y-%m-%d").to_string();
    let is_available = crate::automation::movie_is_available(item, Some(min_avail), &today_str);
    let mut obj = json!({
        "id": arr_id,
        "title": item.title,
        "sortTitle": item.sort_title,
        "titleSlug": title_slug(&item.title, item.year),
        "year": item.year.unwrap_or(0),
        "tmdbId": item.tmdb_id.unwrap_or(0),
        "imdbId": item.imdb_id.as_deref().unwrap_or(""),
        "overview": item.overview.as_deref().unwrap_or(""),
        "status": item.status,
        "runtime": item.runtime_mins.unwrap_or(0),
        "images": build_images_json(item.poster_url.as_deref(), item.backdrop_url.as_deref()),
        "originalLanguage": default_english_language(),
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

    let all_vte = version_target_episodes::Entity::find()
        .all(&state.db)
        .await
        .map_err(|e| AppError::Internal(e.into()))?;
    let mut vte_by_target: HashMap<String, HashMap<String, bool>> = HashMap::new();
    for vte in all_vte {
        vte_by_target
            .entry(vte.version_target_id)
            .or_default()
            .insert(vte.episode_id, vte.monitored);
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
                None,
                arr_id,
            ));
        } else {
            for vt in targets {
                let arr_id = uuid_to_arr_id(&vt.id);
                let rf = rfs.get(&vt.root_folder_id);
                let files = files_by_target.remove(&vt.id).unwrap_or_default();
                let ep_mon = vte_by_target.get(&vt.id);
                out.push(build_series_json(
                    &item,
                    Some(&vt),
                    rf,
                    &item_seasons,
                    &item_eps,
                    &files,
                    ep_mon,
                    arr_id,
                ));
            }
        }
    }

    Ok(out)
}

#[allow(clippy::too_many_arguments)]
fn build_series_json(
    item: &media_items::Model,
    target: Option<&version_targets::Model>,
    rf: Option<&root_folders::Model>,
    item_seasons: &[seasons::Model],
    item_eps: &[episodes::Model],
    files: &[media_files::Model],
    ep_monitored_map: Option<&HashMap<String, bool>>,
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

    let target_monitored = target.map(|t| t.monitored).unwrap_or(false);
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
            let season_monitored = if let Some(mon_map) = ep_monitored_map
                && !s_eps.is_empty()
            {
                let any_tracked = s_eps.iter().any(|e| mon_map.contains_key(&e.id));
                if any_tracked {
                    s_eps
                        .iter()
                        .any(|e| mon_map.get(&e.id).copied().unwrap_or(false))
                } else {
                    target_monitored && s.season_number > 0
                }
            } else {
                target_monitored && s.season_number > 0
            };
            json!({
                "seasonNumber": s.season_number,
                "monitored": season_monitored,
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

    let ended = item.status.eq_ignore_ascii_case("ended");
    json!({
        "id": arr_id,
        "title": item.title,
        "sortTitle": item.sort_title,
        "titleSlug": title_slug(&item.title, item.year),
        "year": item.year.unwrap_or(0),
        "tvdbId": item.tvdb_id.unwrap_or(0),
        "tmdbId": item.tmdb_id.unwrap_or(0),
        "imdbId": item.imdb_id.as_deref().unwrap_or(""),
        "overview": item.overview.as_deref().unwrap_or(""),
        "status": item.status,
        "ended": ended,
        "seriesType": item.series_type,
        "seasonFolder": item.use_season_folders,
        "images": build_images_json(item.poster_url.as_deref(), item.backdrop_url.as_deref()),
        "originalLanguage": default_english_language(),
        "languageProfileId": 1,
        "monitored": target_monitored,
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
            let scene_name = FsPath::new(&mf.relative_path)
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or("")
                .to_string();
            json!({
                "id": uuid_to_arr_id(&mf.id),
                "seriesId": series_arr_id,
                "seasonNumber": sn,
                "relativePath": mf.relative_path,
                "path": full_path,
                "size": mf.size_bytes,
                "dateAdded": mf.discovered_at.to_rfc3339(),
                "sceneName": scene_name,
                "originalFilePath": mf.relative_path,
                "languages": build_file_languages_json(&mf),
                "quality": build_arr_quality_ref(&mf),
                "customFormats": [],
                "customFormatScore": mf.custom_format_score.unwrap_or(0),
                "qualityCutoffNotMet": false,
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
    let scene_name = FsPath::new(&mf.relative_path)
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("")
        .to_string();
    Ok(Json(json!({
        "id": uuid_to_arr_id(&mf.id),
        "seriesId": vt.as_ref().map(|t| uuid_to_arr_id(&t.id)).unwrap_or(0),
        "seasonNumber": sn,
        "relativePath": mf.relative_path,
        "path": full_path,
        "size": mf.size_bytes,
        "dateAdded": mf.discovered_at.to_rfc3339(),
        "sceneName": scene_name,
        "originalFilePath": mf.relative_path,
        "languages": [default_english_language()],
        "quality": build_arr_quality_ref(&mf),
        "customFormats": [],
        "customFormatScore": mf.custom_format_score.unwrap_or(0),
        "qualityCutoffNotMet": false,
        "mediaInfo": build_arr_media_info(&mf),
        "releaseGroup": mf.release_group.as_deref().unwrap_or(""),
    })))
}

// ============================================================================
// GET /moviefile & GET /moviefile/{id} (Radarr / Bazarr / Profilarr)
// ============================================================================

#[derive(Deserialize, Default)]
pub struct MovieFileQuery {
    #[serde(rename = "movieId", default)]
    pub movie_id: Option<i32>,
}

pub async fn list_movie_files(
    State(state): State<Arc<AppState>>,
    ArrAuth(auth): ArrAuth,
    Query(query): Query<MovieFileQuery>,
) -> Result<Json<Value>, AppError> {
    auth.require_permission("library.view")?;

    let movie_items: HashMap<String, media_items::Model> = media_items::Entity::find()
        .filter(media_items::Column::MediaType.eq("movies"))
        .all(&state.db)
        .await
        .map_err(|e| AppError::Internal(e.into()))?
        .into_iter()
        .map(|i| (i.id.clone(), i))
        .collect();
    if movie_items.is_empty() {
        return Ok(Json(Value::Array(Vec::new())));
    }

    let rfs: HashMap<String, String> = root_folders::Entity::find()
        .all(&state.db)
        .await
        .map_err(|e| AppError::Internal(e.into()))?
        .into_iter()
        .map(|r| (r.id, r.path))
        .collect();

    let targets: HashMap<String, version_targets::Model> = version_targets::Entity::find()
        .all(&state.db)
        .await
        .map_err(|e| AppError::Internal(e.into()))?
        .into_iter()
        .filter(|vt| movie_items.contains_key(&vt.media_item_id))
        .map(|vt| (vt.id.clone(), vt))
        .collect();

    let files = media_files::Entity::find()
        .all(&state.db)
        .await
        .map_err(|e| AppError::Internal(e.into()))?;

    let mut out = Vec::new();
    for mf in files {
        let Some(vt) = targets.get(&mf.version_target_id) else {
            continue;
        };
        let movie_arr_id = uuid_to_arr_id(&vt.id);
        if let Some(filter_id) = query.movie_id
            && movie_arr_id != filter_id
            && uuid_to_arr_id(&vt.media_item_id) != filter_id
        {
            continue;
        }
        let root_path = rfs.get(&vt.root_folder_id).map(String::as_str).unwrap_or("");
        out.push(build_movie_file_json(&mf, movie_arr_id, root_path, &vt.folder_path));
    }

    Ok(Json(Value::Array(out)))
}

pub async fn get_movie_file(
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
    let Some(vt) = version_targets::Entity::find_by_id(&mf.version_target_id)
        .one(&state.db)
        .await
        .map_err(|e| AppError::Internal(e.into()))?
    else {
        return Err(AppError::NotFound);
    };
    let root_path = root_folders::Entity::find_by_id(&vt.root_folder_id)
        .one(&state.db)
        .await
        .map_err(|e| AppError::Internal(e.into()))?
        .map(|r| r.path)
        .unwrap_or_default();

    Ok(Json(build_movie_file_json(
        &mf,
        uuid_to_arr_id(&vt.id),
        &root_path,
        &vt.folder_path,
    )))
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

pub async fn queue_details(
    State(state): State<Arc<AppState>>,
    ArrAuth(auth): ArrAuth,
    flavor: ArrFlavor,
) -> Result<Json<Value>, AppError> {
    let Json(paged) = list_queue(
        State(state),
        ArrAuth(auth),
        flavor,
        Query(PagedQuery {
            page: Some(1),
            page_size: Some(250),
        }),
    )
    .await?;
    let records = paged
        .get("records")
        .cloned()
        .unwrap_or_else(|| Value::Array(Vec::new()));
    Ok(Json(records))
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
            let target_arr_id = r.version_target_id.as_deref().map(uuid_to_arr_id);
            let mut rec = json!({
                "id": uuid_to_arr_id(&r.id),
                "title": r.release_title,
                "status": status,
                "trackedDownloadStatus": td_status,
                "trackedDownloadState": td_state,
                "statusMessages": messages,
                "downloadId": r.external_id,
                "size": r.size_bytes.unwrap_or(0),
                "sizeleft": if matches!(r.state.as_str(), "importing" | "relocating") { 0 } else { r.size_bytes.unwrap_or(0) },
                "timeleft": "00:00:00",
                "languages": [default_english_language()],
                "quality": {
                    "quality": {
                        "id": canonical_quality_id_pub(r.quality.as_deref().unwrap_or("Unknown")),
                        "name": r.quality.as_deref().unwrap_or("Unknown"),
                    },
                    "revision": { "version": 1, "real": 0, "isRepack": false }
                },
                "protocol": r.protocol,
                "indexer": r.indexer_name.as_deref().unwrap_or(""),
                "downloadClient": clients.get(&r.client_id).map(String::as_str).unwrap_or(""),
                "added": r.grabbed_at.to_rfc3339(),
            });
            if flavor == ArrFlavor::Radarr {
                if let Some(tid) = target_arr_id {
                    rec["movieId"] = json!(tid);
                }
            } else {
                if let Some(tid) = target_arr_id {
                    rec["seriesId"] = json!(tid);
                }
                let ep_ids = parse_string_vec(&r.episode_ids_json);
                if let Some(eid) = ep_ids.first() {
                    rec["episodeId"] = json!(uuid_to_arr_id(eid));
                }
            }
            rec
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
    let collected =
        crate::health::collect_health_issues(&state.db, &state.secret_key, &state.config)
            .await
            .map_err(AppError::Internal)?;
    let issues: Vec<Value> = collected
        .into_iter()
        .map(|issue| {
            json!({
                "source": issue.source,
                "type": issue.severity,
                "message": issue.message,
                "wikiUrl": "",
            })
        })
        .collect();

    Ok(Json(Value::Array(issues)))
}

// ============================================================================
// GET /history (Bazarr / Dashboards)
// ============================================================================

#[derive(Deserialize, Default)]
pub struct HistoryQuery {
    #[serde(default)]
    pub page: Option<usize>,
    #[serde(rename = "pageSize", default)]
    pub page_size: Option<usize>,
    #[serde(rename = "movieId", default)]
    pub movie_id: Option<i32>,
    #[serde(rename = "seriesId", default)]
    pub series_id: Option<i32>,
    #[serde(rename = "episodeId", default)]
    pub episode_id: Option<i32>,
}

pub async fn list_history(
    State(state): State<Arc<AppState>>,
    ArrAuth(auth): ArrAuth,
    flavor: ArrFlavor,
    Query(query): Query<HistoryQuery>,
) -> Result<Json<Value>, AppError> {
    auth.require_permission("library.view")?;
    let page = query.page.unwrap_or(1).max(1);
    let page_size = query.page_size.unwrap_or(20).clamp(1, 250);

    let all_rows = activity_history::Entity::find()
        .order_by_desc(activity_history::Column::CreatedAt)
        .all(&state.db)
        .await
        .map_err(|e| AppError::Internal(e.into()))?;

    let item_types: HashMap<String, String> = media_items::Entity::find()
        .all(&state.db)
        .await
        .map_err(|e| AppError::Internal(e.into()))?
        .into_iter()
        .map(|i| (i.id, i.media_type))
        .collect();

    let filtered: Vec<activity_history::Model> = all_rows
        .into_iter()
        .filter(|h| {
            if flavor != ArrFlavor::Unified
                && let Some(mid) = h.media_item_id.as_deref()
                && let Some(mt) = item_types.get(mid)
                && !flavor_matches_media_type(flavor, mt)
            {
                return false;
            }
            if let Some(m_filter) = query.movie_id {
                let matches_vt = h
                    .version_target_id
                    .as_deref()
                    .map(|id| uuid_to_arr_id(id) == m_filter)
                    .unwrap_or(false);
                let matches_mi = h
                    .media_item_id
                    .as_deref()
                    .map(|id| uuid_to_arr_id(id) == m_filter)
                    .unwrap_or(false);
                if !matches_vt && !matches_mi {
                    return false;
                }
            }
            if let Some(s_filter) = query.series_id {
                let matches_vt = h
                    .version_target_id
                    .as_deref()
                    .map(|id| uuid_to_arr_id(id) == s_filter)
                    .unwrap_or(false);
                let matches_mi = h
                    .media_item_id
                    .as_deref()
                    .map(|id| uuid_to_arr_id(id) == s_filter)
                    .unwrap_or(false);
                if !matches_vt && !matches_mi {
                    return false;
                }
            }
            if let Some(e_filter) = query.episode_id
                && h.episode_id.as_deref().map(uuid_to_arr_id) != Some(e_filter)
            {
                return false;
            }
            true
        })
        .collect();

    let total = filtered.len();
    let offset = (page - 1).saturating_mul(page_size);
    let records: Vec<Value> = filtered
        .into_iter()
        .skip(offset)
        .take(page_size)
        .map(|h| {
            let arr_event = match h.event_type.as_str() {
                "grabbed" => "grabbed",
                "imported" | "upgraded" => "downloadFolderImported",
                "failed" | "import_failed" => "downloadFailed",
                "deleted" => {
                    if flavor == ArrFlavor::Sonarr {
                        "episodeFileDeleted"
                    } else {
                        "movieFileDeleted"
                    }
                }
                other => other,
            };
            let target_id = h
                .version_target_id
                .as_deref()
                .or(h.media_item_id.as_deref())
                .map(uuid_to_arr_id);
            let mut rec = json!({
                "id": uuid_to_arr_id(&h.id),
                "sourceTitle": h.source_title,
                "eventType": arr_event,
                "date": h.created_at.to_rfc3339(),
                "languages": [default_english_language()],
                "quality": {
                    "quality": {
                        "id": canonical_quality_id_pub(h.quality.as_deref().unwrap_or("Unknown")),
                        "name": h.quality.as_deref().unwrap_or("Unknown"),
                    },
                    "revision": { "version": 1, "real": 0, "isRepack": false }
                },
                "data": {
                    "indexer": h.indexer_name.as_deref().unwrap_or(""),
                    "downloadClient": h.download_client_name.as_deref().unwrap_or(""),
                    "protocol": h.protocol.as_deref().unwrap_or(""),
                }
            });
            if flavor == ArrFlavor::Radarr {
                if let Some(tid) = target_id {
                    rec["movieId"] = json!(tid);
                }
            } else {
                if let Some(tid) = target_id {
                    rec["seriesId"] = json!(tid);
                }
                if let Some(eid) = h.episode_id.as_deref() {
                    rec["episodeId"] = json!(uuid_to_arr_id(eid));
                }
            }
            rec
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

// ============================================================================
// GET /language, /language/{id}, /languageprofile (Profilarr / Recyclarr / Bazarr / Seerr)
// ============================================================================

const ARR_LANGUAGES: &[(i32, &str)] = &[
    (-2, "Original"),
    (-1, "Any"),
    (0, "Unknown"),
    (1, "English"),
    (2, "French"),
    (3, "Spanish"),
    (4, "German"),
    (5, "Italian"),
    (6, "Danish"),
    (7, "Dutch"),
    (8, "Japanese"),
    (9, "Icelandic"),
    (10, "Chinese"),
    (11, "Russian"),
    (12, "Polish"),
    (13, "Vietnamese"),
    (14, "Swedish"),
    (15, "Norwegian"),
    (16, "Finnish"),
    (17, "Turkish"),
    (18, "Portuguese"),
    (19, "Flemish"),
    (20, "Greek"),
    (21, "Korean"),
    (22, "Hungarian"),
    (23, "Hebrew"),
    (24, "Lithuanian"),
    (25, "Czech"),
    (26, "Arabic"),
    (27, "Hindi"),
    (28, "Bulgarian"),
    (29, "Malayalam"),
    (30, "Ukrainian"),
    (31, "Slovak"),
    (32, "Thai"),
    (33, "Portuguese (Brazil)"),
    (34, "Spanish (Latino)"),
    (35, "Romanian"),
];

pub async fn list_languages(ArrAuth(auth): ArrAuth) -> Result<Json<Value>, AppError> {
    auth.require_permission("library.view")?;
    let items: Vec<Value> = ARR_LANGUAGES
        .iter()
        .map(|(id, name)| {
            json!({
                "id": id,
                "name": name,
                "nameLower": name.to_ascii_lowercase(),
            })
        })
        .collect();
    Ok(Json(Value::Array(items)))
}

pub async fn get_language(
    ArrAuth(auth): ArrAuth,
    Path(id): Path<i32>,
) -> Result<Json<Value>, AppError> {
    auth.require_permission("library.view")?;
    let Some((lid, name)) = ARR_LANGUAGES.iter().find(|(lid, _)| *lid == id) else {
        return Err(AppError::NotFound);
    };
    Ok(Json(json!({
        "id": lid,
        "name": name,
        "nameLower": name.to_ascii_lowercase(),
    })))
}

pub async fn list_language_profiles(ArrAuth(auth): ArrAuth) -> Result<Json<Value>, AppError> {
    auth.require_permission("library.view")?;
    Ok(Json(json!([
        {
            "id": 1,
            "name": "English",
            "upgradeAllowed": false,
            "cutoff": { "id": 1, "name": "English" },
            "languages": [
                {
                    "id": 1,
                    "language": { "id": 1, "name": "English" },
                    "allowed": true
                }
            ]
        }
    ])))
}

// ============================================================================
// GET /diskspace (Homepage / Homarr / Organizr)
// ============================================================================

pub async fn get_diskspace(
    State(state): State<Arc<AppState>>,
    ArrAuth(auth): ArrAuth,
) -> Result<Json<Value>, AppError> {
    auth.require_permission("library.view")?;
    let folders = root_folders::Entity::find()
        .order_by_asc(root_folders::Column::Path)
        .all(&state.db)
        .await
        .map_err(|e| AppError::Internal(e.into()))?;

    let mut seen_paths = BTreeSet::new();
    let mut out = Vec::new();
    for rf in folders {
        if !seen_paths.insert(rf.path.clone()) {
            continue;
        }
        let path_clone = rf.path.clone();
        let status = tokio::task::spawn_blocking(move || inspect_path(&path_clone))
            .await
            .map_err(|e| AppError::Internal(anyhow::anyhow!("Disk space check failed: {e}")))?;
        out.push(json!({
            "id": uuid_to_arr_id(&rf.id),
            "path": rf.path,
            "label": rf.path,
            "freeSpace": status.free_bytes.unwrap_or(0),
            "totalSpace": status.total_bytes.unwrap_or(0),
        }));
    }

    Ok(Json(Value::Array(out)))
}

// ============================================================================
// GET /wanted/missing & GET /wanted/cutoff (Homepage / Homarr / Huntarr)
// ============================================================================

pub async fn list_wanted_missing(
    State(state): State<Arc<AppState>>,
    ArrAuth(auth): ArrAuth,
    flavor: ArrFlavor,
    Query(query): Query<PagedQuery>,
) -> Result<Json<Value>, AppError> {
    auth.require_permission("library.view")?;
    let page = query.page.unwrap_or(1).max(1);
    let page_size = query.page_size.unwrap_or(10).clamp(1, 250);
    let offset = (page - 1).saturating_mul(page_size);

    let records: Vec<Value> = if flavor == ArrFlavor::Radarr {
        load_arr_movies(&state, None)
            .await?
            .into_iter()
            .filter(|m| {
                m.get("monitored").and_then(Value::as_bool).unwrap_or(false)
                    && !m.get("hasFile").and_then(Value::as_bool).unwrap_or(false)
            })
            .collect()
    } else {
        let all_files = media_files::Entity::find()
            .all(&state.db)
            .await
            .map_err(|e| AppError::Internal(e.into()))?;
        let ep_has_file: BTreeSet<String> = all_files
            .into_iter()
            .filter_map(|f| f.episode_id)
            .collect();

        let tv_items: HashMap<String, media_items::Model> = media_items::Entity::find()
            .filter(media_items::Column::MediaType.is_in(["tv", "anime"]))
            .all(&state.db)
            .await
            .map_err(|e| AppError::Internal(e.into()))?
            .into_iter()
            .map(|i| (i.id.clone(), i))
            .collect();

        let targets_by_item: HashMap<String, version_targets::Model> = version_targets::Entity::find()
            .all(&state.db)
            .await
            .map_err(|e| AppError::Internal(e.into()))?
            .into_iter()
            .filter(|vt| vt.monitored && tv_items.contains_key(&vt.media_item_id))
            .map(|vt| (vt.media_item_id.clone(), vt))
            .collect();

        let eps = episodes::Entity::find()
            .order_by_desc(episodes::Column::AirDate)
            .all(&state.db)
            .await
            .map_err(|e| AppError::Internal(e.into()))?;

        let today = Utc::now().format("%Y-%m-%d").to_string();
        eps.into_iter()
            .filter(|ep| {
                if ep.season_number <= 0 || ep_has_file.contains(&ep.id) {
                    return false;
                }
                if !targets_by_item.contains_key(&ep.media_item_id) {
                    return false;
                }
                ep.air_date
                    .as_deref()
                    .map(|d| d <= today.as_str())
                    .unwrap_or(false)
            })
            .map(|ep| {
                let series_arr_id = targets_by_item
                    .get(&ep.media_item_id)
                    .map(|vt| uuid_to_arr_id(&vt.id))
                    .unwrap_or_else(|| uuid_to_arr_id(&ep.media_item_id));
                json!({
                    "id": uuid_to_arr_id(&ep.id),
                    "seriesId": series_arr_id,
                    "seasonNumber": ep.season_number,
                    "episodeNumber": ep.episode_number,
                    "title": ep.title.unwrap_or_default(),
                    "airDate": ep.air_date,
                    "airDateUtc": ep.air_timestamp.map(|t| t.to_rfc3339()),
                    "overview": ep.overview.unwrap_or_default(),
                    "hasFile": false,
                    "monitored": true,
                })
            })
            .collect()
    };

    let total = records.len();
    let page_records: Vec<Value> = records.into_iter().skip(offset).take(page_size).collect();
    Ok(Json(json!({
        "page": page,
        "pageSize": page_size,
        "sortKey": if flavor == ArrFlavor::Radarr { "title" } else { "airDateUtc" },
        "sortDirection": "descending",
        "totalRecords": total,
        "records": page_records,
    })))
}

pub async fn list_wanted_cutoff(
    State(state): State<Arc<AppState>>,
    ArrAuth(auth): ArrAuth,
    flavor: ArrFlavor,
    Query(query): Query<PagedQuery>,
) -> Result<Json<Value>, AppError> {
    auth.require_permission("library.view")?;
    let page = query.page.unwrap_or(1).max(1);
    let page_size = query.page_size.unwrap_or(10).clamp(1, 250);
    let offset = (page - 1) * page_size;

    let global_limits = crate::quality::load_global_size_limits(&state.db, &state.secret_key)
        .await
        .unwrap_or_else(|_| crate::quality::preset_size_limits("trash"));
    let simple_map =
        crate::quality::simple::load_simple_profile_configs(&state.db, &state.secret_key)
            .await
            .unwrap_or_default();
    let bad_groups = crate::quality::simple::load_bad_groups_feed(&state.db, &state.secret_key)
        .await
        .unwrap_or_default();
    let formats: Vec<crate::quality::CustomFormat> =
        crate::db::entities::custom_formats::Entity::find()
            .all(&state.db)
            .await
            .map_err(|e| AppError::Internal(e.into()))?
            .into_iter()
            .map(crate::quality::CustomFormat::from_model)
            .collect();
    let profiles_map: HashMap<String, crate::quality::QualityProfile> =
        crate::db::entities::quality_profiles::Entity::find()
            .all(&state.db)
            .await
            .map_err(|e| AppError::Internal(e.into()))?
            .into_iter()
            .map(|m| {
                let id = m.id.clone();
                let mut p = crate::quality::QualityProfile::from_model(m)
                    .with_global_size_limits(&global_limits);
                let sc = simple_map.get(&p.id).cloned().unwrap_or_else(|| {
                    crate::quality::simple::SimpleProfileConfig::for_profile(
                        &p.source,
                        !p.format_scores.is_empty(),
                    )
                });
                p.simple_config = Some(sc);
                (id, p)
            })
            .collect();

    let items: HashMap<String, media_items::Model> = media_items::Entity::find()
        .all(&state.db)
        .await
        .map_err(|e| AppError::Internal(e.into()))?
        .into_iter()
        .map(|i| (i.id.clone(), i))
        .collect();
    let targets = version_targets::Entity::find()
        .filter(version_targets::Column::Monitored.eq(true))
        .all(&state.db)
        .await
        .map_err(|e| AppError::Internal(e.into()))?;
    let all_files = media_files::Entity::find()
        .all(&state.db)
        .await
        .map_err(|e| AppError::Internal(e.into()))?;

    let mut files_by_target: HashMap<String, Vec<media_files::Model>> = HashMap::new();
    for f in all_files {
        files_by_target
            .entry(f.version_target_id.clone())
            .or_default()
            .push(f);
    }

    let records: Vec<Value> = if flavor == ArrFlavor::Radarr {
        let mut out = Vec::new();
        for vt in targets {
            let Some(item) = items.get(&vt.media_item_id) else {
                continue;
            };
            if !item.media_type.eq_ignore_ascii_case("movies") {
                continue;
            }
            let Some(files) = files_by_target.get(&vt.id).filter(|f| !f.is_empty()) else {
                continue;
            };
            let prof = vt
                .quality_profile_id
                .as_deref()
                .and_then(|pid| profiles_map.get(pid));
            if !crate::library::lifecycle::compute_target_cutoff_met_with_formats(
                prof,
                files,
                &formats,
                &bad_groups.groups,
                item.original_language.as_deref(),
                item.runtime_mins,
            ) {
                out.push(json!({
                    "id": uuid_to_arr_id(&vt.id),
                    "title": item.title,
                    "year": item.year.unwrap_or(0),
                    "tmdbId": item.tmdb_id.unwrap_or(0),
                    "imdbId": item.imdb_id.clone().unwrap_or_default(),
                    "monitored": vt.monitored,
                    "hasFile": true,
                    "qualityProfileId": vt.quality_profile_id.as_deref().map(uuid_to_arr_id).unwrap_or(0),
                }));
            }
        }
        out
    } else {
        let eps = episodes::Entity::find()
            .all(&state.db)
            .await
            .map_err(|e| AppError::Internal(e.into()))?;
        let ep_map: HashMap<String, episodes::Model> =
            eps.into_iter().map(|e| (e.id.clone(), e)).collect();
        let mut out = Vec::new();
        for vt in targets {
            let Some(item) = items.get(&vt.media_item_id) else {
                continue;
            };
            if item.media_type.eq_ignore_ascii_case("movies") {
                continue;
            }
            let Some(files) = files_by_target.get(&vt.id) else {
                continue;
            };
            let prof = vt
                .quality_profile_id
                .as_deref()
                .and_then(|pid| profiles_map.get(pid));
            let series_arr_id = uuid_to_arr_id(&vt.id);
            for f in files {
                let Some(ep_id) = f.episode_id.as_deref() else {
                    continue;
                };
                let Some(ep) = ep_map.get(ep_id) else {
                    continue;
                };
                if !crate::library::lifecycle::compute_target_cutoff_met_with_formats(
                    prof,
                    std::slice::from_ref(f),
                    &formats,
                    &bad_groups.groups,
                    item.original_language.as_deref(),
                    ep.runtime_mins.or(item.runtime_mins),
                ) {
                    out.push(json!({
                        "id": uuid_to_arr_id(&ep.id),
                        "seriesId": series_arr_id,
                        "episodeFileId": uuid_to_arr_id(&f.id),
                        "seasonNumber": ep.season_number,
                        "episodeNumber": ep.episode_number,
                        "title": ep.title.clone().unwrap_or_default(),
                        "airDate": ep.air_date,
                        "airDateUtc": ep.air_timestamp.map(|t| t.to_rfc3339()),
                        "hasFile": true,
                        "monitored": true,
                    }));
                }
            }
        }
        out
    };

    let total = records.len();
    let page_records: Vec<Value> = records.into_iter().skip(offset).take(page_size).collect();
    Ok(Json(json!({
        "page": page,
        "pageSize": page_size,
        "sortKey": if flavor == ArrFlavor::Radarr { "title" } else { "airDateUtc" },
        "sortDirection": "descending",
        "totalRecords": total,
        "records": page_records,
    })))
}

// ============================================================================
// GET /parse (Profilarr / Recyclarr release parser)
// ============================================================================

#[derive(Deserialize, Default)]
pub struct ParseQuery {
    #[serde(default)]
    pub title: Option<String>,
    #[serde(default)]
    pub path: Option<String>,
}

pub async fn parse_release(
    State(state): State<Arc<AppState>>,
    ArrAuth(auth): ArrAuth,
    Query(query): Query<ParseQuery>,
) -> Result<Json<Value>, AppError> {
    auth.require_permission("library.view")?;
    let raw = query.title.or(query.path).unwrap_or_default();
    let parsed = crate::library::parser::parse_release_name(&raw);
    let tier = crate::library::lifecycle::derive_quality_tier(
        parsed.resolution.as_deref(),
        parsed.quality_source.as_deref(),
    )
    .unwrap_or_else(|| "Unknown".to_string());
    let full_season =
        parsed.season.is_some() && parsed.episodes.is_empty() && parsed.episode.is_none();

    let langs_json: Vec<Value> = if parsed.languages.is_empty() {
        vec![default_english_language()]
    } else {
        parsed
            .languages
            .iter()
            .map(|l| arr_language_from_code_or_name(l))
            .collect()
    };

    let all_cfs: Vec<crate::quality::CustomFormat> =
        crate::db::entities::custom_formats::Entity::find()
            .all(&state.db)
            .await
            .map_err(|e| AppError::Internal(e.into()))?
            .into_iter()
            .map(crate::quality::CustomFormat::from_model)
            .collect();
    let matched_cfs: Vec<Value> = all_cfs
        .iter()
        .filter(|cf| crate::quality::scorer::matches_custom_format(&raw, &parsed, cf))
        .map(|cf| {
            json!({
                "id": uuid_to_arr_id(&cf.id),
                "name": cf.name,
            })
        })
        .collect();

    Ok(Json(json!({
        "id": 0,
        "title": raw,
        "parsedMovieInfo": {
            "releaseTitle": raw,
            "movieTitle": parsed.title,
            "year": parsed.year.unwrap_or(0),
            "releaseGroup": parsed.release_group.as_deref().unwrap_or(""),
            "edition": parsed.edition.as_deref().unwrap_or(""),
            "languages": langs_json,
            "quality": {
                "quality": {
                    "id": canonical_quality_id_pub(&tier),
                    "name": tier,
                    "source": parsed.quality_source.as_deref().unwrap_or("unknown"),
                    "resolution": parsed.resolution.as_deref().and_then(|r| r.trim_end_matches('p').parse::<i32>().ok()).unwrap_or(0),
                },
                "revision": {
                    "version": parsed.revision.version,
                    "real": parsed.revision.real,
                    "isRepack": parsed.revision.is_repack
                }
            }
        },
        "parsedEpisodeInfo": {
            "releaseTitle": raw,
            "seriesTitle": parsed.title,
            "seasonNumber": parsed.season.unwrap_or(0),
            "episodeNumbers": parsed.episodes,
            "fullSeason": full_season,
            "airDate": parsed.air_date,
            "releaseGroup": parsed.release_group.as_deref().unwrap_or(""),
            "languages": langs_json,
            "quality": {
                "quality": {
                    "id": canonical_quality_id_pub(&tier),
                    "name": tier,
                    "source": parsed.quality_source.as_deref().unwrap_or("unknown"),
                    "resolution": parsed.resolution.as_deref().and_then(|r| r.trim_end_matches('p').parse::<i32>().ok()).unwrap_or(0),
                },
                "revision": {
                    "version": parsed.revision.version,
                    "real": parsed.revision.real,
                    "isRepack": parsed.revision.is_repack
                }
            }
        },
        "languages": langs_json,
        "customFormats": matched_cfs,
        "customFormatScore": 0,
    })))
}

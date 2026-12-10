use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::path::Path as FsPath;
use std::sync::Arc;

use axum::{
    Json, Router,
    extract::{Path, Query, State},
    http::StatusCode,
    routing::{get, patch},
};
use chrono::Utc;
use sea_orm::{
    ActiveModelTrait, ColumnTrait, EntityTrait, QueryFilter, QueryOrder, QuerySelect, Set,
    TransactionTrait,
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use utoipa::{IntoParams, ToSchema};

use crate::{
    auth::extractor::AuthUser,
    db::{
        entities::{
            download_clients, episodes, indexers, libraries, media_files,
            media_items, quality_profiles, root_folders, version_target_episodes, version_targets,
        },
        settings_store::set_setting,
    },
    error::{AppError, ErrorEnvelope},
    library::lifecycle::{ensure_cutoff_met_populated, parse_tags_json},
    routes::{
        AppState,
        arr_v3_write::{SETTING_ARR_CUSTOM_TAGS, load_custom_arr_tags},
    },
};

// ============================================================================
// Shared Pagination Envelope
// ============================================================================

#[derive(Debug, Serialize, ToSchema)]
pub struct PaginationMeta {
    pub total: usize,
    pub page: usize,
    pub page_size: usize,
    pub has_more: bool,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct PaginatedResponse<T: ToSchema> {
    pub data: Vec<T>,
    pub meta: PaginationMeta,
}

fn paginate_vec<T: ToSchema>(
    items: Vec<T>,
    page: Option<usize>,
    page_size: Option<usize>,
) -> PaginatedResponse<T> {
    let total = items.len();
    let page = page.unwrap_or(1).max(1);
    let page_size = page_size.unwrap_or(50).clamp(1, 200);
    let start = (page - 1).saturating_mul(page_size);
    let data = if start >= total {
        Vec::new()
    } else {
        items.into_iter().skip(start).take(page_size).collect()
    };
    let has_more = start.saturating_add(page_size) < total;
    PaginatedResponse {
        data,
        meta: PaginationMeta {
            total,
            page,
            page_size,
            has_more,
        },
    }
}

// ============================================================================
// Routers
// ============================================================================

/// Extra native endpoints mounted under `/api/v1/library`.
pub fn library_extras_router() -> Router<Arc<AppState>> {
    Router::new()
        .route("/lookup", get(lookup_media))
        .route("/files", get(list_library_files))
        .route("/items/{id}/episodes", get(list_item_episodes))
        .route("/episodes/monitoring", patch(bulk_update_episode_monitoring))
}

/// Native wanted endpoints mounted under `/api/v1/wanted`.
pub fn wanted_router() -> Router<Arc<AppState>> {
    Router::new()
        .route("/missing", get(list_wanted_missing))
        .route("/cutoff", get(list_wanted_cutoff))
}

/// First-class tag registry mounted under `/api/v1/tags`.
pub fn tags_router() -> Router<Arc<AppState>> {
    Router::new()
        .route("/", get(list_tags).post(create_tag))
        .route("/{tag}", patch(rename_tag).delete(delete_tag))
}

// ============================================================================
// GET /api/v1/library/lookup
// ============================================================================

#[derive(Debug, Deserialize, IntoParams)]
pub struct LookupMediaQuery {
    pub tmdb_id: Option<i32>,
    pub tvdb_id: Option<i32>,
    pub imdb_id: Option<String>,
    pub q: Option<String>,
    pub media_type: Option<String>,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct LookupMediaItem {
    pub in_library: bool,
    pub media_item_id: Option<String>,
    pub media_type: String,
    pub title: String,
    pub year: Option<i32>,
    pub tmdb_id: Option<i32>,
    pub tvdb_id: Option<i32>,
    pub imdb_id: Option<String>,
    pub overview: Option<String>,
    pub poster_url: Option<String>,
    pub monitored: bool,
    pub has_file: bool,
    pub version_target_ids: Vec<String>,
}

/// Unified external-ID and title lookup across the local library (and TMDB when configured).
#[utoipa::path(
    get,
    path = "/api/v1/library/lookup",
    tag = "Library",
    params(LookupMediaQuery),
    security(("BearerAuth" = []), ("ApiKeyAuth" = [])),
    responses(
        (status = 200, description = "Matching local and/or TMDB media items", body = [LookupMediaItem]),
        (status = 400, description = "Missing lookup criteria", body = ErrorEnvelope),
        (status = 401, description = "Unauthorized", body = ErrorEnvelope)
    )
)]
pub async fn lookup_media(
    State(state): State<Arc<AppState>>,
    auth: AuthUser,
    Query(query): Query<LookupMediaQuery>,
) -> Result<Json<Vec<LookupMediaItem>>, AppError> {
    auth.require_permission("library.view")?;

    let imdb = query
        .imdb_id
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty());
    let q = query
        .q
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty());

    if query.tmdb_id.is_none() && query.tvdb_id.is_none() && imdb.is_none() && q.is_none() {
        return Err(AppError::validation(
            "Provide at least one lookup parameter (tmdb_id, tvdb_id, imdb_id, or q)",
            json!({
                "fields": {
                    "query": "one of tmdb_id, tvdb_id, imdb_id, or q is required"
                }
            }),
        ));
    }

    let mut db_q = media_items::Entity::find().order_by_asc(media_items::Column::SortTitle);
    if let Some(mt) = query
        .media_type
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        db_q = db_q.filter(media_items::Column::MediaType.eq(mt));
    }
    if let Some(tmdb_id) = query.tmdb_id {
        db_q = db_q.filter(media_items::Column::TmdbId.eq(tmdb_id));
    }
    if let Some(tvdb_id) = query.tvdb_id {
        db_q = db_q.filter(media_items::Column::TvdbId.eq(tvdb_id));
    }
    if let Some(imdb_id) = imdb {
        db_q = db_q.filter(media_items::Column::ImdbId.eq(imdb_id));
    }

    let mut local_items = db_q
        .all(&state.db)
        .await
        .map_err(|e| AppError::Internal(e.into()))?;

    if let Some(search) = q {
        let needle = search.to_ascii_lowercase();
        local_items.retain(|item| item.title.to_ascii_lowercase().contains(&needle));
    }

    let item_ids: Vec<String> = local_items.iter().map(|i| i.id.clone()).collect();
    let targets = if item_ids.is_empty() {
        Vec::new()
    } else {
        version_targets::Entity::find()
            .filter(version_targets::Column::MediaItemId.is_in(item_ids))
            .all(&state.db)
            .await
            .map_err(|e| AppError::Internal(e.into()))?
    };
    let target_ids: Vec<String> = targets.iter().map(|t| t.id.clone()).collect();
    let files = if target_ids.is_empty() {
        Vec::new()
    } else {
        media_files::Entity::find()
            .filter(media_files::Column::VersionTargetId.is_in(target_ids))
            .all(&state.db)
            .await
            .map_err(|e| AppError::Internal(e.into()))?
    };
    let targets_with_files: HashSet<&str> = files
        .iter()
        .map(|f| f.version_target_id.as_str())
        .collect();

    let mut targets_by_item: HashMap<&str, Vec<&version_targets::Model>> = HashMap::new();
    for t in &targets {
        targets_by_item
            .entry(t.media_item_id.as_str())
            .or_default()
            .push(t);
    }

    let mut results: Vec<LookupMediaItem> = Vec::with_capacity(local_items.len());
    for item in local_items {
        let item_targets = targets_by_item
            .get(item.id.as_str())
            .cloned()
            .unwrap_or_default();
        let monitored = item_targets.iter().any(|t| t.monitored);
        let has_file = item_targets
            .iter()
            .any(|t| targets_with_files.contains(t.id.as_str()));
        let version_target_ids = item_targets.iter().map(|t| t.id.clone()).collect();

        results.push(LookupMediaItem {
            in_library: true,
            media_item_id: Some(item.id),
            media_type: item.media_type,
            title: item.title,
            year: item.year,
            tmdb_id: item.tmdb_id,
            tvdb_id: item.tvdb_id,
            imdb_id: item.imdb_id,
            overview: item.overview,
            poster_url: item.poster_url,
            monitored,
            has_file,
            version_target_ids,
        });
    }

    Ok(Json(results))
}

// ============================================================================
// GET /api/v1/library/files
// ============================================================================

#[derive(Debug, Deserialize, IntoParams)]
pub struct LibraryFilesQuery {
    pub library_id: Option<String>,
    pub media_item_id: Option<String>,
    pub media_type: Option<String>,
    pub page: Option<usize>,
    pub page_size: Option<usize>,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct NativeMediaFileView {
    pub id: String,
    pub media_item_id: String,
    pub library_id: String,
    pub version_target_id: String,
    pub media_type: String,
    pub title: String,
    pub year: Option<i32>,
    pub tmdb_id: Option<i32>,
    pub tvdb_id: Option<i32>,
    pub imdb_id: Option<String>,
    pub episode_id: Option<String>,
    pub season_number: Option<i32>,
    pub episode_number: Option<i32>,
    pub path: String,
    pub relative_path: String,
    pub size_bytes: i64,
    pub resolution: Option<String>,
    pub video_codec: Option<String>,
    pub hdr_format: Option<String>,
    pub audio_codec: Option<String>,
    pub audio_channels: Option<String>,
    pub audio_languages: Vec<String>,
    pub subtitle_languages: Vec<String>,
    pub quality_tier: Option<String>,
    pub release_group: Option<String>,
    pub discovered_at: String,
}

fn join_abs_path(root_path: &str, relative: &str) -> String {
    let rel = relative.trim();
    if rel.is_empty() {
        return root_path.to_string();
    }
    FsPath::new(root_path)
        .join(rel)
        .to_string_lossy()
        .replace('\\', "/")
}

fn extract_media_info_lang_list(raw: Option<&str>, key: &str) -> Vec<String> {
    raw.and_then(|s| serde_json::from_str::<Value>(s).ok())
        .and_then(|v| v.get(key).and_then(Value::as_array).cloned())
        .map(|arr| {
            arr.into_iter()
                .filter_map(|v| v.as_str().map(str::to_string))
                .collect()
        })
        .unwrap_or_default()
}

/// Paginated list of media files with absolute paths and track metadata (ideal for subtitle managers like Bazarr).
#[utoipa::path(
    get,
    path = "/api/v1/library/files",
    tag = "Library",
    params(LibraryFilesQuery),
    security(("BearerAuth" = []), ("ApiKeyAuth" = [])),
    responses(
        (status = 200, description = "Paginated media files", body = PaginatedResponse<NativeMediaFileView>),
        (status = 401, description = "Unauthorized", body = ErrorEnvelope)
    )
)]
pub async fn list_library_files(
    State(state): State<Arc<AppState>>,
    auth: AuthUser,
    Query(query): Query<LibraryFilesQuery>,
) -> Result<Json<PaginatedResponse<NativeMediaFileView>>, AppError> {
    auth.require_permission("library.view")?;

    let mut target_q = version_targets::Entity::find();
    if let Some(lib_id) = query
        .library_id
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        target_q = target_q.filter(version_targets::Column::LibraryId.eq(lib_id));
    }
    if let Some(item_id) = query
        .media_item_id
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        target_q = target_q.filter(version_targets::Column::MediaItemId.eq(item_id));
    }

    let targets = target_q
        .all(&state.db)
        .await
        .map_err(|e| AppError::Internal(e.into()))?;
    if targets.is_empty() {
        return Ok(Json(paginate_vec(Vec::new(), query.page, query.page_size)));
    }

    let target_map: HashMap<String, version_targets::Model> =
        targets.into_iter().map(|t| (t.id.clone(), t)).collect();

    let items: HashMap<String, media_items::Model> = media_items::Entity::find()
        .all(&state.db)
        .await
        .map_err(|e| AppError::Internal(e.into()))?
        .into_iter()
        .map(|i| (i.id.clone(), i))
        .collect();
    let roots: HashMap<String, String> = root_folders::Entity::find()
        .all(&state.db)
        .await
        .map_err(|e| AppError::Internal(e.into()))?
        .into_iter()
        .map(|r| (r.id, r.path))
        .collect();
    let eps: HashMap<String, (i32, i32)> = episodes::Entity::find()
        .all(&state.db)
        .await
        .map_err(|e| AppError::Internal(e.into()))?
        .into_iter()
        .map(|e| (e.id, (e.season_number, e.episode_number)))
        .collect();

    let all_files = media_files::Entity::find()
        .order_by_desc(media_files::Column::DiscoveredAt)
        .all(&state.db)
        .await
        .map_err(|e| AppError::Internal(e.into()))?;

    let mt_filter = query
        .media_type
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty());

    let mut out = Vec::new();
    for mf in all_files {
        let Some(vt) = target_map.get(&mf.version_target_id) else {
            continue;
        };
        let Some(item) = items.get(&vt.media_item_id) else {
            continue;
        };
        if let Some(mt) = mt_filter
            && !item.media_type.eq_ignore_ascii_case(mt)
        {
            continue;
        }
        let root_path = roots
            .get(&vt.root_folder_id)
            .map(String::as_str)
            .unwrap_or("");
        let (season_number, episode_number) = mf
            .episode_id
            .as_deref()
            .and_then(|eid| eps.get(eid).copied())
            .map(|(s, e)| (Some(s), Some(e)))
            .unwrap_or((None, None));

        let audio_languages =
            extract_media_info_lang_list(mf.media_info_json.as_deref(), "audio_languages");
        let subtitle_languages =
            extract_media_info_lang_list(mf.media_info_json.as_deref(), "subtitle_languages");

        out.push(NativeMediaFileView {
            id: mf.id,
            media_item_id: item.id.clone(),
            library_id: vt.library_id.clone(),
            version_target_id: vt.id.clone(),
            media_type: item.media_type.clone(),
            title: item.title.clone(),
            year: item.year,
            tmdb_id: item.tmdb_id,
            tvdb_id: item.tvdb_id,
            imdb_id: item.imdb_id.clone(),
            episode_id: mf.episode_id,
            season_number,
            episode_number,
            path: join_abs_path(root_path, &mf.relative_path),
            relative_path: mf.relative_path,
            size_bytes: mf.size_bytes,
            resolution: mf.resolution,
            video_codec: mf.video_codec,
            hdr_format: mf.hdr_format,
            audio_codec: mf.audio_codec,
            audio_channels: mf.audio_channels,
            audio_languages,
            subtitle_languages,
            quality_tier: mf.quality_tier,
            release_group: mf.release_group,
            discovered_at: mf.discovered_at.to_rfc3339(),
        });
    }

    Ok(Json(paginate_vec(out, query.page, query.page_size)))
}

// ============================================================================
// GET /api/v1/library/items/{id}/episodes & PATCH /api/v1/library/episodes/monitoring
// ============================================================================

#[derive(Debug, Serialize, ToSchema)]
pub struct NativeEpisodeView {
    pub id: String,
    pub media_item_id: String,
    pub season_number: i32,
    pub episode_number: i32,
    pub title: Option<String>,
    pub air_date: Option<String>,
    pub monitored: bool,
    pub has_file: bool,
    pub file_ids: Vec<String>,
}

/// List episodes for a TV/Anime media item with monitoring and file presence status.
#[utoipa::path(
    get,
    path = "/api/v1/library/items/{id}/episodes",
    tag = "Library",
    params(("id" = String, Path, description = "Media item UUID")),
    security(("BearerAuth" = []), ("ApiKeyAuth" = [])),
    responses(
        (status = 200, description = "Ordered episode list", body = [NativeEpisodeView]),
        (status = 404, description = "Media item not found", body = ErrorEnvelope)
    )
)]
pub async fn list_item_episodes(
    State(state): State<Arc<AppState>>,
    auth: AuthUser,
    Path(id): Path<String>,
) -> Result<Json<Vec<NativeEpisodeView>>, AppError> {
    auth.require_permission("library.view")?;
    let Some(item) = media_items::Entity::find_by_id(&id)
        .one(&state.db)
        .await
        .map_err(|e| AppError::Internal(e.into()))?
    else {
        return Err(AppError::NotFound);
    };

    let ep_rows = episodes::Entity::find()
        .filter(episodes::Column::MediaItemId.eq(&item.id))
        .order_by_asc(episodes::Column::SeasonNumber)
        .order_by_asc(episodes::Column::EpisodeNumber)
        .all(&state.db)
        .await
        .map_err(|e| AppError::Internal(e.into()))?;

    let targets = version_targets::Entity::find()
        .filter(version_targets::Column::MediaItemId.eq(&item.id))
        .all(&state.db)
        .await
        .map_err(|e| AppError::Internal(e.into()))?;
    let target_ids: Vec<String> = targets.iter().map(|t| t.id.clone()).collect();

    let vte_rows = if target_ids.is_empty() {
        Vec::new()
    } else {
        version_target_episodes::Entity::find()
            .filter(version_target_episodes::Column::VersionTargetId.is_in(target_ids.clone()))
            .all(&state.db)
            .await
            .map_err(|e| AppError::Internal(e.into()))?
    };
    let vte_map: HashMap<(&str, &str), bool> = vte_rows
        .iter()
        .map(|row| {
            (
                (row.version_target_id.as_str(), row.episode_id.as_str()),
                row.monitored,
            )
        })
        .collect();

    let file_rows = if target_ids.is_empty() {
        Vec::new()
    } else {
        media_files::Entity::find()
            .filter(media_files::Column::VersionTargetId.is_in(target_ids))
            .all(&state.db)
            .await
            .map_err(|e| AppError::Internal(e.into()))?
    };
    let mut files_by_ep: HashMap<String, Vec<String>> = HashMap::new();
    for mf in file_rows {
        if let Some(eid) = mf.episode_id {
            files_by_ep.entry(eid).or_default().push(mf.id);
        }
    }

    let out = ep_rows
        .into_iter()
        .map(|ep| {
            let file_ids = files_by_ep.remove(&ep.id).unwrap_or_default();
            let has_file = !file_ids.is_empty();
            let monitored = targets.iter().any(|vt| {
                vt.monitored
                    && vte_map
                        .get(&(vt.id.as_str(), ep.id.as_str()))
                        .copied()
                        .unwrap_or(ep.season_number > 0)
            });
            NativeEpisodeView {
                id: ep.id,
                media_item_id: ep.media_item_id,
                season_number: ep.season_number,
                episode_number: ep.episode_number,
                title: ep.title,
                air_date: ep.air_date,
                monitored,
                has_file,
                file_ids,
            }
        })
        .collect();

    Ok(Json(out))
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct BulkEpisodeMonitoringRequest {
    pub episode_ids: Vec<String>,
    pub version_target_id: Option<String>,
    pub monitored: bool,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct BulkEpisodeMonitoringResponse {
    pub updated: usize,
}

/// Bulk monitor or unmonitor episodes across one or all version targets.
#[utoipa::path(
    patch,
    path = "/api/v1/library/episodes/monitoring",
    tag = "Library",
    request_body = BulkEpisodeMonitoringRequest,
    security(("BearerAuth" = []), ("ApiKeyAuth" = [])),
    responses(
        (status = 200, description = "Monitoring flags updated", body = BulkEpisodeMonitoringResponse),
        (status = 400, description = "Validation error", body = ErrorEnvelope),
        (status = 403, description = "Forbidden", body = ErrorEnvelope)
    )
)]
pub async fn bulk_update_episode_monitoring(
    State(state): State<Arc<AppState>>,
    auth: AuthUser,
    Json(body): Json<BulkEpisodeMonitoringRequest>,
) -> Result<Json<BulkEpisodeMonitoringResponse>, AppError> {
    auth.require_permission("library.manage")?;
    if body.episode_ids.is_empty() {
        return Err(AppError::validation(
            "episode_ids must not be empty",
            json!({ "fields": { "episode_ids": "provide at least one episode UUID" } }),
        ));
    }
    if body.episode_ids.len() > 500 {
        return Err(AppError::validation(
            "episode_ids exceeds maximum batch size of 500",
            json!({ "fields": { "episode_ids": "maximum 500 episode IDs per request" } }),
        ));
    }

    let ep_rows = episodes::Entity::find()
        .filter(episodes::Column::Id.is_in(body.episode_ids.clone()))
        .all(&state.db)
        .await
        .map_err(|e| AppError::Internal(e.into()))?;
    if ep_rows.is_empty() {
        return Ok(Json(BulkEpisodeMonitoringResponse { updated: 0 }));
    }

    let item_ids: Vec<String> = ep_rows
        .iter()
        .map(|e| e.media_item_id.clone())
        .collect::<HashSet<_>>()
        .into_iter()
        .collect();

    let mut target_q = version_targets::Entity::find()
        .filter(version_targets::Column::MediaItemId.is_in(item_ids));
    if let Some(vt_id) = body
        .version_target_id
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        target_q = target_q.filter(version_targets::Column::Id.eq(vt_id));
    }
    let targets = target_q
        .all(&state.db)
        .await
        .map_err(|e| AppError::Internal(e.into()))?;
    let target_ids: Vec<String> = targets.iter().map(|t| t.id.clone()).collect();
    if target_ids.is_empty() {
        return Ok(Json(BulkEpisodeMonitoringResponse { updated: 0 }));
    }

    let existing: HashMap<(String, String), version_target_episodes::Model> =
        version_target_episodes::Entity::find()
            .filter(version_target_episodes::Column::VersionTargetId.is_in(target_ids))
            .all(&state.db)
            .await
            .map_err(|e| AppError::Internal(e.into()))?
            .into_iter()
            .map(|r| ((r.version_target_id.clone(), r.episode_id.clone()), r))
            .collect();

    let txn = state
        .db
        .begin()
        .await
        .map_err(|e| AppError::Internal(e.into()))?;
    let mut updated = 0usize;
    let mut newly_monitored_by_target: HashMap<String, HashSet<String>> = HashMap::new();
    for ep in &ep_rows {
        for vt in targets.iter().filter(|t| t.media_item_id == ep.media_item_id) {
            if let Some(row) = existing.get(&(vt.id.clone(), ep.id.clone())) {
                if row.monitored != body.monitored {
                    let mut active: version_target_episodes::ActiveModel = row.clone().into();
                    active.monitored = Set(body.monitored);
                    active
                        .update(&txn)
                        .await
                        .map_err(|e| AppError::Internal(e.into()))?;
                    updated += 1;
                }
            } else {
                let model = version_target_episodes::ActiveModel {
                    version_target_id: Set(vt.id.clone()),
                    episode_id: Set(ep.id.clone()),
                    monitored: Set(body.monitored),
                };
                version_target_episodes::Entity::insert(model)
                    .on_conflict(
                        sea_orm::sea_query::OnConflict::columns([
                            version_target_episodes::Column::VersionTargetId,
                            version_target_episodes::Column::EpisodeId,
                        ])
                        .update_column(version_target_episodes::Column::Monitored)
                        .to_owned(),
                    )
                    .exec(&txn)
                    .await
                    .map_err(|e| AppError::Internal(e.into()))?;
                updated += 1;
            }
            if body.monitored && !vt.monitored {
                newly_monitored_by_target
                    .entry(vt.id.clone())
                    .or_default()
                    .insert(ep.id.clone());
            }
        }
    }

    if body.monitored && !newly_monitored_by_target.is_empty() {
        for vt in &targets {
            let Some(monitored_ep_ids) = newly_monitored_by_target.get(&vt.id) else {
                continue;
            };
            crate::routes::libraries::backfill_unmonitored_sibling_episodes(
                &txn,
                &vt.media_item_id,
                &vt.id,
                monitored_ep_ids,
            )
            .await?;

            let mut active: version_targets::ActiveModel = vt.clone().into();
            active.monitored = Set(true);
            active.updated_at = Set(Utc::now().fixed_offset());
            active
                .update(&txn)
                .await
                .map_err(|e| AppError::Internal(e.into()))?;
        }
    }

    txn.commit()
        .await
        .map_err(|e| AppError::Internal(e.into()))?;

    crate::routes::calendar::invalidate_calendar_cache();
    crate::routes::system::invalidate_dashboard_cache();
    crate::routes::library_browse::invalidate_browse_cache();

    Ok(Json(BulkEpisodeMonitoringResponse { updated }))
}

// ============================================================================
// GET /api/v1/wanted/missing & GET /api/v1/wanted/cutoff
// ============================================================================

#[derive(Debug, Deserialize, IntoParams)]
pub struct WantedQuery {
    pub media_type: Option<String>,
    pub library_id: Option<String>,
    pub page: Option<usize>,
    pub page_size: Option<usize>,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct WantedMissingItem {
    pub kind: &'static str, // "movie" | "episode"
    pub media_item_id: String,
    pub version_target_id: String,
    pub library_id: String,
    pub media_type: String,
    pub title: String,
    pub year: Option<i32>,
    pub tmdb_id: Option<i32>,
    pub episode_id: Option<String>,
    pub season_number: Option<i32>,
    pub episode_number: Option<i32>,
    pub episode_title: Option<String>,
    pub air_date: Option<String>,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct WantedCutoffItem {
    pub media_item_id: String,
    pub version_target_id: String,
    pub library_id: String,
    pub media_type: String,
    pub title: String,
    pub year: Option<i32>,
    pub tmdb_id: Option<i32>,
    pub quality_profile_id: Option<String>,
    pub quality_profile_name: Option<String>,
    pub file_count: usize,
}

/// Paginated list of monitored missing movies and aired episodes.
#[utoipa::path(
    get,
    path = "/api/v1/wanted/missing",
    tag = "Wanted",
    params(WantedQuery),
    security(("BearerAuth" = []), ("ApiKeyAuth" = [])),
    responses(
        (status = 200, description = "Paginated missing items", body = PaginatedResponse<WantedMissingItem>),
        (status = 401, description = "Unauthorized", body = ErrorEnvelope)
    )
)]
pub async fn list_wanted_missing(
    State(state): State<Arc<AppState>>,
    auth: AuthUser,
    Query(query): Query<WantedQuery>,
) -> Result<Json<PaginatedResponse<WantedMissingItem>>, AppError> {
    auth.require_permission("library.view")?;

    let mut target_q =
        version_targets::Entity::find().filter(version_targets::Column::Monitored.eq(true));
    if let Some(lib_id) = query
        .library_id
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        target_q = target_q.filter(version_targets::Column::LibraryId.eq(lib_id));
    }
    let targets = target_q
        .all(&state.db)
        .await
        .map_err(|e| AppError::Internal(e.into()))?;
    if targets.is_empty() {
        return Ok(Json(paginate_vec(Vec::new(), query.page, query.page_size)));
    }

    let items: HashMap<String, media_items::Model> = media_items::Entity::find()
        .all(&state.db)
        .await
        .map_err(|e| AppError::Internal(e.into()))?
        .into_iter()
        .map(|i| (i.id.clone(), i))
        .collect();
    let files: Vec<(String, Option<String>)> = media_files::Entity::find()
        .select_only()
        .column(media_files::Column::VersionTargetId)
        .column(media_files::Column::EpisodeId)
        .into_tuple()
        .all(&state.db)
        .await
        .map_err(|e| AppError::Internal(e.into()))?;
    let all_eps = episodes::Entity::find()
        .order_by_asc(episodes::Column::SeasonNumber)
        .order_by_asc(episodes::Column::EpisodeNumber)
        .all(&state.db)
        .await
        .map_err(|e| AppError::Internal(e.into()))?;
    let vte_rows = version_target_episodes::Entity::find()
        .all(&state.db)
        .await
        .map_err(|e| AppError::Internal(e.into()))?;

    let mut targets_with_files: HashSet<&str> = HashSet::new();
    let mut target_eps_with_files: HashSet<(&str, &str)> = HashSet::new();
    for (vt_id, ep_id) in &files {
        targets_with_files.insert(vt_id.as_str());
        if let Some(eid) = ep_id.as_deref() {
            target_eps_with_files.insert((vt_id.as_str(), eid));
        }
    }
    let vte_map: HashMap<(&str, &str), bool> = vte_rows
        .iter()
        .map(|r| {
            (
                (r.version_target_id.as_str(), r.episode_id.as_str()),
                r.monitored,
            )
        })
        .collect();
    let mut eps_by_item: HashMap<&str, Vec<&episodes::Model>> = HashMap::new();
    for ep in &all_eps {
        eps_by_item
            .entry(ep.media_item_id.as_str())
            .or_default()
            .push(ep);
    }

    let today = Utc::now().format("%Y-%m-%d").to_string();
    let mt_filter = query
        .media_type
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty());

    let mut out = Vec::new();
    for vt in &targets {
        let Some(item) = items.get(&vt.media_item_id) else {
            continue;
        };
        if let Some(mt) = mt_filter
            && !item.media_type.eq_ignore_ascii_case(mt)
        {
            continue;
        }
        if item.media_type.eq_ignore_ascii_case("movies") {
            if !targets_with_files.contains(vt.id.as_str()) {
                out.push(WantedMissingItem {
                    kind: "movie",
                    media_item_id: item.id.clone(),
                    version_target_id: vt.id.clone(),
                    library_id: vt.library_id.clone(),
                    media_type: item.media_type.clone(),
                    title: item.title.clone(),
                    year: item.year,
                    tmdb_id: item.tmdb_id,
                    episode_id: None,
                    season_number: None,
                    episode_number: None,
                    episode_title: None,
                    air_date: None,
                });
            }
        } else if let Some(item_eps) = eps_by_item.get(item.id.as_str()) {
            for ep in item_eps {
                let is_mon = vte_map
                    .get(&(vt.id.as_str(), ep.id.as_str()))
                    .copied()
                    .unwrap_or(ep.season_number > 0);
                if !is_mon {
                    continue;
                }
                // Only count episodes that have a valid air_date on or before today
                let aired = ep
                    .air_date
                    .as_deref()
                    .and_then(|s| s.trim().get(0..10))
                    .is_some_and(|d| d <= today.as_str());
                if !aired {
                    continue;
                }
                if !target_eps_with_files.contains(&(vt.id.as_str(), ep.id.as_str())) {
                    out.push(WantedMissingItem {
                        kind: "episode",
                        media_item_id: item.id.clone(),
                        version_target_id: vt.id.clone(),
                        library_id: vt.library_id.clone(),
                        media_type: item.media_type.clone(),
                        title: item.title.clone(),
                        year: item.year,
                        tmdb_id: item.tmdb_id,
                        episode_id: Some(ep.id.clone()),
                        season_number: Some(ep.season_number),
                        episode_number: Some(ep.episode_number),
                        episode_title: ep.title.clone(),
                        air_date: ep.air_date.clone(),
                    });
                }
            }
        }
    }

    out.sort_by(|a, b| {
        a.title
            .to_ascii_lowercase()
            .cmp(&b.title.to_ascii_lowercase())
            .then_with(|| a.season_number.cmp(&b.season_number))
            .then_with(|| a.episode_number.cmp(&b.episode_number))
            .then_with(|| a.version_target_id.cmp(&b.version_target_id))
    });

    Ok(Json(paginate_vec(out, query.page, query.page_size)))
}

/// Paginated list of monitored version targets that have files but have not met their quality profile cutoff.
#[utoipa::path(
    get,
    path = "/api/v1/wanted/cutoff",
    tag = "Wanted",
    params(WantedQuery),
    security(("BearerAuth" = []), ("ApiKeyAuth" = [])),
    responses(
        (status = 200, description = "Paginated cutoff-unmet version targets", body = PaginatedResponse<WantedCutoffItem>),
        (status = 401, description = "Unauthorized", body = ErrorEnvelope)
    )
)]
pub async fn list_wanted_cutoff(
    State(state): State<Arc<AppState>>,
    auth: AuthUser,
    Query(query): Query<WantedQuery>,
) -> Result<Json<PaginatedResponse<WantedCutoffItem>>, AppError> {
    auth.require_permission("library.view")?;

    ensure_cutoff_met_populated(&state.db, &state.secret_key)
        .await
        .map_err(AppError::Internal)?;

    let mut target_q = version_targets::Entity::find()
        .filter(version_targets::Column::Monitored.eq(true))
        .filter(version_targets::Column::CutoffMet.eq(false));
    if let Some(lib_id) = query
        .library_id
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        target_q = target_q.filter(version_targets::Column::LibraryId.eq(lib_id));
    }
    let targets = target_q
        .all(&state.db)
        .await
        .map_err(|e| AppError::Internal(e.into()))?;
    if targets.is_empty() {
        return Ok(Json(paginate_vec(Vec::new(), query.page, query.page_size)));
    }

    let profile_names: HashMap<String, String> = quality_profiles::Entity::find()
        .all(&state.db)
        .await
        .map_err(|e| AppError::Internal(e.into()))?
        .into_iter()
        .map(|p| (p.id, p.name))
        .collect();

    let item_ids: Vec<String> = targets
        .iter()
        .map(|t| t.media_item_id.clone())
        .collect::<std::collections::HashSet<_>>()
        .into_iter()
        .collect();
    let mut items: HashMap<String, media_items::Model> = HashMap::with_capacity(item_ids.len());
    for chunk in item_ids.chunks(500) {
        for item in media_items::Entity::find()
            .filter(media_items::Column::Id.is_in(chunk.iter().cloned()))
            .all(&state.db)
            .await
            .map_err(|e| AppError::Internal(e.into()))?
        {
            items.insert(item.id.clone(), item);
        }
    }

    let target_ids: Vec<String> = targets.iter().map(|t| t.id.clone()).collect();
    let mut file_counts_by_target: HashMap<String, usize> = HashMap::new();
    for chunk in target_ids.chunks(500) {
        for f in media_files::Entity::find()
            .filter(media_files::Column::VersionTargetId.is_in(chunk.iter().cloned()))
            .all(&state.db)
            .await
            .map_err(|e| AppError::Internal(e.into()))?
        {
            *file_counts_by_target.entry(f.version_target_id).or_insert(0) += 1;
        }
    }

    let mt_filter = query
        .media_type
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty());

    let mut out = Vec::new();
    for vt in targets {
        let Some(item) = items.get(&vt.media_item_id) else {
            continue;
        };
        if let Some(mt) = mt_filter
            && !item.media_type.eq_ignore_ascii_case(mt)
        {
            continue;
        }
        let file_count = file_counts_by_target.get(&vt.id).copied().unwrap_or(0);
        if file_count == 0 {
            continue;
        }
        let quality_profile_name = vt
            .quality_profile_id
            .as_deref()
            .and_then(|pid| profile_names.get(pid).cloned());
        out.push(WantedCutoffItem {
            media_item_id: item.id.clone(),
            version_target_id: vt.id,
            library_id: vt.library_id,
            media_type: item.media_type.clone(),
            title: item.title.clone(),
            year: item.year,
            tmdb_id: item.tmdb_id,
            quality_profile_id: vt.quality_profile_id,
            quality_profile_name,
            file_count,
        });
    }

    out.sort_by(|a, b| {
        a.title
            .to_ascii_lowercase()
            .cmp(&b.title.to_ascii_lowercase())
            .then_with(|| a.version_target_id.cmp(&b.version_target_id))
    });

    Ok(Json(paginate_vec(out, query.page, query.page_size)))
}

// ============================================================================
// First-Class Tags (/api/v1/tags)
// ============================================================================

#[derive(Debug, Serialize, ToSchema)]
pub struct TagSummary {
    pub name: String,
    pub media_items: usize,
    pub version_targets: usize,
    pub libraries: usize,
    pub indexers: usize,
    pub download_clients: usize,
    pub total_usages: usize,
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct CreateTagRequest {
    pub name: String,
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct RenameTagRequest {
    pub name: String,
}

fn normalize_tag_name(raw: &str) -> Result<String, AppError> {
    let clean = raw.trim().to_ascii_lowercase();
    if clean.is_empty()
        || clean.len() > 64
        || !clean
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, '-' | '_' | '.'))
    {
        return Err(AppError::validation(
            "Tag name must be 1..64 characters using only a-z, 0-9, '-', '_', or '.'",
            json!({ "fields": { "name": "must match ^[a-z0-9._-]{1,64}$" } }),
        ));
    }
    Ok(clean)
}

async fn collect_tag_summaries(state: &AppState) -> Result<Vec<TagSummary>, AppError> {
    #[derive(Default)]
    struct Counts {
        media_items: usize,
        version_targets: usize,
        libraries: usize,
        indexers: usize,
        download_clients: usize,
    }

    let mut map: BTreeMap<String, Counts> = BTreeMap::new();
    for t in load_custom_arr_tags(state).await {
        let clean = t.trim().to_ascii_lowercase();
        if !clean.is_empty() {
            map.entry(clean).or_default();
        }
    }

    for row in media_items::Entity::find()
        .all(&state.db)
        .await
        .map_err(|e| AppError::Internal(e.into()))?
    {
        for t in parse_tags_json(&row.tags_json) {
            map.entry(t.to_ascii_lowercase()).or_default().media_items += 1;
        }
    }
    for row in version_targets::Entity::find()
        .all(&state.db)
        .await
        .map_err(|e| AppError::Internal(e.into()))?
    {
        for t in parse_tags_json(&row.tags_json) {
            map.entry(t.to_ascii_lowercase())
                .or_default()
                .version_targets += 1;
        }
    }
    for row in libraries::Entity::find()
        .all(&state.db)
        .await
        .map_err(|e| AppError::Internal(e.into()))?
    {
        for t in parse_tags_json(&row.default_tags_json) {
            map.entry(t.to_ascii_lowercase()).or_default().libraries += 1;
        }
    }
    for row in indexers::Entity::find()
        .all(&state.db)
        .await
        .map_err(|e| AppError::Internal(e.into()))?
    {
        for t in parse_tags_json(&row.tags_json) {
            map.entry(t.to_ascii_lowercase()).or_default().indexers += 1;
        }
    }
    for row in download_clients::Entity::find()
        .all(&state.db)
        .await
        .map_err(|e| AppError::Internal(e.into()))?
    {
        for t in parse_tags_json(&row.tags_json) {
            map.entry(t.to_ascii_lowercase())
                .or_default()
                .download_clients += 1;
        }
    }

    Ok(map
        .into_iter()
        .map(|(name, c)| {
            let total_usages =
                c.media_items + c.version_targets + c.libraries + c.indexers + c.download_clients;
            TagSummary {
                name,
                media_items: c.media_items,
                version_targets: c.version_targets,
                libraries: c.libraries,
                indexers: c.indexers,
                download_clients: c.download_clients,
                total_usages,
            }
        })
        .collect())
}

/// List all tags and their usage counts across Marquee entities.
#[utoipa::path(
    get,
    path = "/api/v1/tags",
    tag = "Tags",
    security(("BearerAuth" = []), ("ApiKeyAuth" = [])),
    responses(
        (status = 200, description = "List of tags with usage counts", body = [TagSummary]),
        (status = 401, description = "Unauthorized", body = ErrorEnvelope)
    )
)]
pub async fn list_tags(
    State(state): State<Arc<AppState>>,
    auth: AuthUser,
) -> Result<Json<Vec<TagSummary>>, AppError> {
    auth.require_permission("library.view")?;
    Ok(Json(collect_tag_summaries(&state).await?))
}

/// Create or register a tag name.
#[utoipa::path(
    post,
    path = "/api/v1/tags",
    tag = "Tags",
    request_body = CreateTagRequest,
    security(("BearerAuth" = []), ("ApiKeyAuth" = [])),
    responses(
        (status = 201, description = "Tag created", body = TagSummary),
        (status = 400, description = "Validation error", body = ErrorEnvelope)
    )
)]
pub async fn create_tag(
    State(state): State<Arc<AppState>>,
    auth: AuthUser,
    Json(body): Json<CreateTagRequest>,
) -> Result<(StatusCode, Json<TagSummary>), AppError> {
    auth.require_permission("library.manage")?;
    let clean = normalize_tag_name(&body.name)?;

    let mut custom: BTreeSet<String> = load_custom_arr_tags(&state)
        .await
        .into_iter()
        .map(|s| s.trim().to_ascii_lowercase())
        .filter(|s| !s.is_empty())
        .collect();
    custom.insert(clean.clone());
    let serialized = serde_json::to_string(&custom.into_iter().collect::<Vec<_>>())
        .map_err(|e| AppError::Internal(e.into()))?;
    set_setting(
        &state.db,
        &state.secret_key,
        SETTING_ARR_CUSTOM_TAGS,
        &serialized,
        false,
    )
    .await
    .map_err(AppError::Internal)?;

    let summary = collect_tag_summaries(&state)
        .await?
        .into_iter()
        .find(|t| t.name == clean)
        .unwrap_or(TagSummary {
            name: clean,
            media_items: 0,
            version_targets: 0,
            libraries: 0,
            indexers: 0,
            download_clients: 0,
            total_usages: 0,
        });

    Ok((StatusCode::CREATED, Json(summary)))
}

fn rewrite_tags_vec(raw_json: &str, old_tag: &str, new_tag: Option<&str>) -> Option<String> {
    let tags = parse_tags_json(raw_json);
    let mut changed = false;
    let mut out: BTreeSet<String> = BTreeSet::new();
    for t in tags {
        if t.eq_ignore_ascii_case(old_tag) {
            changed = true;
            if let Some(replacement) = new_tag {
                out.insert(replacement.to_string());
            }
        } else {
            out.insert(t.to_ascii_lowercase());
        }
    }
    if changed {
        serde_json::to_string(&out.into_iter().collect::<Vec<_>>()).ok()
    } else {
        None
    }
}

async fn mutate_tag_everywhere(
    state: &AppState,
    old_tag: &str,
    new_tag: Option<&str>,
) -> Result<bool, AppError> {
    let mut existed = false;

    // 1. Custom tags list
    let mut custom: BTreeSet<String> = load_custom_arr_tags(state)
        .await
        .into_iter()
        .map(|s| s.trim().to_ascii_lowercase())
        .filter(|s| !s.is_empty())
        .collect();
    if custom.remove(old_tag) {
        existed = true;
        if let Some(replacement) = new_tag {
            custom.insert(replacement.to_string());
        }
    }

    // 2. Rewrite across entity tables inside a transaction
    let txn = state
        .db
        .begin()
        .await
        .map_err(|e| AppError::Internal(e.into()))?;

    for row in media_items::Entity::find()
        .all(&txn)
        .await
        .map_err(|e| AppError::Internal(e.into()))?
    {
        if let Some(updated_json) = rewrite_tags_vec(&row.tags_json, old_tag, new_tag) {
            existed = true;
            let mut active: media_items::ActiveModel = row.into();
            active.tags_json = Set(updated_json);
            active
                .update(&txn)
                .await
                .map_err(|e| AppError::Internal(e.into()))?;
        }
    }
    for row in version_targets::Entity::find()
        .all(&txn)
        .await
        .map_err(|e| AppError::Internal(e.into()))?
    {
        if let Some(updated_json) = rewrite_tags_vec(&row.tags_json, old_tag, new_tag) {
            existed = true;
            let mut active: version_targets::ActiveModel = row.into();
            active.tags_json = Set(updated_json);
            active
                .update(&txn)
                .await
                .map_err(|e| AppError::Internal(e.into()))?;
        }
    }
    for row in libraries::Entity::find()
        .all(&txn)
        .await
        .map_err(|e| AppError::Internal(e.into()))?
    {
        if let Some(updated_json) = rewrite_tags_vec(&row.default_tags_json, old_tag, new_tag) {
            existed = true;
            let mut active: libraries::ActiveModel = row.into();
            active.default_tags_json = Set(updated_json);
            active
                .update(&txn)
                .await
                .map_err(|e| AppError::Internal(e.into()))?;
        }
    }
    for row in indexers::Entity::find()
        .all(&txn)
        .await
        .map_err(|e| AppError::Internal(e.into()))?
    {
        if let Some(updated_json) = rewrite_tags_vec(&row.tags_json, old_tag, new_tag) {
            existed = true;
            let mut active: indexers::ActiveModel = row.into();
            active.tags_json = Set(updated_json);
            active
                .update(&txn)
                .await
                .map_err(|e| AppError::Internal(e.into()))?;
        }
    }
    for row in download_clients::Entity::find()
        .all(&txn)
        .await
        .map_err(|e| AppError::Internal(e.into()))?
    {
        if let Some(updated_json) = rewrite_tags_vec(&row.tags_json, old_tag, new_tag) {
            existed = true;
            let mut active: download_clients::ActiveModel = row.into();
            active.tags_json = Set(updated_json);
            active
                .update(&txn)
                .await
                .map_err(|e| AppError::Internal(e.into()))?;
        }
    }

    txn.commit()
        .await
        .map_err(|e| AppError::Internal(e.into()))?;

    if existed {
        let serialized = serde_json::to_string(&custom.into_iter().collect::<Vec<_>>())
            .map_err(|e| AppError::Internal(e.into()))?;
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

    Ok(existed)
}

/// Rename a tag across all Marquee entities.
#[utoipa::path(
    patch,
    path = "/api/v1/tags/{tag}",
    tag = "Tags",
    params(("tag" = String, Path, description = "Existing tag name")),
    request_body = RenameTagRequest,
    security(("BearerAuth" = []), ("ApiKeyAuth" = [])),
    responses(
        (status = 200, description = "Renamed tag summary", body = TagSummary),
        (status = 400, description = "Validation error", body = ErrorEnvelope),
        (status = 404, description = "Tag not found", body = ErrorEnvelope)
    )
)]
pub async fn rename_tag(
    State(state): State<Arc<AppState>>,
    auth: AuthUser,
    Path(tag): Path<String>,
    Json(body): Json<RenameTagRequest>,
) -> Result<Json<TagSummary>, AppError> {
    auth.require_permission("library.manage")?;
    let old_tag = normalize_tag_name(&tag)?;
    let new_tag = normalize_tag_name(&body.name)?;

    if old_tag == new_tag {
        let existing = collect_tag_summaries(&state)
            .await?
            .into_iter()
            .find(|t| t.name == old_tag)
            .ok_or(AppError::NotFound)?;
        return Ok(Json(existing));
    }

    let existed = mutate_tag_everywhere(&state, &old_tag, Some(&new_tag)).await?;
    if !existed {
        return Err(AppError::NotFound);
    }

    let summary = collect_tag_summaries(&state)
        .await?
        .into_iter()
        .find(|t| t.name == new_tag)
        .unwrap_or(TagSummary {
            name: new_tag,
            media_items: 0,
            version_targets: 0,
            libraries: 0,
            indexers: 0,
            download_clients: 0,
            total_usages: 0,
        });

    Ok(Json(summary))
}

/// Delete a tag from the registry and strip it from all Marquee entities.
#[utoipa::path(
    delete,
    path = "/api/v1/tags/{tag}",
    tag = "Tags",
    params(("tag" = String, Path, description = "Tag name to delete")),
    security(("BearerAuth" = []), ("ApiKeyAuth" = [])),
    responses(
        (status = 204, description = "Tag deleted"),
        (status = 400, description = "Validation error", body = ErrorEnvelope)
    )
)]
pub async fn delete_tag(
    State(state): State<Arc<AppState>>,
    auth: AuthUser,
    Path(tag): Path<String>,
) -> Result<StatusCode, AppError> {
    auth.require_permission("library.manage")?;
    let clean = normalize_tag_name(&tag)?;
    let _ = mutate_tag_everywhere(&state, &clean, None).await?;
    Ok(StatusCode::NO_CONTENT)
}

use std::sync::{Arc, OnceLock};
use std::time::Duration;

use axum::{
    Json, Router,
    extract::{Path, Query, State},
    response::{IntoResponse, Response},
    routing::{get, post},
};
use chrono::Utc;
use sea_orm::{ActiveModelTrait, ColumnTrait, EntityTrait, QueryFilter, Set};
use serde::{Deserialize, Serialize};

use crate::{
    auth::extractor::AuthUser,
    db::entities::{collections, version_targets},
    error::{AppError, ErrorEnvelope},
    library::collections::{
        AddedCollectionMovie, CollectionBatchSyncResult, CollectionSyncResult, CollectionView,
        add_missing_movies, list_collections_enriched, sync_all_collections, sync_collection,
    },
    routes::AppState,
};

pub fn router() -> Router<Arc<AppState>> {
    Router::new()
        .route("/", get(list_collections))
        .route("/sync", post(sync_all))
        .route("/{id}", axum::routing::put(update_collection))
        .route("/{id}/sync", post(sync_one))
        .route("/{id}/add-missing", post(add_missing))
}

static COLLECTIONS_CACHE: OnceLock<moka::future::Cache<String, Arc<Vec<CollectionView>>>> =
    OnceLock::new();

fn collections_cache() -> &'static moka::future::Cache<String, Arc<Vec<CollectionView>>> {
    COLLECTIONS_CACHE.get_or_init(|| {
        moka::future::Cache::builder()
            .max_capacity(32)
            .time_to_live(Duration::from_secs(60))
            .build()
    })
}

pub fn invalidate_collections_cache() {
    if let Some(cache) = COLLECTIONS_CACHE.get() {
        cache.invalidate_all();
    }
}

#[derive(Debug, Deserialize, Default)]
pub(crate) struct CollectionsListQuery {
    pub page: Option<usize>,
    pub page_size: Option<usize>,
    pub filter: Option<String>,
    pub q: Option<String>,
}

#[derive(Debug, Serialize)]
struct PaginatedCollectionsResponse {
    items: Vec<CollectionView>,
    total_count: usize,
    filtered_count: usize,
    monitored_count: usize,
    total_missing_movies: usize,
    page: usize,
    page_size: usize,
    has_more: bool,
}

/// List all discovered movie collections/franchises with live library ownership counts.
/// Pass `?page=1&page_size=24&filter=all|monitored|missing&q=...` for server-side pagination.
#[utoipa::path(
    get,
    path = "/api/v1/collections",
    tag = "Library",
    security(("BearerAuth" = []), ("ApiKeyAuth" = [])),
    responses(
        (status = 200, description = "List of movie collections", body = [CollectionView]),
        (status = 401, description = "Unauthorized", body = ErrorEnvelope)
    )
)]
pub(crate) async fn list_collections(
    State(state): State<Arc<AppState>>,
    auth: AuthUser,
    Query(query): Query<CollectionsListQuery>,
) -> Result<Response, AppError> {
    auth.require_permission("library.view")?;
    let cache_key = state
        .config
        .database_url
        .clone()
        .unwrap_or_else(|| state.config.config_dir.display().to_string());
    let shared = if let Some(cached) = collections_cache().get(&cache_key).await {
        cached
    } else {
        let views = list_collections_enriched(&state.db)
            .await
            .map_err(AppError::Internal)?;
        let arc = Arc::new(views);
        collections_cache()
            .insert(cache_key, Arc::clone(&arc))
            .await;
        arc
    };

    let Some(raw_page) = query.page else {
        return Ok(Json(shared).into_response());
    };

    let page = raw_page.max(1);
    let page_size = query.page_size.unwrap_or(24).clamp(1, 100);
    let filter = query
        .filter
        .as_deref()
        .map(str::trim)
        .unwrap_or("all")
        .to_ascii_lowercase();
    let q = query
        .q
        .as_deref()
        .map(str::trim)
        .unwrap_or("")
        .to_ascii_lowercase();

    let total_count = shared.len();
    let monitored_count = shared.iter().filter(|c| c.monitored).count();
    let total_missing_movies: usize = shared.iter().map(|c| c.missing_count).sum();

    let filtered: Vec<&CollectionView> = shared
        .iter()
        .filter(|col| {
            if filter == "monitored" && !col.monitored {
                return false;
            }
            if filter == "missing" && col.missing_count == 0 {
                return false;
            }
            if !q.is_empty() {
                let title_hit = col.title.to_ascii_lowercase().contains(&q);
                let part_hit = col
                    .parts
                    .iter()
                    .any(|p| p.title.to_ascii_lowercase().contains(&q));
                if !title_hit && !part_hit {
                    return false;
                }
            }
            true
        })
        .collect();

    let filtered_count = filtered.len();
    let start = (page - 1).saturating_mul(page_size).min(filtered_count);
    let end = (start + page_size).min(filtered_count);
    let items: Vec<CollectionView> = filtered[start..end].iter().map(|c| (*c).clone()).collect();
    let has_more = end < filtered_count;

    Ok(Json(PaginatedCollectionsResponse {
        items,
        total_count,
        filtered_count,
        monitored_count,
        total_missing_movies,
        page,
        page_size,
        has_more,
    })
    .into_response())
}

#[derive(Deserialize)]
struct UpdateCollectionRequest {
    monitored: Option<bool>,
    library_id: Option<String>,
    root_folder_id: Option<String>,
    quality_profile_id: Option<String>,
    minimum_availability: Option<String>,
    search_on_add: Option<bool>,
}

async fn update_collection(
    State(state): State<Arc<AppState>>,
    auth: AuthUser,
    Path(id): Path<String>,
    Json(body): Json<UpdateCollectionRequest>,
) -> Result<Json<CollectionView>, AppError> {
    auth.require_permission("library.manage")?;
    let existing = collections::Entity::find_by_id(&id)
        .one(&state.db)
        .await
        .map_err(|e| AppError::Internal(e.into()))?
        .ok_or(AppError::NotFound)?;

    let mut active: collections::ActiveModel = existing.into();
    if let Some(m) = body.monitored {
        active.monitored = Set(m);
    }
    if let Some(lid) = body.library_id {
        let trimmed = lid.trim();
        active.library_id = Set((!trimmed.is_empty()).then(|| trimmed.to_string()));
    }
    if let Some(rf) = body.root_folder_id {
        let trimmed = rf.trim();
        active.root_folder_id = Set((!trimmed.is_empty()).then(|| trimmed.to_string()));
    }
    if let Some(qp) = body.quality_profile_id {
        let trimmed = qp.trim();
        active.quality_profile_id = Set((!trimmed.is_empty()).then(|| trimmed.to_string()));
    }
    if let Some(ma) = body.minimum_availability {
        let norm = ma.trim().to_ascii_lowercase();
        if matches!(norm.as_str(), "announced" | "in_cinemas" | "released") {
            active.minimum_availability = Set(norm);
        }
    }
    if let Some(s) = body.search_on_add {
        active.search_on_add = Set(s);
    }
    active.updated_at = Set(Utc::now().fixed_offset());
    active
        .update(&state.db)
        .await
        .map_err(|e| AppError::Internal(e.into()))?;
    invalidate_collections_cache();

    let all = list_collections_enriched(&state.db)
        .await
        .map_err(AppError::Internal)?;
    let updated = all
        .into_iter()
        .find(|c| c.id == id)
        .ok_or(AppError::NotFound)?;
    Ok(Json(updated))
}

#[derive(Deserialize, Default)]
struct SyncAllCollectionsRequest {
    #[serde(default = "default_true")]
    include_unmonitored: bool,
}

fn default_true() -> bool {
    true
}

async fn sync_all(
    State(state): State<Arc<AppState>>,
    auth: AuthUser,
    body: Option<Json<SyncAllCollectionsRequest>>,
) -> Result<Json<CollectionBatchSyncResult>, AppError> {
    auth.require_permission("library.manage")?;
    let include_unmonitored = body.map(|Json(b)| b.include_unmonitored).unwrap_or(true);
    let res = sync_all_collections(
        &state.db,
        &state.secret_key,
        &state.http_client,
        include_unmonitored,
    )
    .await
    .map_err(|e| AppError::BadRequest(e.to_string()))?;
    invalidate_collections_cache();
    Ok(Json(res))
}

async fn sync_one(
    State(state): State<Arc<AppState>>,
    auth: AuthUser,
    Path(id): Path<String>,
) -> Result<Json<CollectionSyncResult>, AppError> {
    auth.require_permission("library.manage")?;
    let res = sync_collection(&state.db, &state.secret_key, &state.http_client, &id)
        .await
        .map_err(|e| AppError::BadRequest(e.to_string()))?;
    invalidate_collections_cache();
    if !res.added_movies.is_empty()
        && let Ok(Some(col)) = collections::Entity::find_by_id(&id).one(&state.db).await
        && col.search_on_add
    {
        spawn_collection_search_on_add(state.clone(), res.added_movies.clone());
    }
    Ok(Json(res))
}

#[derive(Deserialize, Default)]
struct AddMissingRequest {
    #[serde(default)]
    tmdb_ids: Option<Vec<i32>>,
    #[serde(default)]
    search_on_add: Option<bool>,
}

async fn add_missing(
    State(state): State<Arc<AppState>>,
    auth: AuthUser,
    Path(id): Path<String>,
    body: Option<Json<AddMissingRequest>>,
) -> Result<Json<Vec<AddedCollectionMovie>>, AppError> {
    auth.require_permission("library.manage")?;
    let req = body.map(|Json(b)| b).unwrap_or_default();
    let should_search = match req.search_on_add {
        Some(flag) => flag,
        None => collections::Entity::find_by_id(&id)
            .one(&state.db)
            .await
            .ok()
            .flatten()
            .map(|c| c.search_on_add)
            .unwrap_or(false),
    };
    let added = add_missing_movies(
        &state.db,
        &state.secret_key,
        &state.http_client,
        &id,
        req.tmdb_ids,
    )
    .await
    .map_err(|e| AppError::BadRequest(e.to_string()))?;
    invalidate_collections_cache();
    if should_search && !added.is_empty() {
        spawn_collection_search_on_add(state.clone(), added.clone());
    }
    Ok(Json(added))
}

fn spawn_collection_search_on_add(state: Arc<AppState>, added: Vec<AddedCollectionMovie>) {
    tokio::spawn(async move {
        for (idx, movie) in added.into_iter().enumerate() {
            if idx > 0 {
                tokio::time::sleep(std::time::Duration::from_millis(1500)).await;
            }
            let targets = version_targets::Entity::find()
                .filter(version_targets::Column::MediaItemId.eq(&movie.media_item_id))
                .all(&state.db)
                .await
                .unwrap_or_default();
            if targets.is_empty() {
                continue;
            }
            crate::routes::libraries::run_search_on_add(
                state.clone(),
                movie.media_item_id,
                true,
                targets,
            )
            .await;
        }
    });
}

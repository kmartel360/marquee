use std::sync::Arc;

use axum::{
    Json, Router,
    extract::{Path, State},
    routing::{get, post},
};
use chrono::Utc;
use sea_orm::{ActiveModelTrait, EntityTrait, Set};
use serde::Deserialize;

use crate::{
    auth::extractor::AuthUser,
    db::entities::collections,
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

/// List all discovered movie collections/franchises with live library ownership counts.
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
) -> Result<Json<Vec<CollectionView>>, AppError> {
    auth.require_permission("library.view")?;
    let views = list_collections_enriched(&state.db)
        .await
        .map_err(AppError::Internal)?;
    Ok(Json(views))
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
    Ok(Json(res))
}

#[derive(Deserialize, Default)]
struct AddMissingRequest {
    #[serde(default)]
    tmdb_ids: Option<Vec<i32>>,
}

async fn add_missing(
    State(state): State<Arc<AppState>>,
    auth: AuthUser,
    Path(id): Path<String>,
    body: Option<Json<AddMissingRequest>>,
) -> Result<Json<Vec<AddedCollectionMovie>>, AppError> {
    auth.require_permission("library.manage")?;
    let tmdb_ids = body.and_then(|Json(b)| b.tmdb_ids);
    let added = add_missing_movies(
        &state.db,
        &state.secret_key,
        &state.http_client,
        &id,
        tmdb_ids,
    )
    .await
    .map_err(|e| AppError::BadRequest(e.to_string()))?;
    Ok(Json(added))
}

use std::collections::BTreeMap;
use std::sync::Arc;

use axum::{
    Json, Router,
    extract::{Path, State},
    http::StatusCode,
    routing::{delete, get, post, put},
};
use chrono::Utc;
use sea_orm::{ActiveModelTrait, EntityTrait, QueryOrder, Set};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::{
    auth::extractor::AuthUser,
    db::entities::{custom_formats, profile_sync_sources, quality_profiles, version_targets},
    error::AppError,
    quality::{
        CANONICAL_QUALITIES, CustomFormat, FormatCondition, QualityProfile, QualityTierConfig,
        default_all_tiers,
        scorer::{ReleaseEvaluation, UpgradeDecision, is_upgrade, score_release},
        sync::{SyncSummary, import_raw_payload, run_sync_source},
    },
    routes::AppState,
};

#[derive(Deserialize)]
struct UpsertProfileRequest {
    name: String,
    #[serde(default = "default_any")]
    media_type: String,
    #[serde(default = "default_true")]
    upgrade_allowed: bool,
    cutoff_quality: String,
    #[serde(default)]
    min_format_score: i32,
    #[serde(default)]
    cutoff_format_score: i32,
    #[serde(default = "default_one")]
    min_upgrade_increment: i32,
    #[serde(default)]
    qualities: Vec<QualityTierConfig>,
    #[serde(default)]
    format_scores: BTreeMap<String, i32>,
}

fn default_any() -> String {
    "any".to_string()
}

fn default_true() -> bool {
    true
}

fn default_one() -> i32 {
    1
}

#[derive(Deserialize)]
struct UpsertCustomFormatRequest {
    name: String,
    #[serde(default)]
    description: Option<String>,
    #[serde(default)]
    include_when_renaming: bool,
    conditions: Vec<FormatCondition>,
}

#[derive(Deserialize)]
struct EvaluateReleaseRequest {
    profile_id: String,
    release_title: String,
    #[serde(default)]
    size_bytes: Option<u64>,
    #[serde(default)]
    runtime_mins: Option<i32>,
    #[serde(default)]
    current_release_title: Option<String>,
    #[serde(default)]
    current_size_bytes: Option<u64>,
}

#[derive(Serialize)]
struct EvaluateReleaseResponse {
    evaluation: ReleaseEvaluation,
    upgrade_decision: Option<UpgradeDecision>,
}

#[derive(Deserialize)]
struct CreateSyncSourceRequest {
    name: String,
    /// `profilarr` | `trash`
    kind: String,
    repo_url: String,
    #[serde(default = "default_main")]
    branch: String,
    #[serde(default = "default_any")]
    media_type: String,
}

fn default_main() -> String {
    "main".to_string()
}

#[derive(Deserialize)]
struct ImportPayloadRequest {
    /// `profilarr` | `trash`
    kind: String,
    #[serde(default = "default_any")]
    media_type: String,
    payload: String,
}

#[derive(Deserialize)]
struct AssignVersionProfileRequest {
    quality_profile_id: Option<String>,
}

pub fn router() -> Router<Arc<AppState>> {
    Router::new()
        .route("/tiers", get(list_canonical_tiers))
        .route("/profiles", get(list_profiles).post(create_profile))
        .route("/profiles/{id}", put(update_profile).delete(delete_profile))
        .route("/formats", get(list_formats).post(create_format))
        .route("/formats/{id}", put(update_format).delete(delete_format))
        .route("/evaluate", post(evaluate_release))
        .route("/import", post(import_payload))
        .route(
            "/sync/sources",
            get(list_sync_sources).post(create_sync_source),
        )
        .route("/sync/sources/{id}", delete(delete_sync_source))
        .route("/sync/sources/{id}/run", post(trigger_sync_source))
        .route(
            "/version-targets/{id}/profile",
            put(assign_version_target_profile),
        )
}

async fn list_canonical_tiers(auth: AuthUser) -> Result<Json<Vec<&'static str>>, AppError> {
    auth.require_permission("library.view")?;
    Ok(Json(CANONICAL_QUALITIES.to_vec()))
}

async fn list_profiles(
    State(state): State<Arc<AppState>>,
    auth: AuthUser,
) -> Result<Json<Vec<QualityProfile>>, AppError> {
    auth.require_permission("library.view")?;
    let rows = quality_profiles::Entity::find()
        .order_by_asc(quality_profiles::Column::Name)
        .all(&state.db)
        .await
        .map_err(|e| AppError::Internal(e.into()))?;
    Ok(Json(
        rows.into_iter().map(QualityProfile::from_model).collect(),
    ))
}

async fn create_profile(
    State(state): State<Arc<AppState>>,
    auth: AuthUser,
    Json(body): Json<UpsertProfileRequest>,
) -> Result<(StatusCode, Json<QualityProfile>), AppError> {
    auth.require_permission("system.settings")?;
    let name = body.name.trim();
    if name.is_empty() {
        return Err(AppError::BadRequest("Profile name is required".to_string()));
    }

    let qualities = if body.qualities.is_empty() {
        default_all_tiers(true)
    } else {
        body.qualities
    };
    let now = Utc::now().fixed_offset();
    let id = Uuid::new_v4().to_string();

    let inserted = quality_profiles::ActiveModel {
        id: Set(id),
        name: Set(name.to_string()),
        media_type: Set(body.media_type),
        upgrade_allowed: Set(body.upgrade_allowed),
        cutoff_quality: Set(body.cutoff_quality),
        min_format_score: Set(body.min_format_score),
        cutoff_format_score: Set(body.cutoff_format_score),
        min_upgrade_increment: Set(body.min_upgrade_increment.max(1)),
        qualities_json: Set(serde_json::to_string(&qualities).map_err(|e| AppError::Internal(e.into()))?),
        format_scores_json: Set(
            serde_json::to_string(&body.format_scores).map_err(|e| AppError::Internal(e.into()))?
        ),
        source: Set("custom".to_string()),
        external_id: Set(None),
        created_at: Set(now),
        updated_at: Set(now),
    }
    .insert(&state.db)
    .await
    .map_err(|e| {
        tracing::warn!(error = ?e, "failed to create quality profile");
        AppError::BadRequest("Failed to create quality profile (name may already exist)".to_string())
    })?;

    Ok((StatusCode::CREATED, Json(QualityProfile::from_model(inserted))))
}

async fn update_profile(
    State(state): State<Arc<AppState>>,
    auth: AuthUser,
    Path(id): Path<String>,
    Json(body): Json<UpsertProfileRequest>,
) -> Result<Json<QualityProfile>, AppError> {
    auth.require_permission("system.settings")?;
    let Some(existing) = quality_profiles::Entity::find_by_id(&id)
        .one(&state.db)
        .await
        .map_err(|e| AppError::Internal(e.into()))?
    else {
        return Err(AppError::NotFound);
    };

    let name = body.name.trim();
    if name.is_empty() {
        return Err(AppError::BadRequest("Profile name is required".to_string()));
    }

    let mut active: quality_profiles::ActiveModel = existing.into();
    active.name = Set(name.to_string());
    active.media_type = Set(body.media_type);
    active.upgrade_allowed = Set(body.upgrade_allowed);
    active.cutoff_quality = Set(body.cutoff_quality);
    active.min_format_score = Set(body.min_format_score);
    active.cutoff_format_score = Set(body.cutoff_format_score);
    active.min_upgrade_increment = Set(body.min_upgrade_increment.max(1));
    if !body.qualities.is_empty() {
        active.qualities_json =
            Set(serde_json::to_string(&body.qualities).map_err(|e| AppError::Internal(e.into()))?);
    }
    active.format_scores_json = Set(
        serde_json::to_string(&body.format_scores).map_err(|e| AppError::Internal(e.into()))?,
    );
    active.updated_at = Set(Utc::now().fixed_offset());

    let updated = active
        .update(&state.db)
        .await
        .map_err(|e| {
            tracing::warn!(error = ?e, profile_id = %id, "failed to update quality profile");
            AppError::BadRequest("Failed to update quality profile".to_string())
        })?;

    Ok(Json(QualityProfile::from_model(updated)))
}

async fn delete_profile(
    State(state): State<Arc<AppState>>,
    auth: AuthUser,
    Path(id): Path<String>,
) -> Result<StatusCode, AppError> {
    auth.require_permission("system.settings")?;
    let res = quality_profiles::Entity::delete_by_id(&id)
        .exec(&state.db)
        .await
        .map_err(|e| AppError::Internal(e.into()))?;
    if res.rows_affected == 0 {
        return Err(AppError::NotFound);
    }
    Ok(StatusCode::NO_CONTENT)
}

async fn list_formats(
    State(state): State<Arc<AppState>>,
    auth: AuthUser,
) -> Result<Json<Vec<CustomFormat>>, AppError> {
    auth.require_permission("library.view")?;
    let rows = custom_formats::Entity::find()
        .order_by_asc(custom_formats::Column::Name)
        .all(&state.db)
        .await
        .map_err(|e| AppError::Internal(e.into()))?;
    Ok(Json(rows.into_iter().map(CustomFormat::from_model).collect()))
}

async fn create_format(
    State(state): State<Arc<AppState>>,
    auth: AuthUser,
    Json(body): Json<UpsertCustomFormatRequest>,
) -> Result<(StatusCode, Json<CustomFormat>), AppError> {
    auth.require_permission("system.settings")?;
    let name = body.name.trim();
    if name.is_empty() {
        return Err(AppError::BadRequest("Custom format name is required".to_string()));
    }
    if body.conditions.is_empty() {
        return Err(AppError::BadRequest(
            "At least one condition is required".to_string(),
        ));
    }

    let now = Utc::now().fixed_offset();
    let inserted = custom_formats::ActiveModel {
        id: Set(Uuid::new_v4().to_string()),
        name: Set(name.to_string()),
        description: Set(body.description),
        include_when_renaming: Set(body.include_when_renaming),
        conditions_json: Set(
            serde_json::to_string(&body.conditions).map_err(|e| AppError::Internal(e.into()))?
        ),
        source: Set("custom".to_string()),
        external_id: Set(None),
        created_at: Set(now),
        updated_at: Set(now),
    }
    .insert(&state.db)
    .await
    .map_err(|e| AppError::BadRequest(format!("Failed to create custom format: {e}")))?;

    Ok((StatusCode::CREATED, Json(CustomFormat::from_model(inserted))))
}

async fn update_format(
    State(state): State<Arc<AppState>>,
    auth: AuthUser,
    Path(id): Path<String>,
    Json(body): Json<UpsertCustomFormatRequest>,
) -> Result<Json<CustomFormat>, AppError> {
    auth.require_permission("system.settings")?;
    let Some(existing) = custom_formats::Entity::find_by_id(&id)
        .one(&state.db)
        .await
        .map_err(|e| AppError::Internal(e.into()))?
    else {
        return Err(AppError::NotFound);
    };

    let mut active: custom_formats::ActiveModel = existing.into();
    active.name = Set(body.name.trim().to_string());
    active.description = Set(body.description);
    active.include_when_renaming = Set(body.include_when_renaming);
    active.conditions_json =
        Set(serde_json::to_string(&body.conditions).map_err(|e| AppError::Internal(e.into()))?);
    active.updated_at = Set(Utc::now().fixed_offset());

    let updated = active
        .update(&state.db)
        .await
        .map_err(|e| AppError::BadRequest(format!("Failed to update custom format: {e}")))?;

    Ok(Json(CustomFormat::from_model(updated)))
}

async fn delete_format(
    State(state): State<Arc<AppState>>,
    auth: AuthUser,
    Path(id): Path<String>,
) -> Result<StatusCode, AppError> {
    auth.require_permission("system.settings")?;
    let res = custom_formats::Entity::delete_by_id(&id)
        .exec(&state.db)
        .await
        .map_err(|e| AppError::Internal(e.into()))?;
    if res.rows_affected == 0 {
        return Err(AppError::NotFound);
    }
    Ok(StatusCode::NO_CONTENT)
}

async fn evaluate_release(
    State(state): State<Arc<AppState>>,
    auth: AuthUser,
    Json(body): Json<EvaluateReleaseRequest>,
) -> Result<Json<EvaluateReleaseResponse>, AppError> {
    auth.require_permission("library.view")?;
    let Some(profile_row) = quality_profiles::Entity::find_by_id(&body.profile_id)
        .one(&state.db)
        .await
        .map_err(|e| AppError::Internal(e.into()))?
    else {
        return Err(AppError::NotFound);
    };

    let profile = QualityProfile::from_model(profile_row);
    let formats: Vec<CustomFormat> = custom_formats::Entity::find()
        .all(&state.db)
        .await
        .map_err(|e| AppError::Internal(e.into()))?
        .into_iter()
        .map(CustomFormat::from_model)
        .collect();

    let evaluation = score_release(
        &body.release_title,
        body.size_bytes,
        body.runtime_mins,
        &profile,
        &formats,
    );

    let upgrade_decision = body.current_release_title.as_deref().map(|cur| {
        let cur_eval = score_release(cur, body.current_size_bytes, body.runtime_mins, &profile, &formats);
        is_upgrade(&cur_eval, &evaluation, &profile)
    });

    Ok(Json(EvaluateReleaseResponse {
        evaluation,
        upgrade_decision,
    }))
}

async fn import_payload(
    State(state): State<Arc<AppState>>,
    auth: AuthUser,
    Json(body): Json<ImportPayloadRequest>,
) -> Result<Json<SyncSummary>, AppError> {
    auth.require_permission("system.settings")?;
    if body.payload.trim().is_empty() {
        return Err(AppError::BadRequest("Import payload is empty".to_string()));
    }
    let summary = import_raw_payload(&state.db, &body.kind, &body.media_type, &body.payload)
        .await
        .map_err(|e| AppError::BadRequest(e.to_string()))?;
    Ok(Json(summary))
}

async fn list_sync_sources(
    State(state): State<Arc<AppState>>,
    auth: AuthUser,
) -> Result<Json<Vec<profile_sync_sources::Model>>, AppError> {
    auth.require_permission("system.settings")?;
    let rows = profile_sync_sources::Entity::find()
        .order_by_asc(profile_sync_sources::Column::Name)
        .all(&state.db)
        .await
        .map_err(|e| AppError::Internal(e.into()))?;
    Ok(Json(rows))
}

async fn create_sync_source(
    State(state): State<Arc<AppState>>,
    auth: AuthUser,
    Json(body): Json<CreateSyncSourceRequest>,
) -> Result<(StatusCode, Json<profile_sync_sources::Model>), AppError> {
    auth.require_permission("system.settings")?;
    if !matches!(body.kind.as_str(), "profilarr" | "trash") {
        return Err(AppError::BadRequest(
            "Sync source kind must be 'profilarr' or 'trash'".to_string(),
        ));
    }
    let name = body.name.trim();
    let repo_url = body.repo_url.trim();
    if name.is_empty() || repo_url.is_empty() {
        return Err(AppError::BadRequest(
            "Name and repository URL are required".to_string(),
        ));
    }

    let now = Utc::now().fixed_offset();
    let inserted = profile_sync_sources::ActiveModel {
        id: Set(Uuid::new_v4().to_string()),
        name: Set(name.to_string()),
        kind: Set(body.kind),
        repo_url: Set(repo_url.to_string()),
        branch: Set(body.branch),
        media_type: Set(body.media_type),
        enabled: Set(true),
        last_synced_at: Set(None),
        last_status: Set(None),
        last_error: Set(None),
        created_at: Set(now),
        updated_at: Set(now),
    }
    .insert(&state.db)
    .await
    .map_err(|e| AppError::Internal(e.into()))?;

    Ok((StatusCode::CREATED, Json(inserted)))
}

async fn delete_sync_source(
    State(state): State<Arc<AppState>>,
    auth: AuthUser,
    Path(id): Path<String>,
) -> Result<StatusCode, AppError> {
    auth.require_permission("system.settings")?;
    let res = profile_sync_sources::Entity::delete_by_id(&id)
        .exec(&state.db)
        .await
        .map_err(|e| AppError::Internal(e.into()))?;
    if res.rows_affected == 0 {
        return Err(AppError::NotFound);
    }
    Ok(StatusCode::NO_CONTENT)
}

async fn trigger_sync_source(
    State(state): State<Arc<AppState>>,
    auth: AuthUser,
    Path(id): Path<String>,
) -> Result<Json<SyncSummary>, AppError> {
    auth.require_permission("system.settings")?;
    let Some(source) = profile_sync_sources::Entity::find_by_id(&id)
        .one(&state.db)
        .await
        .map_err(|e| AppError::Internal(e.into()))?
    else {
        return Err(AppError::NotFound);
    };

    let summary = run_sync_source(&state.db, &state.http_client, &source)
        .await
        .map_err(|e| AppError::ServiceUnavailable(format!("Sync failed: {e}")))?;

    Ok(Json(summary))
}

async fn assign_version_target_profile(
    State(state): State<Arc<AppState>>,
    auth: AuthUser,
    Path(id): Path<String>,
    Json(body): Json<AssignVersionProfileRequest>,
) -> Result<Json<serde_json::Value>, AppError> {
    auth.require_permission("library.manage")?;
    let Some(target) = version_targets::Entity::find_by_id(&id)
        .one(&state.db)
        .await
        .map_err(|e| AppError::Internal(e.into()))?
    else {
        return Err(AppError::NotFound);
    };

    if let Some(pid) = body.quality_profile_id.as_deref() {
        let exists = quality_profiles::Entity::find_by_id(pid)
            .one(&state.db)
            .await
            .map_err(|e| AppError::Internal(e.into()))?
            .is_some();
        if !exists {
            return Err(AppError::BadRequest(format!(
                "Quality profile '{pid}' does not exist"
            )));
        }
    }

    let mut active: version_targets::ActiveModel = target.into();
    active.quality_profile_id = Set(body.quality_profile_id.clone());
    active.updated_at = Set(Utc::now().fixed_offset());
    active
        .update(&state.db)
        .await
        .map_err(|e| AppError::Internal(e.into()))?;

    Ok(Json(serde_json::json!({
        "id": id,
        "quality_profile_id": body.quality_profile_id
    })))
}

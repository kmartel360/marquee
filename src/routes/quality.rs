use std::collections::BTreeMap;
use std::sync::Arc;

use axum::{
    Json, Router,
    extract::{Path, State},
    http::StatusCode,
    routing::{get, post, put},
};
use chrono::Utc;
use sea_orm::{ActiveModelTrait, ColumnTrait, EntityTrait, QueryFilter, QueryOrder, Set};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::{
    auth::extractor::AuthUser,
    db::entities::{custom_formats, profile_sync_sources, quality_profiles, version_targets},
    error::{AppError, ErrorEnvelope},
    quality::{
        CANONICAL_QUALITIES, CustomFormat, FormatCondition, GlobalSizeLimits, QualityProfile,
        QualityTierConfig, SimulationResponse, default_all_tiers, load_global_size_limits,
        preset_size_limits, save_global_size_limits,
        scorer::{
            ReleaseEvaluation, UpgradeDecision, is_upgrade, score_release_with_bad_groups,
        },
        simple::{
            BadGroupsFeed, SimpleProfileConfig, delete_simple_profile_config, load_bad_groups_feed,
            load_simple_profile_configs, refresh_bad_groups_feed, save_bad_groups_feed,
            save_simple_profile_config,
        },
        simulate_profile_with_bad_groups,
        sync::{
            CatalogProfileEntry, SyncSummary, import_catalog_profiles, import_raw_payload,
            list_catalog_profiles, run_sync_source,
        },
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
    #[serde(default)]
    simple_config: Option<SimpleProfileConfig>,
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

#[derive(Deserialize)]
struct ApplySizePresetRequest {
    preset: String,
}

#[derive(Deserialize)]
struct UpdateBadGroupsFeedRequest {
    source: String,
    #[serde(default)]
    custom_url: Option<String>,
    #[serde(default = "default_true")]
    refresh: bool,
}

#[derive(Deserialize)]
struct SimulateProfileRequest {
    #[serde(default)]
    profile_id: Option<String>,
    #[serde(default)]
    draft_profile: Option<QualityProfile>,
    #[serde(default)]
    custom_release_title: Option<String>,
    #[serde(default)]
    custom_size_gb: Option<f64>,
    #[serde(default = "default_sim_runtime")]
    runtime_mins: i32,
}

fn default_sim_runtime() -> i32 {
    120
}

#[derive(Deserialize)]
struct CatalogListRequest {
    kind: String,
    repo_url: String,
    #[serde(default = "default_main")]
    branch: String,
    #[serde(default = "default_movies")]
    media_type: String,
}

#[derive(Deserialize)]
struct CatalogImportRequest {
    kind: String,
    repo_url: String,
    #[serde(default = "default_main")]
    branch: String,
    #[serde(default = "default_movies")]
    media_type: String,
    #[serde(default)]
    selected_urls: Vec<String>,
}

fn default_movies() -> String {
    "movies".to_string()
}

pub fn router() -> Router<Arc<AppState>> {
    Router::new()
        .route("/tiers", get(list_canonical_tiers))
        .route("/anime-presets", get(list_anime_simple_presets))
        .route("/profiles", get(list_profiles).post(create_profile))
        .route(
            "/profiles/{id}",
            get(get_profile).put(update_profile).delete(delete_profile),
        )
        .route("/formats", get(list_formats).post(create_format))
        .route(
            "/formats/{id}",
            get(get_format).put(update_format).delete(delete_format),
        )
        .route(
            "/size-limits",
            get(get_size_limits).put(update_size_limits),
        )
        .route("/size-limits/preset", post(apply_size_limits_preset))
        .route("/bad-groups", get(get_bad_groups_feed).put(update_bad_groups_feed))
        .route("/bad-groups/refresh", post(refresh_bad_groups_feed_route))
        .route("/simulate", post(simulate_profile_route))
        .route("/evaluate", post(evaluate_release))
        .route("/import", post(import_payload))
        .route("/catalog", post(list_catalog_route))
        .route("/catalog/import", post(import_catalog_route))
        .route(
            "/sync/sources",
            get(list_sync_sources).post(create_sync_source),
        )
        .route(
            "/sync/sources/{id}",
            axum::routing::patch(update_sync_source).delete(delete_sync_source),
        )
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

async fn list_anime_simple_presets(
    auth: AuthUser,
) -> Result<Json<Vec<crate::quality::simple::AnimeSimplePreset>>, AppError> {
    auth.require_permission("library.view")?;
    Ok(Json(crate::quality::simple::anime_simple_presets()))
}

/// List all configured quality profiles.
#[utoipa::path(
    get,
    path = "/api/v1/quality/profiles",
    tag = "Quality",
    security(("BearerAuth" = []), ("ApiKeyAuth" = [])),
    responses(
        (status = 200, description = "Quality profiles", body = serde_json::Value),
        (status = 401, description = "Unauthorized", body = ErrorEnvelope)
    )
)]
pub(crate) async fn list_profiles(
    State(state): State<Arc<AppState>>,
    auth: AuthUser,
) -> Result<Json<Vec<QualityProfile>>, AppError> {
    auth.require_permission("library.view")?;
    let rows = quality_profiles::Entity::find()
        .order_by_asc(quality_profiles::Column::Name)
        .all(&state.db)
        .await
        .map_err(|e| AppError::Internal(e.into()))?;
    let simple_map = load_simple_profile_configs(&state.db, &state.secret_key)
        .await
        .unwrap_or_default();
    Ok(Json(
        rows.into_iter()
            .map(|row| {
                let mut p = QualityProfile::from_model(row);
                let cfg = simple_map
                    .get(&p.id)
                    .cloned()
                    .unwrap_or_else(|| {
                        SimpleProfileConfig::for_profile(&p.source, !p.format_scores.is_empty())
                    });
                p.simple_config = Some(cfg);
                p
            })
            .collect(),
    ))
}

/// Get a single quality profile by ID.
#[utoipa::path(
    get,
    path = "/api/v1/quality/profiles/{id}",
    tag = "Quality",
    params(("id" = String, Path, description = "Quality profile UUID")),
    security(("BearerAuth" = []), ("ApiKeyAuth" = [])),
    responses(
        (status = 200, description = "Quality profile details", body = serde_json::Value),
        (status = 404, description = "Not found", body = ErrorEnvelope)
    )
)]
pub(crate) async fn get_profile(
    State(state): State<Arc<AppState>>,
    auth: AuthUser,
    Path(id): Path<String>,
) -> Result<Json<QualityProfile>, AppError> {
    auth.require_permission("library.view")?;
    let row = quality_profiles::Entity::find_by_id(&id)
        .one(&state.db)
        .await
        .map_err(|e| AppError::Internal(e.into()))?
        .ok_or(AppError::NotFound)?;
    let simple_map = load_simple_profile_configs(&state.db, &state.secret_key)
        .await
        .unwrap_or_default();
    let mut p = QualityProfile::from_model(row);
    let cfg = simple_map.get(&p.id).cloned().unwrap_or_else(|| {
        SimpleProfileConfig::for_profile(&p.source, !p.format_scores.is_empty())
    });
    p.simple_config = Some(cfg);
    Ok(Json(p))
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

    let mut profile = QualityProfile::from_model(inserted);
    let simple_cfg = body.simple_config.unwrap_or_else(|| {
        SimpleProfileConfig::for_profile(&profile.source, !profile.format_scores.is_empty())
    });
    save_simple_profile_config(&state.db, &state.secret_key, &profile.id, &simple_cfg)
        .await
        .map_err(AppError::Internal)?;
    profile.simple_config = Some(simple_cfg);

    Ok((StatusCode::CREATED, Json(profile)))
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

    let mut profile = QualityProfile::from_model(updated);
    if let Some(simple_cfg) = body.simple_config {
        save_simple_profile_config(&state.db, &state.secret_key, &profile.id, &simple_cfg)
            .await
            .map_err(AppError::Internal)?;
        profile.simple_config = Some(simple_cfg);
    } else {
        crate::library::lifecycle::invalidate_cutoff_met_for_profile(&state.db, &profile.id).await;
        let simple_map = load_simple_profile_configs(&state.db, &state.secret_key)
            .await
            .unwrap_or_default();
        let cfg = simple_map.get(&profile.id).cloned().unwrap_or_else(|| {
            SimpleProfileConfig::for_profile(&profile.source, !profile.format_scores.is_empty())
        });
        profile.simple_config = Some(cfg);
    }

    Ok(Json(profile))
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
    // Clear dangling references on version targets and libraries.
    crate::library::lifecycle::invalidate_cutoff_met_for_profile(&state.db, &id).await;
    let _ = version_targets::Entity::update_many()
        .col_expr(
            version_targets::Column::QualityProfileId,
            sea_orm::sea_query::Expr::value(Option::<String>::None),
        )
        .filter(version_targets::Column::QualityProfileId.eq(&id))
        .exec(&state.db)
        .await;
    let _ = crate::db::entities::libraries::Entity::update_many()
        .col_expr(
            crate::db::entities::libraries::Column::DefaultQualityProfileId,
            sea_orm::sea_query::Expr::value(Option::<String>::None),
        )
        .filter(crate::db::entities::libraries::Column::DefaultQualityProfileId.eq(&id))
        .exec(&state.db)
        .await;
    let _ = delete_simple_profile_config(&state.db, &state.secret_key, &id).await;
    crate::library::lifecycle::invalidate_all_cutoff_met(&state.db).await;
    Ok(StatusCode::NO_CONTENT)
}

/// List all configured custom formats.
#[utoipa::path(
    get,
    path = "/api/v1/quality/formats",
    tag = "Quality",
    security(("BearerAuth" = []), ("ApiKeyAuth" = [])),
    responses(
        (status = 200, description = "Custom formats", body = serde_json::Value),
        (status = 401, description = "Unauthorized", body = ErrorEnvelope)
    )
)]
pub(crate) async fn list_formats(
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

/// Get a single custom format by ID.
#[utoipa::path(
    get,
    path = "/api/v1/quality/formats/{id}",
    tag = "Quality",
    params(("id" = String, Path, description = "Custom format UUID")),
    security(("BearerAuth" = []), ("ApiKeyAuth" = [])),
    responses(
        (status = 200, description = "Custom format details", body = serde_json::Value),
        (status = 404, description = "Not found", body = ErrorEnvelope)
    )
)]
pub(crate) async fn get_format(
    State(state): State<Arc<AppState>>,
    auth: AuthUser,
    Path(id): Path<String>,
) -> Result<Json<CustomFormat>, AppError> {
    auth.require_permission("library.view")?;
    let row = custom_formats::Entity::find_by_id(&id)
        .one(&state.db)
        .await
        .map_err(|e| AppError::Internal(e.into()))?
        .ok_or(AppError::NotFound)?;
    Ok(Json(CustomFormat::from_model(row)))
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

    crate::library::lifecycle::invalidate_all_cutoff_met(&state.db).await;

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
    let _ = delete_simple_profile_config(&state.db, &state.secret_key, &id).await;
    crate::library::lifecycle::invalidate_all_cutoff_met(&state.db).await;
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

    let global_limits = load_global_size_limits(&state.db, &state.secret_key)
        .await
        .map_err(AppError::Internal)?;
    let simple_map = load_simple_profile_configs(&state.db, &state.secret_key)
        .await
        .unwrap_or_default();
    let bad_groups_feed = load_bad_groups_feed(&state.db, &state.secret_key)
        .await
        .unwrap_or_default();
    let mut profile =
        QualityProfile::from_model(profile_row).with_global_size_limits(&global_limits);
    let simple_cfg = simple_map
        .get(&profile.id)
        .cloned()
        .unwrap_or_else(|| {
            SimpleProfileConfig::for_profile(&profile.source, !profile.format_scores.is_empty())
        });
    profile.simple_config = Some(simple_cfg);
    let formats: Vec<CustomFormat> = custom_formats::Entity::find()
        .all(&state.db)
        .await
        .map_err(|e| AppError::Internal(e.into()))?
        .into_iter()
        .map(CustomFormat::from_model)
        .collect();

    let evaluation = score_release_with_bad_groups(
        &body.release_title,
        body.size_bytes,
        body.runtime_mins,
        &profile,
        &formats,
        &bad_groups_feed.groups,
    );

    let upgrade_decision = body.current_release_title.as_deref().map(|cur| {
        let cur_eval = score_release_with_bad_groups(
            cur,
            body.current_size_bytes,
            body.runtime_mins,
            &profile,
            &formats,
            &bad_groups_feed.groups,
        );
        is_upgrade(&cur_eval, &evaluation, &profile)
    });

    Ok(Json(EvaluateReleaseResponse {
        evaluation,
        upgrade_decision,
    }))
}

async fn get_size_limits(
    State(state): State<Arc<AppState>>,
    auth: AuthUser,
) -> Result<Json<GlobalSizeLimits>, AppError> {
    auth.require_permission("library.view")?;
    let limits = load_global_size_limits(&state.db, &state.secret_key)
        .await
        .map_err(AppError::Internal)?;
    Ok(Json(limits))
}

async fn update_size_limits(
    State(state): State<Arc<AppState>>,
    auth: AuthUser,
    Json(body): Json<GlobalSizeLimits>,
) -> Result<Json<GlobalSizeLimits>, AppError> {
    auth.require_permission("system.settings")?;
    if body.tiers.is_empty() {
        return Err(AppError::BadRequest("Size limit tiers cannot be empty".to_string()));
    }
    for tier in &body.tiers {
        if !tier.min_mb_per_min.is_finite() || tier.min_mb_per_min < 0.0 {
            return Err(AppError::BadRequest(format!(
                "Invalid minimum size limit for '{}': must be >= 0",
                tier.name
            )));
        }
        if let Some(max) = tier.max_mb_per_min {
            if !max.is_finite() || max < 0.0 {
                return Err(AppError::BadRequest(format!(
                    "Invalid maximum size limit for '{}': must be >= 0",
                    tier.name
                )));
            }
            if max < tier.min_mb_per_min {
                return Err(AppError::BadRequest(format!(
                    "Invalid size limits for '{}': min ({}) cannot exceed max ({})",
                    tier.name, tier.min_mb_per_min, max
                )));
            }
        }
    }
    save_global_size_limits(&state.db, &state.secret_key, &body)
        .await
        .map_err(AppError::Internal)?;
    Ok(Json(body))
}

async fn apply_size_limits_preset(
    State(state): State<Arc<AppState>>,
    auth: AuthUser,
    Json(body): Json<ApplySizePresetRequest>,
) -> Result<Json<GlobalSizeLimits>, AppError> {
    auth.require_permission("system.settings")?;
    let limits = preset_size_limits(&body.preset);
    save_global_size_limits(&state.db, &state.secret_key, &limits)
        .await
        .map_err(AppError::Internal)?;
    Ok(Json(limits))
}

async fn get_bad_groups_feed(
    State(state): State<Arc<AppState>>,
    auth: AuthUser,
) -> Result<Json<BadGroupsFeed>, AppError> {
    auth.require_permission("library.view")?;
    let feed = load_bad_groups_feed(&state.db, &state.secret_key)
        .await
        .map_err(AppError::Internal)?;
    Ok(Json(feed))
}

async fn update_bad_groups_feed(
    State(state): State<Arc<AppState>>,
    auth: AuthUser,
    Json(body): Json<UpdateBadGroupsFeedRequest>,
) -> Result<Json<BadGroupsFeed>, AppError> {
    auth.require_permission("system.settings")?;
    let source = body.source.trim().to_ascii_lowercase();
    if !matches!(source.as_str(), "trash" | "dictionarry" | "both" | "custom") {
        return Err(AppError::BadRequest(
            "Invalid bad-groups source (expected 'trash', 'dictionarry', 'both', or 'custom')"
                .to_string(),
        ));
    }
    let custom_url = body
        .custom_url
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());
    if source == "custom" {
        let Some(ref url) = custom_url else {
            return Err(AppError::BadRequest(
                "Custom URL is required when source is 'custom'".to_string(),
            ));
        };
        crate::http_client::reject_cloud_metadata_url(url)
            .map_err(|e| AppError::BadRequest(e.to_string()))?;
    }

    let mut feed = load_bad_groups_feed(&state.db, &state.secret_key)
        .await
        .map_err(AppError::Internal)?;
    feed.source = source;
    feed.custom_url = custom_url;
    save_bad_groups_feed(&state.db, &state.secret_key, &feed)
        .await
        .map_err(AppError::Internal)?;

    if body.refresh {
        let refreshed = refresh_bad_groups_feed(&state.db, &state.secret_key, &state.http_client)
            .await
            .map_err(AppError::Internal)?;
        return Ok(Json(refreshed));
    }

    Ok(Json(feed))
}

async fn refresh_bad_groups_feed_route(
    State(state): State<Arc<AppState>>,
    auth: AuthUser,
) -> Result<Json<BadGroupsFeed>, AppError> {
    auth.require_permission("system.settings")?;
    let refreshed = refresh_bad_groups_feed(&state.db, &state.secret_key, &state.http_client)
        .await
        .map_err(AppError::Internal)?;
    Ok(Json(refreshed))
}

async fn simulate_profile_route(
    State(state): State<Arc<AppState>>,
    auth: AuthUser,
    Json(body): Json<SimulateProfileRequest>,
) -> Result<Json<SimulationResponse>, AppError> {
    auth.require_permission("library.view")?;

    let mut profile = if let Some(draft) = body.draft_profile {
        draft
    } else if let Some(pid) = body.profile_id.as_deref() {
        let Some(row) = quality_profiles::Entity::find_by_id(pid)
            .one(&state.db)
            .await
            .map_err(|e| AppError::Internal(e.into()))?
        else {
            return Err(AppError::NotFound);
        };
        QualityProfile::from_model(row)
    } else {
        return Err(AppError::BadRequest(
            "Provide either profile_id or draft_profile".to_string(),
        ));
    };

    if profile.simple_config.is_none() {
        let simple_map = load_simple_profile_configs(&state.db, &state.secret_key)
            .await
            .unwrap_or_default();
        let cfg = simple_map.get(&profile.id).cloned().unwrap_or_else(|| {
            SimpleProfileConfig::for_profile(&profile.source, !profile.format_scores.is_empty())
        });
        profile.simple_config = Some(cfg);
    }

    let global_limits = load_global_size_limits(&state.db, &state.secret_key)
        .await
        .map_err(AppError::Internal)?;
    let bad_groups_feed = load_bad_groups_feed(&state.db, &state.secret_key)
        .await
        .unwrap_or_default();
    let formats: Vec<CustomFormat> = custom_formats::Entity::find()
        .all(&state.db)
        .await
        .map_err(|e| AppError::Internal(e.into()))?
        .into_iter()
        .map(CustomFormat::from_model)
        .collect();

    let result = simulate_profile_with_bad_groups(
        &profile,
        &formats,
        &global_limits,
        body.custom_release_title.as_deref(),
        body.custom_size_gb,
        body.runtime_mins,
        &bad_groups_feed.groups,
    );
    Ok(Json(result))
}

async fn list_catalog_route(
    State(state): State<Arc<AppState>>,
    auth: AuthUser,
    Json(body): Json<CatalogListRequest>,
) -> Result<Json<Vec<CatalogProfileEntry>>, AppError> {
    auth.require_permission("system.settings")?;
    crate::http_client::reject_cloud_metadata_url(body.repo_url.trim())
        .map_err(|e| AppError::BadRequest(e.to_string()))?;
    let entries = list_catalog_profiles(
        &state.db,
        &state.http_client,
        &body.kind,
        &body.repo_url,
        &body.branch,
        &body.media_type,
    )
    .await
    .map_err(|e| AppError::ServiceUnavailable(format!("Catalog lookup failed: {e}")))?;
    Ok(Json(entries))
}

async fn import_catalog_route(
    State(state): State<Arc<AppState>>,
    auth: AuthUser,
    Json(body): Json<CatalogImportRequest>,
) -> Result<Json<SyncSummary>, AppError> {
    auth.require_permission("system.settings")?;
    crate::http_client::reject_cloud_metadata_url(body.repo_url.trim())
        .map_err(|e| AppError::BadRequest(e.to_string()))?;
    let summary = import_catalog_profiles(
        &state.db,
        &state.http_client,
        &body.kind,
        &body.repo_url,
        &body.branch,
        &body.media_type,
        &body.selected_urls,
    )
    .await
    .map_err(|e| AppError::ServiceUnavailable(format!("Catalog import failed: {e}")))?;
    Ok(Json(summary))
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

#[derive(Deserialize)]
struct UpdateSyncSourceRequest {
    enabled: bool,
}

async fn update_sync_source(
    State(state): State<Arc<AppState>>,
    auth: AuthUser,
    Path(id): Path<String>,
    Json(body): Json<UpdateSyncSourceRequest>,
) -> Result<Json<profile_sync_sources::Model>, AppError> {
    auth.require_permission("system.settings")?;
    let Some(existing) = profile_sync_sources::Entity::find_by_id(&id)
        .one(&state.db)
        .await
        .map_err(|e| AppError::Internal(e.into()))?
    else {
        return Err(AppError::NotFound);
    };

    let mut active: profile_sync_sources::ActiveModel = existing.into();
    active.enabled = Set(body.enabled);
    active.updated_at = Set(Utc::now().fixed_offset());
    let updated = active
        .update(&state.db)
        .await
        .map_err(|e| AppError::Internal(e.into()))?;

    Ok(Json(updated))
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
    let _ = delete_simple_profile_config(&state.db, &state.secret_key, &id).await;
    crate::library::lifecycle::invalidate_all_cutoff_met(&state.db).await;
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
    active.cutoff_met = Set(None);
    active.updated_at = Set(Utc::now().fixed_offset());
    active
        .update(&state.db)
        .await
        .map_err(|e| AppError::Internal(e.into()))?;

    crate::routes::library_browse::invalidate_browse_cache();
    crate::routes::system::invalidate_dashboard_cache();

    Ok(Json(serde_json::json!({
        "id": id,
        "quality_profile_id": body.quality_profile_id
    })))
}

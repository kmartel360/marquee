use std::sync::Arc;

use axum::{
    Json, Router,
    extract::{Path, Query, State},
    http::StatusCode,
    routing::{get, post},
};
use chrono::Utc;
use sea_orm::{ActiveModelTrait, EntityTrait, QueryOrder, Set};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::{
    auth::extractor::AuthUser,
    db::entities::{indexers, release_profiles},
    error::{AppError, ErrorEnvelope},
    indexers::{
        IndexerCapabilities, IndexerView, client,
        prowlarr::{
            self, ProwlarrConfigView, ProwlarrDeleteResult, ProwlarrSyncResult,
            ProwlarrTestResult, SaveProwlarrConfigRequest, SyncProwlarrRequest,
            TestProwlarrRequest,
        },
        search::{
            AutoSearchResponse, InteractiveSearchRequest, InteractiveSearchResponse,
            run_automatic_search, run_interactive_search,
        },
    },
    quality::release_profiles::{ReleaseProfileRule, normalize_terms, validate_term},
    routes::AppState,
};

#[derive(Deserialize)]
struct UpsertIndexerRequest {
    name: String,
    /// `newznab` | `torznab`
    protocol: String,
    base_url: String,
    #[serde(default)]
    api_key: Option<String>,
    #[serde(default)]
    categories: Vec<i32>,
    #[serde(default = "default_true")]
    enabled: bool,
    #[serde(default = "default_true")]
    enable_rss: bool,
    #[serde(default = "default_true")]
    enable_interactive_search: bool,
    #[serde(default = "default_true")]
    enable_automatic_search: bool,
    #[serde(default = "default_priority")]
    priority: i32,
    #[serde(default = "default_rate_limit")]
    rate_limit_per_min: i32,
    #[serde(default = "default_min_seeders")]
    minimum_seeders: i32,
    #[serde(default)]
    use_proxy: bool,
    #[serde(default)]
    tags: Vec<String>,
    #[serde(default)]
    download_client_id: Option<String>,
    #[serde(default = "default_api_path")]
    api_path: String,
    #[serde(default)]
    additional_params: Option<String>,
    #[serde(default)]
    retention_days: Option<i32>,
    #[serde(default)]
    allow_insecure_tls: bool,
    #[serde(default)]
    seed_ratio_limit: Option<f64>,
    #[serde(default)]
    seed_time_limit_mins: Option<i32>,
    #[serde(default)]
    season_pack_seed_time_mins: Option<i32>,
    #[serde(default = "default_freeleech_mode")]
    freeleech_mode: String,
    #[serde(default)]
    skip_stalled_strikes: bool,
}

fn default_freeleech_mode() -> String {
    "none".to_string()
}

fn normalize_freeleech_mode(raw: &str) -> String {
    match raw.trim().to_ascii_lowercase().as_str() {
        "prefer" => "prefer".to_string(),
        "only" => "only".to_string(),
        _ => "none".to_string(),
    }
}

fn default_true() -> bool {
    true
}

fn default_priority() -> i32 {
    25
}

fn default_rate_limit() -> i32 {
    30
}

fn default_min_seeders() -> i32 {
    1
}

fn default_api_path() -> String {
    "/api".to_string()
}

fn normalize_api_path(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        "/api".to_string()
    } else if trimmed.starts_with('/') {
        trimmed.trim_end_matches('/').to_string()
    } else {
        format!("/{}", trimmed.trim_end_matches('/'))
    }
}

#[derive(Deserialize)]
struct TestIndexerRequest {
    #[serde(default)]
    id: Option<String>,
    #[serde(default)]
    protocol: Option<String>,
    #[serde(default)]
    base_url: Option<String>,
    #[serde(default)]
    api_path: Option<String>,
    #[serde(default)]
    api_key: Option<String>,
    #[serde(default)]
    allow_insecure_tls: Option<bool>,
}

pub fn router() -> Router<Arc<AppState>> {
    Router::new()
        .route("/", get(list_indexers).post(create_indexer))
        .route(
            "/{id}",
            get(get_indexer)
                .put(update_indexer)
                .delete(delete_indexer),
        )
        .route("/{id}/reset-health", post(reset_indexer_health))
        .route("/test", post(test_indexer_connection))
        .route("/presets", get(list_indexer_presets))
        .route("/search", post(interactive_search))
        .route("/auto-search", post(automatic_search))
        .route(
            "/prowlarr",
            get(get_prowlarr_config)
                .put(save_prowlarr_config)
                .delete(delete_prowlarr_config),
        )
        .route("/prowlarr/test", post(test_prowlarr_connection))
        .route("/prowlarr/sync", post(sync_prowlarr))
        .route(
            "/release-profiles",
            get(list_release_profiles).post(create_release_profile),
        )
        .route(
            "/release-profiles/{id}",
            get(get_release_profile)
                .put(update_release_profile)
                .delete(delete_release_profile),
        )
}

#[derive(Serialize)]
struct IndexerPreset {
    id: &'static str,
    name: &'static str,
    protocol: &'static str,
    base_url: &'static str,
    api_path: &'static str,
    api_key_placeholder: Option<&'static str>,
    requires_api_key: bool,
    categories: Vec<i32>,
    minimum_seeders: i32,
    description: &'static str,
}

async fn list_indexer_presets(
    auth: AuthUser,
) -> Result<Json<Vec<IndexerPreset>>, AppError> {
    auth.require_permission("library.view")?;
    Ok(Json(vec![
        IndexerPreset {
            id: "animetosho_torznab",
            name: "AnimeTosho (Torznab)",
            protocol: "torznab",
            base_url: "https://feed.animetosho.org",
            api_path: "/api",
            api_key_placeholder: Some("0"),
            requires_api_key: false,
            categories: vec![5070],
            minimum_seeders: 1,
            description: "Keyless anime torrent indexer mirroring Nyaa with AniDB metadata.",
        },
        IndexerPreset {
            id: "animetosho_newznab",
            name: "AnimeTosho (Newznab)",
            protocol: "newznab",
            base_url: "https://feed.animetosho.org",
            api_path: "/api",
            api_key_placeholder: Some("0"),
            requires_api_key: false,
            categories: vec![5070],
            minimum_seeders: 0,
            description: "Keyless anime Usenet NZB indexer mirroring Nyaa with AniDB metadata.",
        },
        IndexerPreset {
            id: "nyaa_prowlarr",
            name: "Nyaa.si (Torznab via Prowlarr/Jackett)",
            protocol: "torznab",
            base_url: "http://prowlarr:9696",
            api_path: "/1/api",
            api_key_placeholder: None,
            requires_api_key: true,
            categories: vec![5070],
            minimum_seeders: 1,
            description: "Primary public anime tracker (connect via Prowlarr or Jackett Torznab URL).",
        },
    ]))
}

/// List configured Newznab/Torznab/RSS indexers.
#[utoipa::path(
    get,
    path = "/api/v1/indexers",
    tag = "Indexers",
    security(("BearerAuth" = []), ("ApiKeyAuth" = [])),
    responses(
        (status = 200, description = "Configured indexers", body = serde_json::Value),
        (status = 401, description = "Unauthorized", body = ErrorEnvelope)
    )
)]
pub(crate) async fn list_indexers(
    State(state): State<Arc<AppState>>,
    auth: AuthUser,
) -> Result<Json<Vec<IndexerView>>, AppError> {
    auth.require_permission("library.view")?;
    let can_manage = auth.has_permission("system.settings");
    let rows = indexers::Entity::find()
        .order_by_asc(indexers::Column::Priority)
        .order_by_asc(indexers::Column::Name)
        .all(&state.db)
        .await
        .map_err(|e| AppError::Internal(e.into()))?;
    let views = rows
        .into_iter()
        .map(|m| {
            let v = IndexerView::from_model(m);
            if can_manage { v } else { v.redacted() }
        })
        .collect();
    Ok(Json(views))
}

/// Get a single indexer by ID.
#[utoipa::path(
    get,
    path = "/api/v1/indexers/{id}",
    tag = "Indexers",
    params(("id" = String, Path, description = "Indexer UUID")),
    security(("BearerAuth" = []), ("ApiKeyAuth" = [])),
    responses(
        (status = 200, description = "Indexer details", body = serde_json::Value),
        (status = 404, description = "Not found", body = ErrorEnvelope)
    )
)]
pub(crate) async fn get_indexer(
    State(state): State<Arc<AppState>>,
    auth: AuthUser,
    Path(id): Path<String>,
) -> Result<Json<IndexerView>, AppError> {
    auth.require_permission("library.view")?;
    let can_manage = auth.has_permission("system.settings");
    let row = indexers::Entity::find_by_id(&id)
        .one(&state.db)
        .await
        .map_err(|e| AppError::Internal(e.into()))?
        .ok_or(AppError::NotFound)?;
    let v = IndexerView::from_model(row);
    Ok(Json(if can_manage { v } else { v.redacted() }))
}

async fn create_indexer(
    State(state): State<Arc<AppState>>,
    auth: AuthUser,
    Json(body): Json<UpsertIndexerRequest>,
) -> Result<(StatusCode, Json<IndexerView>), AppError> {
    auth.require_permission("system.settings")?;
    validate_indexer_input(&body)?;

    let api_key_enc = match body.api_key.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        Some(raw) => Some(state.secret_key.encrypt(raw).map_err(AppError::Internal)?),
        None => None,
    };

    let now = Utc::now().fixed_offset();
    let inserted = indexers::ActiveModel {
        id: Set(Uuid::new_v4().to_string()),
        name: Set(body.name.trim().to_string()),
        protocol: Set(body.protocol.to_ascii_lowercase()),
        base_url: Set(body.base_url.trim().trim_end_matches('/').to_string()),
        api_key_enc: Set(api_key_enc),
        categories_json: Set(
            serde_json::to_string(&body.categories).map_err(|e| AppError::Internal(e.into()))?
        ),
        enabled: Set(body.enabled),
        enable_rss: Set(body.enable_rss),
        enable_interactive_search: Set(body.enable_interactive_search),
        enable_automatic_search: Set(body.enable_automatic_search),
        priority: Set(body.priority.clamp(1, 50)),
        rate_limit_per_min: Set(body.rate_limit_per_min.max(1)),
        minimum_seeders: Set(body.minimum_seeders.max(0)),
        use_proxy: Set(body.use_proxy),
        tags_json: Set(
            serde_json::to_string(&body.tags).map_err(|e| AppError::Internal(e.into()))?
        ),
        download_client_id: Set(body
            .download_client_id
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string)),
        api_path: Set(normalize_api_path(&body.api_path)),
        additional_params: Set(body
            .additional_params
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string)),
        retention_days: Set(body.retention_days.filter(|d| *d > 0)),
        allow_insecure_tls: Set(body.allow_insecure_tls),
        total_queries: Set(0),
        total_failures: Set(0),
        consecutive_failures: Set(0),
        avg_response_ms: Set(0),
        last_error: Set(None),
        backoff_until: Set(None),
        last_checked_at: Set(None),
        seed_ratio_limit: Set(body.seed_ratio_limit.filter(|r| *r >= 0.0)),
        seed_time_limit_mins: Set(body.seed_time_limit_mins.filter(|m| *m >= 0)),
        season_pack_seed_time_mins: Set(body.season_pack_seed_time_mins.filter(|m| *m >= 0)),
        freeleech_mode: Set(normalize_freeleech_mode(&body.freeleech_mode)),
        skip_stalled_strikes: Set(body.skip_stalled_strikes),
        last_rss_guid: Set(None),
        last_rss_pub_date: Set(None),
        created_at: Set(now),
        updated_at: Set(now),
    }
    .insert(&state.db)
    .await
    .map_err(|e| {
        tracing::warn!(error = ?e, "failed to create indexer");
        AppError::BadRequest("Failed to create indexer (check for duplicate name or invalid settings)".to_string())
    })?;

    Ok((StatusCode::CREATED, Json(IndexerView::from_model(inserted))))
}

async fn update_indexer(
    State(state): State<Arc<AppState>>,
    auth: AuthUser,
    Path(id): Path<String>,
    Json(body): Json<UpsertIndexerRequest>,
) -> Result<Json<IndexerView>, AppError> {
    auth.require_permission("system.settings")?;
    validate_indexer_input(&body)?;

    let Some(existing) = indexers::Entity::find_by_id(&id)
        .one(&state.db)
        .await
        .map_err(|e| AppError::Internal(e.into()))?
    else {
        return Err(AppError::NotFound);
    };

    let mut active: indexers::ActiveModel = existing.into();
    active.name = Set(body.name.trim().to_string());
    active.protocol = Set(body.protocol.to_ascii_lowercase());
    active.base_url = Set(body.base_url.trim().trim_end_matches('/').to_string());
    if let Some(raw) = body.api_key.as_deref().map(str::trim) {
        if raw.is_empty() {
            active.api_key_enc = Set(None);
        } else {
            active.api_key_enc = Set(Some(
                state.secret_key.encrypt(raw).map_err(AppError::Internal)?,
            ));
        }
    }
    active.categories_json =
        Set(serde_json::to_string(&body.categories).map_err(|e| AppError::Internal(e.into()))?);
    active.enabled = Set(body.enabled);
    active.enable_rss = Set(body.enable_rss);
    active.enable_interactive_search = Set(body.enable_interactive_search);
    active.enable_automatic_search = Set(body.enable_automatic_search);
    active.priority = Set(body.priority.clamp(1, 50));
    active.rate_limit_per_min = Set(body.rate_limit_per_min.max(1));
    active.minimum_seeders = Set(body.minimum_seeders.max(0));
    active.use_proxy = Set(body.use_proxy);
    active.tags_json =
        Set(serde_json::to_string(&body.tags).map_err(|e| AppError::Internal(e.into()))?);
    active.download_client_id = Set(body
        .download_client_id
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string));
    active.api_path = Set(normalize_api_path(&body.api_path));
    active.additional_params = Set(body
        .additional_params
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string));
    active.retention_days = Set(body.retention_days.filter(|d| *d > 0));
    active.allow_insecure_tls = Set(body.allow_insecure_tls);
    active.seed_ratio_limit = Set(body.seed_ratio_limit.filter(|r| *r >= 0.0));
    active.seed_time_limit_mins = Set(body.seed_time_limit_mins.filter(|m| *m >= 0));
    active.season_pack_seed_time_mins = Set(body.season_pack_seed_time_mins.filter(|m| *m >= 0));
    active.freeleech_mode = Set(normalize_freeleech_mode(&body.freeleech_mode));
    active.skip_stalled_strikes = Set(body.skip_stalled_strikes);
    active.updated_at = Set(Utc::now().fixed_offset());

    let updated = active
        .update(&state.db)
        .await
        .map_err(|e| {
            tracing::warn!(error = ?e, indexer_id = %id, "failed to update indexer");
            AppError::BadRequest("Failed to update indexer".to_string())
        })?;

    Ok(Json(IndexerView::from_model(updated)))
}

async fn delete_indexer(
    State(state): State<Arc<AppState>>,
    auth: AuthUser,
    Path(id): Path<String>,
) -> Result<StatusCode, AppError> {
    auth.require_permission("system.settings")?;
    let res = indexers::Entity::delete_by_id(&id)
        .exec(&state.db)
        .await
        .map_err(|e| AppError::Internal(e.into()))?;
    if res.rows_affected == 0 {
        return Err(AppError::NotFound);
    }
    Ok(StatusCode::NO_CONTENT)
}

async fn reset_indexer_health(
    State(state): State<Arc<AppState>>,
    auth: AuthUser,
    Path(id): Path<String>,
) -> Result<Json<IndexerView>, AppError> {
    auth.require_permission("system.settings")?;
    let Some(existing) = indexers::Entity::find_by_id(&id)
        .one(&state.db)
        .await
        .map_err(|e| AppError::Internal(e.into()))?
    else {
        return Err(AppError::NotFound);
    };

    let mut active: indexers::ActiveModel = existing.into();
    active.consecutive_failures = Set(0);
    active.last_error = Set(None);
    active.backoff_until = Set(None);
    active.updated_at = Set(Utc::now().fixed_offset());

    let updated = active
        .update(&state.db)
        .await
        .map_err(|e| AppError::Internal(e.into()))?;

    Ok(Json(IndexerView::from_model(updated)))
}

async fn test_indexer_connection(
    State(state): State<Arc<AppState>>,
    auth: AuthUser,
    Json(body): Json<TestIndexerRequest>,
) -> Result<Json<IndexerCapabilities>, AppError> {
    auth.require_permission("system.settings")?;

    let (existing_model_for_health, protocol, base_url, api_path, api_key, allow_insecure_tls) =
        if let Some(id) = body.id.as_deref().filter(|s| !s.is_empty()) {
            let Some(existing) = indexers::Entity::find_by_id(id)
                .one(&state.db)
                .await
                .map_err(|e| AppError::Internal(e.into()))?
            else {
                return Err(AppError::NotFound);
            };
            let override_url = body
                .base_url
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty());
            let override_key = body
                .api_key
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty());
            let override_path = body
                .api_path
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty());
            let is_unsaved_override = override_url.is_some()
                || override_key.is_some()
                || override_path.is_some()
                || body.allow_insecure_tls.is_some();

            let url = override_url
                .map(str::to_string)
                .unwrap_or_else(|| existing.base_url.clone());
            let key = if let Some(raw) = override_key {
                Some(raw.to_string())
            } else if !crate::http_client::same_url_origin(&url, &existing.base_url) {
                None
            } else {
                existing.api_key_enc.as_deref().and_then(|enc| {
                    match state.secret_key.decrypt(enc) {
                        Ok(v) => Some(v),
                        Err(err) => {
                            tracing::warn!(indexer_id = %existing.id, error = ?err, "failed to decrypt indexer api_key");
                            None
                        }
                    }
                })
            };
            let proto = body
                .protocol
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .unwrap_or(&existing.protocol)
                .to_ascii_lowercase();
            let path = override_path
                .map(normalize_api_path)
                .unwrap_or_else(|| existing.api_path.clone());
            let tls = body.allow_insecure_tls.unwrap_or(existing.allow_insecure_tls);
            let health_model = if is_unsaved_override {
                None
            } else {
                Some(existing)
            };
            (health_model, proto, url, path, key, tls)
        } else {
            let url = body
                .base_url
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .ok_or_else(|| AppError::BadRequest("Indexer URL is required".to_string()))?;
            let proto = body
                .protocol
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .unwrap_or("newznab")
                .to_ascii_lowercase();
            let path = body
                .api_path
                .as_deref()
                .map(normalize_api_path)
                .unwrap_or_else(default_api_path);
            let tls = body.allow_insecure_tls.unwrap_or(false);
            (None, proto, url.to_string(), path, body.api_key, tls)
        };

    crate::http_client::reject_cloud_metadata_url(&base_url)
        .map_err(|e| AppError::BadRequest(e.to_string()))?;

    let started = std::time::Instant::now();
    let caps = client::test_indexer_with_options(
        &state.http_client,
        &protocol,
        &base_url,
        &api_path,
        api_key.as_deref(),
        allow_insecure_tls,
    )
    .await
    .map_err(|e| AppError::BadRequest(e.to_string()))?;

    if let Some(model) = existing_model_for_health {
        let elapsed_ms = started.elapsed().as_millis() as i32;
        let _ = crate::indexers::record_success(&state.db, &model.id, elapsed_ms).await;
    }

    Ok(Json(caps))
}

async fn interactive_search(
    State(state): State<Arc<AppState>>,
    auth: AuthUser,
    Json(body): Json<InteractiveSearchRequest>,
) -> Result<Json<InteractiveSearchResponse>, AppError> {
    auth.require_permission("library.view")?;
    let resp = run_interactive_search(
        &state.db,
        &state.secret_key,
        &state.http_client,
        &state.release_tokens,
        body,
    )
        .await
        .map_err(AppError::Internal)?;
    Ok(Json(resp))
}

async fn automatic_search(
    State(state): State<Arc<AppState>>,
    auth: AuthUser,
    Json(body): Json<InteractiveSearchRequest>,
) -> Result<Json<AutoSearchResponse>, AppError> {
    auth.require_permission("queue.manage")?;
    let resp = run_automatic_search(
        &state.db,
        &state.secret_key,
        &state.http_client,
        &state.release_tokens,
        Some(&state.events),
        body,
    )
    .await
    .map_err(|e| AppError::BadRequest(e.to_string()))?;

    Ok(Json(resp))
}

async fn get_prowlarr_config(
    State(state): State<Arc<AppState>>,
    auth: AuthUser,
) -> Result<Json<ProwlarrConfigView>, AppError> {
    auth.require_permission("system.settings")?;
    let cfg = prowlarr::load_config(&state.db, &state.secret_key)
        .await
        .map_err(AppError::Internal)?;
    Ok(Json(cfg))
}

async fn save_prowlarr_config(
    State(state): State<Arc<AppState>>,
    auth: AuthUser,
    Json(body): Json<SaveProwlarrConfigRequest>,
) -> Result<Json<ProwlarrConfigView>, AppError> {
    auth.require_permission("system.settings")?;
    let cfg = prowlarr::save_config(&state.db, &state.secret_key, body)
        .await
        .map_err(|e| AppError::BadRequest(e.to_string()))?;
    Ok(Json(cfg))
}

#[derive(Deserialize)]
struct DeleteProwlarrQuery {
    #[serde(default = "default_true")]
    remove_synced_indexers: bool,
}

async fn delete_prowlarr_config(
    State(state): State<Arc<AppState>>,
    auth: AuthUser,
    Query(query): Query<DeleteProwlarrQuery>,
) -> Result<Json<ProwlarrDeleteResult>, AppError> {
    auth.require_permission("system.settings")?;
    let res = prowlarr::delete_config(&state.db, &state.secret_key, query.remove_synced_indexers)
        .await
        .map_err(AppError::Internal)?;
    Ok(Json(res))
}

async fn test_prowlarr_connection(
    State(state): State<Arc<AppState>>,
    auth: AuthUser,
    Json(body): Json<TestProwlarrRequest>,
) -> Result<Json<ProwlarrTestResult>, AppError> {
    auth.require_permission("system.settings")?;
    let res = prowlarr::test_connection(&state.db, &state.secret_key, &state.http_client, body)
        .await
        .map_err(|e| AppError::BadRequest(e.to_string()))?;
    Ok(Json(res))
}

async fn sync_prowlarr(
    State(state): State<Arc<AppState>>,
    auth: AuthUser,
    body: Option<Json<SyncProwlarrRequest>>,
) -> Result<Json<ProwlarrSyncResult>, AppError> {
    auth.require_permission("system.settings")?;
    let req = body.map(|Json(b)| b).unwrap_or_default();
    let res = prowlarr::sync_from_prowlarr(&state.db, &state.secret_key, &state.http_client, req)
        .await
        .map_err(|e| AppError::BadRequest(e.to_string()))?;
    Ok(Json(res))
}

fn validate_indexer_input(body: &UpsertIndexerRequest) -> Result<(), AppError> {
    if body.name.trim().is_empty() {
        return Err(AppError::BadRequest("Indexer name is required".to_string()));
    }
    let proto = body.protocol.to_ascii_lowercase();
    if proto != "newznab" && proto != "torznab" && proto != "torrent_rss" {
        return Err(AppError::BadRequest(
            "Protocol must be 'newznab', 'torznab', or 'torrent_rss'".to_string(),
        ));
    }
    let url = body.base_url.trim();
    crate::http_client::reject_cloud_metadata_url(url)
        .map_err(|e| AppError::BadRequest(e.to_string()))?;
    if let Ok(parsed) = url::Url::parse(url) {
        if !parsed.username().is_empty() || parsed.password().is_some() {
            return Err(AppError::BadRequest(
                "Indexer base URL must not embed username/password credentials".to_string(),
            ));
        }
        if proto != "torrent_rss" && parsed.query().is_some() {
            return Err(AppError::BadRequest(
                "Indexer base URL must not contain query parameters; put API keys in the API Key field and extra parameters in Additional Parameters"
                    .to_string(),
            ));
        }
    }
    Ok(())
}

#[derive(Deserialize)]
struct UpsertReleaseProfileRequest {
    name: String,
    #[serde(default = "default_true")]
    enabled: bool,
    #[serde(default)]
    required: Vec<String>,
    #[serde(default)]
    ignored: Vec<String>,
    #[serde(default)]
    indexer_id: Option<String>,
    #[serde(default)]
    tags: Vec<String>,
}

fn validate_release_profile_input(body: &UpsertReleaseProfileRequest) -> Result<(), AppError> {
    if body.name.trim().is_empty() {
        return Err(AppError::BadRequest(
            "Release profile name is required".to_string(),
        ));
    }
    let req = normalize_terms(&body.required);
    let ign = normalize_terms(&body.ignored);
    if req.is_empty() && ign.is_empty() {
        return Err(AppError::BadRequest(
            "At least one Must Contain or Must Not Contain term is required".to_string(),
        ));
    }
    for term in req.iter().chain(ign.iter()) {
        validate_term(term).map_err(AppError::BadRequest)?;
    }
    Ok(())
}

/// List all Release Profiles (Must Contain / Must Not Contain rules).
#[utoipa::path(
    get,
    path = "/api/v1/indexers/release-profiles",
    tag = "Indexers",
    security(("BearerAuth" = []), ("ApiKeyAuth" = [])),
    responses(
        (status = 200, description = "List of release profiles", body = [ReleaseProfileRule]),
        (status = 401, description = "Unauthorized", body = ErrorEnvelope)
    )
)]
pub(crate) async fn list_release_profiles(
    State(state): State<Arc<AppState>>,
    auth: AuthUser,
) -> Result<Json<Vec<ReleaseProfileRule>>, AppError> {
    auth.require_permission("library.view")?;
    let rows = release_profiles::Entity::find()
        .order_by_asc(release_profiles::Column::Name)
        .all(&state.db)
        .await
        .map_err(|e| AppError::Internal(e.into()))?;
    Ok(Json(
        rows.into_iter()
            .map(ReleaseProfileRule::from_model)
            .collect(),
    ))
}

async fn get_release_profile(
    State(state): State<Arc<AppState>>,
    auth: AuthUser,
    Path(id): Path<String>,
) -> Result<Json<ReleaseProfileRule>, AppError> {
    auth.require_permission("library.view")?;
    let row = release_profiles::Entity::find_by_id(&id)
        .one(&state.db)
        .await
        .map_err(|e| AppError::Internal(e.into()))?
        .ok_or(AppError::NotFound)?;
    Ok(Json(ReleaseProfileRule::from_model(row)))
}

async fn create_release_profile(
    State(state): State<Arc<AppState>>,
    auth: AuthUser,
    Json(body): Json<UpsertReleaseProfileRequest>,
) -> Result<(StatusCode, Json<ReleaseProfileRule>), AppError> {
    auth.require_permission("system.settings")?;
    validate_release_profile_input(&body)?;

    let indexer_id = body
        .indexer_id
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string);
    if let Some(ref idx_id) = indexer_id
        && indexers::Entity::find_by_id(idx_id)
            .one(&state.db)
            .await
            .map_err(|e| AppError::Internal(e.into()))?
            .is_none()
    {
        return Err(AppError::BadRequest(format!(
            "Scoped indexer `{idx_id}` not found"
        )));
    }

    let now = Utc::now().fixed_offset();
    let required = normalize_terms(&body.required);
    let ignored = normalize_terms(&body.ignored);
    let tags = normalize_terms(&body.tags);

    let model = release_profiles::ActiveModel {
        id: Set(Uuid::new_v4().to_string()),
        name: Set(body.name.trim().to_string()),
        enabled: Set(body.enabled),
        required_json: Set(serde_json::to_string(&required).unwrap_or_else(|_| "[]".to_string())),
        ignored_json: Set(serde_json::to_string(&ignored).unwrap_or_else(|_| "[]".to_string())),
        indexer_id: Set(indexer_id),
        tags_json: Set(serde_json::to_string(&tags).unwrap_or_else(|_| "[]".to_string())),
        created_at: Set(now),
        updated_at: Set(now),
    }
    .insert(&state.db)
    .await
    .map_err(|e| AppError::Internal(e.into()))?;

    Ok((StatusCode::CREATED, Json(ReleaseProfileRule::from_model(model))))
}

async fn update_release_profile(
    State(state): State<Arc<AppState>>,
    auth: AuthUser,
    Path(id): Path<String>,
    Json(body): Json<UpsertReleaseProfileRequest>,
) -> Result<Json<ReleaseProfileRule>, AppError> {
    auth.require_permission("system.settings")?;
    validate_release_profile_input(&body)?;

    let existing = release_profiles::Entity::find_by_id(&id)
        .one(&state.db)
        .await
        .map_err(|e| AppError::Internal(e.into()))?
        .ok_or(AppError::NotFound)?;

    let indexer_id = body
        .indexer_id
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string);
    if let Some(ref idx_id) = indexer_id
        && indexers::Entity::find_by_id(idx_id)
            .one(&state.db)
            .await
            .map_err(|e| AppError::Internal(e.into()))?
            .is_none()
    {
        return Err(AppError::BadRequest(format!(
            "Scoped indexer `{idx_id}` not found"
        )));
    }

    let now = Utc::now().fixed_offset();
    let required = normalize_terms(&body.required);
    let ignored = normalize_terms(&body.ignored);
    let tags = normalize_terms(&body.tags);

    let mut active: release_profiles::ActiveModel = existing.into();
    active.name = Set(body.name.trim().to_string());
    active.enabled = Set(body.enabled);
    active.required_json =
        Set(serde_json::to_string(&required).unwrap_or_else(|_| "[]".to_string()));
    active.ignored_json =
        Set(serde_json::to_string(&ignored).unwrap_or_else(|_| "[]".to_string()));
    active.indexer_id = Set(indexer_id);
    active.tags_json = Set(serde_json::to_string(&tags).unwrap_or_else(|_| "[]".to_string()));
    active.updated_at = Set(now);

    let updated = active
        .update(&state.db)
        .await
        .map_err(|e| AppError::Internal(e.into()))?;
    Ok(Json(ReleaseProfileRule::from_model(updated)))
}

async fn delete_release_profile(
    State(state): State<Arc<AppState>>,
    auth: AuthUser,
    Path(id): Path<String>,
) -> Result<StatusCode, AppError> {
    auth.require_permission("system.settings")?;
    let res = release_profiles::Entity::delete_by_id(&id)
        .exec(&state.db)
        .await
        .map_err(|e| AppError::Internal(e.into()))?;
    if res.rows_affected == 0 {
        return Err(AppError::NotFound);
    }
    Ok(StatusCode::NO_CONTENT)
}

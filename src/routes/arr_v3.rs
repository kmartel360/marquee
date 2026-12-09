use std::collections::BTreeMap;
use std::sync::Arc;

use axum::{
    Json, Router,
    extract::{FromRequestParts, Path, State},
    http::{StatusCode, request::Parts},
    routing::{get, put},
};
use chrono::Utc;
use sea_orm::{ActiveModelTrait, EntityTrait, QueryOrder, Set};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use uuid::Uuid;

use crate::{
    auth::extractor::{AuthUser, authenticate_api_key},
    db::entities::{custom_formats, delay_profiles, quality_profiles},
    error::AppError,
    middleware::security::API_KEY_HEADER_NAME,
    quality::{
        CANONICAL_QUALITIES, CustomFormat, FormatCondition, GlobalSizeLimits, QualityProfile,
        QualityTierConfig, load_global_size_limits, normalize_external_quality,
        save_global_size_limits,
        sync::{build_canonical_tiers, map_arr_numeric_field, map_trash_implementation},
    },
    routes::AppState,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ArrFlavor {
    Radarr,
    Sonarr,
    Unified,
}

impl ArrFlavor {
    fn app_name(self) -> &'static str {
        match self {
            Self::Sonarr => "Sonarr",
            Self::Radarr | Self::Unified => "Radarr",
        }
    }

    fn version(self) -> &'static str {
        match self {
            Self::Sonarr => "4.0.10.2544",
            Self::Radarr | Self::Unified => "5.14.0.9383",
        }
    }

    fn media_type(self) -> &'static str {
        match self {
            Self::Radarr => "movies",
            Self::Sonarr => "tv",
            Self::Unified => "any",
        }
    }

    fn url_base(self) -> &'static str {
        match self {
            Self::Radarr => "/radarr",
            Self::Sonarr => "/sonarr",
            Self::Unified => "",
        }
    }
}

/// Extractor for `/api/v3/*` routes supporting both `X-Api-Key` header and `?apikey=` query param.
pub struct ArrAuth(pub AuthUser);

impl FromRequestParts<Arc<AppState>> for ArrAuth {
    type Rejection = AppError;

    async fn from_request_parts(
        parts: &mut Parts,
        state: &Arc<AppState>,
    ) -> Result<Self, Self::Rejection> {
        // 1. Check X-Api-Key header
        if let Some(val) = parts.headers.get(API_KEY_HEADER_NAME) {
            let raw = val
                .to_str()
                .ok()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .ok_or_else(|| AppError::Unauthorized("Invalid API key".to_string()))?;
            let user = authenticate_api_key(state, raw).await?;
            return Ok(Self(user));
        }

        // 2. Check `?apikey=` query parameter (used by Profilarr / Recyclarr / Sonarr/Radarr clients)
        if let Some(query) = parts.uri.query() {
            for (k, v) in url::form_urlencoded::parse(query.as_bytes()) {
                if k.eq_ignore_ascii_case("apikey") && !v.trim().is_empty() {
                    let user = authenticate_api_key(state, v.trim()).await?;
                    return Ok(Self(user));
                }
            }
        }

        Err(AppError::Unauthorized(
            "API key required via X-Api-Key header or ?apikey= parameter".to_string(),
        ))
    }
}

/// Deterministic positive 31-bit integer ID derived from a Marquee UUID so Profilarr/Recyclarr
/// see stable integer IDs across restarts without requiring a schema migration.
pub fn uuid_to_arr_id(uuid: &str) -> i32 {
    let digest = Sha256::digest(uuid.as_bytes());
    let raw = u32::from_be_bytes([digest[0], digest[1], digest[2], digest[3]]) & 0x7FFF_FFFF;
    if raw == 0 { 1 } else { raw as i32 }
}

/// Stable quality IDs matching canonical tier index (1-based).
pub fn canonical_quality_id_pub(canonical: &str) -> i32 {
    canonical_quality_id(canonical)
}

fn canonical_quality_id(canonical: &str) -> i32 {
    CANONICAL_QUALITIES
        .iter()
        .position(|q| q.eq_ignore_ascii_case(canonical))
        .map(|i| (i + 1) as i32)
        .unwrap_or(99)
}

fn canonical_from_quality_id(id: i32) -> Option<&'static str> {
    if id <= 0 {
        return None;
    }
    CANONICAL_QUALITIES.get((id - 1) as usize).copied()
}

pub fn router(flavor: ArrFlavor) -> Router<Arc<AppState>> {
    Router::new()
        .route(
            "/system/status",
            get(move |state: State<Arc<AppState>>, auth: ArrAuth| async move {
                system_status(state, auth, flavor).await
            }),
        )
        .route(
            "/customformat",
            get(move |state: State<Arc<AppState>>, auth: ArrAuth| async move {
                list_custom_formats(state, auth, flavor).await
            })
            .post(
                move |state: State<Arc<AppState>>,
                      auth: ArrAuth,
                      body: Json<ArrCustomFormat>| async move {
                    create_custom_format(state, auth, flavor, body).await
                },
            ),
        )
        .route("/customformat/schema", get(custom_format_schema))
        .route(
            "/customformat/{id}",
            get(
                move |state: State<Arc<AppState>>, auth: ArrAuth, path: Path<i32>| async move {
                    get_custom_format(state, auth, flavor, path).await
                },
            )
            .put(
                move |state: State<Arc<AppState>>,
                      auth: ArrAuth,
                      path: Path<i32>,
                      body: Json<ArrCustomFormat>| async move {
                    update_custom_format(state, auth, flavor, path, body).await
                },
            )
            .delete(delete_custom_format),
        )
        .route(
            "/qualityprofile",
            get(move |state: State<Arc<AppState>>, auth: ArrAuth| async move {
                list_quality_profiles(state, auth, flavor).await
            })
            .post(
                move |state: State<Arc<AppState>>,
                      auth: ArrAuth,
                      body: Json<ArrQualityProfile>| async move {
                    create_quality_profile(state, auth, flavor, body).await
                },
            ),
        )
        .route("/qualityprofile/schema", get(quality_profile_schema))
        .route(
            "/qualityprofile/{id}",
            get(get_quality_profile)
                .put(
                    move |state: State<Arc<AppState>>,
                          auth: ArrAuth,
                          path: Path<i32>,
                          body: Json<ArrQualityProfile>| async move {
                        update_quality_profile(state, auth, flavor, path, body).await
                    },
                )
                .delete(delete_quality_profile),
        )
        .route("/qualitydefinition", get(list_quality_definitions))
        .route("/qualitydefinition/update", put(bulk_update_quality_definitions))
        .route(
            "/qualitydefinition/{id}",
            get(get_quality_definition).put(update_quality_definition),
        )
        .route(
            "/delayprofile",
            get(list_delay_profiles).post(create_delay_profile),
        )
        .route(
            "/delayprofile/{id}",
            get(get_delay_profile)
                .put(update_delay_profile)
                .delete(delete_delay_profile),
        )
        .route(
            "/releaseprofile",
            get(list_release_profiles).post(create_release_profile),
        )
        .route(
            "/releaseprofile/{id}",
            get(get_release_profile)
                .put(update_release_profile)
                .delete(delete_release_profile),
        )
        // Wave 1 read-only Arr v3 endpoints (Bazarr, Homepage / Homarr / Organizr)
        .route(
            "/rootfolder",
            get(move |state, auth| async move {
                super::arr_v3_read::list_root_folders(state, auth, flavor).await
            }),
        )
        .route(
            "/tag",
            get(super::arr_v3_read::list_tags).post(super::arr_v3_write::create_tag),
        )
        .route(
            "/tag/{id}",
            get(super::arr_v3_write::get_tag)
                .put(super::arr_v3_write::update_tag)
                .delete(super::arr_v3_write::delete_tag),
        )
        .route(
            "/movie",
            get(super::arr_v3_read::list_movies)
                .post(super::arr_v3_write::add_movie)
                .put(super::arr_v3_write::update_movie_from_body),
        )
        .route("/movie/lookup", get(super::arr_v3_write::lookup_movies))
        .route(
            "/movie/lookup/tmdb",
            get(super::arr_v3_write::lookup_movie_by_tmdb),
        )
        .route(
            "/movie/lookup/imdb",
            get(super::arr_v3_write::lookup_movie_by_imdb),
        )
        .route(
            "/movie/{id}",
            get(super::arr_v3_read::get_movie)
                .put(super::arr_v3_write::update_movie)
                .delete(super::arr_v3_write::delete_movie),
        )
        .route("/moviefile", get(super::arr_v3_read::list_movie_files))
        .route(
            "/moviefile/{id}",
            get(super::arr_v3_read::get_movie_file).delete(super::arr_v3_write::delete_movie_file),
        )
        .route(
            "/series",
            get(super::arr_v3_read::list_series)
                .post(super::arr_v3_write::add_series)
                .put(super::arr_v3_write::update_series_from_body),
        )
        .route("/series/lookup", get(super::arr_v3_write::lookup_series))
        .route(
            "/series/{id}",
            get(super::arr_v3_read::get_series)
                .put(super::arr_v3_write::update_series)
                .delete(super::arr_v3_write::delete_series),
        )
        .route("/episode", get(super::arr_v3_read::list_episodes))
        .route(
            "/episode/monitor",
            put(super::arr_v3_write::monitor_episodes),
        )
        .route("/episodefile", get(super::arr_v3_read::list_episode_files))
        .route(
            "/episodefile/{id}",
            get(super::arr_v3_read::get_episode_file)
                .delete(super::arr_v3_write::delete_episode_file),
        )
        .route(
            "/config/naming",
            get(move |state, auth| async move {
                super::arr_v3_write::get_naming_config(state, auth, flavor).await
            })
            .put(move |state, auth, body| async move {
                super::arr_v3_write::update_naming_config(state, auth, flavor, body).await
            }),
        )
        .route(
            "/config/naming/{id}",
            get(move |state, auth, _path: Path<i32>| async move {
                super::arr_v3_write::get_naming_config(state, auth, flavor).await
            })
            .put(move |state, auth, _path: Path<i32>, body| async move {
                super::arr_v3_write::update_naming_config(state, auth, flavor, body).await
            }),
        )
        .route(
            "/config/mediamanagement",
            get(super::arr_v3_write::get_media_management_config)
                .put(super::arr_v3_write::update_media_management_config),
        )
        .route(
            "/config/mediamanagement/{id}",
            get(
                move |state, auth, _path: Path<i32>| async move {
                    super::arr_v3_write::get_media_management_config(state, auth).await
                },
            )
            .put(move |state, auth, _path: Path<i32>, body| async move {
                super::arr_v3_write::update_media_management_config(state, auth, body).await
            }),
        )
        .route(
            "/command",
            get(super::arr_v3_write::list_commands).post(move |state, auth, body| async move {
                super::arr_v3_write::run_command(state, auth, flavor, body).await
            }),
        )
        .route("/command/{id}", get(super::arr_v3_write::get_command))
        .route(
            "/queue",
            get(move |state, auth, query| async move {
                super::arr_v3_read::list_queue(state, auth, flavor, query).await
            }),
        )
        .route(
            "/queue/{id}",
            axum::routing::delete(super::arr_v3_write::delete_queue_item),
        )
        .route(
            "/queue/details",
            get(move |state, auth| async move {
                super::arr_v3_read::queue_details(state, auth, flavor).await
            }),
        )
        .route(
            "/queue/status",
            get(move |state, auth| async move {
                super::arr_v3_read::queue_status(state, auth, flavor).await
            }),
        )
        .route(
            "/calendar",
            get(move |state, auth, query| async move {
                super::arr_v3_read::list_calendar(state, auth, flavor, query).await
            }),
        )
        .route("/health", get(super::arr_v3_read::list_health))
        .route(
            "/history",
            get(move |state, auth, query| async move {
                super::arr_v3_read::list_history(state, auth, flavor, query).await
            }),
        )
        .route("/language", get(super::arr_v3_read::list_languages))
        .route("/language/{id}", get(super::arr_v3_read::get_language))
        .route(
            "/languageprofile",
            get(super::arr_v3_read::list_language_profiles),
        )
        .route("/diskspace", get(super::arr_v3_read::get_diskspace))
        .route(
            "/wanted/missing",
            get(move |state, auth, query| async move {
                super::arr_v3_read::list_wanted_missing(state, auth, flavor, query).await
            }),
        )
        .route(
            "/wanted/cutoff",
            get(move |state, auth, query| async move {
                super::arr_v3_read::list_wanted_cutoff(state, auth, flavor, query).await
            }),
        )
        .route("/parse", get(super::arr_v3_read::parse_release))
        .fallback(arr_v3_not_found)
}

/// Standard Radarr/Sonarr `/api` version discovery payload.
pub async fn api_version_info() -> Json<serde_json::Value> {
    Json(serde_json::json!({
        "current": "v3",
        "deprecated": []
    }))
}

async fn custom_format_schema(
    ArrAuth(auth): ArrAuth,
) -> Result<Json<serde_json::Value>, AppError> {
    auth.require_permission("library.view")?;
    Ok(Json(serde_json::json!([
        {
            "name": "Release Title",
            "implementation": "ReleaseTitleSpecification",
            "implementationName": "Release Title",
            "negate": false,
            "required": false,
            "fields": [{ "order": 0, "name": "value", "label": "Regular Expression", "type": "textbox", "value": "" }]
        },
        {
            "name": "Release Group",
            "implementation": "ReleaseGroupSpecification",
            "implementationName": "Release Group",
            "negate": false,
            "required": false,
            "fields": [{ "order": 0, "name": "value", "label": "Regular Expression", "type": "textbox", "value": "" }]
        },
        {
            "name": "Source",
            "implementation": "SourceSpecification",
            "implementationName": "Source",
            "negate": false,
            "required": false,
            "fields": [{ "order": 0, "name": "value", "label": "Source", "type": "select", "value": 0 }]
        },
        {
            "name": "Resolution",
            "implementation": "ResolutionSpecification",
            "implementationName": "Resolution",
            "negate": false,
            "required": false,
            "fields": [{ "order": 0, "name": "value", "label": "Resolution", "type": "select", "value": 1080 }]
        },
        {
            "name": "Quality Modifier",
            "implementation": "QualityModifierSpecification",
            "implementationName": "Quality Modifier",
            "negate": false,
            "required": false,
            "fields": [{ "order": 0, "name": "value", "label": "Quality Modifier", "type": "select", "value": 0 }]
        },
        {
            "name": "Language",
            "implementation": "LanguageSpecification",
            "implementationName": "Language",
            "negate": false,
            "required": false,
            "fields": [{ "order": 0, "name": "value", "label": "Language", "type": "select", "value": 1 }]
        },
        {
            "name": "Indexer Flag",
            "implementation": "IndexerFlagSpecification",
            "implementationName": "Indexer Flag",
            "negate": false,
            "required": false,
            "fields": [{ "order": 0, "name": "value", "label": "Flag", "type": "select", "value": 0 }]
        },
        {
            "name": "Size",
            "implementation": "SizeSpecification",
            "implementationName": "Size",
            "negate": false,
            "required": false,
            "fields": [
                { "order": 0, "name": "min", "label": "Minimum Size", "type": "number", "value": 0 },
                { "order": 1, "name": "max", "label": "Maximum Size", "type": "number", "value": 100 }
            ]
        }
    ])))
}

async fn arr_v3_not_found() -> (StatusCode, Json<serde_json::Value>) {
    (
        StatusCode::NOT_FOUND,
        Json(serde_json::json!({
            "message": "NotFound",
            "error": "Arr v3 endpoint not found",
            "code": "not_found"
        })),
    )
}

// ============================================================================
// System Status
// ============================================================================

async fn system_status(
    State(state): State<Arc<AppState>>,
    ArrAuth(auth): ArrAuth,
    flavor: ArrFlavor,
) -> Result<Json<serde_json::Value>, AppError> {
    auth.require_permission("library.view")?;
    let base_path = state.proxy_config.snapshot().base_path;
    let url_base = format!("{}{}", base_path, flavor.url_base());
    Ok(Json(serde_json::json!({
        "appName": flavor.app_name(),
        "instanceName": format!("Marquee ({})", flavor.app_name()),
        "version": flavor.version(),
        "buildTime": "2026-01-01T00:00:00Z",
        "isDebug": false,
        "isProduction": true,
        "isAdmin": true,
        "isUserInteractive": false,
        "startupPath": "/app",
        "appData": "/config",
        "osName": std::env::consts::OS,
        "osVersion": "1.0",
        "isNetCore": true,
        "isLinux": cfg!(target_os = "linux"),
        "isOsx": cfg!(target_os = "macos"),
        "isWindows": cfg!(target_os = "windows"),
        "isDocker": true,
        "mode": "console",
        "branch": "main",
        "authentication": "apiKey",
        "sqliteVersion": "3.45.0",
        "urlBase": url_base,
        "runtimeVersion": "8.0.0",
        "runtimeName": "marquee"
    })))
}

// ============================================================================
// Custom Formats (`/api/v3/customformat`)
// ============================================================================

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct ArrCustomFormat {
    #[serde(default)]
    id: i32,
    name: String,
    #[serde(default)]
    include_custom_format_when_renaming: bool,
    #[serde(default)]
    specifications: Vec<ArrSpecification>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct ArrSpecification {
    #[serde(default)]
    name: String,
    #[serde(default = "default_release_title_impl")]
    implementation: String,
    #[serde(default)]
    implementation_name: Option<String>,
    #[serde(default)]
    negate: bool,
    #[serde(default)]
    required: bool,
    /// Radarr/Sonarr v3 uses an array of `{ name, value }` objects; TRaSH uses `{ value: ... }`.
    #[serde(default)]
    fields: serde_json::Value,
}

fn default_release_title_impl() -> String {
    "ReleaseTitleSpecification".to_string()
}

fn condition_to_arr_impl(cond_type: &str, pattern: &str) -> &'static str {
    match cond_type {
        "release_group" => "ReleaseGroupSpecification",
        "resolution" => "ResolutionSpecification",
        "source" => {
            if pattern.eq_ignore_ascii_case("remux") {
                "QualityModifierSpecification"
            } else {
                "SourceSpecification"
            }
        }
        "edition" => "EditionSpecification",
        "size" => "SizeSpecification",
        _ => "ReleaseTitleSpecification",
    }
}

fn condition_to_arr_fields(cond_type: &str, pattern: &str, flavor: ArrFlavor) -> serde_json::Value {
    match cond_type {
        "size" => {
            let parts: Vec<&str> = pattern.split("..").collect();
            if parts.len() == 2
                && let (Ok(min), Ok(max)) = (
                    parts[0].trim().parse::<f64>(),
                    parts[1].trim().parse::<f64>(),
                )
            {
                return serde_json::json!([
                    { "name": "min", "value": min },
                    { "name": "max", "value": max }
                ]);
            }
            serde_json::json!([{ "name": "value", "value": pattern }])
        }
        "resolution" => {
            let stripped = pattern.trim().trim_end_matches(['p', 'P']);
            if let Ok(num) = stripped.parse::<i64>() {
                return serde_json::json!([{ "name": "value", "value": num }]);
            }
            serde_json::json!([{ "name": "value", "value": pattern }])
        }
        "source" => {
            let lower = pattern.trim().to_ascii_lowercase();
            let numeric = if flavor == ArrFlavor::Sonarr {
                match lower.as_str() {
                    "hdtv" => Some(1),
                    "raw-?hd" | "rawhd" => Some(2),
                    "web-?dl" | "web-dl" | "webdl" => Some(3),
                    "webrip" => Some(4),
                    "dvd" => Some(5),
                    "bluray" | "blu-ray" => Some(6),
                    "remux" => Some(7),
                    _ => None,
                }
            } else {
                match lower.as_str() {
                    "cam" => Some(1),
                    "telesync" | "ts" => Some(2),
                    "telecine" => Some(3),
                    "workprint" => Some(4),
                    "dvd" => Some(5),
                    "hdtv" => Some(6),
                    "web-?dl" | "web-dl" | "webdl" => Some(7),
                    "webrip" => Some(8),
                    "bluray" | "blu-ray" => Some(9),
                    "remux" => Some(5),
                    _ => None,
                }
            };
            if let Some(n) = numeric {
                serde_json::json!([{ "name": "value", "value": n }])
            } else {
                serde_json::json!([{ "name": "value", "value": pattern }])
            }
        }
        _ => serde_json::json!([{ "name": "value", "value": pattern }]),
    }
}

fn cf_to_arr(cf: &CustomFormat, flavor: ArrFlavor) -> ArrCustomFormat {
    ArrCustomFormat {
        id: uuid_to_arr_id(&cf.id),
        name: cf.name.clone(),
        include_custom_format_when_renaming: cf.include_when_renaming,
        specifications: cf
            .conditions
            .iter()
            .map(|c| {
                let impl_name = condition_to_arr_impl(&c.condition_type, &c.pattern);
                ArrSpecification {
                    name: c.name.clone(),
                    implementation: impl_name.to_string(),
                    implementation_name: Some(impl_name.to_string()),
                    negate: c.negate,
                    required: c.required,
                    fields: condition_to_arr_fields(&c.condition_type, &c.pattern, flavor),
                }
            })
            .collect(),
    }
}

fn extract_arr_field<'a>(fields: &'a serde_json::Value, key: &str) -> Option<&'a serde_json::Value> {
    if let Some(arr) = fields.as_array() {
        arr.iter()
            .find(|item| {
                item.get("name")
                    .and_then(|n| n.as_str())
                    .is_some_and(|n| n.eq_ignore_ascii_case(key))
            })
            .and_then(|item| item.get("value"))
    } else {
        fields.get(key)
    }
}

fn arr_specs_to_conditions(specs: &[ArrSpecification], flavor: ArrFlavor) -> Vec<FormatCondition> {
    let is_sonarr = flavor == ArrFlavor::Sonarr;
    specs
        .iter()
        .filter_map(|spec| {
            let name = if spec.name.trim().is_empty() {
                spec.implementation.clone()
            } else {
                spec.name.clone()
            };

            if spec.implementation.eq_ignore_ascii_case("SizeSpecification") {
                let min = extract_arr_field(&spec.fields, "min").and_then(|v| v.as_f64());
                let max = extract_arr_field(&spec.fields, "max").and_then(|v| v.as_f64());
                if min.is_some() || max.is_some() {
                    let min_v = min.unwrap_or(0.0);
                    let max_v = max.unwrap_or(0.0);
                    return Some(FormatCondition {
                        name,
                        condition_type: "size".to_string(),
                        pattern: format!("{min_v}..{max_v}"),
                        negate: spec.negate,
                        required: spec.required,
                    });
                }
            }

            let val = extract_arr_field(&spec.fields, "value")?;

            let pattern = match val {
                serde_json::Value::String(s) => s.clone(),
                serde_json::Value::Number(n) => {
                    map_arr_numeric_field(&spec.implementation, n, is_sonarr)?
                }
                _ => return None,
            };
            if pattern.trim().is_empty() {
                return None;
            }
            Some(FormatCondition {
                name,
                condition_type: map_trash_implementation(&spec.implementation).to_string(),
                pattern,
                negate: spec.negate,
                required: spec.required,
            })
        })
        .collect()
}

async fn list_custom_formats(
    State(state): State<Arc<AppState>>,
    ArrAuth(auth): ArrAuth,
    flavor: ArrFlavor,
) -> Result<Json<Vec<ArrCustomFormat>>, AppError> {
    auth.require_permission("library.view")?;
    let rows = custom_formats::Entity::find()
        .order_by_asc(custom_formats::Column::Name)
        .all(&state.db)
        .await
        .map_err(|e| AppError::Internal(e.into()))?;
    Ok(Json(
        rows.into_iter()
            .map(|m| cf_to_arr(&CustomFormat::from_model(m), flavor))
            .collect(),
    ))
}

async fn get_custom_format(
    State(state): State<Arc<AppState>>,
    ArrAuth(auth): ArrAuth,
    flavor: ArrFlavor,
    Path(id): Path<i32>,
) -> Result<Json<ArrCustomFormat>, AppError> {
    auth.require_permission("library.view")?;
    let rows = custom_formats::Entity::find()
        .all(&state.db)
        .await
        .map_err(|e| AppError::Internal(e.into()))?;
    let found = rows
        .into_iter()
        .find(|m| uuid_to_arr_id(&m.id) == id)
        .ok_or(AppError::NotFound)?;
    Ok(Json(cf_to_arr(&CustomFormat::from_model(found), flavor)))
}

async fn create_custom_format(
    State(state): State<Arc<AppState>>,
    ArrAuth(auth): ArrAuth,
    flavor: ArrFlavor,
    Json(body): Json<ArrCustomFormat>,
) -> Result<(StatusCode, Json<ArrCustomFormat>), AppError> {
    auth.require_permission("system.settings")?;
    let name = body.name.trim();
    if name.is_empty() {
        return Err(AppError::BadRequest("Custom format name is required".to_string()));
    }
    let conditions = arr_specs_to_conditions(&body.specifications, flavor);
    let now = Utc::now().fixed_offset();
    let id = Uuid::new_v4().to_string();

    let inserted = custom_formats::ActiveModel {
        id: Set(id),
        name: Set(name.to_string()),
        description: Set(Some("Synced via Profilarr / Arr v3 API".to_string())),
        include_when_renaming: Set(body.include_custom_format_when_renaming),
        conditions_json: Set(
            serde_json::to_string(&conditions).map_err(|e| AppError::Internal(e.into()))?
        ),
        source: Set("profilarr".to_string()),
        external_id: Set(Some(format!(
            "arrv3:{}",
            name.to_ascii_lowercase().replace(' ', "-")
        ))),
        created_at: Set(now),
        updated_at: Set(now),
    }
    .insert(&state.db)
    .await
    .map_err(|e| {
        tracing::warn!(error = ?e, "failed to create custom format via arr_v3");
        AppError::BadRequest("Failed to create custom format (name may already exist)".to_string())
    })?;

    Ok((
        StatusCode::CREATED,
        Json(cf_to_arr(&CustomFormat::from_model(inserted), flavor)),
    ))
}

async fn update_custom_format(
    State(state): State<Arc<AppState>>,
    ArrAuth(auth): ArrAuth,
    flavor: ArrFlavor,
    Path(id): Path<i32>,
    Json(body): Json<ArrCustomFormat>,
) -> Result<Json<ArrCustomFormat>, AppError> {
    auth.require_permission("system.settings")?;
    let rows = custom_formats::Entity::find()
        .all(&state.db)
        .await
        .map_err(|e| AppError::Internal(e.into()))?;
    let existing = rows
        .into_iter()
        .find(|m| uuid_to_arr_id(&m.id) == id)
        .ok_or(AppError::NotFound)?;

    let name = body.name.trim().to_string();
    if name.is_empty() {
        return Err(AppError::BadRequest(
            "Custom format name is required".to_string(),
        ));
    }

    let conditions = arr_specs_to_conditions(&body.specifications, flavor);
    let mut active: custom_formats::ActiveModel = existing.into();
    active.name = Set(name);
    active.include_when_renaming = Set(body.include_custom_format_when_renaming);
    active.conditions_json =
        Set(serde_json::to_string(&conditions).map_err(|e| AppError::Internal(e.into()))?);
    active.updated_at = Set(Utc::now().fixed_offset());

    let updated = active
        .update(&state.db)
        .await
        .map_err(|e| AppError::BadRequest(format!("Failed to update custom format: {e}")))?;
    crate::library::lifecycle::invalidate_all_cutoff_met(&state.db).await;
    Ok(Json(cf_to_arr(&CustomFormat::from_model(updated), flavor)))
}

async fn delete_custom_format(
    State(state): State<Arc<AppState>>,
    ArrAuth(auth): ArrAuth,
    Path(id): Path<i32>,
) -> Result<StatusCode, AppError> {
    auth.require_permission("system.settings")?;
    let rows = custom_formats::Entity::find()
        .all(&state.db)
        .await
        .map_err(|e| AppError::Internal(e.into()))?;
    let existing = rows
        .into_iter()
        .find(|m| uuid_to_arr_id(&m.id) == id)
        .ok_or(AppError::NotFound)?;
    custom_formats::Entity::delete_by_id(existing.id)
        .exec(&state.db)
        .await
        .map_err(|e| AppError::Internal(e.into()))?;
    crate::library::lifecycle::invalidate_all_cutoff_met(&state.db).await;
    Ok(StatusCode::OK)
}

// ============================================================================
// Quality Profiles (`/api/v3/qualityprofile`)
// ============================================================================

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct ArrQualityProfile {
    #[serde(default)]
    id: i32,
    name: String,
    #[serde(default = "default_true")]
    upgrade_allowed: bool,
    #[serde(default)]
    cutoff: i32,
    #[serde(default)]
    items: Vec<ArrQualityItem>,
    #[serde(default)]
    min_format_score: i32,
    #[serde(default)]
    cutoff_format_score: i32,
    #[serde(default = "default_one")]
    min_upgrade_format_score: i32,
    #[serde(default)]
    format_items: Vec<ArrFormatItem>,
    #[serde(default)]
    language: Option<serde_json::Value>,
}

fn default_true() -> bool {
    true
}

fn default_one() -> i32 {
    1
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct ArrQualityItem {
    #[serde(default)]
    id: Option<i32>,
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    quality: Option<ArrQualityRef>,
    #[serde(default)]
    items: Vec<ArrQualityItem>,
    #[serde(default)]
    allowed: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct ArrQualityRef {
    #[serde(default)]
    id: i32,
    name: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct ArrFormatItem {
    format: i32,
    #[serde(default)]
    name: String,
    #[serde(default)]
    score: i32,
}

fn profile_to_arr(profile: &QualityProfile, all_cfs: &[CustomFormat]) -> ArrQualityProfile {
    // Emit grouped qualities as real Radarr/Sonarr v3 quality groups so Recyclarr/Profilarr
    // preserve Quality Groups across round-trips.
    let mut items: Vec<ArrQualityItem> = Vec::new();
    let mut emitted_groups: std::collections::HashSet<String> = std::collections::HashSet::new();
    let mut next_group_id: i32 = 1000;
    let mut cutoff_id = canonical_quality_id(&profile.cutoff_quality);

    for q in &profile.qualities {
        if let Some(grp_name) = q.group.as_deref().map(str::trim).filter(|g| !g.is_empty()) {
            let key = grp_name.to_ascii_lowercase();
            if !emitted_groups.insert(key.clone()) {
                continue;
            }
            let gid = next_group_id;
            next_group_id += 1;
            let members: Vec<&QualityTierConfig> = profile
                .qualities
                .iter()
                .filter(|m| {
                    m.group
                        .as_deref()
                        .map(str::trim)
                        .is_some_and(|g| g.eq_ignore_ascii_case(grp_name))
                })
                .collect();
            let group_allowed = members.iter().any(|m| m.allowed);
            if grp_name.eq_ignore_ascii_case(&profile.cutoff_quality)
                || members
                    .iter()
                    .any(|m| m.name.eq_ignore_ascii_case(&profile.cutoff_quality))
            {
                cutoff_id = gid;
            }
            let sub_items = members
                .into_iter()
                .map(|m| ArrQualityItem {
                    id: None,
                    name: None,
                    quality: Some(ArrQualityRef {
                        id: canonical_quality_id(&m.name),
                        name: m.name.clone(),
                    }),
                    items: Vec::new(),
                    allowed: m.allowed,
                })
                .collect();
            items.push(ArrQualityItem {
                id: Some(gid),
                name: Some(grp_name.to_string()),
                quality: None,
                items: sub_items,
                allowed: group_allowed,
            });
        } else {
            let qid = canonical_quality_id(&q.name);
            items.push(ArrQualityItem {
                id: None,
                name: None,
                quality: Some(ArrQualityRef {
                    id: qid,
                    name: q.name.clone(),
                }),
                items: Vec::new(),
                allowed: q.allowed,
            });
        }
    }

    let format_items: Vec<ArrFormatItem> = all_cfs
        .iter()
        .map(|cf| ArrFormatItem {
            format: uuid_to_arr_id(&cf.id),
            name: cf.name.clone(),
            score: profile.format_scores.get(&cf.id).copied().unwrap_or(0),
        })
        .collect();

    ArrQualityProfile {
        id: uuid_to_arr_id(&profile.id),
        name: profile.name.clone(),
        upgrade_allowed: profile.upgrade_allowed,
        cutoff: cutoff_id,
        items,
        min_format_score: profile.min_format_score,
        cutoff_format_score: profile.cutoff_format_score,
        min_upgrade_format_score: profile.min_upgrade_increment,
        format_items,
        language: Some(serde_json::json!({ "id": 1, "name": "English" })),
    }
}

fn collect_arr_items(
    items: &[ArrQualityItem],
    parent_allowed: bool,
    out: &mut BTreeMap<String, QualityTierConfig>,
    group_id_to_quality: &mut BTreeMap<i32, String>,
) {
    for item in items {
        let effective_allowed = parent_allowed && item.allowed;
        if let Some(qref) = &item.quality {
            if let Some(canon) = normalize_external_quality(&qref.name)
                .or_else(|| canonical_from_quality_id(qref.id).map(str::to_string))
            {
                group_id_to_quality.insert(qref.id, canon.clone());
                out.insert(
                    canon.clone(),
                    QualityTierConfig {
                        name: canon,
                        allowed: effective_allowed,
                        min_mb_per_min: None,
                        max_mb_per_min: None,
                        group: None,
                    },
                );
            }
        } else if !item.items.is_empty() {
            // Radarr/Sonarr orders merged quality groups lowest-to-highest (e.g. SDTV/DVD first),
            // whereas CANONICAL_QUALITIES is ordered highest-to-lowest. Pick the highest-priority
            // canonical quality in the group as the representative cutoff quality, and preserve
            // the group name on every member tier so CF scores break ties within the group.
            let group_opt = item
                .name
                .as_deref()
                .map(str::trim)
                .filter(|g| !g.is_empty())
                .map(str::to_string);
            let mut best_canon: Option<(usize, String)> = None;
            for sub in &item.items {
                if let Some(qref) = &sub.quality
                    && let Some(canon) = normalize_external_quality(&qref.name)
                        .or_else(|| canonical_from_quality_id(qref.id).map(str::to_string))
                {
                    let rank = CANONICAL_QUALITIES
                        .iter()
                        .position(|q| q.eq_ignore_ascii_case(&canon))
                        .unwrap_or(usize::MAX);
                    if best_canon.as_ref().is_none_or(|(r, _)| rank < *r) {
                        best_canon = Some((rank, canon.clone()));
                    }
                    group_id_to_quality.insert(qref.id, canon.clone());
                    out.insert(
                        canon.clone(),
                        QualityTierConfig {
                            name: canon,
                            allowed: effective_allowed,
                            min_mb_per_min: None,
                            max_mb_per_min: None,
                            group: group_opt.clone(),
                        },
                    );
                }
            }
            if let (Some(gid), Some((_, bc))) = (item.id, best_canon) {
                group_id_to_quality.insert(gid, bc);
            }
        }
    }
}

fn arr_profile_to_parts(
    body: &ArrQualityProfile,
    all_cfs: &[CustomFormat],
) -> (Vec<QualityTierConfig>, String, BTreeMap<String, i32>) {
    let mut allowed_map = BTreeMap::new();
    let mut id_to_canon = BTreeMap::new();
    collect_arr_items(&body.items, true, &mut allowed_map, &mut id_to_canon);
    let tiers = build_canonical_tiers(&allowed_map);

    let cutoff = id_to_canon
        .get(&body.cutoff)
        .cloned()
        .or_else(|| canonical_from_quality_id(body.cutoff).map(str::to_string))
        .or_else(|| tiers.iter().find(|t| t.allowed).map(|t| t.name.clone()))
        .unwrap_or_else(|| "Bluray-1080p".to_string());

    let mut arr_id_to_uuid = BTreeMap::new();
    let mut name_to_uuid = BTreeMap::new();
    for cf in all_cfs {
        arr_id_to_uuid.insert(uuid_to_arr_id(&cf.id), cf.id.clone());
        name_to_uuid.insert(cf.name.to_ascii_lowercase(), cf.id.clone());
    }

    let mut scores = BTreeMap::new();
    for fi in &body.format_items {
        if fi.score == 0 {
            continue;
        }
        if let Some(uid) = arr_id_to_uuid
            .get(&fi.format)
            .or_else(|| name_to_uuid.get(&fi.name.to_ascii_lowercase()))
        {
            scores.insert(uid.clone(), fi.score);
        }
    }

    (tiers, cutoff, scores)
}

async fn load_all_cfs(db: &sea_orm::DatabaseConnection) -> Result<Vec<CustomFormat>, AppError> {
    let rows = custom_formats::Entity::find()
        .order_by_asc(custom_formats::Column::Name)
        .all(db)
        .await
        .map_err(|e| AppError::Internal(e.into()))?;
    Ok(rows.into_iter().map(CustomFormat::from_model).collect())
}

async fn list_quality_profiles(
    State(state): State<Arc<AppState>>,
    ArrAuth(auth): ArrAuth,
    flavor: ArrFlavor,
) -> Result<Json<Vec<ArrQualityProfile>>, AppError> {
    auth.require_permission("library.view")?;
    let all_cfs = load_all_cfs(&state.db).await?;
    let rows = quality_profiles::Entity::find()
        .order_by_asc(quality_profiles::Column::Name)
        .all(&state.db)
        .await
        .map_err(|e| AppError::Internal(e.into()))?;

    let filtered: Vec<ArrQualityProfile> = rows
        .into_iter()
        .map(QualityProfile::from_model)
        .filter(|p| match flavor {
            ArrFlavor::Radarr => p.media_type == "movies" || p.media_type == "any",
            ArrFlavor::Sonarr => p.media_type == "tv" || p.media_type == "anime" || p.media_type == "any",
            ArrFlavor::Unified => true,
        })
        .map(|p| profile_to_arr(&p, &all_cfs))
        .collect();

    Ok(Json(filtered))
}

async fn quality_profile_schema(
    State(state): State<Arc<AppState>>,
    ArrAuth(auth): ArrAuth,
) -> Result<Json<ArrQualityProfile>, AppError> {
    auth.require_permission("library.view")?;
    let all_cfs = load_all_cfs(&state.db).await?;
    let blank = QualityProfile {
        id: "schema".to_string(),
        name: String::new(),
        media_type: "any".to_string(),
        upgrade_allowed: true,
        cutoff_quality: "Bluray-1080p".to_string(),
        min_format_score: 0,
        cutoff_format_score: 0,
        min_upgrade_increment: 1,
        qualities: crate::quality::default_all_tiers(false),
        format_scores: BTreeMap::new(),
        source: "profilarr".to_string(),
        external_id: None,
        simple_config: None,
    };
    let mut arr = profile_to_arr(&blank, &all_cfs);
    arr.id = 0;
    Ok(Json(arr))
}

async fn get_quality_profile(
    State(state): State<Arc<AppState>>,
    ArrAuth(auth): ArrAuth,
    Path(id): Path<i32>,
) -> Result<Json<ArrQualityProfile>, AppError> {
    auth.require_permission("library.view")?;
    let all_cfs = load_all_cfs(&state.db).await?;
    let rows = quality_profiles::Entity::find()
        .all(&state.db)
        .await
        .map_err(|e| AppError::Internal(e.into()))?;
    let found = rows
        .into_iter()
        .find(|m| uuid_to_arr_id(&m.id) == id)
        .ok_or(AppError::NotFound)?;
    Ok(Json(profile_to_arr(
        &QualityProfile::from_model(found),
        &all_cfs,
    )))
}

async fn create_quality_profile(
    State(state): State<Arc<AppState>>,
    ArrAuth(auth): ArrAuth,
    flavor: ArrFlavor,
    Json(body): Json<ArrQualityProfile>,
) -> Result<(StatusCode, Json<ArrQualityProfile>), AppError> {
    auth.require_permission("system.settings")?;
    let name = body.name.trim();
    if name.is_empty() {
        return Err(AppError::BadRequest("Profile name is required".to_string()));
    }
    let all_cfs = load_all_cfs(&state.db).await?;
    let (tiers, cutoff, scores) = arr_profile_to_parts(&body, &all_cfs);
    let now = Utc::now().fixed_offset();
    let media_type = flavor.media_type();
    let ext_id = format!(
        "arrv3:{}:{}",
        media_type,
        name.to_ascii_lowercase().replace(' ', "-")
    );

    let tiers_json = serde_json::to_string(&tiers).map_err(|e| AppError::Internal(e.into()))?;
    let scores_json = serde_json::to_string(&scores).map_err(|e| AppError::Internal(e.into()))?;

    let existing_rows = quality_profiles::Entity::find()
        .all(&state.db)
        .await
        .map_err(|e| AppError::Internal(e.into()))?;

    // 1. Idempotent upsert if this flavor already has a profile with the same external_id
    //    or the same name + compatible media_type.
    if let Some(existing) = existing_rows.iter().find(|m| {
        m.external_id.as_deref() == Some(ext_id.as_str())
            || (m.name.eq_ignore_ascii_case(name)
                && (m.media_type == media_type || m.media_type == "any"))
    }) {
        let mut active: quality_profiles::ActiveModel = existing.clone().into();
        active.upgrade_allowed = Set(body.upgrade_allowed);
        active.cutoff_quality = Set(cutoff);
        active.min_format_score = Set(body.min_format_score);
        active.cutoff_format_score = Set(body.cutoff_format_score);
        active.min_upgrade_increment = Set(body.min_upgrade_format_score.max(1));
        active.qualities_json = Set(tiers_json);
        active.format_scores_json = Set(scores_json);
        active.source = Set("profilarr".to_string());
        active.external_id = Set(Some(ext_id));
        active.updated_at = Set(now);
        let updated = active
            .update(&state.db)
            .await
            .map_err(|e| AppError::BadRequest(format!("Failed to update quality profile: {e}")))?;
        return Ok((
            StatusCode::CREATED,
            Json(profile_to_arr(&QualityProfile::from_model(updated), &all_cfs)),
        ));
    }

    // 2. If the other flavor (e.g. Radarr vs Sonarr) already claimed this exact name,
    //    disambiguate cleanly with "(Movies)" / "(TV)" so both flavors can sync without a 400.
    let final_name = if existing_rows
        .iter()
        .any(|m| m.name.eq_ignore_ascii_case(name))
    {
        let suffix = match flavor {
            ArrFlavor::Radarr => " (Movies)",
            ArrFlavor::Sonarr => " (TV)",
            ArrFlavor::Unified => " (Synced)",
        };
        format!("{name}{suffix}")
    } else {
        name.to_string()
    };

    let inserted = quality_profiles::ActiveModel {
        id: Set(Uuid::new_v4().to_string()),
        name: Set(final_name),
        media_type: Set(media_type.to_string()),
        upgrade_allowed: Set(body.upgrade_allowed),
        cutoff_quality: Set(cutoff),
        min_format_score: Set(body.min_format_score),
        cutoff_format_score: Set(body.cutoff_format_score),
        min_upgrade_increment: Set(body.min_upgrade_format_score.max(1)),
        qualities_json: Set(tiers_json),
        format_scores_json: Set(scores_json),
        source: Set("profilarr".to_string()),
        external_id: Set(Some(ext_id)),
        created_at: Set(now),
        updated_at: Set(now),
    }
    .insert(&state.db)
    .await
    .map_err(|e| AppError::BadRequest(format!("Failed to create quality profile: {e}")))?;

    Ok((
        StatusCode::CREATED,
        Json(profile_to_arr(&QualityProfile::from_model(inserted), &all_cfs)),
    ))
}

async fn update_quality_profile(
    State(state): State<Arc<AppState>>,
    ArrAuth(auth): ArrAuth,
    flavor: ArrFlavor,
    Path(id): Path<i32>,
    Json(body): Json<ArrQualityProfile>,
) -> Result<Json<ArrQualityProfile>, AppError> {
    auth.require_permission("system.settings")?;
    let all_cfs = load_all_cfs(&state.db).await?;
    let rows = quality_profiles::Entity::find()
        .all(&state.db)
        .await
        .map_err(|e| AppError::Internal(e.into()))?;
    let existing = rows
        .into_iter()
        .find(|m| uuid_to_arr_id(&m.id) == id)
        .ok_or(AppError::NotFound)?;

    let name = body.name.trim().to_string();
    if name.is_empty() {
        return Err(AppError::BadRequest(
            "Quality profile name is required".to_string(),
        ));
    }

    let (tiers, cutoff, scores) = arr_profile_to_parts(&body, &all_cfs);
    let keep_existing_media_type = existing.media_type == "any"
        || (flavor == ArrFlavor::Sonarr && existing.media_type == "anime");
    let mut active: quality_profiles::ActiveModel = existing.into();
    active.name = Set(name);
    if flavor != ArrFlavor::Unified && !keep_existing_media_type {
        active.media_type = Set(flavor.media_type().to_string());
    }
    active.upgrade_allowed = Set(body.upgrade_allowed);
    active.cutoff_quality = Set(cutoff);
    active.min_format_score = Set(body.min_format_score);
    active.cutoff_format_score = Set(body.cutoff_format_score);
    active.min_upgrade_increment = Set(body.min_upgrade_format_score.max(1));
    active.qualities_json =
        Set(serde_json::to_string(&tiers).map_err(|e| AppError::Internal(e.into()))?);
    active.format_scores_json =
        Set(serde_json::to_string(&scores).map_err(|e| AppError::Internal(e.into()))?);
    active.updated_at = Set(Utc::now().fixed_offset());

    let updated = active
        .update(&state.db)
        .await
        .map_err(|e| AppError::BadRequest(format!("Failed to update quality profile: {e}")))?;
    crate::library::lifecycle::invalidate_cutoff_met_for_profile(&state.db, &updated.id).await;
    Ok(Json(profile_to_arr(
        &QualityProfile::from_model(updated),
        &all_cfs,
    )))
}

async fn delete_quality_profile(
    State(state): State<Arc<AppState>>,
    ArrAuth(auth): ArrAuth,
    Path(id): Path<i32>,
) -> Result<StatusCode, AppError> {
    auth.require_permission("system.settings")?;
    let rows = quality_profiles::Entity::find()
        .all(&state.db)
        .await
        .map_err(|e| AppError::Internal(e.into()))?;
    let existing = rows
        .into_iter()
        .find(|m| uuid_to_arr_id(&m.id) == id)
        .ok_or(AppError::NotFound)?;
    let deleted_id = existing.id.clone();
    quality_profiles::Entity::delete_by_id(existing.id)
        .exec(&state.db)
        .await
        .map_err(|e| AppError::Internal(e.into()))?;
    crate::library::lifecycle::invalidate_cutoff_met_for_profile(&state.db, &deleted_id).await;
    Ok(StatusCode::OK)
}

// ============================================================================
// Quality Definitions (`/api/v3/qualitydefinition`)
// ============================================================================

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct ArrQualityDefinition {
    id: i32,
    quality: ArrQualityRef,
    title: String,
    weight: i32,
    min_size: f64,
    #[serde(default)]
    max_size: Option<f64>,
    #[serde(default)]
    preferred_size: Option<f64>,
}

fn limits_to_arr_defs(limits: &GlobalSizeLimits) -> Vec<ArrQualityDefinition> {
    limits
        .tiers
        .iter()
        .enumerate()
        .map(|(idx, t)| {
            let qid = canonical_quality_id(&t.name);
            ArrQualityDefinition {
                id: qid,
                quality: ArrQualityRef {
                    id: qid,
                    name: t.name.clone(),
                },
                title: t.name.clone(),
                weight: (limits.tiers.len() - idx) as i32,
                min_size: t.min_mb_per_min,
                max_size: t.max_mb_per_min,
                preferred_size: t.max_mb_per_min,
            }
        })
        .collect()
}

async fn list_quality_definitions(
    State(state): State<Arc<AppState>>,
    ArrAuth(auth): ArrAuth,
) -> Result<Json<Vec<ArrQualityDefinition>>, AppError> {
    auth.require_permission("library.view")?;
    let limits = load_global_size_limits(&state.db, &state.secret_key)
        .await
        .map_err(AppError::Internal)?;
    Ok(Json(limits_to_arr_defs(&limits)))
}

async fn get_quality_definition(
    State(state): State<Arc<AppState>>,
    ArrAuth(auth): ArrAuth,
    Path(id): Path<i32>,
) -> Result<Json<ArrQualityDefinition>, AppError> {
    auth.require_permission("library.view")?;
    let limits = load_global_size_limits(&state.db, &state.secret_key)
        .await
        .map_err(AppError::Internal)?;
    let def = limits_to_arr_defs(&limits)
        .into_iter()
        .find(|d| d.id == id)
        .ok_or(AppError::NotFound)?;
    Ok(Json(def))
}

async fn update_quality_definition(
    State(state): State<Arc<AppState>>,
    ArrAuth(auth): ArrAuth,
    Path(id): Path<i32>,
    Json(body): Json<ArrQualityDefinition>,
) -> Result<Json<ArrQualityDefinition>, AppError> {
    auth.require_permission("system.settings")?;
    let mut limits = load_global_size_limits(&state.db, &state.secret_key)
        .await
        .map_err(AppError::Internal)?;
    let target_name = canonical_from_quality_id(id)
        .map(str::to_string)
        .or_else(|| normalize_external_quality(&body.quality.name))
        .ok_or(AppError::NotFound)?;

    if let Some(tier) = limits
        .tiers
        .iter_mut()
        .find(|t| t.name.eq_ignore_ascii_case(&target_name))
    {
        tier.min_mb_per_min = body.min_size.max(0.0);
        tier.max_mb_per_min = body.max_size.filter(|&v| v > 0.0);
        limits.preset = "custom".to_string();
    } else {
        return Err(AppError::NotFound);
    }

    save_global_size_limits(&state.db, &state.secret_key, &limits)
        .await
        .map_err(AppError::Internal)?;

    let updated = limits_to_arr_defs(&limits)
        .into_iter()
        .find(|d| d.id == id)
        .ok_or(AppError::NotFound)?;
    Ok(Json(updated))
}

async fn bulk_update_quality_definitions(
    State(state): State<Arc<AppState>>,
    ArrAuth(auth): ArrAuth,
    Json(body): Json<Vec<ArrQualityDefinition>>,
) -> Result<Json<Vec<ArrQualityDefinition>>, AppError> {
    auth.require_permission("system.settings")?;
    let mut limits = load_global_size_limits(&state.db, &state.secret_key)
        .await
        .map_err(AppError::Internal)?;

    for item in &body {
        let target_name = canonical_from_quality_id(item.id)
            .map(str::to_string)
            .or_else(|| normalize_external_quality(&item.quality.name));
        if let Some(name) = target_name
            && let Some(tier) = limits
                .tiers
                .iter_mut()
                .find(|t| t.name.eq_ignore_ascii_case(&name))
        {
            tier.min_mb_per_min = item.min_size.max(0.0);
            tier.max_mb_per_min = item.max_size.filter(|&v| v > 0.0);
            limits.preset = "custom".to_string();
        }
    }

    save_global_size_limits(&state.db, &state.secret_key, &limits)
        .await
        .map_err(AppError::Internal)?;
    Ok(Json(limits_to_arr_defs(&limits)))
}

// ============================================================================
// Delay Profiles (`/api/v3/delayprofile`)
// ============================================================================

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct ArrDelayProfile {
    #[serde(default)]
    id: i32,
    #[serde(default = "default_true")]
    enable_usenet: bool,
    #[serde(default = "default_true")]
    enable_torrent: bool,
    #[serde(default = "default_preferred_protocol")]
    preferred_protocol: String,
    #[serde(default)]
    usenet_delay: i32,
    #[serde(default)]
    torrent_delay: i32,
    #[serde(default)]
    bypass_if_highest_quality: bool,
    #[serde(default)]
    bypass_if_above_custom_format_score: bool,
    #[serde(default)]
    minimum_custom_format_score: i32,
    #[serde(default)]
    order: i32,
    #[serde(default)]
    tags: Vec<i32>,
}

fn default_preferred_protocol() -> String {
    "usenet".to_string()
}

fn delay_profile_arr_id(m: &delay_profiles::Model) -> i32 {
    if m.is_default {
        1
    } else {
        let id = uuid_to_arr_id(&m.id);
        if id == 1 { 2 } else { id }
    }
}

fn delay_profile_to_arr(m: &delay_profiles::Model) -> ArrDelayProfile {
    let pref = match m.preferred_protocol.to_ascii_lowercase().as_str() {
        "torrent" => "torrent",
        _ => "usenet",
    };
    ArrDelayProfile {
        id: delay_profile_arr_id(m),
        enable_usenet: true,
        enable_torrent: true,
        preferred_protocol: pref.to_string(),
        usenet_delay: m.usenet_delay_mins.max(0),
        torrent_delay: m.torrent_delay_mins.max(0),
        bypass_if_highest_quality: m.bypass_if_highest_quality,
        bypass_if_above_custom_format_score: m.bypass_if_above_cf_score.is_some(),
        minimum_custom_format_score: m.bypass_if_above_cf_score.unwrap_or(0),
        order: m.priority,
        tags: Vec::new(),
    }
}

async fn list_delay_profiles(
    State(state): State<Arc<AppState>>,
    ArrAuth(auth): ArrAuth,
) -> Result<Json<Vec<ArrDelayProfile>>, AppError> {
    auth.require_permission("library.view")?;
    let rows = delay_profiles::Entity::find()
        .order_by_asc(delay_profiles::Column::Priority)
        .all(&state.db)
        .await
        .map_err(|e| AppError::Internal(e.into()))?;
    Ok(Json(rows.iter().map(delay_profile_to_arr).collect()))
}

async fn get_delay_profile(
    State(state): State<Arc<AppState>>,
    ArrAuth(auth): ArrAuth,
    Path(id): Path<i32>,
) -> Result<Json<ArrDelayProfile>, AppError> {
    auth.require_permission("library.view")?;
    let rows = delay_profiles::Entity::find()
        .all(&state.db)
        .await
        .map_err(|e| AppError::Internal(e.into()))?;
    let found = rows
        .iter()
        .find(|m| delay_profile_arr_id(m) == id)
        .ok_or(AppError::NotFound)?;
    Ok(Json(delay_profile_to_arr(found)))
}

async fn create_delay_profile(
    State(state): State<Arc<AppState>>,
    ArrAuth(auth): ArrAuth,
    Json(body): Json<ArrDelayProfile>,
) -> Result<(StatusCode, Json<ArrDelayProfile>), AppError> {
    auth.require_permission("system.settings")?;
    let now = Utc::now().fixed_offset();
    let pref = match body.preferred_protocol.to_ascii_lowercase().as_str() {
        "torrent" => "torrent",
        "usenet" => "usenet",
        _ => "none",
    };
    let bypass_cf = if body.bypass_if_above_custom_format_score {
        Some(body.minimum_custom_format_score)
    } else {
        None
    };

    let inserted = delay_profiles::ActiveModel {
        id: Set(Uuid::new_v4().to_string()),
        name: Set(format!("Synced Delay Profile {}", body.order)),
        priority: Set(body.order),
        enabled: Set(body.enable_usenet || body.enable_torrent),
        is_default: Set(false),
        preferred_protocol: Set(pref.to_string()),
        usenet_delay_mins: Set(body.usenet_delay.max(0)),
        torrent_delay_mins: Set(body.torrent_delay.max(0)),
        fallback_protocol_delay_mins: Set(0),
        min_usenet_age_mins: Set(0),
        bypass_if_highest_quality: Set(body.bypass_if_highest_quality),
        bypass_if_above_cf_score: Set(bypass_cf),
        tags_json: Set("[]".to_string()),
        created_at: Set(now),
        updated_at: Set(now),
    }
    .insert(&state.db)
    .await
    .map_err(|e| AppError::BadRequest(format!("Failed to create delay profile: {e}")))?;

    Ok((StatusCode::CREATED, Json(delay_profile_to_arr(&inserted))))
}

async fn update_delay_profile(
    State(state): State<Arc<AppState>>,
    ArrAuth(auth): ArrAuth,
    Path(id): Path<i32>,
    Json(body): Json<ArrDelayProfile>,
) -> Result<Json<ArrDelayProfile>, AppError> {
    auth.require_permission("system.settings")?;
    let rows = delay_profiles::Entity::find()
        .all(&state.db)
        .await
        .map_err(|e| AppError::Internal(e.into()))?;
    let existing = rows
        .into_iter()
        .find(|m| delay_profile_arr_id(m) == id)
        .ok_or(AppError::NotFound)?;

    let pref = match body.preferred_protocol.to_ascii_lowercase().as_str() {
        "torrent" => "torrent",
        "usenet" => "usenet",
        _ => "none",
    };
    let bypass_cf = if body.bypass_if_above_custom_format_score {
        Some(body.minimum_custom_format_score)
    } else {
        None
    };

    let mut active: delay_profiles::ActiveModel = existing.into();
    active.preferred_protocol = Set(pref.to_string());
    active.usenet_delay_mins = Set(body.usenet_delay.max(0));
    active.torrent_delay_mins = Set(body.torrent_delay.max(0));
    active.bypass_if_highest_quality = Set(body.bypass_if_highest_quality);
    active.bypass_if_above_cf_score = Set(bypass_cf);
    active.enabled = Set(body.enable_usenet || body.enable_torrent);
    active.updated_at = Set(Utc::now().fixed_offset());

    let updated = active
        .update(&state.db)
        .await
        .map_err(|e| AppError::BadRequest(format!("Failed to update delay profile: {e}")))?;
    Ok(Json(delay_profile_to_arr(&updated)))
}

async fn delete_delay_profile(
    State(state): State<Arc<AppState>>,
    ArrAuth(auth): ArrAuth,
    Path(id): Path<i32>,
) -> Result<StatusCode, AppError> {
    auth.require_permission("system.settings")?;
    let rows = delay_profiles::Entity::find()
        .all(&state.db)
        .await
        .map_err(|e| AppError::Internal(e.into()))?;
    let existing = rows
        .into_iter()
        .find(|m| delay_profile_arr_id(m) == id)
        .ok_or(AppError::NotFound)?;
    if existing.is_default {
        return Err(AppError::BadRequest(
            "Cannot delete the default delay profile".to_string(),
        ));
    }
    delay_profiles::Entity::delete_by_id(existing.id)
        .exec(&state.db)
        .await
        .map_err(|e| AppError::Internal(e.into()))?;
    Ok(StatusCode::OK)
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct ArrReleaseProfile {
    #[serde(default)]
    id: i32,
    #[serde(default)]
    name: String,
    #[serde(default = "default_true_bool")]
    enabled: bool,
    #[serde(default)]
    required: Vec<String>,
    #[serde(default)]
    ignored: Vec<String>,
    #[serde(default)]
    indexer_id: i32,
    #[serde(default)]
    tags: Vec<i32>,
}

fn default_true_bool() -> bool {
    true
}

fn release_profile_to_arr(
    m: &crate::db::entities::release_profiles::Model,
    tag_name_to_id: &std::collections::HashMap<String, i32>,
) -> ArrReleaseProfile {
    let required: Vec<String> = serde_json::from_str(&m.required_json).unwrap_or_default();
    let ignored: Vec<String> = serde_json::from_str(&m.ignored_json).unwrap_or_default();
    let tag_names: Vec<String> = serde_json::from_str(&m.tags_json).unwrap_or_default();
    let tags = tag_names
        .iter()
        .filter_map(|t| tag_name_to_id.get(&t.to_ascii_lowercase()).copied())
        .collect();
    let indexer_id = m
        .indexer_id
        .as_deref()
        .filter(|s| !s.trim().is_empty())
        .map(uuid_to_arr_id)
        .unwrap_or(0);
    ArrReleaseProfile {
        id: uuid_to_arr_id(&m.id),
        name: m.name.clone(),
        enabled: m.enabled,
        required,
        ignored,
        indexer_id,
        tags,
    }
}

async fn arr_tag_maps(
    state: &Arc<AppState>,
) -> (
    std::collections::HashMap<String, i32>,
    std::collections::HashMap<i32, String>,
) {
    let mut labels = std::collections::BTreeSet::new();
    let collect = |raw: &str, set: &mut std::collections::BTreeSet<String>| {
        if let Ok(list) = serde_json::from_str::<Vec<String>>(raw) {
            for t in list {
                let clean = t.trim().to_ascii_lowercase();
                if !clean.is_empty() {
                    set.insert(clean);
                }
            }
        }
    };
    for t in super::arr_v3_write::load_custom_arr_tags(state).await {
        let clean = t.trim().to_ascii_lowercase();
        if !clean.is_empty() {
            labels.insert(clean);
        }
    }
    if let Ok(rows) = crate::db::entities::media_items::Entity::find().all(&state.db).await {
        for r in rows {
            collect(&r.tags_json, &mut labels);
        }
    }
    if let Ok(rows) = crate::db::entities::version_targets::Entity::find().all(&state.db).await {
        for r in rows {
            collect(&r.tags_json, &mut labels);
        }
    }
    if let Ok(rows) = crate::db::entities::libraries::Entity::find().all(&state.db).await {
        for r in rows {
            collect(&r.default_tags_json, &mut labels);
        }
    }
    if let Ok(rows) = crate::db::entities::indexers::Entity::find().all(&state.db).await {
        for r in rows {
            collect(&r.tags_json, &mut labels);
        }
    }
    if let Ok(rows) = crate::db::entities::release_profiles::Entity::find().all(&state.db).await {
        for r in rows {
            collect(&r.tags_json, &mut labels);
        }
    }
    let mut name_to_id = std::collections::HashMap::new();
    let mut id_to_name = std::collections::HashMap::new();
    for name in labels {
        let id = super::arr_v3_read::tag_to_arr_id(&name);
        name_to_id.insert(name.clone(), id);
        id_to_name.insert(id, name);
    }
    (name_to_id, id_to_name)
}

async fn resolve_arr_indexer_id(
    db: &sea_orm::DatabaseConnection,
    arr_indexer_id: i32,
) -> Option<String> {
    if arr_indexer_id <= 0 {
        return None;
    }
    crate::db::entities::indexers::Entity::find()
        .all(db)
        .await
        .ok()?
        .into_iter()
        .find(|i| uuid_to_arr_id(&i.id) == arr_indexer_id)
        .map(|i| i.id)
}

async fn list_release_profiles(
    State(state): State<Arc<AppState>>,
    ArrAuth(auth): ArrAuth,
) -> Result<Json<Vec<ArrReleaseProfile>>, AppError> {
    auth.require_permission("library.view")?;
    let rows = crate::db::entities::release_profiles::Entity::find()
        .order_by_asc(crate::db::entities::release_profiles::Column::Name)
        .all(&state.db)
        .await
        .map_err(|e| AppError::Internal(e.into()))?;
    let (name_to_id, _) = arr_tag_maps(&state).await;
    Ok(Json(
        rows.iter()
            .map(|r| release_profile_to_arr(r, &name_to_id))
            .collect(),
    ))
}

async fn get_release_profile(
    State(state): State<Arc<AppState>>,
    ArrAuth(auth): ArrAuth,
    Path(id): Path<i32>,
) -> Result<Json<ArrReleaseProfile>, AppError> {
    auth.require_permission("library.view")?;
    let rows = crate::db::entities::release_profiles::Entity::find()
        .all(&state.db)
        .await
        .map_err(|e| AppError::Internal(e.into()))?;
    let existing = rows
        .into_iter()
        .find(|m| uuid_to_arr_id(&m.id) == id)
        .ok_or(AppError::NotFound)?;
    let (name_to_id, _) = arr_tag_maps(&state).await;
    Ok(Json(release_profile_to_arr(&existing, &name_to_id)))
}

async fn create_release_profile(
    State(state): State<Arc<AppState>>,
    ArrAuth(auth): ArrAuth,
    Json(body): Json<ArrReleaseProfile>,
) -> Result<(StatusCode, Json<ArrReleaseProfile>), AppError> {
    auth.require_permission("system.settings")?;
    let name = if body.name.trim().is_empty() {
        "Release Profile".to_string()
    } else {
        body.name.trim().to_string()
    };
    let required = crate::quality::release_profiles::normalize_terms(&body.required);
    let ignored = crate::quality::release_profiles::normalize_terms(&body.ignored);
    for t in required.iter().chain(ignored.iter()) {
        crate::quality::release_profiles::validate_term(t).map_err(AppError::BadRequest)?;
    }
    let (name_to_id, id_to_name) = arr_tag_maps(&state).await;
    let tag_names: Vec<String> = body
        .tags
        .iter()
        .filter_map(|tid| id_to_name.get(tid).cloned())
        .collect();
    let indexer_id = resolve_arr_indexer_id(&state.db, body.indexer_id).await;
    let now = Utc::now().fixed_offset();
    let inserted = crate::db::entities::release_profiles::ActiveModel {
        id: Set(Uuid::new_v4().to_string()),
        name: Set(name),
        enabled: Set(body.enabled),
        required_json: Set(serde_json::to_string(&required).unwrap_or_else(|_| "[]".to_string())),
        ignored_json: Set(serde_json::to_string(&ignored).unwrap_or_else(|_| "[]".to_string())),
        indexer_id: Set(indexer_id),
        tags_json: Set(serde_json::to_string(&tag_names).unwrap_or_else(|_| "[]".to_string())),
        created_at: Set(now),
        updated_at: Set(now),
    }
    .insert(&state.db)
    .await
    .map_err(|e| AppError::BadRequest(format!("Failed to create release profile: {e}")))?;

    Ok((
        StatusCode::CREATED,
        Json(release_profile_to_arr(&inserted, &name_to_id)),
    ))
}

async fn update_release_profile(
    State(state): State<Arc<AppState>>,
    ArrAuth(auth): ArrAuth,
    Path(id): Path<i32>,
    Json(body): Json<ArrReleaseProfile>,
) -> Result<Json<ArrReleaseProfile>, AppError> {
    auth.require_permission("system.settings")?;
    let rows = crate::db::entities::release_profiles::Entity::find()
        .all(&state.db)
        .await
        .map_err(|e| AppError::Internal(e.into()))?;
    let existing = rows
        .into_iter()
        .find(|m| uuid_to_arr_id(&m.id) == id)
        .ok_or(AppError::NotFound)?;

    let required = crate::quality::release_profiles::normalize_terms(&body.required);
    let ignored = crate::quality::release_profiles::normalize_terms(&body.ignored);
    for t in required.iter().chain(ignored.iter()) {
        crate::quality::release_profiles::validate_term(t).map_err(AppError::BadRequest)?;
    }
    let (name_to_id, id_to_name) = arr_tag_maps(&state).await;
    let tag_names: Vec<String> = body
        .tags
        .iter()
        .filter_map(|tid| id_to_name.get(tid).cloned())
        .collect();
    let indexer_id = resolve_arr_indexer_id(&state.db, body.indexer_id).await;

    let mut active: crate::db::entities::release_profiles::ActiveModel = existing.into();
    if !body.name.trim().is_empty() {
        active.name = Set(body.name.trim().to_string());
    }
    active.enabled = Set(body.enabled);
    active.required_json =
        Set(serde_json::to_string(&required).unwrap_or_else(|_| "[]".to_string()));
    active.ignored_json =
        Set(serde_json::to_string(&ignored).unwrap_or_else(|_| "[]".to_string()));
    active.indexer_id = Set(indexer_id);
    active.tags_json =
        Set(serde_json::to_string(&tag_names).unwrap_or_else(|_| "[]".to_string()));
    active.updated_at = Set(Utc::now().fixed_offset());

    let updated = active
        .update(&state.db)
        .await
        .map_err(|e| AppError::BadRequest(format!("Failed to update release profile: {e}")))?;
    Ok(Json(release_profile_to_arr(&updated, &name_to_id)))
}

async fn delete_release_profile(
    State(state): State<Arc<AppState>>,
    ArrAuth(auth): ArrAuth,
    Path(id): Path<i32>,
) -> Result<StatusCode, AppError> {
    auth.require_permission("system.settings")?;
    let rows = crate::db::entities::release_profiles::Entity::find()
        .all(&state.db)
        .await
        .map_err(|e| AppError::Internal(e.into()))?;
    let existing = rows
        .into_iter()
        .find(|m| uuid_to_arr_id(&m.id) == id)
        .ok_or(AppError::NotFound)?;
    crate::db::entities::release_profiles::Entity::delete_by_id(existing.id)
        .exec(&state.db)
        .await
        .map_err(|e| AppError::Internal(e.into()))?;
    Ok(StatusCode::OK)
}

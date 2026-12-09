pub mod arr_v3;
pub mod arr_v3_read;
pub mod arr_v3_write;
pub mod auth;
pub mod calendar;
pub mod collections;
pub mod discover;
pub mod downloads;
pub mod iam;
pub mod indexers;
pub mod libraries;
pub mod library_browse;
pub mod logs;
pub mod media_management;
pub mod media_servers;
pub mod native_api;
pub mod notifications;
pub mod openapi;
pub mod providers;
pub mod quality;
pub mod security;
pub mod settings;
pub mod system;

use std::sync::Arc;
use std::time::Duration;

use axum::{
    Json, Router,
    extract::State,
    http::{HeaderValue, StatusCode, Uri, header},
    middleware,
    response::{IntoResponse, Response},
    routing::get,
};
use chrono::{DateTime, Utc};
use rust_embed::Embed;
use sea_orm::DatabaseConnection;
use serde::Serialize;
use tower::ServiceBuilder;
use tower_http::{compression::CompressionLayer, timeout::TimeoutLayer, trace::TraceLayer};
use utoipa::ToSchema;

use crate::{
    auth::{
        forward_auth::JwksCache,
        oidc::OidcFlowStore,
        plex::PlexPinStore,
        session::SessionStore,
    },
    config::Config,
    crypto::SecretKey,
    db::{self, DbEngine},
    error::AppError,
    events::{EventBus, ScanJobStore},
    http_client::HttpClientFactory,
    indexers::ReleaseTokenStore,
    logging::LogReloadHandle,
    media_servers::PlexDiscoveryStore,
    middleware::{
        proxy::proxy_context_middleware,
        rate_limit::IpRateLimiter,
        request_id::request_id_middleware,
        security::{csrf_guard_middleware, security_headers_middleware},
    },
    runtime_config::ProxyConfigStore,
    tasks::TaskRegistry,
};

#[derive(Embed)]
#[folder = "ui/dist"]
struct UiAssets;

#[derive(Clone)]
pub struct AppState {
    pub config: Arc<Config>,
    pub proxy_config: ProxyConfigStore,
    pub db: DatabaseConnection,
    pub secret_key: Arc<SecretKey>,
    pub sessions: SessionStore,
    pub auth_rate_limiter: Arc<IpRateLimiter>,
    pub client_log_rate_limiter: Arc<IpRateLimiter>,
    pub http_client: HttpClientFactory,
    pub oidc_flows: OidcFlowStore,
    pub plex_pins: PlexPinStore,
    pub plex_discovery: PlexDiscoveryStore,
    pub jwks_cache: JwksCache,
    pub tasks: TaskRegistry,
    pub log_reload: LogReloadHandle,
    pub events: EventBus,
    pub scan_jobs: ScanJobStore,
    pub release_tokens: ReleaseTokenStore,
    pub started_at: DateTime<Utc>,
    pub api_key_touch_cache: moka::future::Cache<String, ()>,
}

/// Build the 5-minute TTL cache used to debounce `api_keys.last_used_at` writes.
pub fn new_api_key_touch_cache() -> moka::future::Cache<String, ()> {
    moka::future::Cache::builder()
        .max_capacity(4096)
        .time_to_live(Duration::from_secs(300))
        .build()
}

#[derive(Serialize, ToSchema)]
pub struct HealthResponse {
    pub status: &'static str,
    pub version: &'static str,
    pub database: DatabaseHealth,
}

#[derive(Serialize, ToSchema)]
pub struct DatabaseHealth {
    pub engine: DbEngine,
    pub status: &'static str,
}

#[derive(Clone)]
pub(crate) struct MountedBasePath(pub(crate) String);

pub fn build_router(state: Arc<AppState>) -> Router {
    let api_v1_timed = Router::new()
        .route("/health", get(healthz))
        .route("/dashboard", get(system::dashboard_overview))
        .route("/openapi.json", get(openapi::openapi_json))
        .nest("/auth", auth::router(state.clone()))
        .nest("/logs", logs::router(state.clone()))
        .nest("/settings", settings::router())
        .nest("/settings/metadata", libraries::metadata_router())
        .nest("/libraries", libraries::libraries_router())
        .nest(
            "/library",
            libraries::library_items_router().merge(native_api::library_extras_router()),
        )
        .nest("/wanted", native_api::wanted_router())
        .nest("/tags", native_api::tags_router())
        .nest("/calendar", calendar::router())
        .nest("/collections", collections::router())
        .nest("/discover", discover::router())
        .nest("/media-management", media_management::router())
        .nest("/media-servers", media_servers::router())
        .nest("/notifications", notifications::router())
        .nest("/quality", quality::router())
        .nest("/indexers", indexers::router())
        .nest("/downloads", downloads::router())
        .nest("/iam", iam::router())
        .nest("/security", security::router())
        .nest("/system", system::router())
        .fallback(api_not_found)
        .layer(TimeoutLayer::with_status_code(
            StatusCode::REQUEST_TIMEOUT,
            Duration::from_secs(30),
        ))
        .layer(middleware::from_fn_with_state(
            state.proxy_config.clone(),
            csrf_guard_middleware,
        ));

    // Long-lived SSE stream is mounted without the 30s request timeout.
    let api_v1 = Router::new()
        .route("/events", get(system::sse_events))
        .merge(api_v1_timed);

    let arr_timeout = TimeoutLayer::with_status_code(
        StatusCode::REQUEST_TIMEOUT,
        Duration::from_secs(30),
    );

    let core_app = Router::new()
        .route("/", get(static_or_spa_fallback))
        .route("/healthz", get(healthz))
        .route("/api/docs", get(openapi::api_docs_html))
        .route("/api/docs/app.js", get(openapi::api_docs_js))
        .route("/api", get(arr_v3::api_version_info))
        .route("/radarr/api", get(arr_v3::api_version_info))
        .route("/sonarr/api", get(arr_v3::api_version_info))
        .nest("/api/v1", api_v1)
        .nest(
            "/api/v3",
            arr_v3::router(arr_v3::ArrFlavor::Unified).layer(arr_timeout),
        )
        .nest(
            "/radarr/api/v3",
            arr_v3::router(arr_v3::ArrFlavor::Radarr).layer(arr_timeout),
        )
        .nest(
            "/sonarr/api/v3",
            arr_v3::router(arr_v3::ArrFlavor::Sonarr).layer(arr_timeout),
        )
        .fallback(static_or_spa_fallback);

    let mounted_base = state.proxy_config.snapshot().base_path;
    let root = if mounted_base.is_empty() {
        core_app
    } else {
        let base_slash = format!("{mounted_base}/");
        Router::new()
            .route("/healthz", get(healthz))
            .route(&base_slash, get(static_or_spa_fallback))
            .nest(&mounted_base, core_app)
    };

    let outer_layers = ServiceBuilder::new()
        .layer(axum::Extension(MountedBasePath(mounted_base)))
        .layer(TraceLayer::new_for_http())
        .layer(CompressionLayer::new())
        .layer(middleware::from_fn_with_state(
            state.proxy_config.clone(),
            proxy_context_middleware,
        ))
        .layer(middleware::from_fn(request_id_middleware))
        .layer(middleware::from_fn_with_state(
            state.proxy_config.clone(),
            security_headers_middleware,
        ));

    root.with_state(state).layer(outer_layers)
}

/// Unauthenticated health and database connectivity check.
#[utoipa::path(
    get,
    path = "/api/v1/health",
    tag = "Health",
    responses(
        (status = 200, description = "Service and database healthy", body = HealthResponse),
        (status = 503, description = "Database unavailable", body = crate::error::ErrorEnvelope)
    )
)]
pub(crate) async fn healthz(State(state): State<Arc<AppState>>) -> impl IntoResponse {
    match db::health_check(&state.db).await {
        Ok(engine) => (
            StatusCode::OK,
            Json(HealthResponse {
                status: "ok",
                version: env!("CARGO_PKG_VERSION"),
                database: DatabaseHealth {
                    engine,
                    status: "ok",
                },
            }),
        )
            .into_response(),
        Err(err) => {
            tracing::error!(error = ?err, "healthz database check failed");
            AppError::ServiceUnavailable("Database unavailable".to_string()).into_response()
        }
    }
}

async fn api_not_found() -> AppError {
    AppError::NotFound
}

async fn static_or_spa_fallback(
    axum::Extension(MountedBasePath(mounted_base)): axum::Extension<MountedBasePath>,
    uri: Uri,
) -> Response {
    let path = uri.path().trim_start_matches('/');

    if path == "api"
        || path.starts_with("api/")
        || path == "radarr/api"
        || path.starts_with("radarr/api/")
        || path == "sonarr/api"
        || path.starts_with("sonarr/api/")
    {
        return AppError::NotFound.into_response();
    }

    if !path.is_empty()
        && let Some(content) = UiAssets::get(path)
    {
        return asset_response(path, content.data.into_owned());
    }

    // Never serve index.html for missing static asset files (prevents MIME mismatch errors).
    if path.starts_with("assets/") || path.ends_with(".js") || path.ends_with(".css") {
        return StatusCode::NOT_FOUND.into_response();
    }

    match UiAssets::get("index.html") {
        Some(index) => {
            let html = String::from_utf8_lossy(&index.data);
            let escaped_base = mounted_base
                .replace('&', "&amp;")
                .replace('"', "&quot;")
                .replace('<', "&lt;")
                .replace('>', "&gt;");
            let base_href = format!("{escaped_base}/");
            let with_base = html.replacen(
                "<head>",
                &format!("<head><base href=\"{base_href}\"><meta name=\"marquee-base\" content=\"{escaped_base}\">"),
                1,
            );
            let rendered = with_base;

            let mut res = (StatusCode::OK, rendered).into_response();
            res.headers_mut().insert(
                header::CONTENT_TYPE,
                HeaderValue::from_static("text/html; charset=utf-8"),
            );
            res.headers_mut().insert(
                header::CACHE_CONTROL,
                HeaderValue::from_static("no-cache"),
            );
            res
        }
        None => (
            StatusCode::SERVICE_UNAVAILABLE,
            "Frontend assets are not built. Run `npm --prefix ui run build`.",
        )
            .into_response(),
    }
}

fn asset_response(path: &str, body: Vec<u8>) -> Response {
    let mime = mime_guess::from_path(path).first_or_octet_stream();
    let cache_control = if path.starts_with("assets/") {
        "public, max-age=31536000, immutable"
    } else {
        "no-cache"
    };

    let mut res = (StatusCode::OK, body).into_response();
    if let Ok(ct) = HeaderValue::from_str(mime.as_ref()) {
        res.headers_mut().insert(header::CONTENT_TYPE, ct);
    }
    res.headers_mut().insert(
        header::CACHE_CONTROL,
        HeaderValue::from_static(cache_control),
    );
    res
}

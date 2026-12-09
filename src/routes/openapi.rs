use axum::{
    Json,
    http::{HeaderValue, StatusCode, header},
    response::{IntoResponse, Response},
};
use utoipa::{
    Modify, OpenApi,
    openapi::security::{ApiKey, ApiKeyValue, HttpAuthScheme, HttpBuilder, SecurityScheme},
};

use crate::{
    db::DbEngine,
    error::ErrorEnvelope,
    health::HealthIssue,
    notifications::{ChannelType, NotificationEvent, NotificationPayload},
    routes::{
        DatabaseHealth, HealthResponse,
        calendar::{CalendarEvent, CalendarResponse},
        native_api::{
            BulkEpisodeMonitoringRequest, BulkEpisodeMonitoringResponse, CreateTagRequest,
            LookupMediaItem, NativeEpisodeView, NativeMediaFileView, PaginatedResponse,
            PaginationMeta, RenameTagRequest, TagSummary, WantedCutoffItem, WantedMissingItem,
        },
        system::{
            DashboardActivityEntry, DashboardKpi, DashboardLibraryStorage,
            DashboardOverviewResponse, DashboardRecentItem, DashboardServicesSummary,
            DashboardTriage, DashboardTriageItem, DiskSpaceEntry, DiskSummary, HealthSummary,
            MediaSummaryCounts, QueueSummaryCounts, SeriesSummaryCounts, SystemHealthResponse,
            SystemStatusResponse, SystemSummaryResponse,
        },
    },
};

struct SecurityAddon;

impl Modify for SecurityAddon {
    fn modify(&self, openapi: &mut utoipa::openapi::OpenApi) {
        let components = openapi.components.get_or_insert_with(Default::default);
        components.add_security_scheme(
            "BearerAuth",
            SecurityScheme::Http(
                HttpBuilder::new()
                    .scheme(HttpAuthScheme::Bearer)
                    .bearer_format("Marquee API Key (mq_...)")
                    .description(Some(
                        "Scoped Marquee API key passed as `Authorization: Bearer mq_...`",
                    ))
                    .build(),
            ),
        );
        components.add_security_scheme(
            "ApiKeyAuth",
            SecurityScheme::ApiKey(ApiKey::Header(ApiKeyValue::with_description(
                "X-Api-Key",
                "Scoped Marquee API key passed in the `X-Api-Key` header",
            ))),
        );
    }
}

#[derive(OpenApi)]
#[openapi(
    info(
        title = "Marquee API",
        version = "1.0.0",
        description = "Native unified REST API for Marquee (Movies, TV, Anime, Multi-Version Targets, Quality Profiles, Indexers, Downloads, Calendar, and System Operations). Authenticate with `Authorization: Bearer <api_key>` or `X-Api-Key: <api_key>`."
    ),
    modifiers(&SecurityAddon),
    tags(
        (name = "Health", description = "Unauthenticated health checks"),
        (name = "System", description = "System status, unified dashboard summary, disk space, and operations"),
        (name = "Library", description = "Unified movies, TV, anime lookup, episodes, and media files"),
        (name = "Wanted", description = "Missing media and quality cutoff-unmet items"),
        (name = "Tags", description = "First-class tag registry across all Marquee entities"),
        (name = "Calendar", description = "Unified movie release & episode air-date calendar and iCal feed"),
        (name = "Quality", description = "Quality profiles and custom formats"),
        (name = "Indexers", description = "Newznab, Torznab, RSS indexers and Prowlarr sync"),
        (name = "Downloads", description = "Download clients, aggregated queue, history, and blocklist"),
        (name = "Media Servers", description = "Plex, Jellyfin, and Emby connections"),
        (name = "Notifications", description = "Notification channels and HMAC-SHA256 signed outbound webhooks")
    ),
    paths(
        crate::routes::healthz,
        crate::routes::system::system_status,
        crate::routes::system::dashboard_overview,
        crate::routes::system::system_summary,
        crate::routes::system::system_health,
        crate::routes::system::system_diskspace,
        crate::routes::native_api::lookup_media,
        crate::routes::native_api::list_library_files,
        crate::routes::libraries::list_unmatched_media,
        crate::routes::library_browse::browse_library_items,
        crate::routes::native_api::list_item_episodes,
        crate::routes::native_api::bulk_update_episode_monitoring,
        crate::routes::native_api::list_wanted_missing,
        crate::routes::native_api::list_wanted_cutoff,
        crate::routes::native_api::list_tags,
        crate::routes::native_api::create_tag,
        crate::routes::native_api::rename_tag,
        crate::routes::native_api::delete_tag,
        crate::routes::calendar::list_calendar_events,
        crate::routes::calendar::calendar_ical_feed,
        crate::routes::collections::list_collections,
        crate::routes::discover::get_discover_shelves,
        crate::routes::quality::list_profiles,
        crate::routes::quality::get_profile,
        crate::routes::quality::list_formats,
        crate::routes::quality::get_format,
        crate::routes::indexers::list_indexers,
        crate::routes::indexers::get_indexer,
        crate::routes::indexers::list_release_profiles,
        crate::routes::downloads::list_clients,
        crate::routes::downloads::get_client,
        crate::routes::downloads::get_queue,
        crate::routes::downloads::list_history,
        crate::routes::downloads::list_blocklist,
        crate::routes::media_servers::list_media_servers,
        crate::routes::media_servers::get_media_server,
        crate::routes::notifications::list_channels,
        crate::routes::notifications::get_channel,
    ),
    components(
        schemas(
            ErrorEnvelope,
            crate::quality::release_profiles::ReleaseProfileRule,
            crate::library::collections::CollectionView,
            crate::library::collections::CollectionPartView,
            crate::routes::libraries::UnmatchedItemView,
            crate::routes::libraries::UnmatchedFileView,
            crate::routes::libraries::UnmatchedMediaResponse,
            crate::routes::discover::DiscoverItemView,
            crate::routes::discover::DiscoverShelfView,
            crate::routes::discover::DiscoverShelvesResponse,
            crate::routes::library_browse::BrowseVersionSummary,
            crate::routes::library_browse::BrowseMediaItem,
            crate::routes::library_browse::BrowseScrubberBucket,
            crate::routes::library_browse::LibraryBrowseResponse,
            DbEngine,
            HealthResponse,
            DatabaseHealth,
            SystemStatusResponse,
            SystemSummaryResponse,
            DashboardOverviewResponse,
            DashboardKpi,
            DashboardRecentItem,
            DashboardTriage,
            DashboardTriageItem,
            DashboardLibraryStorage,
            DashboardActivityEntry,
            DashboardServicesSummary,
            SystemHealthResponse,
            HealthIssue,
            MediaSummaryCounts,
            SeriesSummaryCounts,
            QueueSummaryCounts,
            DiskSummary,
            HealthSummary,
            DiskSpaceEntry,
            PaginationMeta,
            PaginatedResponse<NativeMediaFileView>,
            PaginatedResponse<WantedMissingItem>,
            PaginatedResponse<WantedCutoffItem>,
            LookupMediaItem,
            NativeMediaFileView,
            NativeEpisodeView,
            BulkEpisodeMonitoringRequest,
            BulkEpisodeMonitoringResponse,
            WantedMissingItem,
            WantedCutoffItem,
            TagSummary,
            CreateTagRequest,
            RenameTagRequest,
            CalendarResponse,
            CalendarEvent,
            ChannelType,
            NotificationEvent,
            NotificationPayload,
        )
    )
)]
pub struct ApiDoc;

/// Serves the live OpenAPI 3.1 JSON specification at `/api/v1/openapi.json`.
pub async fn openapi_json() -> impl IntoResponse {
    let spec = ApiDoc::openapi();
    (
        StatusCode::OK,
        [(header::CACHE_CONTROL, HeaderValue::from_static("no-cache"))],
        Json(spec),
    )
}

/// Self-contained, CSP-compliant interactive API Explorer at `/api/docs`.
pub(crate) async fn api_docs_html(
    axum::Extension(super::MountedBasePath(mounted_base)): axum::Extension<super::MountedBasePath>,
) -> Response {
    let base = mounted_base
        .replace('&', "&amp;")
        .replace('"', "&quot;")
        .replace('<', "&lt;")
        .replace('>', "&gt;");
    let html = format!(
        r#"<!doctype html>
<html lang="en">
<head>
  <meta charset="utf-8" />
  <meta name="viewport" content="width=device-width, initial-scale=1" />
  <meta name="marquee-base" content="{base}" />
  <title>Marquee API Reference</title>
  <style>
    :root {{ color-scheme: dark; --bg:#0b0f17; --card:#121826; --border:#232d42; --fg:#e5edf7; --muted:#94a3b8; --accent:#38bdf8; --get:#22c55e; --post:#3b82f6; --put:#f59e0b; --patch:#a855f7; --delete:#ef4444; }}
    * {{ box-sizing: border-box; }}
    body {{ margin:0; font-family: system-ui, -apple-system, Segoe UI, Roboto, sans-serif; background:var(--bg); color:var(--fg); line-height:1.5; }}
    header {{ border-bottom:1px solid var(--border); padding:16px 24px; display:flex; flex-wrap:wrap; gap:12px; align-items:center; justify-content:space-between; background:var(--card); }}
    h1 {{ margin:0; font-size:1.2rem; }}
    .muted {{ color:var(--muted); font-size:0.9rem; }}
    .controls {{ display:flex; gap:8px; flex-wrap:wrap; align-items:center; }}
    input {{ background:#0b0f17; color:var(--fg); border:1px solid var(--border); border-radius:6px; padding:8px 10px; min-width:260px; font-size:0.9rem; }}
    button, a.btn {{ background:var(--accent); color:#04111d; border:none; border-radius:6px; padding:8px 12px; font-weight:600; cursor:pointer; text-decoration:none; font-size:0.85rem; }}
    button.secondary, a.btn.secondary {{ background:transparent; color:var(--fg); border:1px solid var(--border); }}
    main {{ max-width:1040px; margin:24px auto; padding:0 16px 48px; }}
    .endpoint {{ background:var(--card); border:1px solid var(--border); border-radius:10px; margin-bottom:14px; overflow:hidden; }}
    .ep-head {{ padding:12px 16px; display:flex; align-items:center; gap:10px; flex-wrap:wrap; border-bottom:1px solid var(--border); }}
    .method {{ font-weight:700; font-size:0.75rem; padding:3px 8px; border-radius:4px; text-transform:uppercase; color:#04111d; }}
    .m-get {{ background:var(--get); }} .m-post {{ background:var(--post); }} .m-put {{ background:var(--put); }} .m-patch {{ background:var(--patch); }} .m-delete {{ background:var(--delete); }}
    .path {{ font-family: ui-monospace, SFMono-Regular, Menlo, monospace; font-size:0.92rem; }}
    .ep-body {{ padding:12px 16px; }}
    pre {{ background:#070a10; border:1px solid var(--border); border-radius:8px; padding:12px; overflow:auto; font-size:0.82rem; max-height:360px; }}
  </style>
</head>
<body>
  <header>
    <div>
      <h1 id="title">Marquee API Reference</h1>
      <div id="subtitle" class="muted">Loading OpenAPI 3.1 specification...</div>
    </div>
    <div class="controls">
      <input id="apiKey" type="password" placeholder="Optional API Key (Bearer mq_...)" />
      <a class="btn secondary" href="{base}/api/v1/openapi.json" target="_blank" rel="noopener">Download openapi.json</a>
    </div>
  </header>
  <main id="content"><p class="muted">Loading...</p></main>
  <script src="{base}/api/docs/app.js"></script>
</body>
</html>"#
    );

    let mut res = (StatusCode::OK, html).into_response();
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

/// Same-origin JS for `/api/docs` (strictly CSP-compliant with `script-src 'self'`).
pub async fn api_docs_js() -> Response {
    const JS: &str = r#"(async function () {
  const base = document.querySelector('meta[name="marquee-base"]')?.content || '';
  const root = document.getElementById('content');
  const keyInput = document.getElementById('apiKey');
  try {
    const res = await fetch(`${base}/api/v1/openapi.json`);
    const spec = await res.json();
    document.getElementById('title').textContent = `${spec.info?.title || 'Marquee API'} (${spec.info?.version || ''})`;
    document.getElementById('subtitle').textContent = spec.info?.description || '';
    root.innerHTML = '';
    const paths = spec.paths || {};
    for (const [path, methods] of Object.entries(paths)) {
      for (const [method, op] of Object.entries(methods)) {
        const card = document.createElement('section');
        card.className = 'endpoint';
        const head = document.createElement('div');
        head.className = 'ep-head';
        const badge = document.createElement('span');
        badge.className = `method m-${method.toLowerCase()}`;
        badge.textContent = method;
        const pEl = document.createElement('span');
        pEl.className = 'path';
        pEl.textContent = path;
        const summary = document.createElement('span');
        summary.className = 'muted';
        summary.textContent = op.summary || '';
        head.append(badge, pEl, summary);
        const body = document.createElement('div');
        body.className = 'ep-body';
        if (method.toLowerCase() === 'get' && !path.includes('{')) {
          const btn = document.createElement('button');
          btn.textContent = 'Try it out';
          const out = document.createElement('pre');
          out.style.display = 'none';
          btn.addEventListener('click', async () => {
            out.style.display = 'block';
            out.textContent = 'Requesting...';
            const headers = {};
            const key = keyInput.value.trim();
            if (key) headers['Authorization'] = `Bearer ${key}`;
            try {
              const r = await fetch(`${base}${path}`, { headers });
              const txt = await r.text();
              let formatted = txt;
              try { formatted = JSON.stringify(JSON.parse(txt), null, 2); } catch {}
              out.textContent = `HTTP ${r.status}\n\n${formatted}`;
            } catch (e) {
              out.textContent = String(e);
            }
          });
          body.append(btn, out);
        }
        card.append(head, body);
        root.append(card);
      }
    }
  } catch (err) {
    root.innerHTML = '';
    const pre = document.createElement('pre');
    pre.textContent = `Failed to load OpenAPI spec: ${String(err)}`;
    root.append(pre);
  }
})();"#;

    let mut res = (StatusCode::OK, JS).into_response();
    res.headers_mut().insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("application/javascript; charset=utf-8"),
    );
    res.headers_mut().insert(
        header::CACHE_CONTROL,
        HeaderValue::from_static("no-cache"),
    );
    res
}

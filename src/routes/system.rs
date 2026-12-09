use std::collections::{HashMap, HashSet};
use std::convert::Infallible;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use axum::{
    Json, Router,
    body::Body,
    extract::{DefaultBodyLimit, Path, Query, State},
    http::{HeaderMap, HeaderValue, StatusCode, header},
    response::{
        IntoResponse, Response,
        sse::{Event, KeepAlive, Sse},
    },
    routing::{delete, get, post},
};
use chrono::{DateTime, Utc};
use futures::stream::Stream;
use sea_orm::{ColumnTrait, EntityTrait, PaginatorTrait, QueryFilter, QueryOrder, QuerySelect};
use serde::{Deserialize, Serialize};
use tokio_stream::StreamExt;
use tokio_stream::wrappers::BroadcastStream;
use utoipa::ToSchema;

use crate::{
    auth::{
        audit::{AuditEvent, record_audit},
        extractor::AuthUser,
    },
    db::{
        DbEngine,
        entities::{
            activity_history, download_clients, episodes, indexers, libraries,
            media_files, media_items, media_servers, pending_delayed_grabs,
            root_folders, tracked_downloads, version_target_episodes, version_targets,
        },
    },
    diagnostics::{ProxyDiagnostics, build_diagnostics},
    error::{AppError, ErrorEnvelope},
    library::{fs::inspect_path_async, media_management::is_read_only_effective},
    middleware::proxy::RequestContext,
    routes::AppState,
    tasks::{self, BackupFileInfo, TaskInfo},
};

#[derive(Deserialize)]
struct LogsTailQuery {
    lines: Option<usize>,
}

#[derive(Serialize)]
struct LogsTailResponse {
    filename: Option<String>,
    lines: Vec<String>,
}

#[derive(Deserialize)]
struct SetLogLevelRequest {
    level: String,
}

#[derive(Deserialize)]
struct FsBrowseQuery {
    path: Option<String>,
}

const MAX_BACKUP_UPLOAD_BYTES: usize = 25 * 1024 * 1024;

pub fn router() -> Router<Arc<AppState>> {
    Router::new()
        .route("/status", get(system_status))
        .route("/summary", get(system_summary))
        .route("/health", get(system_health))
        .route("/diskspace", get(system_diskspace))
        .route("/tasks", get(list_tasks))
        .route("/tasks/{id}/run", post(run_task_now))
        .route("/backups", get(list_backups).post(create_backup))
        .route(
            "/backups/restore",
            post(restore_backup_upload).layer(DefaultBodyLimit::max(MAX_BACKUP_UPLOAD_BYTES)),
        )
        .route("/backups/{filename}", delete(delete_backup))
        .route("/backups/{filename}/download", get(download_backup))
        .route("/backups/{filename}/restore", post(restore_backup))
        .route("/logs", get(tail_logs))
        .route("/logs/download", get(download_logs))
        .route("/logs/level", get(get_log_level).put(set_log_level))
        .route("/diagnostics", get(get_diagnostics))
        .route("/fs/browse", get(browse_fs))
}

#[derive(Debug, Serialize, ToSchema)]
pub struct SystemHealthResponse {
    pub issues: Vec<crate::health::HealthIssue>,
    pub error_count: usize,
    pub warning_count: usize,
}

#[utoipa::path(
    get,
    path = "/api/v1/system/health",
    tag = "System",
    summary = "System health check issues",
    security(("BearerAuth" = []), ("ApiKeyAuth" = [])),
    responses(
        (status = 200, description = "Active health issues", body = SystemHealthResponse),
        (status = 401, description = "Unauthorized", body = ErrorEnvelope),
    )
)]
pub async fn system_health(
    State(state): State<Arc<AppState>>,
    auth: AuthUser,
) -> Result<Json<SystemHealthResponse>, AppError> {
    auth.require_permission("library.view")?;
    let issues =
        crate::health::collect_health_issues(&state.db, &state.secret_key, &state.config)
            .await
            .map_err(AppError::Internal)?;
    let error_count = issues.iter().filter(|i| i.severity == "error").count();
    let warning_count = issues.iter().filter(|i| i.severity != "error").count();
    Ok(Json(SystemHealthResponse {
        issues,
        error_count,
        warning_count,
    }))
}

#[derive(Debug, Serialize, ToSchema)]
pub struct SystemStatusResponse {
    pub app: &'static str,
    pub version: &'static str,
    pub api_version: &'static str,
    pub database_engine: DbEngine,
    pub read_only: bool,
    pub started_at: DateTime<Utc>,
    pub uptime_seconds: i64,
    pub base_path: String,
    pub openapi_url: String,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct MediaSummaryCounts {
    pub total: u64,
    pub monitored: u64,
    pub with_files: u64,
    pub missing: u64,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct SeriesSummaryCounts {
    pub total: u64,
    pub monitored: u64,
    pub episodes_total: u64,
    pub episodes_with_files: u64,
    pub episodes_missing: u64,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct QueueSummaryCounts {
    pub active: u64,
    pub delayed: u64,
    pub failed: u64,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct DiskSummary {
    pub root_folders: usize,
    pub total_bytes: u64,
    pub free_bytes: u64,
    pub unhealthy_folders: usize,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct HealthSummary {
    pub status: &'static str,
    pub warnings: Vec<String>,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct SystemSummaryResponse {
    pub version: &'static str,
    pub read_only: bool,
    pub libraries: u64,
    pub movies: MediaSummaryCounts,
    pub series: SeriesSummaryCounts,
    pub queue: QueueSummaryCounts,
    pub disk: DiskSummary,
    pub health: HealthSummary,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct DiskSpaceEntry {
    pub root_folder_id: String,
    pub library_id: String,
    pub library_name: String,
    pub path: String,
    pub label: String,
    pub exists: bool,
    pub writable: bool,
    pub free_bytes: Option<u64>,
    pub total_bytes: Option<u64>,
}

/// System status and API discovery metadata.
#[utoipa::path(
    get,
    path = "/api/v1/system/status",
    tag = "System",
    security(("BearerAuth" = []), ("ApiKeyAuth" = [])),
    responses(
        (status = 200, description = "Marquee system status", body = SystemStatusResponse),
        (status = 401, description = "Unauthorized", body = ErrorEnvelope)
    )
)]
pub async fn system_status(
    State(state): State<Arc<AppState>>,
    _auth: AuthUser,
) -> Result<Json<SystemStatusResponse>, AppError> {
    let engine = DbEngine::from_backend(sea_orm::ConnectionTrait::get_database_backend(&state.db));
    let read_only =
        is_read_only_effective(&state.db, &state.secret_key, state.config.read_only_mode).await;
    let base_path = state.proxy_config.snapshot().base_path;
    let openapi_url = format!("{base_path}/api/v1/openapi.json");
    let uptime_seconds = (Utc::now() - state.started_at).num_seconds().max(0);

    Ok(Json(SystemStatusResponse {
        app: "marquee",
        version: env!("CARGO_PKG_VERSION"),
        api_version: "v1",
        database_engine: engine,
        read_only,
        started_at: state.started_at,
        uptime_seconds,
        base_path,
        openapi_url,
    }))
}

async fn collect_disk_space(state: &AppState) -> Result<Vec<DiskSpaceEntry>, AppError> {
    let libs = libraries::Entity::find()
        .all(&state.db)
        .await
        .map_err(|e| AppError::Internal(e.into()))?;
    let lib_names: HashMap<String, String> =
        libs.into_iter().map(|l| (l.id, l.name)).collect();

    let folders = root_folders::Entity::find()
        .all(&state.db)
        .await
        .map_err(|e| AppError::Internal(e.into()))?;

    let mut entries = Vec::with_capacity(folders.len());
    for rf in folders {
        let health = inspect_path_async(rf.path.clone()).await;
        let library_name = lib_names
            .get(&rf.library_id)
            .cloned()
            .unwrap_or_else(|| "Library".to_string());
        let label = library_name.clone();
        entries.push(DiskSpaceEntry {
            root_folder_id: rf.id,
            library_id: rf.library_id,
            library_name,
            path: rf.path,
            label,
            exists: health.exists,
            writable: health.writable,
            free_bytes: health.free_bytes,
            total_bytes: health.total_bytes,
        });
    }
    Ok(entries)
}

/// Root folder disk space and writability status.
#[utoipa::path(
    get,
    path = "/api/v1/system/diskspace",
    tag = "System",
    security(("BearerAuth" = []), ("ApiKeyAuth" = [])),
    responses(
        (status = 200, description = "Disk space per configured root folder", body = [DiskSpaceEntry]),
        (status = 401, description = "Unauthorized", body = ErrorEnvelope),
        (status = 403, description = "Forbidden", body = ErrorEnvelope)
    )
)]
pub async fn system_diskspace(
    State(state): State<Arc<AppState>>,
    auth: AuthUser,
) -> Result<Json<Vec<DiskSpaceEntry>>, AppError> {
    auth.require_permission("library.view")?;
    let entries = collect_disk_space(&state).await?;
    Ok(Json(entries))
}

/// Unified single-call dashboard summary (movies, series, episodes, queue, disk, health).
#[utoipa::path(
    get,
    path = "/api/v1/system/summary",
    tag = "System",
    security(("BearerAuth" = []), ("ApiKeyAuth" = [])),
    responses(
        (status = 200, description = "Unified dashboard summary", body = SystemSummaryResponse),
        (status = 401, description = "Unauthorized", body = ErrorEnvelope),
        (status = 403, description = "Forbidden", body = ErrorEnvelope)
    )
)]
pub async fn system_summary(
    State(state): State<Arc<AppState>>,
    auth: AuthUser,
) -> Result<Json<SystemSummaryResponse>, AppError> {
    if !auth.has_permission("library.view") && !auth.has_permission("queue.view") {
        return Err(AppError::Forbidden(
            "Requires library.view or queue.view permission".to_string(),
        ));
    }

    let read_only =
        is_read_only_effective(&state.db, &state.secret_key, state.config.read_only_mode).await;
    let libraries_count = libraries::Entity::find()
        .count(&state.db)
        .await
        .map_err(|e| AppError::Internal(e.into()))?;

    let items = media_items::Entity::find()
        .all(&state.db)
        .await
        .map_err(|e| AppError::Internal(e.into()))?;
    let targets = version_targets::Entity::find()
        .all(&state.db)
        .await
        .map_err(|e| AppError::Internal(e.into()))?;
    let files: Vec<(String, Option<String>)> = media_files::Entity::find()
        .select_only()
        .column(media_files::Column::VersionTargetId)
        .column(media_files::Column::EpisodeId)
        .into_tuple()
        .all(&state.db)
        .await
        .map_err(|e| AppError::Internal(e.into()))?;
    let all_episodes: Vec<(String, String, i32, Option<String>)> = episodes::Entity::find()
        .select_only()
        .column(episodes::Column::Id)
        .column(episodes::Column::MediaItemId)
        .column(episodes::Column::SeasonNumber)
        .column(episodes::Column::AirDate)
        .into_tuple()
        .all(&state.db)
        .await
        .map_err(|e| AppError::Internal(e.into()))?;
    let vte_rows = version_target_episodes::Entity::find()
        .all(&state.db)
        .await
        .map_err(|e| AppError::Internal(e.into()))?;

    let mut vt_to_item: HashMap<&str, &str> = HashMap::with_capacity(targets.len());
    let mut monitored_targets_by_item: HashMap<&str, Vec<&str>> = HashMap::new();
    let mut monitored_items: HashSet<&str> = HashSet::new();
    for vt in &targets {
        vt_to_item.insert(vt.id.as_str(), vt.media_item_id.as_str());
        if vt.monitored {
            monitored_items.insert(vt.media_item_id.as_str());
            monitored_targets_by_item
                .entry(vt.media_item_id.as_str())
                .or_default()
                .push(vt.id.as_str());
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

    let mut items_with_files: HashSet<&str> = HashSet::new();
    let mut episodes_with_files: HashSet<&str> = HashSet::new();
    for (vt_id, ep_id) in &files {
        if let Some(&item_id) = vt_to_item.get(vt_id.as_str()) {
            items_with_files.insert(item_id);
        }
        if let Some(ep_id) = ep_id.as_deref() {
            episodes_with_files.insert(ep_id);
        }
    }

    let mut movies = MediaSummaryCounts {
        total: 0,
        monitored: 0,
        with_files: 0,
        missing: 0,
    };
    let mut series_total: u64 = 0;
    let mut series_monitored: u64 = 0;
    for item in &items {
        let is_monitored = monitored_items.contains(item.id.as_str());
        if item.media_type.eq_ignore_ascii_case("movies") {
            movies.total += 1;
            if is_monitored {
                movies.monitored += 1;
            }
            let has_file = items_with_files.contains(item.id.as_str());
            if has_file {
                movies.with_files += 1;
            } else if is_monitored {
                movies.missing += 1;
            }
        } else {
            series_total += 1;
            if is_monitored {
                series_monitored += 1;
            }
        }
    }

    let today = Utc::now().format("%Y-%m-%d").to_string();
    let episodes_total = all_episodes.len() as u64;
    let mut ep_with_file_count: u64 = 0;
    let mut ep_missing_count: u64 = 0;
    for (ep_id, item_id, season_number, air_date) in &all_episodes {
        if episodes_with_files.contains(ep_id.as_str()) {
            ep_with_file_count += 1;
            continue;
        }
        let aired = air_date
            .as_deref()
            .and_then(|s| s.trim().get(0..10))
            .is_some_and(|d| d <= today.as_str());
        if !aired {
            continue;
        }
        let is_ep_monitored = monitored_targets_by_item
            .get(item_id.as_str())
            .is_some_and(|tids| {
                tids.iter().any(|tid| {
                    vte_map
                        .get(&(*tid, ep_id.as_str()))
                        .copied()
                        .unwrap_or(*season_number > 0)
                })
            });
        if is_ep_monitored {
            ep_missing_count += 1;
        }
    }

    let active_queue = tracked_downloads::Entity::find()
        .filter(tracked_downloads::Column::State.is_in([
            "queued",
            "downloading",
            "relocating",
            "importing",
            "needs_manual_import",
        ]))
        .count(&state.db)
        .await
        .map_err(|e| AppError::Internal(e.into()))?;
    let failed_queue = tracked_downloads::Entity::find()
        .filter(tracked_downloads::Column::State.eq("failed"))
        .count(&state.db)
        .await
        .map_err(|e| AppError::Internal(e.into()))?;
    let delayed_queue = pending_delayed_grabs::Entity::find()
        .filter(pending_delayed_grabs::Column::State.eq("pending"))
        .count(&state.db)
        .await
        .map_err(|e| AppError::Internal(e.into()))?;

    let disk_entries = collect_disk_space(&state).await?;
    let mut seen_paths: HashSet<String> = HashSet::new();
    let mut total_bytes: u64 = 0;
    let mut free_bytes: u64 = 0;
    let mut unhealthy_folders: usize = 0;
    let mut warnings: Vec<String> = Vec::new();
    for entry in &disk_entries {
        if !entry.exists {
            unhealthy_folders += 1;
            warnings.push(format!("Root folder missing: {}", entry.path));
        } else if !entry.writable && !read_only {
            unhealthy_folders += 1;
            warnings.push(format!("Root folder not writable: {}", entry.path));
        }
        let key = crate::library::fs::normalize_root_path(&entry.path).to_ascii_lowercase();
        if seen_paths.insert(key) {
            total_bytes = total_bytes.saturating_add(entry.total_bytes.unwrap_or(0));
            free_bytes = free_bytes.saturating_add(entry.free_bytes.unwrap_or(0));
        }
    }
    if read_only {
        warnings.push("Read-Only Safe Mode is active".to_string());
    }

    Ok(Json(SystemSummaryResponse {
        version: env!("CARGO_PKG_VERSION"),
        read_only,
        libraries: libraries_count,
        movies,
        series: SeriesSummaryCounts {
            total: series_total,
            monitored: series_monitored,
            episodes_total,
            episodes_with_files: ep_with_file_count,
            episodes_missing: ep_missing_count,
        },
        queue: QueueSummaryCounts {
            active: active_queue,
            delayed: delayed_queue,
            failed: failed_queue,
        },
        disk: DiskSummary {
            root_folders: disk_entries.len(),
            total_bytes,
            free_bytes,
            unhealthy_folders,
        },
        health: HealthSummary {
            status: if warnings.is_empty() { "ok" } else { "warning" },
            warnings,
        },
    }))
}

/// Authenticated SSE endpoint streaming live `EventBus` events plus 15s heartbeats
/// with `X-Accel-Buffering: no`.
pub async fn sse_events(
    State(state): State<Arc<AppState>>,
    auth: AuthUser,
) -> Result<Response, AppError> {
    if !auth.has_permission("library.view") && !auth.has_permission("queue.view") {
        return Err(AppError::Forbidden(
            "Requires library.view or queue.view permission".to_string(),
        ));
    }

    let initial = futures::stream::once(async {
        Ok::<Event, Infallible>(
            Event::default()
                .event("connected")
                .data(serde_json::json!({ "status": "connected", "version": env!("CARGO_PKG_VERSION") }).to_string()),
        )
    });

    let rx = state.events.subscribe();
    let live_events = BroadcastStream::new(rx).filter_map(|msg| match msg {
        Ok(ev) => {
            let name = ev.event_name();
            let data = serde_json::to_string(&ev).unwrap_or_default();
            Some(Ok::<Event, Infallible>(Event::default().event(name).data(data)))
        }
        Err(tokio_stream::wrappers::errors::BroadcastStreamRecvError::Lagged(skipped)) => {
            Some(Ok::<Event, Infallible>(
                Event::default()
                    .event("lagged")
                    .data(serde_json::json!({ "skipped": skipped }).to_string()),
            ))
        }
    });

    let stream: std::pin::Pin<Box<dyn Stream<Item = Result<Event, Infallible>> + Send>> =
        Box::pin(initial.chain(live_events));

    let sse = Sse::new(stream).keep_alive(
        KeepAlive::new()
            .interval(Duration::from_secs(15))
            .text("heartbeat"),
    );

    let mut res = sse.into_response();
    res.headers_mut().insert(
        "x-accel-buffering",
        HeaderValue::from_static("no"),
    );
    res.headers_mut().insert(
        header::CACHE_CONTROL,
        HeaderValue::from_static("no-cache"),
    );
    Ok(res)
}

async fn list_tasks(
    State(state): State<Arc<AppState>>,
    auth: AuthUser,
) -> Result<Json<Vec<TaskInfo>>, AppError> {
    auth.require_permission("system.settings")?;
    Ok(Json(state.tasks.list().await))
}

async fn run_task_now(
    State(state): State<Arc<AppState>>,
    auth: AuthUser,
    Path(task_id): Path<String>,
) -> Result<Json<TaskInfo>, AppError> {
    auth.require_permission("system.settings")?;
    let info = state
        .tasks
        .run_now(&task_id)
        .await
        .map_err(|e| AppError::BadRequest(e.to_string()))?;
    Ok(Json(info))
}

async fn list_backups(
    State(state): State<Arc<AppState>>,
    auth: AuthUser,
) -> Result<Json<Vec<BackupFileInfo>>, AppError> {
    auth.require_permission("system.settings")?;
    Ok(Json(tasks::list_backups(&state.config)))
}

async fn create_backup(
    State(state): State<Arc<AppState>>,
    auth: AuthUser,
    ctx: RequestContext,
) -> Result<(StatusCode, Json<BackupFileInfo>), AppError> {
    auth.require_permission("system.settings")?;
    auth.require_permission("system.users")?;
    let info = tasks::create_backup(&state.db, &state.config)
        .await
        .map_err(AppError::Internal)?;

    let ip = ctx.client_ip.to_string();
    record_audit(
        &state.db,
        AuditEvent {
            user_id: Some(&auth.user.id),
            event_type: "system.backup.created",
            provider: None,
            ip_address: Some(&ip),
            user_agent: ctx.user_agent.as_deref(),
            details: Some(serde_json::json!({ "filename": info.filename, "size_bytes": info.size_bytes })),
        },
    )
    .await;

    Ok((StatusCode::CREATED, Json(info)))
}

async fn download_backup(
    State(state): State<Arc<AppState>>,
    auth: AuthUser,
    Path(filename): Path<String>,
) -> Result<Response, AppError> {
    auth.require_permission("system.settings")?;
    auth.require_permission("system.users")?;
    let path = tasks::safe_backup_path(&state.config, &filename)
        .map_err(|e| AppError::BadRequest(e.to_string()))?;
    let bytes = tokio::task::spawn_blocking(move || std::fs::read(&path))
        .await
        .map_err(|e| AppError::Internal(anyhow::anyhow!("Backup read task failed: {e}")))?
        .map_err(|e| AppError::Internal(e.into()))?;

    let content_type = if filename.ends_with(".sqlite") {
        "application/x-sqlite3"
    } else {
        "application/json"
    };
    let mut res = (StatusCode::OK, bytes).into_response();
    res.headers_mut().insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static(content_type),
    );
    if let Ok(disp) = HeaderValue::from_str(&format!("attachment; filename=\"{filename}\"")) {
        res.headers_mut().insert(header::CONTENT_DISPOSITION, disp);
    }
    Ok(res)
}

async fn delete_backup(
    State(state): State<Arc<AppState>>,
    auth: AuthUser,
    ctx: RequestContext,
    Path(filename): Path<String>,
) -> Result<StatusCode, AppError> {
    auth.require_permission("system.settings")?;
    auth.require_permission("system.users")?;
    let path = tasks::safe_backup_path(&state.config, &filename)
        .map_err(|e| AppError::BadRequest(e.to_string()))?;

    tokio::task::spawn_blocking(move || std::fs::remove_file(&path))
        .await
        .map_err(|e| AppError::Internal(anyhow::anyhow!("Backup delete task failed: {e}")))?
        .map_err(|e| AppError::Internal(e.into()))?;

    let ip = ctx.client_ip.to_string();
    record_audit(
        &state.db,
        AuditEvent {
            user_id: Some(&auth.user.id),
            event_type: "system.backup.deleted",
            provider: None,
            ip_address: Some(&ip),
            user_agent: ctx.user_agent.as_deref(),
            details: Some(serde_json::json!({ "filename": filename })),
        },
    )
    .await;

    Ok(StatusCode::NO_CONTENT)
}

async fn reload_runtime_after_restore(state: &AppState) {
    if let Err(err) = state
        .proxy_config
        .load_overrides(&state.db, &state.secret_key)
        .await
    {
        tracing::warn!(error = ?err, "failed to reload proxy_config after backup restore");
    }
    if let Ok(auto_cfg) =
        crate::automation::config::load_automation_config(&state.db, &state.secret_key).await
    {
        state
            .tasks
            .set_interval("completed_download_handling", auto_cfg.cdh_interval_secs)
            .await;
        state
            .tasks
            .set_interval("rss_sync", auto_cfg.rss_interval_secs)
            .await;
        state
            .tasks
            .set_interval("missing_upgrade_sweep", auto_cfg.sweep_interval_secs)
            .await;
    }
    state.sessions.invalidate_cache();
}

async fn restore_backup(
    State(state): State<Arc<AppState>>,
    auth: AuthUser,
    ctx: RequestContext,
    Path(filename): Path<String>,
) -> Result<Json<tasks::BackupRestoreSummary>, AppError> {
    auth.require_permission("system.settings")?;
    auth.require_permission("system.users")?;
    let path = tasks::safe_backup_path(&state.config, &filename)
        .map_err(|e| AppError::BadRequest(e.to_string()))?;
    let summary = tasks::restore_backup(&state.db, &state.secret_key, &path)
        .await
        .map_err(|e| AppError::BadRequest(e.to_string()))?;

    reload_runtime_after_restore(&state).await;

    let ip = ctx.client_ip.to_string();
    record_audit(
        &state.db,
        AuditEvent {
            user_id: Some(&auth.user.id),
            event_type: "system.backup.restored",
            provider: None,
            ip_address: Some(&ip),
            user_agent: ctx.user_agent.as_deref(),
            details: Some(serde_json::json!({
                "filename": filename,
                "restored_settings": summary.restored_settings,
                "total_records": summary.total_records,
            })),
        },
    )
    .await;

    Ok(Json(summary))
}

async fn restore_backup_upload(
    State(state): State<Arc<AppState>>,
    auth: AuthUser,
    ctx: RequestContext,
    body: axum::body::Bytes,
) -> Result<Json<tasks::BackupRestoreSummary>, AppError> {
    auth.require_permission("system.settings")?;
    auth.require_permission("system.users")?;
    if body.is_empty() {
        return Err(AppError::BadRequest("Backup file is empty".to_string()));
    }
    if body.len() > MAX_BACKUP_UPLOAD_BYTES {
        return Err(AppError::BadRequest(
            "Backup file exceeds the 25 MB upload limit".to_string(),
        ));
    }
    let summary = tasks::restore_backup_bytes(&state.db, &state.secret_key, &body)
        .await
        .map_err(|e| AppError::BadRequest(e.to_string()))?;

    reload_runtime_after_restore(&state).await;

    let ip = ctx.client_ip.to_string();
    record_audit(
        &state.db,
        AuditEvent {
            user_id: Some(&auth.user.id),
            event_type: "system.backup.restored",
            provider: None,
            ip_address: Some(&ip),
            user_agent: ctx.user_agent.as_deref(),
            details: Some(serde_json::json!({
                "source": "upload",
                "restored_settings": summary.restored_settings,
                "total_records": summary.total_records,
            })),
        },
    )
    .await;

    Ok(Json(summary))
}

async fn tail_logs(
    State(state): State<Arc<AppState>>,
    auth: AuthUser,
    Query(query): Query<LogsTailQuery>,
) -> Result<Json<LogsTailResponse>, AppError> {
    auth.require_permission("system.audit")?;
    let max_lines = query.lines.unwrap_or(200).min(1000);
    let logs_dir = state.log_reload.logs_dir().to_path_buf();

    let resp = tokio::task::spawn_blocking(move || -> LogsTailResponse {
        let Some(latest) = latest_log_file(&logs_dir) else {
            return LogsTailResponse {
                filename: None,
                lines: Vec::new(),
            };
        };
        let filename = latest
            .file_name()
            .and_then(|n| n.to_str())
            .map(str::to_string);
        let lines = read_tail_lines(&latest, max_lines, 256 * 1024);
        LogsTailResponse { filename, lines }
    })
    .await
    .map_err(|e| AppError::Internal(anyhow::anyhow!("Log tail task failed: {e}")))?;

    Ok(Json(resp))
}

fn read_tail_lines(path: &std::path::Path, max_lines: usize, max_bytes: u64) -> Vec<String> {
    use std::io::{Read, Seek, SeekFrom};

    let Ok(mut file) = std::fs::File::open(path) else {
        return Vec::new();
    };
    let Ok(meta) = file.metadata() else {
        return Vec::new();
    };
    let len = meta.len();
    let start_offset = len.saturating_sub(max_bytes);
    if start_offset > 0 && file.seek(SeekFrom::Start(start_offset)).is_err() {
        return Vec::new();
    }
    let mut buf = Vec::new();
    if file.read_to_end(&mut buf).is_err() {
        return Vec::new();
    }
    let text = String::from_utf8_lossy(&buf);
    // If we seeked into the middle of the file, drop the partial first line.
    let mut lines: Vec<String> = text.lines().map(str::to_string).collect();
    if start_offset > 0 && !lines.is_empty() {
        lines.remove(0);
    }
    let start = lines.len().saturating_sub(max_lines);
    lines[start..]
        .iter()
        .map(|line| crate::routes::logs::redact_secrets(&strip_ansi_codes(line)))
        .collect()
}

/// Strips ANSI CSI escape sequences (e.g. `\x1b[3m`, `\x1b[0m`) so log files
/// render cleanly in the web UI and downloaded `.log` files.
fn strip_ansi_codes(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut chars = input.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '\x1b' && chars.peek() == Some(&'[') {
            chars.next();
            for next in chars.by_ref() {
                if ('@'..='~').contains(&next) {
                    break;
                }
            }
        } else {
            out.push(c);
        }
    }
    out
}

async fn download_logs(
    State(state): State<Arc<AppState>>,
    auth: AuthUser,
) -> Result<Response, AppError> {
    use tokio::io::{AsyncBufReadExt, BufReader};

    auth.require_permission("system.audit")?;
    let logs_dir = state.log_reload.logs_dir().to_path_buf();
    let latest = tokio::task::spawn_blocking(move || latest_log_file(&logs_dir))
        .await
        .map_err(|e| AppError::Internal(anyhow::anyhow!("Log discovery task failed: {e}")))?
        .ok_or(AppError::NotFound)?;

    let raw_filename = latest
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("marquee.log");
    let safe_filename: String = raw_filename
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'))
        .collect();
    let filename = if safe_filename.is_empty() {
        "marquee.log".to_string()
    } else {
        safe_filename
    };

    let file = tokio::fs::File::open(&latest)
        .await
        .map_err(|e| AppError::Internal(e.into()))?;
    let reader = BufReader::new(file);

    let stream = futures::stream::unfold(reader, |mut reader| async move {
        let mut line = String::new();
        match reader.read_line(&mut line).await {
            Ok(0) => None,
            Ok(_) => {
                let redacted = crate::routes::logs::redact_secrets(&strip_ansi_codes(&line));
                Some((Ok::<String, std::io::Error>(redacted), reader))
            }
            Err(e) => Some((Err(e), reader)),
        }
    });

    let mut res = (StatusCode::OK, Body::from_stream(stream)).into_response();
    res.headers_mut().insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("text/plain; charset=utf-8"),
    );
    if let Ok(disp) = HeaderValue::from_str(&format!("attachment; filename=\"{filename}\"")) {
        res.headers_mut().insert(header::CONTENT_DISPOSITION, disp);
    }
    Ok(res)
}

async fn get_log_level(
    State(state): State<Arc<AppState>>,
    auth: AuthUser,
) -> Result<Json<serde_json::Value>, AppError> {
    auth.require_permission("system.audit")?;
    Ok(Json(serde_json::json!({
        "level": state.log_reload.current_level()
    })))
}

async fn set_log_level(
    State(state): State<Arc<AppState>>,
    auth: AuthUser,
    ctx: RequestContext,
    Json(body): Json<SetLogLevelRequest>,
) -> Result<Json<serde_json::Value>, AppError> {
    auth.require_permission("system.settings")?;
    let level_lower = body.level.to_ascii_lowercase();
    let directive = match level_lower.as_str() {
        "trace" => "marquee=trace,tower_http=debug",
        "debug" => "marquee=debug,tower_http=debug",
        "info" => "marquee=info,tower_http=info",
        "warn" => "marquee=warn,tower_http=warn",
        "error" => "marquee=error,tower_http=error",
        _ => {
            return Err(AppError::BadRequest(
                "Log level must be one of: trace, debug, info, warn, error".to_string(),
            ));
        }
    };

    state
        .log_reload
        .set_level(directive)
        .map_err(|e| AppError::BadRequest(e.to_string()))?;

    let ip = ctx.client_ip.to_string();
    record_audit(
        &state.db,
        AuditEvent {
            user_id: Some(&auth.user.id),
            event_type: "system.log_level.updated",
            provider: None,
            ip_address: Some(&ip),
            user_agent: ctx.user_agent.as_deref(),
            details: Some(serde_json::json!({ "level": level_lower })),
        },
    )
    .await;

    Ok(Json(serde_json::json!({ "level": level_lower, "directive": directive })))
}

async fn get_diagnostics(
    State(state): State<Arc<AppState>>,
    auth: AuthUser,
    ctx: RequestContext,
    headers: HeaderMap,
) -> Result<Json<ProxyDiagnostics>, AppError> {
    auth.require_permission("system.settings")?;
    let proxy = state.proxy_config.snapshot();
    Ok(Json(build_diagnostics(&state.config, &proxy, &ctx, &headers)))
}

async fn browse_fs(
    auth: AuthUser,
    Query(query): Query<FsBrowseQuery>,
) -> Result<Json<crate::library::fs::BrowseResponse>, AppError> {
    auth.require_permission("system.settings")?;
    Ok(Json(
        crate::library::fs::browse_directory_async(query.path).await,
    ))
}

fn latest_log_file(logs_dir: &std::path::Path) -> Option<PathBuf> {
    let entries = std::fs::read_dir(logs_dir).ok()?;
    let mut files: Vec<(std::time::SystemTime, PathBuf)> = entries
        .flatten()
        .filter_map(|e| {
            let path = e.path();
            if path.is_file() {
                let mtime = e.metadata().ok()?.modified().ok()?;
                Some((mtime, path))
            } else {
                None
            }
        })
        .collect();
    files.sort_by_key(|b| std::cmp::Reverse(b.0));
    files.into_iter().next().map(|(_, p)| p)
}

#[derive(Debug, Serialize, ToSchema)]
pub struct DashboardKpi {
    pub movies_total: u64,
    pub movies_on_disk: u64,
    pub movies_wanted: u64,
    pub tv_shows_total: u64,
    pub tv_episodes_total: u64,
    pub tv_episodes_on_disk: u64,
    pub total_files: u64,
    pub total_size_bytes: i64,
    pub free_disk_bytes: u64,
    pub total_disk_bytes: u64,
    pub unmatched_count: u64,
    pub health_error_count: u64,
    pub health_warning_count: u64,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct DashboardRecentItem {
    pub id: String,
    pub title: String,
    pub year: Option<i32>,
    pub media_type: String,
    pub poster_url: Option<String>,
    pub status: String,
    pub quality_badge: Option<String>,
    pub has_file: bool,
    pub created_at: String,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct DashboardTriageItem {
    pub id: String,
    pub title: String,
    pub year: Option<i32>,
    pub media_type: String,
    pub tmdb_id: Option<i32>,
    pub subtitle: String,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct DashboardTriage {
    pub missing_total: u64,
    pub missing: Vec<DashboardTriageItem>,
    pub upgrades_total: u64,
    pub upgrades: Vec<DashboardTriageItem>,
    pub unmatched_total: u64,
    pub unmatched: Vec<DashboardTriageItem>,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct DashboardLibraryStorage {
    pub id: String,
    pub name: String,
    pub media_type: String,
    pub item_count: u64,
    pub file_count: u64,
    pub size_bytes: i64,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct DashboardActivityEntry {
    pub id: String,
    pub event_type: String,
    pub media_item_id: Option<String>,
    pub source_title: String,
    pub quality: Option<String>,
    pub indexer_name: Option<String>,
    pub download_client_name: Option<String>,
    pub reason: Option<String>,
    pub transfer_method: Option<String>,
    pub relative_path: Option<String>,
    pub created_at: String,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct DashboardServicesSummary {
    pub download_clients_total: u64,
    pub download_clients_enabled: u64,
    pub download_clients_error: u64,
    pub indexers_total: u64,
    pub indexers_enabled: u64,
    pub indexers_backoff: u64,
    pub media_servers_total: u64,
    pub media_servers_enabled: u64,
    pub media_servers_error: u64,
    pub health_issues: Vec<crate::health::HealthIssue>,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct DashboardOverviewResponse {
    pub kpi: DashboardKpi,
    pub recently_added: Vec<DashboardRecentItem>,
    pub triage: DashboardTriage,
    pub storage_libraries: Vec<DashboardLibraryStorage>,
    pub disk_space: Vec<DiskSpaceEntry>,
    pub recent_activity: Vec<DashboardActivityEntry>,
    pub services: DashboardServicesSummary,
}

static DASHBOARD_CACHE: std::sync::OnceLock<
    moka::future::Cache<String, Arc<DashboardOverviewResponse>>,
> = std::sync::OnceLock::new();

fn dashboard_cache() -> &'static moka::future::Cache<String, Arc<DashboardOverviewResponse>> {
    DASHBOARD_CACHE.get_or_init(|| {
        moka::future::Cache::builder()
            .max_capacity(32)
            .time_to_live(Duration::from_secs(30))
            .build()
    })
}

/// Invalidate cached dashboard overview (called on scans, imports, and media updates).
pub fn invalidate_dashboard_cache() {
    if let Some(cache) = DASHBOARD_CACHE.get() {
        cache.invalidate_all();
    }
}

#[utoipa::path(
    get,
    path = "/api/v1/dashboard",
    tag = "System",
    security(("BearerAuth" = []), ("ApiKeyAuth" = [])),
    responses(
        (status = 200, description = "Aggregated dashboard overview", body = DashboardOverviewResponse),
        (status = 403, description = "Forbidden", body = ErrorEnvelope)
    )
)]
pub async fn dashboard_overview(
    State(state): State<Arc<AppState>>,
    auth: AuthUser,
) -> Result<Json<Arc<DashboardOverviewResponse>>, AppError> {
    if !auth.has_permission("library.view") && !auth.has_permission("queue.view") {
        return Err(AppError::Forbidden(
            "Requires library.view or queue.view permission".to_string(),
        ));
    }

    let cache_key = state
        .config
        .database_url
        .clone()
        .unwrap_or_else(|| state.config.config_dir.display().to_string());
    if let Some(cached) = dashboard_cache().get(&cache_key).await {
        return Ok(Json(cached));
    }

    let now = Utc::now();
    crate::library::lifecycle::ensure_cutoff_met_populated(&state.db, &state.secret_key)
        .await
        .map_err(AppError::Internal)?;
    let libs = libraries::Entity::find()
        .all(&state.db)
        .await
        .map_err(|e| AppError::Internal(e.into()))?;
    let items = media_items::Entity::find()
        .all(&state.db)
        .await
        .map_err(|e| AppError::Internal(e.into()))?;
    let targets = version_targets::Entity::find()
        .all(&state.db)
        .await
        .map_err(|e| AppError::Internal(e.into()))?;
    type DashFileRow = (String, Option<String>, i64, Option<String>, Option<String>);
    let files: Vec<DashFileRow> = media_files::Entity::find()
        .select_only()
        .column(media_files::Column::VersionTargetId)
        .column(media_files::Column::EpisodeId)
        .column(media_files::Column::SizeBytes)
        .column(media_files::Column::Resolution)
        .column(media_files::Column::QualityTier)
        .into_tuple()
        .all(&state.db)
        .await
        .map_err(|e| AppError::Internal(e.into()))?;
    let all_episodes: Vec<(String, String, i32)> = episodes::Entity::find()
        .select_only()
        .column(episodes::Column::Id)
        .column(episodes::Column::MediaItemId)
        .column(episodes::Column::SeasonNumber)
        .into_tuple()
        .all(&state.db)
        .await
        .map_err(|e| AppError::Internal(e.into()))?;

    let mut vt_to_item: HashMap<&str, &str> = HashMap::with_capacity(targets.len());
    let mut vt_by_item: HashMap<&str, Vec<&version_targets::Model>> = HashMap::new();
    let mut lib_items: HashMap<&str, HashSet<&str>> = HashMap::new();
    let mut lib_file_counts: HashMap<&str, (u64, i64)> = HashMap::new();

    for vt in &targets {
        vt_to_item.insert(vt.id.as_str(), vt.media_item_id.as_str());
        vt_by_item
            .entry(vt.media_item_id.as_str())
            .or_default()
            .push(vt);
        lib_items
            .entry(vt.library_id.as_str())
            .or_default()
            .insert(vt.media_item_id.as_str());
    }

    let vt_to_lib: HashMap<&str, &str> = targets
        .iter()
        .map(|vt| (vt.id.as_str(), vt.library_id.as_str()))
        .collect();

    let mut files_by_vt: HashMap<&str, Vec<&DashFileRow>> = HashMap::new();
    let mut items_with_files: HashSet<&str> = HashSet::new();
    let mut episodes_with_files: HashSet<&str> = HashSet::new();
    let mut total_size_bytes: i64 = 0;

    for f in &files {
        total_size_bytes += f.2;
        files_by_vt.entry(f.0.as_str()).or_default().push(f);
        if let Some(&item_id) = vt_to_item.get(f.0.as_str()) {
            items_with_files.insert(item_id);
        }
        if let Some(ep_id) = f.1.as_deref() {
            episodes_with_files.insert(ep_id);
        }
        if let Some(&lib_id) = vt_to_lib.get(f.0.as_str()) {
            let entry = lib_file_counts.entry(lib_id).or_insert((0, 0));
            entry.0 += 1;
            entry.1 += f.2;
        }
    }

    let mut ep_counts_by_item: HashMap<&str, (u64, u64)> = HashMap::new();
    for (ep_id, item_id, season_number) in &all_episodes {
        if *season_number == 0 {
            continue;
        }
        let entry = ep_counts_by_item
            .entry(item_id.as_str())
            .or_insert((0, 0));
        entry.0 += 1;
        if episodes_with_files.contains(ep_id.as_str()) {
            entry.1 += 1;
        }
    }

    let mut movies_total: u64 = 0;
    let mut movies_on_disk: u64 = 0;
    let mut movies_wanted: u64 = 0;
    let mut tv_shows_total: u64 = 0;
    let mut tv_episodes_total: u64 = 0;
    let mut tv_episodes_on_disk: u64 = 0;
    let mut unmatched_items_count: u64 = 0;
    let mut unmatched_tv_files_count: u64 = 0;

    let mut missing_all: Vec<DashboardTriageItem> = Vec::new();
    let mut upgrades_all: Vec<DashboardTriageItem> = Vec::new();
    let mut unmatched_all: Vec<DashboardTriageItem> = Vec::new();

    for item in &items {
        let is_movie = item.media_type.eq_ignore_ascii_case("movies");
        let vts = vt_by_item
            .get(item.id.as_str())
            .map(Vec::as_slice)
            .unwrap_or(&[]);
        let has_file = items_with_files.contains(item.id.as_str());
        let is_monitored = vts.iter().any(|vt| vt.monitored);

        if is_movie {
            movies_total += 1;
            if has_file {
                movies_on_disk += 1;
            } else if is_monitored {
                movies_wanted += 1;
            }
        } else {
            tv_shows_total += 1;
            let (ep_tot, ep_avail) = ep_counts_by_item
                .get(item.id.as_str())
                .copied()
                .unwrap_or((0, 0));
            tv_episodes_total += ep_tot;
            tv_episodes_on_disk += ep_avail;
        }

        // Missing triage
        let missing_monitored_labels: Vec<String> = vts
            .iter()
            .filter(|vt| vt.monitored && !files_by_vt.contains_key(vt.id.as_str()))
            .map(|vt| vt.label.clone())
            .collect();
        if !missing_monitored_labels.is_empty() || (!has_file && is_monitored) {
            let subtitle = if !is_movie {
                let (ep_tot, ep_avail) = ep_counts_by_item
                    .get(item.id.as_str())
                    .copied()
                    .unwrap_or((0, 0));
                if ep_tot > 0 {
                    format!("{ep_avail}/{ep_tot} episodes")
                } else {
                    missing_monitored_labels.join(" · ")
                }
            } else {
                missing_monitored_labels.join(" · ")
            };
            missing_all.push(DashboardTriageItem {
                id: item.id.clone(),
                title: item.title.clone(),
                year: item.year,
                media_type: item.media_type.clone(),
                tmdb_id: item.tmdb_id,
                subtitle: if subtitle.is_empty() {
                    item.media_type.clone()
                } else {
                    subtitle
                },
            });
        }

        // Upgrades (cutoff unmet) triage
        let cutoff_unmet_labels: Vec<String> = vts
            .iter()
            .filter(|vt| {
                if !vt.monitored {
                    return false;
                }
                let Some(vt_files) = files_by_vt.get(vt.id.as_str()) else {
                    return false;
                };
                !vt_files.is_empty() && !vt.cutoff_met.unwrap_or(false)
            })
            .map(|vt| vt.label.clone())
            .collect();
        if !cutoff_unmet_labels.is_empty() {
            upgrades_all.push(DashboardTriageItem {
                id: item.id.clone(),
                title: item.title.clone(),
                year: item.year,
                media_type: item.media_type.clone(),
                tmdb_id: item.tmdb_id,
                subtitle: cutoff_unmet_labels.join(" · "),
            });
        }

        // Unmatched triage (tmdb_id IS NULL or non-movie files with episode_id IS NULL)
        let mut item_unmatched_files = 0u64;
        if !is_movie {
            for vt in vts {
                if let Some(fs) = files_by_vt.get(vt.id.as_str()) {
                    item_unmatched_files += fs.iter().filter(|f| f.1.is_none()).count() as u64;
                }
            }
            unmatched_tv_files_count += item_unmatched_files;
        }
        if item.tmdb_id.is_none() {
            unmatched_items_count += 1;
            unmatched_all.push(DashboardTriageItem {
                id: item.id.clone(),
                title: item.title.clone(),
                year: item.year,
                media_type: item.media_type.clone(),
                tmdb_id: None,
                subtitle: "Unmatched title (no TMDB ID)".to_string(),
            });
        } else if item_unmatched_files > 0 {
            unmatched_all.push(DashboardTriageItem {
                id: item.id.clone(),
                title: item.title.clone(),
                year: item.year,
                media_type: item.media_type.clone(),
                tmdb_id: item.tmdb_id,
                subtitle: format!("{item_unmatched_files} unmatched episode file(s)"),
            });
        }
    }

    // Recently added (top 14 by created_at desc)
    let mut sorted_recent: Vec<&media_items::Model> = items.iter().collect();
    sorted_recent.sort_by_key(|b| std::cmp::Reverse(b.created_at));
    let recently_added: Vec<DashboardRecentItem> = sorted_recent
        .into_iter()
        .take(14)
        .map(|item| {
            let vts = vt_by_item
                .get(item.id.as_str())
                .map(Vec::as_slice)
                .unwrap_or(&[]);
            let quality_badge = vts
                .iter()
                .filter_map(|vt| files_by_vt.get(vt.id.as_str()))
                .flatten()
                .find_map(|f| f.3.clone().or_else(|| f.4.clone()));
            DashboardRecentItem {
                id: item.id.clone(),
                title: item.title.clone(),
                year: item.year,
                media_type: item.media_type.clone(),
                poster_url: item.poster_url.clone(),
                status: item.status.clone(),
                quality_badge,
                has_file: items_with_files.contains(item.id.as_str()),
                created_at: item.created_at.to_rfc3339(),
            }
        })
        .collect();

    // Per-library storage
    let mut storage_libraries: Vec<DashboardLibraryStorage> = libs
        .iter()
        .map(|l| {
            let item_count = lib_items
                .get(l.id.as_str())
                .map(|s| s.len() as u64)
                .unwrap_or(0);
            let (file_count, size_bytes) = lib_file_counts
                .get(l.id.as_str())
                .copied()
                .unwrap_or((0, 0));
            DashboardLibraryStorage {
                id: l.id.clone(),
                name: l.name.clone(),
                media_type: l.media_type.clone(),
                item_count,
                file_count,
                size_bytes,
            }
        })
        .collect();
    storage_libraries.sort_by_key(|b| std::cmp::Reverse(b.size_bytes));

    let disk_space = collect_disk_space(&state).await?;
    let free_disk_bytes: u64 = disk_space.iter().filter_map(|d| d.free_bytes).sum();
    let total_disk_bytes: u64 = disk_space.iter().filter_map(|d| d.total_bytes).sum();

    // Recent overnight activity (last 8 rows from activity_history)
    let raw_activity = activity_history::Entity::find()
        .order_by_desc(activity_history::Column::CreatedAt)
        .limit(8)
        .all(&state.db)
        .await
        .unwrap_or_default();
    let recent_activity: Vec<DashboardActivityEntry> = raw_activity
        .into_iter()
        .map(|row| {
            let parsed_details: serde_json::Value =
                serde_json::from_str(&row.details_json).unwrap_or(serde_json::Value::Null);
            let reason = parsed_details
                .get("reason")
                .and_then(|v| v.as_str())
                .map(str::to_string);
            let transfer_method = parsed_details
                .get("transfer_method")
                .and_then(|v| v.as_str())
                .map(str::to_string);
            let relative_path = parsed_details
                .get("relative_path")
                .and_then(|v| v.as_str())
                .map(str::to_string);
            DashboardActivityEntry {
                id: row.id,
                event_type: row.event_type,
                media_item_id: row.media_item_id,
                source_title: row.source_title,
                quality: row.quality,
                indexer_name: row.indexer_name,
                download_client_name: row.download_client_name,
                reason,
                transfer_method,
                relative_path,
                created_at: row.created_at.to_rfc3339(),
            }
        })
        .collect();

    // Services & Health summary
    let all_clients = download_clients::Entity::find()
        .all(&state.db)
        .await
        .unwrap_or_default();
    let all_indexers = indexers::Entity::find()
        .all(&state.db)
        .await
        .unwrap_or_default();
    let all_servers = media_servers::Entity::find()
        .all(&state.db)
        .await
        .unwrap_or_default();

    let health_issues =
        crate::health::collect_health_issues(&state.db, &state.secret_key, &state.config)
            .await
            .unwrap_or_default();
    let health_error_count = health_issues
        .iter()
        .filter(|i| i.severity == "error")
        .count() as u64;
    let health_warning_count = health_issues
        .iter()
        .filter(|i| i.severity == "warning")
        .count() as u64;

    let services = DashboardServicesSummary {
        download_clients_total: all_clients.len() as u64,
        download_clients_enabled: all_clients.iter().filter(|c| c.enabled).count() as u64,
        download_clients_error: all_clients
            .iter()
            .filter(|c| c.enabled && c.last_error.is_some())
            .count() as u64,
        indexers_total: all_indexers.len() as u64,
        indexers_enabled: all_indexers.iter().filter(|i| i.enabled).count() as u64,
        indexers_backoff: all_indexers
            .iter()
            .filter(|i| {
                i.enabled
                    && i.backoff_until
                        .is_some_and(|b| b.with_timezone(&Utc) > now)
            })
            .count() as u64,
        media_servers_total: all_servers.len() as u64,
        media_servers_enabled: all_servers.iter().filter(|s| s.enabled).count() as u64,
        media_servers_error: all_servers
            .iter()
            .filter(|s| s.enabled && s.last_error.is_some())
            .count() as u64,
        health_issues,
    };

    let missing_total = missing_all.len() as u64;
    let upgrades_total = upgrades_all.len() as u64;
    let unmatched_total = unmatched_all.len() as u64;

    let payload = Arc::new(DashboardOverviewResponse {
        kpi: DashboardKpi {
            movies_total,
            movies_on_disk,
            movies_wanted,
            tv_shows_total,
            tv_episodes_total,
            tv_episodes_on_disk,
            total_files: files.len() as u64,
            total_size_bytes,
            free_disk_bytes,
            total_disk_bytes,
            unmatched_count: unmatched_items_count + unmatched_tv_files_count,
            health_error_count,
            health_warning_count,
        },
        recently_added,
        triage: DashboardTriage {
            missing_total,
            missing: missing_all.into_iter().take(8).collect(),
            upgrades_total,
            upgrades: upgrades_all.into_iter().take(8).collect(),
            unmatched_total,
            unmatched: unmatched_all.into_iter().take(8).collect(),
        },
        storage_libraries,
        disk_space,
        recent_activity,
        services,
    });
    dashboard_cache().insert(cache_key, payload.clone()).await;
    Ok(Json(payload))
}

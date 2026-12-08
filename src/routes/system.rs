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
use sea_orm::{ColumnTrait, EntityTrait, PaginatorTrait, QueryFilter};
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
            episodes, libraries, media_files, media_items, pending_delayed_grabs, root_folders,
            tracked_downloads, version_target_episodes, version_targets,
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
    let files = media_files::Entity::find()
        .all(&state.db)
        .await
        .map_err(|e| AppError::Internal(e.into()))?;
    let all_episodes = episodes::Entity::find()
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
    for mf in &files {
        if let Some(&item_id) = vt_to_item.get(mf.version_target_id.as_str()) {
            items_with_files.insert(item_id);
        }
        if let Some(ep_id) = mf.episode_id.as_deref() {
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
    for ep in &all_episodes {
        if episodes_with_files.contains(ep.id.as_str()) {
            ep_with_file_count += 1;
            continue;
        }
        let aired = ep
            .air_date
            .as_deref()
            .and_then(|s| s.trim().get(0..10))
            .is_some_and(|d| d <= today.as_str());
        if !aired {
            continue;
        }
        let is_ep_monitored = monitored_targets_by_item
            .get(ep.media_item_id.as_str())
            .is_some_and(|tids| {
                tids.iter().any(|tid| {
                    vte_map
                        .get(&(*tid, ep.id.as_str()))
                        .copied()
                        .unwrap_or(ep.season_number > 0)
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

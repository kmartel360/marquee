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
use futures::stream::Stream;
use serde::{Deserialize, Serialize};
use tokio_stream::StreamExt;
use tokio_stream::wrappers::BroadcastStream;

use crate::{
    auth::{
        audit::{AuditEvent, record_audit},
        extractor::AuthUser,
    },
    diagnostics::{ProxyDiagnostics, build_diagnostics},
    error::AppError,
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

    let mut res = (StatusCode::OK, bytes).into_response();
    res.headers_mut().insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("application/json"),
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

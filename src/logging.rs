use std::path::{Path, PathBuf};
use std::sync::{Arc, RwLock};

use anyhow::{Context, Result};
use chrono::{Local, SecondsFormat};
use tracing_appender::non_blocking::WorkerGuard;
use tracing_subscriber::{
    EnvFilter,
    fmt::{self, format::Writer, time::FormatTime},
    layer::SubscriberExt,
    reload,
    util::SubscriberInitExt,
};

use crate::config::LogFormat;

/// Formats log timestamps in the container/host local timezone (honoring `TZ`),
/// emitting RFC 3339 with microsecond precision (e.g. `2026-12-06T20:24:15.426097-05:00`).
#[derive(Clone, Copy, Default)]
struct LocalTimer;

impl FormatTime for LocalTimer {
    fn format_time(&self, w: &mut Writer<'_>) -> std::fmt::Result {
        write!(
            w,
            "{}",
            Local::now().to_rfc3339_opts(SecondsFormat::Micros, true)
        )
    }
}

type ReloadFn = Arc<dyn Fn(&str) -> Result<()> + Send + Sync>;

#[derive(Clone)]
pub struct LogReloadHandle {
    reload_fn: Option<ReloadFn>,
    logs_dir: PathBuf,
    current_level: Arc<RwLock<String>>,
}

impl std::fmt::Debug for LogReloadHandle {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("LogReloadHandle")
            .field("logs_dir", &self.logs_dir)
            .field("reloadable", &self.reload_fn.is_some())
            .finish()
    }
}

impl LogReloadHandle {
    pub fn noop(config_dir: &Path) -> Self {
        Self {
            reload_fn: None,
            logs_dir: config_dir.join("logs"),
            current_level: Arc::new(RwLock::new("info".to_string())),
        }
    }

    pub fn logs_dir(&self) -> &Path {
        &self.logs_dir
    }

    pub fn current_level(&self) -> String {
        self.current_level
            .read()
            .expect("log level lock poisoned")
            .clone()
    }

    pub fn set_level(&self, directive: &str) -> Result<()> {
        if let Some(f) = &self.reload_fn {
            f(directive)?;
        } else {
            // Validate directive syntax even in test/noop mode.
            let _ = EnvFilter::try_new(directive)
                .with_context(|| format!("Invalid log filter directive: {directive}"))?;
        }
        let parsed_level = extract_level_name(directive);
        *self.current_level.write().expect("log level lock poisoned") = parsed_level;
        Ok(())
    }
}

/// Initializes structured logging to both stdout and a daily rolling log file
/// at `<config_dir>/logs/marquee.log`, returning both the flush guard and a
/// runtime log-level reload handle.
pub fn init_logging(config_dir: &Path, format: LogFormat) -> Result<(WorkerGuard, LogReloadHandle)> {
    let logs_dir = config_dir.join("logs");
    std::fs::create_dir_all(&logs_dir)
        .with_context(|| format!("Failed to create logs directory at {}", logs_dir.display()))?;

    let file_appender = tracing_appender::rolling::Builder::new()
        .rotation(tracing_appender::rolling::Rotation::DAILY)
        .filename_prefix("marquee.log")
        .max_log_files(14)
        .build(&logs_dir)
        .with_context(|| format!("Failed to initialize rolling log file in {}", logs_dir.display()))?;
    let (non_blocking, guard) = tracing_appender::non_blocking(file_appender);

    let initial_level_name = std::env::var("RUST_LOG")
        .ok()
        .map(|v| extract_level_name(&v))
        .unwrap_or_else(|| "info".to_string());
    let initial_filter = EnvFilter::try_from_default_env()
        .unwrap_or_else(|_| EnvFilter::new("marquee=info,tower_http=info"));

    let (filter_layer, reload_handle) = reload::Layer::new(initial_filter);

    let registry = tracing_subscriber::registry().with(filter_layer);

    match format {
        LogFormat::Json => {
            registry
                .with(fmt::layer().json().with_timer(LocalTimer))
                .with(
                    fmt::layer()
                        .json()
                        .with_timer(LocalTimer)
                        .with_ansi(false)
                        .with_writer(non_blocking),
                )
                .init();
        }
        LogFormat::Pretty => {
            registry
                .with(fmt::layer().compact().with_timer(LocalTimer))
                .with(
                    fmt::layer()
                        .compact()
                        .with_timer(LocalTimer)
                        .with_ansi(false)
                        .with_writer(non_blocking),
                )
                .init();
        }
    }

    let handle = LogReloadHandle {
        reload_fn: Some(Arc::new(move |directive: &str| {
            let new_filter = EnvFilter::try_new(directive)
                .with_context(|| format!("Invalid log filter directive: {directive}"))?;
            reload_handle
                .reload(new_filter)
                .map_err(|e| anyhow::anyhow!("Failed to reload log filter: {e}"))?;
            tracing::info!(directive, "runtime log level updated");
            Ok(())
        })),
        logs_dir: logs_dir.clone(),
        current_level: Arc::new(RwLock::new(initial_level_name)),
    };

    tracing::info!(logs_dir = %logs_dir.display(), "logging initialized");
    Ok((guard, handle))
}

fn extract_level_name(directive: &str) -> String {
    let lower = directive.to_ascii_lowercase();
    for lvl in ["trace", "debug", "info", "warn", "error"] {
        if lower == lvl || lower.contains(&format!("marquee={lvl}")) {
            return lvl.to_string();
        }
    }
    "info".to_string()
}

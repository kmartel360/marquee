use std::path::{Path, PathBuf};
use std::sync::Arc;

use anyhow::{Context, Result};
use tracing_appender::non_blocking::WorkerGuard;
use tracing_subscriber::{
    EnvFilter, fmt, layer::SubscriberExt, reload, util::SubscriberInitExt,
};

use crate::config::LogFormat;

type ReloadFn = Arc<dyn Fn(&str) -> Result<()> + Send + Sync>;

#[derive(Clone)]
pub struct LogReloadHandle {
    reload_fn: Option<ReloadFn>,
    logs_dir: PathBuf,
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
        }
    }

    pub fn logs_dir(&self) -> &Path {
        &self.logs_dir
    }

    pub fn set_level(&self, directive: &str) -> Result<()> {
        if let Some(f) = &self.reload_fn {
            f(directive)
        } else {
            // Validate directive syntax even in test/noop mode.
            let _ = EnvFilter::try_new(directive)
                .with_context(|| format!("Invalid log filter directive: {directive}"))?;
            Ok(())
        }
    }
}

/// Initializes structured logging to both stdout and a daily rolling log file
/// at `<config_dir>/logs/marquee.log`, returning both the flush guard and a
/// runtime log-level reload handle.
pub fn init_logging(config_dir: &Path, format: LogFormat) -> Result<(WorkerGuard, LogReloadHandle)> {
    let logs_dir = config_dir.join("logs");
    std::fs::create_dir_all(&logs_dir)
        .with_context(|| format!("Failed to create logs directory at {}", logs_dir.display()))?;

    let file_appender = tracing_appender::rolling::daily(&logs_dir, "marquee.log");
    let (non_blocking, guard) = tracing_appender::non_blocking(file_appender);

    let initial_filter = EnvFilter::try_from_default_env()
        .unwrap_or_else(|_| EnvFilter::new("marquee=info,tower_http=info"));

    let (filter_layer, reload_handle) = reload::Layer::new(initial_filter);

    let registry = tracing_subscriber::registry().with(filter_layer);

    match format {
        LogFormat::Json => {
            registry
                .with(fmt::layer().json())
                .with(fmt::layer().json().with_ansi(false).with_writer(non_blocking))
                .init();
        }
        LogFormat::Pretty => {
            registry
                .with(fmt::layer().compact())
                .with(
                    fmt::layer()
                        .compact()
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
    };

    tracing::info!(logs_dir = %logs_dir.display(), "logging initialized");
    Ok((guard, handle))
}

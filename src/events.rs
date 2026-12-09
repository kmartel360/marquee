use std::collections::VecDeque;
use std::sync::Arc;

use chrono::{DateTime, Utc};
use serde::Serialize;
use tokio::sync::{RwLock, broadcast};

use crate::library::scanner::ScanSummary;

#[derive(Debug, Clone, Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum AppEvent {
    ScanStarted {
        job_id: String,
        library_id: Option<String>,
        library_name: String,
    },
    ScanProgress {
        job_id: String,
        library_id: String,
        library_name: String,
        processed: usize,
        total: usize,
        current_title: String,
    },
    ScanCompleted {
        job_id: String,
        library_id: Option<String>,
        library_name: String,
        summary: ScanSummary,
    },
    ScanFailed {
        job_id: String,
        library_id: Option<String>,
        library_name: String,
        error: String,
    },
    MediaUpdated {
        media_item_id: String,
        reason: String,
    },
    QueueUpdated,
    DownloadImported {
        tracked_download_id: String,
        media_item_id: Option<String>,
        title: String,
        is_upgrade: bool,
    },
    DownloadFailed {
        tracked_download_id: String,
        media_item_id: Option<String>,
        title: String,
        reason: String,
    },
}

impl AppEvent {
    pub fn event_name(&self) -> &'static str {
        match self {
            Self::ScanStarted { .. } => "scan_started",
            Self::ScanProgress { .. } => "scan_progress",
            Self::ScanCompleted { .. } => "scan_completed",
            Self::ScanFailed { .. } => "scan_failed",
            Self::MediaUpdated { .. } => "media_updated",
            Self::QueueUpdated => "queue_updated",
            Self::DownloadImported { .. } => "download_imported",
            Self::DownloadFailed { .. } => "download_failed",
        }
    }
}

#[derive(Clone)]
pub struct EventBus {
    tx: broadcast::Sender<AppEvent>,
}

impl EventBus {
    pub fn new() -> Self {
        let (tx, _) = broadcast::channel(256);
        Self { tx }
    }

    pub fn publish(&self, event: AppEvent) {
        if matches!(
            event,
            AppEvent::ScanCompleted { .. }
                | AppEvent::MediaUpdated { .. }
                | AppEvent::DownloadImported { .. }
        ) {
            crate::routes::library_browse::invalidate_browse_cache();
            crate::routes::system::invalidate_dashboard_cache();
            crate::routes::libraries::invalidate_libraries_cache();
            crate::routes::collections::invalidate_collections_cache();
            crate::routes::calendar::invalidate_calendar_cache();
            crate::routes::discover::invalidate_discover_cache();
        }
        let _ = self.tx.send(event);
    }

    pub fn subscribe(&self) -> broadcast::Receiver<AppEvent> {
        self.tx.subscribe()
    }
}

impl Default for EventBus {
    fn default() -> Self {
        Self::new()
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct ScanJobStatus {
    pub job_id: String,
    pub library_id: Option<String>,
    pub library_name: String,
    pub status: String,
    pub processed: usize,
    pub total: usize,
    pub current_title: Option<String>,
    pub summary: Option<ScanSummary>,
    pub error: Option<String>,
    pub started_at: DateTime<Utc>,
    pub finished_at: Option<DateTime<Utc>>,
}

#[derive(Clone, Default)]
pub struct ScanJobStore {
    jobs: Arc<RwLock<VecDeque<ScanJobStatus>>>,
}

impl ScanJobStore {
    pub fn new() -> Self {
        Self::default()
    }

    pub async fn start(&self, job_id: String, library_id: Option<String>, library_name: String) {
        let mut guard = self.jobs.write().await;
        guard.push_front(ScanJobStatus {
            job_id,
            library_id,
            library_name,
            status: "running".to_string(),
            processed: 0,
            total: 0,
            current_title: None,
            summary: None,
            error: None,
            started_at: Utc::now(),
            finished_at: None,
        });
        while guard.len() > 20 {
            guard.pop_back();
        }
    }

    pub async fn update_progress(
        &self,
        job_id: &str,
        processed: usize,
        total: usize,
        current_title: String,
    ) {
        let mut guard = self.jobs.write().await;
        if let Some(job) = guard.iter_mut().find(|j| j.job_id == job_id) {
            job.processed = processed;
            job.total = total;
            job.current_title = Some(current_title);
        }
    }

    pub async fn complete(&self, job_id: &str, summary: ScanSummary) {
        let mut guard = self.jobs.write().await;
        if let Some(job) = guard.iter_mut().find(|j| j.job_id == job_id) {
            job.status = "completed".to_string();
            job.summary = Some(summary);
            job.finished_at = Some(Utc::now());
        }
    }

    pub async fn fail(&self, job_id: &str, err: String) {
        let mut guard = self.jobs.write().await;
        if let Some(job) = guard.iter_mut().find(|j| j.job_id == job_id) {
            job.status = "failed".to_string();
            job.error = Some(err);
            job.finished_at = Some(Utc::now());
        }
    }

    pub async fn list(&self) -> Vec<ScanJobStatus> {
        self.jobs.read().await.iter().cloned().collect()
    }

    /// Returns the active `job_id` if a scan for this specific library (or an all-libraries scan)
    /// is currently running.
    pub async fn active_job_for_library(&self, library_id: &str) -> Option<String> {
        self.jobs
            .read()
            .await
            .iter()
            .find(|j| {
                j.status == "running"
                    && (j.library_id.is_none() || j.library_id.as_deref() == Some(library_id))
            })
            .map(|j| j.job_id.clone())
    }

    /// Returns the active `job_id` if an all-libraries scan is currently running.
    pub async fn active_job_for_all(&self) -> Option<String> {
        self.jobs
            .read()
            .await
            .iter()
            .find(|j| j.status == "running" && j.library_id.is_none())
            .map(|j| j.job_id.clone())
    }
}

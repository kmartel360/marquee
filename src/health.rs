use anyhow::Result;
use chrono::Utc;
use sea_orm::{ColumnTrait, DatabaseConnection, EntityTrait, QueryFilter};
use serde::Serialize;
use utoipa::ToSchema;

use crate::{
    config::Config,
    crypto::SecretKey,
    db::entities::{download_clients, indexers, media_servers, root_folders},
    library::{
        fs::inspect_path_async,
        media_management::load_config as load_mm_config,
        mediainfo::ffprobe_available,
    },
};

#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct HealthIssue {
    pub id: String,
    pub source: String,
    /// `"error"` | `"warning"`
    #[serde(rename = "type")]
    pub severity: String,
    pub message: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub action_url: Option<String>,
}

/// Centralized Sonarr/Radarr-style Health Check Engine.
/// Reused by both `GET /api/v1/system/health` (UI & global banner) and Arr v3 `GET /api/v3/health`.
pub async fn collect_health_issues(
    db: &DatabaseConnection,
    secret_key: &SecretKey,
    config: &Config,
) -> Result<Vec<HealthIssue>> {
    let mut issues = Vec::new();
    let now = Utc::now();

    // 1. Root Folder checks (missing, unreadable, or read-only)
    let roots = root_folders::Entity::find().all(db).await?;
    let mut normalized_roots: Vec<String> = Vec::with_capacity(roots.len());
    for rf in &roots {
        let info = inspect_path_async(rf.path.clone()).await;
        if !info.exists || !info.readable {
            issues.push(HealthIssue {
                id: format!("root_folder_missing:{}", rf.id),
                source: "RootFolderCheck".to_string(),
                severity: "error".to_string(),
                message: format!("Missing or unreadable root folder: {}", rf.path),
                action_url: Some("/settings/libraries".to_string()),
            });
        } else if !info.writable {
            issues.push(HealthIssue {
                id: format!("root_folder_readonly:{}", rf.id),
                source: "MountCheck".to_string(),
                severity: "warning".to_string(),
                message: format!("Root folder is read-only (imports will fail): {}", rf.path),
                action_url: Some("/settings/libraries".to_string()),
            });
        }
        let norm = rf
            .path
            .trim()
            .replace('\\', "/")
            .trim_end_matches('/')
            .to_ascii_lowercase();
        if !norm.is_empty() {
            normalized_roots.push(norm);
        }
    }

    // 2. Download Client health + DownloadClientRootFolderCheck
    let clients = download_clients::Entity::find()
        .filter(download_clients::Column::Enabled.eq(true))
        .all(db)
        .await?;
    for dc in &clients {
        if let Some(err) = dc.last_error.as_deref().filter(|s| !s.trim().is_empty()) {
            issues.push(HealthIssue {
                id: format!("download_client_error:{}", dc.id),
                source: "DownloadClientCheck".to_string(),
                severity: "error".to_string(),
                message: format!("Download client '{}' error: {err}", dc.name),
                action_url: Some("/settings/download-clients".to_string()),
            });
        }
        if let Some(reloc) = dc
            .seed_relocate_path
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            let norm_reloc = reloc
                .replace('\\', "/")
                .trim_end_matches('/')
                .to_ascii_lowercase();
            if normalized_roots
                .iter()
                .any(|r| norm_reloc == *r || norm_reloc.starts_with(&format!("{r}/")))
            {
                issues.push(HealthIssue {
                    id: format!("download_client_root_overlap:{}", dc.id),
                    source: "DownloadClientRootFolderCheck".to_string(),
                    severity: "warning".to_string(),
                    message: format!(
                        "Download client '{}' seed relocate path ({reloc}) overlaps a library root folder",
                        dc.name
                    ),
                    action_url: Some("/settings/download-clients".to_string()),
                });
            }
        }
    }

    // 3. Indexer health & backoff checks
    let enabled_indexers = indexers::Entity::find()
        .filter(indexers::Column::Enabled.eq(true))
        .all(db)
        .await?;
    for idx in &enabled_indexers {
        if let Some(err) = idx.last_error.as_deref().filter(|s| !s.trim().is_empty()) {
            issues.push(HealthIssue {
                id: format!("indexer_error:{}", idx.id),
                source: "IndexerStatusCheck".to_string(),
                severity: "warning".to_string(),
                message: format!("Indexer '{}' error: {err}", idx.name),
                action_url: Some("/settings/indexers".to_string()),
            });
        } else if idx
            .backoff_until
            .is_some_and(|b| b.with_timezone(&Utc) > now)
        {
            issues.push(HealthIssue {
                id: format!("indexer_backoff:{}", idx.id),
                source: "IndexerStatusCheck".to_string(),
                severity: "warning".to_string(),
                message: format!(
                    "Indexer '{}' is temporarily backed off after repeated failures",
                    idx.name
                ),
                action_url: Some("/settings/indexers".to_string()),
            });
        }
    }

    // 4. Media Server sync health
    let servers = media_servers::Entity::find()
        .filter(media_servers::Column::Enabled.eq(true))
        .all(db)
        .await?;
    for srv in &servers {
        if let Some(err) = srv.last_error.as_deref().filter(|s| !s.trim().is_empty()) {
            issues.push(HealthIssue {
                id: format!("media_server_error:{}", srv.id),
                source: "MediaServerCheck".to_string(),
                severity: "warning".to_string(),
                message: format!("Media server '{}' error: {err}", srv.name),
                action_url: Some("/settings/media-servers".to_string()),
            });
        }
    }

    // 5. Media Management checks (ffprobe availability + Read-Only Safe Mode)
    let mm_cfg = load_mm_config(db, secret_key).await.unwrap_or_default();
    if mm_cfg.use_ffprobe && !ffprobe_available().await {
        issues.push(HealthIssue {
            id: "ffprobe_missing".to_string(),
            source: "FfprobeCheck".to_string(),
            severity: "warning".to_string(),
            message: "ffprobe is enabled in Media Management but was not found on PATH".to_string(),
            action_url: Some("/settings/media-management".to_string()),
        });
    }
    if config.read_only_mode || mm_cfg.read_only_mode {
        issues.push(HealthIssue {
            id: "read_only_mode".to_string(),
            source: "ReadOnlyModeCheck".to_string(),
            severity: "warning".to_string(),
            message: "Read-Only Safe Mode is active; disk imports, renames, and file deletions are blocked".to_string(),
            action_url: Some("/settings/media-management".to_string()),
        });
    }

    Ok(issues)
}

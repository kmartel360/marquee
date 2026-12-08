use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use anyhow::{Context, Result, bail};
use chrono::{DateTime, Duration, Utc};
use sea_orm::{ColumnTrait, DatabaseConnection, EntityTrait, QueryFilter};
use serde::{Deserialize, Serialize};
use tokio::sync::RwLock;

use crate::{
    auth::session::SessionStore,
    config::Config,
    crypto::SecretKey,
    db::entities::{
        api_keys, custom_formats, delay_profiles, download_clients, indexers, libraries,
        media_servers, notification_channels, profile_sync_sources, quality_profiles,
        release_profiles, remote_path_mappings, roles, root_folders, settings, user_identities,
        user_roles, users, version_targets, virtual_libraries,
    },
    events::EventBus,
    http_client::HttpClientFactory,
    indexers::ReleaseTokenStore,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum TaskStatus {
    Idle,
    Running,
    Ok,
    Error,
}

#[derive(Debug, Clone, Serialize)]
pub struct TaskInfo {
    pub id: String,
    pub name: String,
    pub description: String,
    pub interval_secs: u64,
    pub status: TaskStatus,
    pub last_run_at: Option<DateTime<Utc>>,
    pub next_run_at: DateTime<Utc>,
    pub last_message: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct BackupFileInfo {
    pub filename: String,
    /// `"config"` (`.json`) or `"sqlite"` (`.sqlite` full database snapshot).
    pub kind: String,
    pub size_bytes: u64,
    pub created_at: DateTime<Utc>,
}

fn default_schema_version() -> u32 {
    1
}

#[derive(Debug, Serialize, Deserialize)]
pub struct ConfigBackupBundle {
    #[serde(default = "default_schema_version")]
    pub schema_version: u32,
    pub version: String,
    pub created_at: DateTime<Utc>,
    pub database_engine: String,
    pub settings: Vec<BackupSettingRow>,
    #[serde(default)]
    pub roles: Vec<roles::Model>,
    #[serde(default)]
    pub users: Vec<users::Model>,
    #[serde(default)]
    pub user_roles: Vec<user_roles::Model>,
    #[serde(default)]
    pub user_identities: Vec<user_identities::Model>,
    #[serde(default)]
    pub api_keys: Vec<api_keys::Model>,
    #[serde(default)]
    pub libraries: Vec<libraries::Model>,
    #[serde(default)]
    pub root_folders: Vec<root_folders::Model>,
    #[serde(default)]
    pub virtual_libraries: Vec<virtual_libraries::Model>,
    #[serde(default)]
    pub quality_profiles: Vec<quality_profiles::Model>,
    #[serde(default)]
    pub custom_formats: Vec<custom_formats::Model>,
    #[serde(default)]
    pub profile_sync_sources: Vec<profile_sync_sources::Model>,
    #[serde(default)]
    pub delay_profiles: Vec<delay_profiles::Model>,
    #[serde(default)]
    pub release_profiles: Vec<release_profiles::Model>,
    #[serde(default)]
    pub download_clients: Vec<download_clients::Model>,
    #[serde(default)]
    pub remote_path_mappings: Vec<remote_path_mappings::Model>,
    #[serde(default)]
    pub indexers: Vec<indexers::Model>,
    #[serde(default)]
    pub media_servers: Vec<media_servers::Model>,
    #[serde(default)]
    pub notification_channels: Vec<notification_channels::Model>,
}

#[derive(Debug, Clone, Serialize)]
pub struct BackupRestoreSummary {
    pub schema_version: u32,
    pub restored_settings: usize,
    pub restored_users: usize,
    pub restored_roles: usize,
    pub restored_libraries: usize,
    pub restored_root_folders: usize,
    pub restored_virtual_libraries: usize,
    pub restored_quality_profiles: usize,
    pub restored_custom_formats: usize,
    pub restored_delay_profiles: usize,
    pub restored_release_profiles: usize,
    pub restored_download_clients: usize,
    pub restored_indexers: usize,
    pub restored_media_servers: usize,
    pub restored_notifications: usize,
    pub total_records: usize,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct BackupSettingRow {
    pub key: String,
    pub value: String,
    pub encrypted: bool,
}

#[derive(Clone)]
pub struct TaskDeps {
    pub db: DatabaseConnection,
    pub sessions: SessionStore,
    pub config: Arc<Config>,
    pub secret_key: Arc<SecretKey>,
    pub http_client: HttpClientFactory,
    pub events: EventBus,
    pub release_tokens: ReleaseTokenStore,
}

#[derive(Clone)]
pub struct TaskRegistry {
    tasks: Arc<RwLock<BTreeMap<String, TaskInfo>>>,
    deps: TaskDeps,
}

impl TaskRegistry {
    pub fn new(deps: TaskDeps) -> Self {
        let now = Utc::now();
        let mut map = BTreeMap::new();
        map.insert(
            "session_cleanup".to_string(),
            TaskInfo {
                id: "session_cleanup".to_string(),
                name: "Session Cleanup".to_string(),
                description: "Removes expired browser sessions from the database.".to_string(),
                interval_secs: 3600,
                status: TaskStatus::Idle,
                last_run_at: None,
                next_run_at: now + Duration::seconds(3600),
                last_message: None,
            },
        );
        map.insert(
            "audit_log_pruning".to_string(),
            TaskInfo {
                id: "audit_log_pruning".to_string(),
                name: "Audit Log Pruning".to_string(),
                description: "Deletes security audit log entries older than 90 days.".to_string(),
                interval_secs: 86_400,
                status: TaskStatus::Idle,
                last_run_at: None,
                next_run_at: now + Duration::seconds(86_400),
                last_message: None,
            },
        );
        map.insert(
            "config_backup".to_string(),
            TaskInfo {
                id: "config_backup".to_string(),
                name: "Config Backup".to_string(),
                description: "Creates a full configuration backup snapshot (settings, users, libraries, clients, indexers, media servers, and profiles) in $CONFIG_DIR/backups/."
                    .to_string(),
                interval_secs: 86_400,
                status: TaskStatus::Idle,
                last_run_at: None,
                next_run_at: now + Duration::seconds(86_400),
                last_message: None,
            },
        );
        map.insert(
            "recycle_bin_cleanup".to_string(),
            TaskInfo {
                id: "recycle_bin_cleanup".to_string(),
                name: "Recycle Bin Cleanup".to_string(),
                description: "Purges expired files from the configured Media Management Recycle Bin."
                    .to_string(),
                interval_secs: 86_400,
                status: TaskStatus::Idle,
                last_run_at: None,
                next_run_at: now + Duration::seconds(86_400),
                last_message: None,
            },
        );
        map.insert(
            "completed_download_handling".to_string(),
            TaskInfo {
                id: "completed_download_handling".to_string(),
                name: "Completed Download Handling".to_string(),
                description: "Polls download clients to import completed releases, clean up finished seeds, and handle failed downloads."
                    .to_string(),
                interval_secs: 60,
                status: TaskStatus::Idle,
                last_run_at: None,
                next_run_at: now + Duration::seconds(60),
                last_message: None,
            },
        );
        map.insert(
            "rss_sync".to_string(),
            TaskInfo {
                id: "rss_sync".to_string(),
                name: "RSS Sync".to_string(),
                description: "Polls enabled indexers for newly published releases matching monitored library items."
                    .to_string(),
                interval_secs: 900,
                status: TaskStatus::Idle,
                last_run_at: None,
                next_run_at: now + Duration::seconds(900),
                last_message: None,
            },
        );
        map.insert(
            "missing_upgrade_sweep".to_string(),
            TaskInfo {
                id: "missing_upgrade_sweep".to_string(),
                name: "Missing & Upgrade Sweep".to_string(),
                description: "Bounded periodic search for monitored missing library items (and opt-in quality upgrades)."
                    .to_string(),
                interval_secs: 3_600,
                status: TaskStatus::Idle,
                last_run_at: None,
                next_run_at: now + Duration::seconds(3_600),
                last_message: None,
            },
        );
        map.insert(
            "profile_sync".to_string(),
            TaskInfo {
                id: "profile_sync".to_string(),
                name: "Profile Auto-Sync".to_string(),
                description: "Syncs enabled community quality profile & custom format repositories (Profilarr / TRaSH Guides)."
                    .to_string(),
                interval_secs: 86_400,
                status: TaskStatus::Idle,
                last_run_at: None,
                next_run_at: now + Duration::seconds(86_400),
                last_message: None,
            },
        );
        map.insert(
            "prowlarr_sync".to_string(),
            TaskInfo {
                id: "prowlarr_sync".to_string(),
                name: "Prowlarr Auto-Sync".to_string(),
                description: "Pulls configured indexers and download clients from Prowlarr when auto-sync is enabled."
                    .to_string(),
                interval_secs: 86_400,
                status: TaskStatus::Idle,
                last_run_at: None,
                next_run_at: now + Duration::seconds(86_400),
                last_message: None,
            },
        );
        map.insert(
            "anime_mapping_sync".to_string(),
            TaskInfo {
                id: "anime_mapping_sync".to_string(),
                name: "Anime ID Mapping Sync".to_string(),
                description: "Refreshes community anime cross-database ID mappings (Fribb anime-lists) using ETag caching."
                    .to_string(),
                interval_secs: 86_400,
                status: TaskStatus::Idle,
                last_run_at: None,
                next_run_at: now + Duration::seconds(86_400),
                last_message: None,
            },
        );
        map.insert(
            "metadata_refresh".to_string(),
            TaskInfo {
                id: "metadata_refresh".to_string(),
                name: "Metadata Refresh".to_string(),
                description: "Periodically refreshes TMDB/TVMaze metadata for monitored shows and upcoming movies (new episodes, air dates, and release dates)."
                    .to_string(),
                interval_secs: 43_200,
                status: TaskStatus::Idle,
                last_run_at: None,
                next_run_at: now + Duration::seconds(43_200),
                last_message: None,
            },
        );
        map.insert(
            "library_rescan".to_string(),
            TaskInfo {
                id: "library_rescan".to_string(),
                name: "Library Disk Rescan".to_string(),
                description: "Non-destructively rescans all library root folders to reconcile manually added, moved, or deleted media files."
                    .to_string(),
                interval_secs: 86_400,
                status: TaskStatus::Idle,
                last_run_at: None,
                next_run_at: now + Duration::seconds(86_400),
                last_message: None,
            },
        );
        map.insert(
            "collection_sync".to_string(),
            TaskInfo {
                id: "collection_sync".to_string(),
                name: "Collection Sync".to_string(),
                description: "Discovers movie franchises from your library, refreshes monitored TMDB collections, and adds newly released sequels."
                    .to_string(),
                interval_secs: 86_400,
                status: TaskStatus::Idle,
                last_run_at: None,
                next_run_at: now + Duration::seconds(86_400),
                last_message: None,
            },
        );

        Self {
            tasks: Arc::new(RwLock::new(map)),
            deps,
        }
    }

    pub async fn list(&self) -> Vec<TaskInfo> {
        self.tasks.read().await.values().cloned().collect()
    }

    pub async fn set_interval(&self, task_id: &str, interval_secs: u64) {
        let clamped = interval_secs.max(15);
        let mut guard = self.tasks.write().await;
        if let Some(task) = guard.get_mut(task_id) {
            task.interval_secs = clamped;
            if let Some(last) = task.last_run_at {
                task.next_run_at = last + Duration::seconds(clamped as i64);
            } else {
                task.next_run_at = Utc::now() + Duration::seconds(clamped as i64);
            }
        }
    }

    pub async fn run_now(&self, task_id: &str) -> Result<TaskInfo> {
        {
            let mut guard = self.tasks.write().await;
            let Some(task) = guard.get_mut(task_id) else {
                bail!("Unknown task id: {task_id}");
            };
            if task.status == TaskStatus::Running {
                return Ok(task.clone());
            }
            task.status = TaskStatus::Running;
        }

        // Spawn the task body on its own Tokio task so that if an HTTP caller times out
        // (e.g. 30s TimeoutLayer) or the task panics, the task still finishes and NEVER
        // stays permanently wedged in TaskStatus::Running.
        let registry = self.clone();
        let id = task_id.to_string();
        let handle = tokio::spawn(async move {
            let deps = registry.deps.clone();
            let id_inner = id.clone();
            let exec_handle = tokio::spawn(async move {
                match id_inner.as_str() {
                    "session_cleanup" => deps
                        .sessions
                        .cleanup_expired(&deps.db)
                        .await
                        .map(|removed| format!("Removed {removed} expired session(s)")),
                    "audit_log_pruning" => {
                        let cutoff = (Utc::now() - Duration::days(90)).fixed_offset();
                        let res = crate::db::entities::audit_logs::Entity::delete_many()
                            .filter(crate::db::entities::audit_logs::Column::CreatedAt.lt(cutoff))
                            .exec(&deps.db)
                            .await?;
                        Ok(format!(
                            "Pruned {} audit log entr{} older than 90 days",
                            res.rows_affected,
                            if res.rows_affected == 1 { "y" } else { "ies" }
                        ))
                    }
                    "config_backup" => create_backup(&deps.db, &deps.config)
                        .await
                        .map(|b| format!("Created backup {} ({} bytes)", b.filename, b.size_bytes)),
                    "recycle_bin_cleanup" => {
                        let mm_cfg = crate::library::media_management::load_config(
                            &deps.db,
                            &deps.secret_key,
                        )
                        .await?;
                        if deps.config.read_only_mode || mm_cfg.read_only_mode {
                            Ok("Recycle bin cleanup skipped (Read-Only Safe Mode is active)"
                                .to_string())
                        } else if mm_cfg.recycle_bin_path.is_none()
                            || mm_cfg.recycle_bin_cleanup_days == 0
                        {
                            Ok("Recycle bin cleanup skipped (disabled or path not set)".to_string())
                        } else {
                            let days = mm_cfg.recycle_bin_cleanup_days;
                            let removed = tokio::task::spawn_blocking(move || {
                                crate::library::importer::cleanup_recycle_bin(&mm_cfg)
                            })
                            .await
                            .map_err(|e| anyhow::anyhow!("recycle bin cleanup panicked: {e}"))??;
                            Ok(format!(
                                "Purged {removed} file(s) older than {days} day(s) from recycle bin"
                            ))
                        }
                    }
                    "completed_download_handling" => {
                        crate::automation::cdh::run_completed_download_handling(&deps)
                            .await
                            .map(|summary| summary.to_message())
                    }
                    "rss_sync" => crate::automation::rss::run_rss_sync(&deps)
                        .await
                        .map(|summary| summary.to_message()),
                    "missing_upgrade_sweep" => {
                        crate::automation::sweep::run_missing_upgrade_sweep(&deps)
                            .await
                            .map(|summary| summary.to_message())
                    }
                    "profile_sync" => {
                        let res = crate::quality::sync::run_all_enabled_sync_sources(
                            &deps.db,
                            &deps.http_client,
                        )
                        .await;
                        if let Err(err) = crate::quality::simple::refresh_bad_groups_feed(
                            &deps.db,
                            &deps.secret_key,
                            &deps.http_client,
                        )
                        .await
                        {
                            tracing::warn!(error = ?err, "bad-groups community feed refresh failed");
                        }
                        res
                    }
                    "prowlarr_sync" => {
                        crate::indexers::prowlarr::run_scheduled_sync(
                            &deps.db,
                            &deps.secret_key,
                            &deps.http_client,
                        )
                        .await
                    }
                    "anime_mapping_sync" => {
                        let summary = crate::library::anime::sync_fribb_mappings(
                            &deps.db,
                            &deps.secret_key,
                            &deps.http_client,
                            false,
                        )
                        .await?;
                        if summary.skipped_not_modified {
                            Ok("Anime mappings unchanged (HTTP 304 Not Modified)".to_string())
                        } else {
                            Ok(format!(
                                "Synced {} anime ID mappings ({} entries parsed)",
                                summary.upserted, summary.total_parsed
                            ))
                        }
                    }
                    "metadata_refresh" => run_scheduled_metadata_refresh(&deps).await,
                    "library_rescan" => run_scheduled_library_rescan(&deps).await,
                    "collection_sync" => {
                        let res = crate::library::collections::sync_all_collections(
                            &deps.db,
                            &deps.secret_key,
                            &deps.http_client,
                            false,
                        )
                        .await?;
                        Ok(format!(
                            "Discovered {} collection(s), synced {} monitored collection(s), added {} movie(s).",
                            res.discovered, res.synced, res.added_movies
                        ))
                    }
                    _ => bail!("Unknown task id: {id_inner}"),
                }
            });

            let outcome: Result<String> = match exec_handle.await {
                Ok(res) => res,
                Err(join_err) => Err(anyhow::anyhow!("Task panicked: {join_err}")),
            };

            let now = Utc::now();
            let mut guard = registry.tasks.write().await;
            let task = guard
                .get_mut(&id)
                .context("Task disappeared during execution")?;
            task.last_run_at = Some(now);
            task.next_run_at = now + Duration::seconds(task.interval_secs as i64);

            match outcome {
                Ok(msg) => {
                    task.status = TaskStatus::Ok;
                    task.last_message = Some(msg);
                }
                Err(err) => {
                    task.status = TaskStatus::Error;
                    task.last_message = Some(err.to_string());
                    tracing::error!(task_id = %id, error = ?err, "background task failed");
                }
            }

            Ok(task.clone())
        });

        handle
            .await
            .map_err(|e| anyhow::anyhow!("Task supervisor join error: {e}"))?
    }

    pub fn spawn_scheduler(self) {
        tokio::spawn(async move {
            let mut ticker = tokio::time::interval(std::time::Duration::from_secs(15));
            ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
            loop {
                ticker.tick().await;
                let now = Utc::now();
                let due: Vec<String> = {
                    let guard = self.tasks.read().await;
                    guard
                        .values()
                        .filter(|t| t.status != TaskStatus::Running && t.next_run_at <= now)
                        .map(|t| t.id.clone())
                        .collect()
                };
                for id in due {
                    let registry = self.clone();
                    tokio::spawn(async move {
                        let _ = registry.run_now(&id).await;
                    });
                }
            }
        });
    }
}

pub fn backups_dir(config: &Config) -> PathBuf {
    config.config_dir.join("backups")
}

pub async fn create_backup(db: &DatabaseConnection, config: &Config) -> Result<BackupFileInfo> {
    let dir = backups_dir(config);
    std::fs::create_dir_all(&dir)
        .with_context(|| format!("Failed to create backups dir at {}", dir.display()))?;

    let setting_rows = settings::Entity::find().all(db).await?;
    let role_rows = roles::Entity::find().all(db).await?;
    let user_rows = users::Entity::find().all(db).await?;
    let user_role_rows = user_roles::Entity::find().all(db).await?;
    let user_identity_rows = user_identities::Entity::find().all(db).await?;
    let api_key_rows = api_keys::Entity::find().all(db).await?;
    let library_rows = libraries::Entity::find().all(db).await?;
    let root_folder_rows = root_folders::Entity::find().all(db).await?;
    let virtual_library_rows = virtual_libraries::Entity::find().all(db).await?;
    let quality_profile_rows = quality_profiles::Entity::find().all(db).await?;
    let custom_format_rows = custom_formats::Entity::find().all(db).await?;
    let sync_source_rows = profile_sync_sources::Entity::find().all(db).await?;
    let delay_profile_rows = delay_profiles::Entity::find().all(db).await?;
    let release_profile_rows = release_profiles::Entity::find().all(db).await?;
    let download_client_rows = download_clients::Entity::find().all(db).await?;
    let remote_path_rows = remote_path_mappings::Entity::find().all(db).await?;
    let indexer_rows = indexers::Entity::find().all(db).await?;
    let media_server_rows = media_servers::Entity::find().all(db).await?;
    let notification_rows = notification_channels::Entity::find().all(db).await?;

    let bundle = ConfigBackupBundle {
        schema_version: 2,
        version: env!("CARGO_PKG_VERSION").to_string(),
        created_at: Utc::now(),
        database_engine: if config.is_postgres() {
            "postgres".to_string()
        } else {
            "sqlite".to_string()
        },
        settings: setting_rows
            .into_iter()
            .map(|r| BackupSettingRow {
                key: r.key,
                value: r.value,
                encrypted: r.encrypted,
            })
            .collect(),
        roles: role_rows,
        users: user_rows,
        user_roles: user_role_rows,
        user_identities: user_identity_rows,
        api_keys: api_key_rows,
        libraries: library_rows,
        root_folders: root_folder_rows,
        virtual_libraries: virtual_library_rows,
        quality_profiles: quality_profile_rows,
        custom_formats: custom_format_rows,
        profile_sync_sources: sync_source_rows,
        delay_profiles: delay_profile_rows,
        release_profiles: release_profile_rows,
        download_clients: download_client_rows,
        remote_path_mappings: remote_path_rows,
        indexers: indexer_rows,
        media_servers: media_server_rows,
        notification_channels: notification_rows,
    };

    let stamp = Utc::now().format("%Y%m%d-%H%M%S-%3f").to_string();
    let filename = format!("marquee-backup-{stamp}.json");
    let path = dir.join(&filename);
    let payload = serde_json::to_vec_pretty(&bundle)?;
    write_private_file(&path, &payload)
        .with_context(|| format!("Failed to write backup file {}", path.display()))?;

    // On SQLite, also write an atomic full-database snapshot (`VACUUM INTO`) so the entire
    // library catalog, episodes, files, blocklist, and history can be recovered alongside config.
    if !config.is_postgres() {
        let db_snap_path = dir.join(format!("marquee-db-{stamp}.sqlite"));
        let snap_str = db_snap_path.to_string_lossy().to_string();
        use sea_orm::{ConnectionTrait, DatabaseBackend, Statement};
        let stmt = Statement::from_sql_and_values(
            DatabaseBackend::Sqlite,
            "VACUUM INTO ?",
            [snap_str.into()],
        );
        match db.execute_raw(stmt).await {
            Ok(_) => {
                #[cfg(unix)]
                {
                    use std::os::unix::fs::PermissionsExt;
                    let _ = std::fs::set_permissions(
                        &db_snap_path,
                        std::fs::Permissions::from_mode(0o600),
                    );
                }
                prune_sqlite_snapshots(&dir, 5);
            }
            Err(err) => {
                tracing::warn!(error = %err, "SQLite VACUUM INTO snapshot failed (JSON config backup succeeded)");
            }
        }
    }

    // Prune older JSON config backups, keeping the newest 20 (SQLite snapshots are pruned separately above).
    let existing = list_backups(config);
    for stale in existing.into_iter().filter(|b| b.kind == "config").skip(20) {
        let _ = std::fs::remove_file(dir.join(stale.filename));
    }

    Ok(BackupFileInfo {
        filename,
        kind: "config".to_string(),
        size_bytes: payload.len() as u64,
        created_at: bundle.created_at,
    })
}

fn prune_sqlite_snapshots(dir: &Path, keep: usize) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    let mut snaps: Vec<(std::time::SystemTime, PathBuf)> = entries
        .flatten()
        .filter_map(|e| {
            let p = e.path();
            if p.extension().and_then(|s| s.to_str()) != Some("sqlite") {
                return None;
            }
            let modified = e
                .metadata()
                .ok()
                .and_then(|m| m.modified().ok())
                .unwrap_or(std::time::UNIX_EPOCH);
            Some((modified, p))
        })
        .collect();
    snaps.sort_by_key(|(m, _)| std::cmp::Reverse(*m));
    for (_, stale) in snaps.into_iter().skip(keep) {
        let _ = std::fs::remove_file(stale);
    }
}

async fn run_scheduled_metadata_refresh(deps: &TaskDeps) -> Result<String> {
    let Some(tmdb_key) = crate::library::tmdb::load_api_key(&deps.db, &deps.secret_key).await?
    else {
        return Ok("Metadata refresh skipped (TMDB API key not configured)".to_string());
    };
    let tmdb_base = crate::library::tmdb::load_base_url(&deps.db, &deps.secret_key).await;
    let prefs = crate::library::tmdb::load_preferences(&deps.db, &deps.secret_key)
        .await
        .unwrap_or_default();

    let monitored_item_ids: std::collections::HashSet<String> = version_targets::Entity::find()
        .filter(version_targets::Column::Monitored.eq(true))
        .all(&deps.db)
        .await?
        .into_iter()
        .map(|t| t.media_item_id)
        .collect();

    if monitored_item_ids.is_empty() {
        return Ok("No monitored items to refresh".to_string());
    }

    let now = Utc::now();
    let stale_24h = now - Duration::hours(24);
    let stale_7d = now - Duration::days(7);

    let mut candidates: Vec<crate::db::entities::media_items::Model> =
        crate::db::entities::media_items::Entity::find()
            .all(&deps.db)
            .await?
            .into_iter()
            .filter(|item| {
                if item.tmdb_id.is_none() || !monitored_item_ids.contains(&item.id) {
                    return false;
                }
                let last_sync = item.last_metadata_sync_at.map(|dt| dt.with_timezone(&Utc));
                let is_movie = item.media_type.eq_ignore_ascii_case("movies");
                let is_settled = if is_movie {
                    item.status.eq_ignore_ascii_case("released")
                } else {
                    item.status.eq_ignore_ascii_case("ended")
                        || item.status.eq_ignore_ascii_case("canceled")
                };
                match last_sync {
                    None => true,
                    Some(ts) if !is_settled => ts <= stale_24h,
                    Some(ts) => ts <= stale_7d,
                }
            })
            .collect();

    // Refresh never-synced and stalest items first; cap per-tick batch at 25 to respect TMDB rate limits.
    candidates.sort_by_key(|item| {
        item.last_metadata_sync_at
            .map(|dt| dt.with_timezone(&Utc).timestamp())
            .unwrap_or(i64::MIN)
    });
    candidates.truncate(25);

    let mut refreshed = 0usize;
    let mut failed = 0usize;
    for item in candidates {
        let Some(tmdb_id) = item.tmdb_id else {
            continue;
        };
        let res = if item.media_type.eq_ignore_ascii_case("movies") {
            crate::library::scanner::enrich_movie_details_with_prefs(
                &deps.db,
                &deps.http_client,
                &tmdb_base,
                &tmdb_key,
                &item.id,
                tmdb_id,
                &prefs,
            )
            .await
        } else {
            crate::library::scanner::enrich_tv_details_and_seasons_with_prefs(
                &deps.db,
                &deps.http_client,
                &tmdb_base,
                &tmdb_key,
                &item.id,
                tmdb_id,
                &prefs,
            )
            .await
        };
        match res {
            Ok(_) => refreshed += 1,
            Err(err) => {
                failed += 1;
                tracing::warn!(
                    media_item_id = %item.id,
                    title = %item.title,
                    error = %err,
                    "scheduled metadata refresh failed"
                );
            }
        }
    }

    Ok(format!(
        "Refreshed metadata for {refreshed} item(s) ({failed} error(s))"
    ))
}

async fn run_scheduled_library_rescan(deps: &TaskDeps) -> Result<String> {
    let libs = libraries::Entity::find().all(&deps.db).await?;
    if libs.is_empty() {
        return Ok("No libraries configured to rescan".to_string());
    }

    let mut total_discovered = 0usize;
    let mut total_indexed = 0usize;
    let mut total_pruned = 0usize;
    let mut scanned_libs = 0usize;

    for lib in libs {
        match crate::library::scanner::scan_library(
            &deps.db,
            &deps.secret_key,
            &deps.http_client,
            &lib,
            None,
            lib.monitor_on_scan,
        )
        .await
        {
            Ok(summary) => {
                scanned_libs += 1;
                total_discovered += summary.items_discovered;
                total_indexed += summary.files_indexed;
                total_pruned += summary.files_pruned;
            }
            Err(err) => {
                tracing::warn!(
                    library_id = %lib.id,
                    library_name = %lib.name,
                    error = %err,
                    "scheduled library rescan failed"
                );
            }
        }
    }

    Ok(format!(
        "Rescanned {scanned_libs} librar(ies): {total_discovered} items, {total_indexed} indexed, {total_pruned} pruned"
    ))
}

fn write_private_file(path: &Path, content: &[u8]) -> Result<()> {
    #[cfg(unix)]
    {
        use std::io::Write;
        use std::os::unix::fs::OpenOptionsExt;

        let mut file = std::fs::OpenOptions::new()
            .create(true)
            .truncate(true)
            .write(true)
            .mode(0o600)
            .open(path)?;
        file.write_all(content)?;
        Ok(())
    }

    #[cfg(not(unix))]
    {
        std::fs::write(path, content)?;
        Ok(())
    }
}

pub fn list_backups(config: &Config) -> Vec<BackupFileInfo> {
    let dir = backups_dir(config);
    let Ok(entries) = std::fs::read_dir(&dir) else {
        return Vec::new();
    };

    let mut out = Vec::new();
    for entry in entries.flatten() {
        let path = entry.path();
        let ext = path.extension().and_then(|e| e.to_str());
        let kind = match ext {
            Some("json") => "config",
            Some("sqlite") => "sqlite",
            _ => continue,
        };
        if let (Some(name), Ok(meta)) = (
            path.file_name().and_then(|n| n.to_str()),
            entry.metadata(),
        ) {
            let created_at = meta
                .modified()
                .map(DateTime::<Utc>::from)
                .unwrap_or_else(|_| Utc::now());
            out.push(BackupFileInfo {
                filename: name.to_string(),
                kind: kind.to_string(),
                size_bytes: meta.len(),
                created_at,
            });
        }
    }
    out.sort_by_key(|b| std::cmp::Reverse(b.created_at));
    out
}

pub fn safe_backup_path(config: &Config, filename: &str) -> Result<PathBuf> {
    if filename.is_empty()
        || filename.starts_with('.')
        || filename.contains("..")
        || (!filename.ends_with(".json") && !filename.ends_with(".sqlite"))
        || !filename
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'))
    {
        bail!("Invalid backup filename");
    }
    let path = backups_dir(config).join(filename);
    let meta = std::fs::symlink_metadata(&path)
        .map_err(|_| anyhow::anyhow!("Backup file not found"))?;
    if meta.file_type().is_symlink() || !meta.is_file() {
        bail!("Backup file not found");
    }
    Ok(path)
}

pub async fn restore_backup(
    db: &DatabaseConnection,
    secret_key: &SecretKey,
    path: &Path,
) -> Result<BackupRestoreSummary> {
    if path.extension().and_then(|e| e.to_str()) == Some("sqlite") {
        bail!(
            "In-app restore only supports .json config backups. To restore a .sqlite snapshot, stop Marquee and replace marquee.db in your config directory."
        );
    }
    let raw = tokio::fs::read(path)
        .await
        .with_context(|| format!("Failed to read backup file {}", path.display()))?;
    restore_backup_bytes(db, secret_key, &raw).await
}

pub async fn restore_backup_bytes(
    db: &DatabaseConnection,
    secret_key: &SecretKey,
    raw: &[u8],
) -> Result<BackupRestoreSummary> {
    let bundle: ConfigBackupBundle =
        serde_json::from_slice(raw).context("Invalid backup JSON format")?;
    if bundle.schema_version == 0 || bundle.schema_version > 2 {
        bail!(
            "Unsupported backup schema_version {} (supported: 1..=2)",
            bundle.schema_version
        );
    }

    // Verify every encrypted value decrypts with the active secret key BEFORE mutating the DB.
    for row in &bundle.settings {
        if row.encrypted {
            secret_key.decrypt(&row.value).with_context(|| {
                format!(
                    "Cannot restore backup: encrypted setting '{}' cannot be decrypted with the current MARQUEE_SECRET_KEY",
                    row.key
                )
            })?;
        }
    }
    for row in &bundle.download_clients {
        if let Some(ref enc) = row.secret_enc {
            secret_key.decrypt(enc).with_context(|| {
                format!(
                    "Cannot restore backup: encrypted credential for download client '{}' cannot be decrypted with the current MARQUEE_SECRET_KEY",
                    row.name
                )
            })?;
        }
    }
    for row in &bundle.indexers {
        if let Some(ref enc) = row.api_key_enc {
            secret_key.decrypt(enc).with_context(|| {
                format!(
                    "Cannot restore backup: encrypted API key for indexer '{}' cannot be decrypted with the current MARQUEE_SECRET_KEY",
                    row.name
                )
            })?;
        }
    }
    for row in &bundle.media_servers {
        if let Some(ref enc) = row.api_token_enc {
            secret_key.decrypt(enc).with_context(|| {
                format!(
                    "Cannot restore backup: encrypted token for media server '{}' cannot be decrypted with the current MARQUEE_SECRET_KEY",
                    row.name
                )
            })?;
        }
    }
    for row in &bundle.notification_channels {
        if let Some(ref enc) = row.secret_config_enc {
            secret_key.decrypt(enc).with_context(|| {
                format!(
                    "Cannot restore backup: encrypted config for notification channel '{}' cannot be decrypted with the current MARQUEE_SECRET_KEY",
                    row.name
                )
            })?;
        }
    }

    let summary = BackupRestoreSummary {
        schema_version: bundle.schema_version,
        restored_settings: bundle.settings.len(),
        restored_users: bundle.users.len(),
        restored_roles: bundle.roles.len(),
        restored_libraries: bundle.libraries.len(),
        restored_root_folders: bundle.root_folders.len(),
        restored_virtual_libraries: bundle.virtual_libraries.len(),
        restored_quality_profiles: bundle.quality_profiles.len(),
        restored_custom_formats: bundle.custom_formats.len(),
        restored_delay_profiles: bundle.delay_profiles.len(),
        restored_release_profiles: bundle.release_profiles.len(),
        restored_download_clients: bundle.download_clients.len(),
        restored_indexers: bundle.indexers.len(),
        restored_media_servers: bundle.media_servers.len(),
        restored_notifications: bundle.notification_channels.len(),
        total_records: bundle.settings.len()
            + bundle.roles.len()
            + bundle.users.len()
            + bundle.user_roles.len()
            + bundle.user_identities.len()
            + bundle.api_keys.len()
            + bundle.libraries.len()
            + bundle.root_folders.len()
            + bundle.virtual_libraries.len()
            + bundle.quality_profiles.len()
            + bundle.custom_formats.len()
            + bundle.profile_sync_sources.len()
            + bundle.delay_profiles.len()
            + bundle.release_profiles.len()
            + bundle.download_clients.len()
            + bundle.remote_path_mappings.len()
            + bundle.indexers.len()
            + bundle.media_servers.len()
            + bundle.notification_channels.len(),
    };

    let now = Utc::now().fixed_offset();

    use sea_orm::{ActiveModelTrait, IntoActiveModel, PaginatorTrait, Set, TransactionTrait};
    db.transaction::<_, (), sea_orm::DbErr>(|txn| {
        Box::pin(async move {
            // 1. Settings
            for row in bundle.settings {
                if let Some(existing) = settings::Entity::find_by_id(&row.key).one(txn).await? {
                    let mut active: settings::ActiveModel = existing.into();
                    active.value = Set(row.value);
                    active.encrypted = Set(row.encrypted);
                    active.updated_at = Set(now);
                    active.update(txn).await?;
                } else {
                    settings::ActiveModel {
                        key: Set(row.key),
                        value: Set(row.value),
                        encrypted: Set(row.encrypted),
                        updated_at: Set(now),
                    }
                    .insert(txn)
                    .await?;
                }
            }

            // 2. Roles (clear conflicting seeded role names with different IDs first)
            for row in bundle.roles {
                if let Some(conflict) = roles::Entity::find()
                    .filter(roles::Column::Name.eq(&row.name))
                    .filter(roles::Column::Id.ne(&row.id))
                    .one(txn)
                    .await?
                {
                    roles::Entity::delete_by_id(conflict.id).exec(txn).await?;
                }
                let exists = roles::Entity::find_by_id(&row.id).one(txn).await?.is_some();
                let active = row.into_active_model().reset_all();
                if exists {
                    active.update(txn).await?;
                } else {
                    active.insert(txn).await?;
                }
            }

            // 3. Users
            for row in bundle.users {
                if let Some(conflict) = users::Entity::find()
                    .filter(users::Column::Username.eq(&row.username))
                    .filter(users::Column::Id.ne(&row.id))
                    .one(txn)
                    .await?
                {
                    users::Entity::delete_by_id(conflict.id).exec(txn).await?;
                }
                if let Some(ref email) = row.email
                    && let Some(conflict) = users::Entity::find()
                        .filter(users::Column::Email.eq(email))
                        .filter(users::Column::Id.ne(&row.id))
                        .one(txn)
                        .await?
                {
                    users::Entity::delete_by_id(conflict.id).exec(txn).await?;
                }
                let exists = users::Entity::find_by_id(&row.id).one(txn).await?.is_some();
                let active = row.into_active_model().reset_all();
                if exists {
                    active.update(txn).await?;
                } else {
                    active.insert(txn).await?;
                }
            }

            // 4. User Roles
            for row in bundle.user_roles {
                let exists = user_roles::Entity::find_by_id((
                    row.user_id.clone(),
                    row.role_id.clone(),
                    row.source.clone(),
                ))
                .one(txn)
                .await?
                .is_some();
                if !exists {
                    let active = row.into_active_model().reset_all();
                    active.insert(txn).await?;
                }
            }

            // 5. User Identities
            for row in bundle.user_identities {
                if let Some(conflict) = user_identities::Entity::find()
                    .filter(user_identities::Column::Provider.eq(&row.provider))
                    .filter(user_identities::Column::ProviderSubject.eq(&row.provider_subject))
                    .filter(user_identities::Column::Id.ne(&row.id))
                    .one(txn)
                    .await?
                {
                    user_identities::Entity::delete_by_id(conflict.id)
                        .exec(txn)
                        .await?;
                }
                let exists = user_identities::Entity::find_by_id(&row.id)
                    .one(txn)
                    .await?
                    .is_some();
                let active = row.into_active_model().reset_all();
                if exists {
                    active.update(txn).await?;
                } else {
                    active.insert(txn).await?;
                }
            }

            // 6. API Keys
            for row in bundle.api_keys {
                if let Some(conflict) = api_keys::Entity::find()
                    .filter(api_keys::Column::KeyHash.eq(&row.key_hash))
                    .filter(api_keys::Column::Id.ne(&row.id))
                    .one(txn)
                    .await?
                {
                    api_keys::Entity::delete_by_id(conflict.id)
                        .exec(txn)
                        .await?;
                }
                let exists = api_keys::Entity::find_by_id(&row.id)
                    .one(txn)
                    .await?
                    .is_some();
                let active = row.into_active_model().reset_all();
                if exists {
                    active.update(txn).await?;
                } else {
                    active.insert(txn).await?;
                }
            }

            // 7. Libraries, Root Folders, Virtual Libraries
            for row in bundle.libraries {
                if let Some(conflict) = libraries::Entity::find()
                    .filter(libraries::Column::Name.eq(&row.name))
                    .filter(libraries::Column::Id.ne(&row.id))
                    .one(txn)
                    .await?
                {
                    let target_count = version_targets::Entity::find()
                        .filter(version_targets::Column::LibraryId.eq(&conflict.id))
                        .count(txn)
                        .await?;
                    if target_count > 0 {
                        // Preserve existing media catalog instead of cascade-deleting it.
                        let suffix = &conflict.id[..conflict.id.len().min(8)];
                        let preserved_name = format!("{} (preserved-{suffix})", conflict.name);
                        let mut conflict_active: libraries::ActiveModel = conflict.into();
                        conflict_active.name = Set(preserved_name);
                        conflict_active.update(txn).await?;
                    } else {
                        libraries::Entity::delete_by_id(conflict.id)
                            .exec(txn)
                            .await?;
                    }
                }
                let exists = libraries::Entity::find_by_id(&row.id)
                    .one(txn)
                    .await?
                    .is_some();
                let active = row.into_active_model().reset_all();
                if exists {
                    active.update(txn).await?;
                } else {
                    active.insert(txn).await?;
                }
            }

            for row in bundle.root_folders {
                if let Some(conflict) = root_folders::Entity::find()
                    .filter(root_folders::Column::Path.eq(&row.path))
                    .filter(root_folders::Column::Id.ne(&row.id))
                    .one(txn)
                    .await?
                {
                    let target_count = version_targets::Entity::find()
                        .filter(version_targets::Column::RootFolderId.eq(&conflict.id))
                        .count(txn)
                        .await?;
                    if target_count > 0 {
                        let suffix = &conflict.id[..conflict.id.len().min(8)];
                        let preserved_path = format!("{} (preserved-{suffix})", conflict.path);
                        let mut conflict_active: root_folders::ActiveModel = conflict.into();
                        conflict_active.path = Set(preserved_path);
                        conflict_active.update(txn).await?;
                    } else {
                        root_folders::Entity::delete_by_id(conflict.id)
                            .exec(txn)
                            .await?;
                    }
                }
                let exists = root_folders::Entity::find_by_id(&row.id)
                    .one(txn)
                    .await?
                    .is_some();
                let active = row.into_active_model().reset_all();
                if exists {
                    active.update(txn).await?;
                } else {
                    active.insert(txn).await?;
                }
            }

            for row in bundle.virtual_libraries {
                if let Some(conflict) = virtual_libraries::Entity::find()
                    .filter(virtual_libraries::Column::Name.eq(&row.name))
                    .filter(virtual_libraries::Column::Id.ne(&row.id))
                    .one(txn)
                    .await?
                {
                    virtual_libraries::Entity::delete_by_id(conflict.id)
                        .exec(txn)
                        .await?;
                }
                let exists = virtual_libraries::Entity::find_by_id(&row.id)
                    .one(txn)
                    .await?
                    .is_some();
                let active = row.into_active_model().reset_all();
                if exists {
                    active.update(txn).await?;
                } else {
                    active.insert(txn).await?;
                }
            }

            // 8. Quality Profiles, Custom Formats, Sync Sources, Delay Profiles
            for row in bundle.quality_profiles {
                if let Some(conflict) = quality_profiles::Entity::find()
                    .filter(quality_profiles::Column::Name.eq(&row.name))
                    .filter(quality_profiles::Column::Id.ne(&row.id))
                    .one(txn)
                    .await?
                {
                    quality_profiles::Entity::delete_by_id(conflict.id)
                        .exec(txn)
                        .await?;
                }
                let exists = quality_profiles::Entity::find_by_id(&row.id)
                    .one(txn)
                    .await?
                    .is_some();
                let active = row.into_active_model().reset_all();
                if exists {
                    active.update(txn).await?;
                } else {
                    active.insert(txn).await?;
                }
            }

            for row in bundle.custom_formats {
                if let Some(conflict) = custom_formats::Entity::find()
                    .filter(custom_formats::Column::Name.eq(&row.name))
                    .filter(custom_formats::Column::Id.ne(&row.id))
                    .one(txn)
                    .await?
                {
                    custom_formats::Entity::delete_by_id(conflict.id)
                        .exec(txn)
                        .await?;
                }
                let exists = custom_formats::Entity::find_by_id(&row.id)
                    .one(txn)
                    .await?
                    .is_some();
                let active = row.into_active_model().reset_all();
                if exists {
                    active.update(txn).await?;
                } else {
                    active.insert(txn).await?;
                }
            }

            for row in bundle.profile_sync_sources {
                let exists = profile_sync_sources::Entity::find_by_id(&row.id)
                    .one(txn)
                    .await?
                    .is_some();
                let active = row.into_active_model().reset_all();
                if exists {
                    active.update(txn).await?;
                } else {
                    active.insert(txn).await?;
                }
            }

            for row in bundle.delay_profiles {
                if let Some(conflict) = delay_profiles::Entity::find()
                    .filter(delay_profiles::Column::Name.eq(&row.name))
                    .filter(delay_profiles::Column::Id.ne(&row.id))
                    .one(txn)
                    .await?
                {
                    delay_profiles::Entity::delete_by_id(conflict.id)
                        .exec(txn)
                        .await?;
                }
                let exists = delay_profiles::Entity::find_by_id(&row.id)
                    .one(txn)
                    .await?
                    .is_some();
                let active = row.into_active_model().reset_all();
                if exists {
                    active.update(txn).await?;
                } else {
                    active.insert(txn).await?;
                }
            }

            // 9. Download Clients & Remote Path Mappings (before Indexers due to optional download_client_id FK)
            for row in bundle.download_clients {
                let exists = download_clients::Entity::find_by_id(&row.id)
                    .one(txn)
                    .await?
                    .is_some();
                let active = row.into_active_model().reset_all();
                if exists {
                    active.update(txn).await?;
                } else {
                    active.insert(txn).await?;
                }
            }

            for row in bundle.remote_path_mappings {
                let exists = remote_path_mappings::Entity::find_by_id(&row.id)
                    .one(txn)
                    .await?
                    .is_some();
                let active = row.into_active_model().reset_all();
                if exists {
                    active.update(txn).await?;
                } else {
                    active.insert(txn).await?;
                }
            }

            // 10. Indexers
            for row in bundle.indexers {
                let exists = indexers::Entity::find_by_id(&row.id)
                    .one(txn)
                    .await?
                    .is_some();
                let active = row.into_active_model().reset_all();
                if exists {
                    active.update(txn).await?;
                } else {
                    active.insert(txn).await?;
                }
            }

            // 10b. Release Profiles (after Indexers due to optional indexer_id reference)
            for row in bundle.release_profiles {
                let exists = release_profiles::Entity::find_by_id(&row.id)
                    .one(txn)
                    .await?
                    .is_some();
                let active = row.into_active_model().reset_all();
                if exists {
                    active.update(txn).await?;
                } else {
                    active.insert(txn).await?;
                }
            }

            // 11. Media Servers
            for row in bundle.media_servers {
                if let Some(conflict) = media_servers::Entity::find()
                    .filter(media_servers::Column::Name.eq(&row.name))
                    .filter(media_servers::Column::Id.ne(&row.id))
                    .one(txn)
                    .await?
                {
                    media_servers::Entity::delete_by_id(conflict.id)
                        .exec(txn)
                        .await?;
                }
                let exists = media_servers::Entity::find_by_id(&row.id)
                    .one(txn)
                    .await?
                    .is_some();
                let active = row.into_active_model().reset_all();
                if exists {
                    active.update(txn).await?;
                } else {
                    active.insert(txn).await?;
                }
            }

            // 12. Notification Channels
            for row in bundle.notification_channels {
                if let Some(conflict) = notification_channels::Entity::find()
                    .filter(notification_channels::Column::Name.eq(&row.name))
                    .filter(notification_channels::Column::Id.ne(&row.id))
                    .one(txn)
                    .await?
                {
                    notification_channels::Entity::delete_by_id(conflict.id)
                        .exec(txn)
                        .await?;
                }
                let exists = notification_channels::Entity::find_by_id(&row.id)
                    .one(txn)
                    .await?
                    .is_some();
                let active = row.into_active_model().reset_all();
                if exists {
                    active.update(txn).await?;
                } else {
                    active.insert(txn).await?;
                }
            }

            // Guard against last-Admin lockout: if users exist in the DB after restore,
            // at least one enabled user must retain admin permissions (system.users + system.settings).
            let all_users = users::Entity::find().all(txn).await?;
            if !all_users.is_empty() {
                let all_roles = roles::Entity::find().all(txn).await?;
                let all_user_roles = user_roles::Entity::find().all(txn).await?;
                let role_perms: std::collections::HashMap<String, Vec<String>> = all_roles
                    .into_iter()
                    .map(|r| {
                        let perms = serde_json::from_str::<Vec<String>>(&r.permissions)
                            .unwrap_or_default();
                        (r.id, perms)
                    })
                    .collect();

                let has_enabled_admin = all_users.iter().filter(|u| !u.disabled).any(|u| {
                    let mut has_users = false;
                    let mut has_settings = false;
                    for ur in all_user_roles.iter().filter(|ur| ur.user_id == u.id) {
                        if let Some(perms) = role_perms.get(&ur.role_id) {
                            for p in perms {
                                if p == "*" {
                                    has_users = true;
                                    has_settings = true;
                                } else if p == "system.users" {
                                    has_users = true;
                                } else if p == "system.settings" {
                                    has_settings = true;
                                }
                            }
                        }
                    }
                    has_users && has_settings
                });

                if !has_enabled_admin {
                    return Err(sea_orm::DbErr::Custom(
                        "Restore aborted: backup would leave no enabled user with admin permissions (system.users + system.settings)"
                            .to_string(),
                    ));
                }
            }

            Ok(())
        })
    })
    .await
    .map_err(|e| anyhow::anyhow!("Backup restore transaction failed: {e}"))?;

    Ok(summary)
}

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
    db::entities::settings,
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
    pub size_bytes: u64,
    pub created_at: DateTime<Utc>,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct ConfigBackupBundle {
    pub version: String,
    pub created_at: DateTime<Utc>,
    pub database_engine: String,
    pub settings: Vec<BackupSettingRow>,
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
                description: "Creates an encrypted settings export snapshot in $CONFIG_DIR/backups/."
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
                        crate::quality::sync::run_all_enabled_sync_sources(
                            &deps.db,
                            &deps.http_client,
                        )
                        .await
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

    let rows = settings::Entity::find().all(db).await?;
    let bundle = ConfigBackupBundle {
        version: env!("CARGO_PKG_VERSION").to_string(),
        created_at: Utc::now(),
        database_engine: if config.is_postgres() {
            "postgres".to_string()
        } else {
            "sqlite".to_string()
        },
        settings: rows
            .into_iter()
            .map(|r| BackupSettingRow {
                key: r.key,
                value: r.value,
                encrypted: r.encrypted,
            })
            .collect(),
    };

    let filename = format!(
        "marquee-backup-{}.json",
        Utc::now().format("%Y%m%d-%H%M%S-%3f")
    );
    let path = dir.join(&filename);
    let payload = serde_json::to_vec_pretty(&bundle)?;
    write_private_file(&path, &payload)
        .with_context(|| format!("Failed to write backup file {}", path.display()))?;

    // Prune older backups, keeping the newest 20.
    let existing = list_backups(config);
    for stale in existing.into_iter().skip(20) {
        let _ = std::fs::remove_file(dir.join(stale.filename));
    }

    Ok(BackupFileInfo {
        filename,
        size_bytes: payload.len() as u64,
        created_at: bundle.created_at,
    })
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
        if path.extension().and_then(|e| e.to_str()) != Some("json") {
            continue;
        }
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
        || filename.contains('/')
        || filename.contains('\\')
        || filename.contains("..")
        || !filename.ends_with(".json")
    {
        bail!("Invalid backup filename");
    }
    let path = backups_dir(config).join(filename);
    if !path.is_file() {
        bail!("Backup file not found");
    }
    Ok(path)
}

pub async fn restore_backup(
    db: &DatabaseConnection,
    secret_key: &SecretKey,
    path: &Path,
) -> Result<usize> {
    let raw = std::fs::read(path)
        .with_context(|| format!("Failed to read backup file {}", path.display()))?;
    let bundle: ConfigBackupBundle =
        serde_json::from_slice(&raw).context("Invalid backup JSON format")?;

    // Verify every encrypted row decrypts with the active secret key BEFORE mutating the DB.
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

    let now = Utc::now().fixed_offset();
    let count = bundle.settings.len();
    let rows = bundle.settings;

    use sea_orm::{ActiveModelTrait, Set, TransactionTrait};
    db.transaction::<_, (), sea_orm::DbErr>(|txn| {
        Box::pin(async move {
            for row in rows {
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
            Ok(())
        })
    })
    .await
    .map_err(|e| anyhow::anyhow!("Backup restore transaction failed: {e}"))?;

    Ok(count)
}

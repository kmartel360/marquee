use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use anyhow::{Context, Result, bail};
use chrono::{DateTime, Duration, Utc};
use sea_orm::{DatabaseConnection, EntityTrait};
use serde::{Deserialize, Serialize};
use tokio::sync::RwLock;

use crate::{
    auth::session::SessionStore,
    config::Config,
    db::entities::settings,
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
pub struct TaskRegistry {
    tasks: Arc<RwLock<BTreeMap<String, TaskInfo>>>,
    db: DatabaseConnection,
    sessions: SessionStore,
    config: Arc<Config>,
}

impl TaskRegistry {
    pub fn new(db: DatabaseConnection, sessions: SessionStore, config: Arc<Config>) -> Self {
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

        Self {
            tasks: Arc::new(RwLock::new(map)),
            db,
            sessions,
            config,
        }
    }

    pub async fn list(&self) -> Vec<TaskInfo> {
        self.tasks.read().await.values().cloned().collect()
    }

    pub async fn run_now(&self, task_id: &str) -> Result<TaskInfo> {
        {
            let mut guard = self.tasks.write().await;
            let Some(task) = guard.get_mut(task_id) else {
                bail!("Unknown task id: {task_id}");
            };
            task.status = TaskStatus::Running;
        }

        let outcome: Result<String> = match task_id {
            "session_cleanup" => self
                .sessions
                .cleanup_expired(&self.db)
                .await
                .map(|removed| format!("Removed {removed} expired session(s)")),
            "config_backup" => create_backup(&self.db, &self.config)
                .await
                .map(|b| format!("Created backup {} ({} bytes)", b.filename, b.size_bytes)),
            _ => bail!("Unknown task id: {task_id}"),
        };

        let now = Utc::now();
        let mut guard = self.tasks.write().await;
        let task = guard
            .get_mut(task_id)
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
                tracing::error!(task_id, error = ?err, "background task failed");
            }
        }

        Ok(task.clone())
    }

    pub fn spawn_scheduler(self) {
        tokio::spawn(async move {
            let mut ticker = tokio::time::interval(std::time::Duration::from_secs(60));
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
                    let _ = self.run_now(&id).await;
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
        Utc::now().format("%Y%m%d-%H%M%S")
    );
    let path = dir.join(&filename);
    let payload = serde_json::to_vec_pretty(&bundle)?;
    write_private_file(&path, &payload)
        .with_context(|| format!("Failed to write backup file {}", path.display()))?;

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

pub async fn restore_backup(db: &DatabaseConnection, path: &Path) -> Result<usize> {
    let raw = std::fs::read(path)
        .with_context(|| format!("Failed to read backup file {}", path.display()))?;
    let bundle: ConfigBackupBundle =
        serde_json::from_slice(&raw).context("Invalid backup JSON format")?;

    let now = Utc::now().fixed_offset();
    let count = bundle.settings.len();
    for row in bundle.settings {
        use sea_orm::{ActiveModelTrait, Set};
        if let Some(existing) = settings::Entity::find_by_id(&row.key).one(db).await? {
            let mut active: settings::ActiveModel = existing.into();
            active.value = Set(row.value);
            active.encrypted = Set(row.encrypted);
            active.updated_at = Set(now);
            active.update(db).await?;
        } else {
            settings::ActiveModel {
                key: Set(row.key),
                value: Set(row.value),
                encrypted: Set(row.encrypted),
                updated_at: Set(now),
            }
            .insert(db)
            .await?;
        }
    }
    Ok(count)
}

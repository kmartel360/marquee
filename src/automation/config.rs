use anyhow::Result;
use sea_orm::{
    ColumnTrait, DatabaseConnection, EntityTrait, QueryFilter,
    prelude::DateTimeWithTimeZone,
    sea_query::Expr,
};
use serde::{Deserialize, Serialize};

use crate::{
    crypto::SecretKey,
    db::entities::{settings, tracked_downloads},
    db::settings_store,
};

pub const SETTING_AUTOMATION_CONFIG: &str = "automation.config";
pub const SETTING_CROSS_SEED_API_KEY: &str = "automation.cross_seed_api_key";

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct AutomationConfig {
    // Core Loop (CDH)
    pub cdh_enabled: bool,
    pub cdh_interval_secs: u64,
    pub auto_fallback_on_failure: bool,
    pub max_import_retries: i32,

    // RSS Sync
    pub rss_enabled: bool,
    pub rss_interval_secs: u64,

    // Missing & Upgrade Sweep (Safely Bounded)
    pub sweep_enabled: bool,
    pub upgrade_sweep_enabled: bool,
    pub sweep_interval_secs: u64,
    pub sweep_batch_size: usize,
    pub sweep_cooldown_hours: u64,
    pub max_active_downloads: usize,
    pub max_auto_grabs_per_hour: usize,

    // Torrent & Seeding Defaults
    pub default_seed_ratio_limit: Option<f64>,
    pub default_seed_time_limit_mins: Option<i32>,
    pub warn_on_copy_fallback: bool,

    // Queue Hygiene & Malware Blocker
    pub malware_blocker_enabled: bool,
    pub blocked_extensions: Vec<String>,
    /// Blocks downloads (mid-download torrents and pre-import torrents & Usenet) with no video or archive files.
    /// Field name preserved for backwards compatibility with saved configs.
    pub block_no_video_torrents: bool,

    // Stalled / Metadata-Stuck Cleanup (Opt-in)
    pub stalled_cleanup_enabled: bool,
    pub max_stalled_mins: u32,
    pub max_metadata_mins: u32,

    // Hybrid Protocol Preference (`score_only` | `usenet_first` | `torrent_first`)
    pub protocol_preference: String,

    // Stage 4: Pre-Air Guard & Cross-Seed Webhook
    pub broadcast_pre_air_guard_enabled: bool,
    pub cross_seed_webhook_url: Option<String>,
}

pub fn default_blocked_extensions() -> Vec<String> {
    [
        ".lnk", ".exe", ".scr", ".bat", ".cmd", ".com", ".pif", ".vbs", ".vbe", ".js", ".jse",
        ".msi", ".msp", ".ps1", ".hta", ".arj", ".zipx",
    ]
    .into_iter()
    .map(str::to_string)
    .collect()
}

impl Default for AutomationConfig {
    fn default() -> Self {
        Self {
            cdh_enabled: true,
            cdh_interval_secs: 60,
            auto_fallback_on_failure: true,
            max_import_retries: 3,
            rss_enabled: true,
            rss_interval_secs: 900,
            sweep_enabled: true,
            upgrade_sweep_enabled: false,
            sweep_interval_secs: 3_600,
            sweep_batch_size: 10,
            sweep_cooldown_hours: 24,
            max_active_downloads: 15,
            max_auto_grabs_per_hour: 20,
            default_seed_ratio_limit: None,
            default_seed_time_limit_mins: None,
            warn_on_copy_fallback: true,
            malware_blocker_enabled: true,
            blocked_extensions: default_blocked_extensions(),
            block_no_video_torrents: true,
            stalled_cleanup_enabled: false,
            max_stalled_mins: 120,
            max_metadata_mins: 20,
            protocol_preference: "score_only".to_string(),
            broadcast_pre_air_guard_enabled: true,
            cross_seed_webhook_url: None,
        }
    }
}

pub async fn load_automation_config(
    db: &DatabaseConnection,
    secret_key: &SecretKey,
) -> Result<AutomationConfig> {
    match settings_store::get_setting(db, secret_key, SETTING_AUTOMATION_CONFIG).await? {
        Some(raw) => Ok(serde_json::from_str(&raw).unwrap_or_default()),
        None => Ok(AutomationConfig::default()),
    }
}

pub async fn save_automation_config(
    db: &DatabaseConnection,
    secret_key: &SecretKey,
    cfg: &AutomationConfig,
) -> Result<()> {
    let raw = serde_json::to_string(cfg)?;
    settings_store::set_setting(db, secret_key, SETTING_AUTOMATION_CONFIG, &raw, false).await?;

    // Clear any stale stalled_since timestamps when stalled cleanup is disabled so re-enabling
    // starts the timer fresh instead of immediately purging previously stalled downloads.
    if !cfg.stalled_cleanup_enabled {
        let _ = tracked_downloads::Entity::update_many()
            .col_expr(
                tracked_downloads::Column::StalledSince,
                Expr::value(Option::<DateTimeWithTimeZone>::None),
            )
            .filter(tracked_downloads::Column::StalledSince.is_not_null())
            .exec(db)
            .await;
    }

    Ok(())
}

pub async fn load_cross_seed_api_key(
    db: &DatabaseConnection,
    secret_key: &SecretKey,
) -> Result<Option<String>> {
    Ok(
        settings_store::get_setting(db, secret_key, SETTING_CROSS_SEED_API_KEY)
            .await?
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty()),
    )
}

pub async fn has_cross_seed_api_key(
    db: &DatabaseConnection,
    secret_key: &SecretKey,
) -> Result<bool> {
    Ok(load_cross_seed_api_key(db, secret_key).await?.is_some())
}

/// Update the encrypted Cross-Seed API key:
/// - `None`: leave existing stored key untouched
/// - `Some("")`: clear stored key
/// - `Some(non_empty)`: encrypt and persist under `automation.cross_seed_api_key`
pub async fn save_cross_seed_api_key(
    db: &DatabaseConnection,
    secret_key: &SecretKey,
    api_key: Option<&str>,
) -> Result<()> {
    let Some(raw) = api_key else {
        return Ok(());
    };
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        let _ = settings::Entity::delete_by_id(SETTING_CROSS_SEED_API_KEY)
            .exec(db)
            .await;
        return Ok(());
    }
    settings_store::set_setting(db, secret_key, SETTING_CROSS_SEED_API_KEY, trimmed, true).await
}

pub mod client;

use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};

use chrono::{DateTime, Duration, Utc};
use futures::future::join_all;
use sea_orm::{ActiveModelTrait, ColumnTrait, DatabaseConnection, EntityTrait, QueryFilter, Set};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};
use utoipa::ToSchema;

use crate::{
    crypto::SecretKey,
    db::entities::notification_channels,
    http_client::HttpClientFactory,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "lowercase")]
pub enum ChannelType {
    Discord,
    Ntfy,
    Gotify,
    Pushover,
    Telegram,
    Webhook,
}

impl ChannelType {
    pub fn parse(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "discord" => Some(Self::Discord),
            "ntfy" => Some(Self::Ntfy),
            "gotify" => Some(Self::Gotify),
            "pushover" => Some(Self::Pushover),
            "telegram" => Some(Self::Telegram),
            "webhook" => Some(Self::Webhook),
            _ => None,
        }
    }

    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Discord => "discord",
            Self::Ntfy => "ntfy",
            Self::Gotify => "gotify",
            Self::Pushover => "pushover",
            Self::Telegram => "telegram",
            Self::Webhook => "webhook",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum NotificationEvent {
    Grab,
    Import,
    Upgrade,
    Rename,
    Delete,
    DownloadFailed,
    HealthIssue,
    Test,
}

impl NotificationEvent {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Grab => "grab",
            Self::Import => "import",
            Self::Upgrade => "upgrade",
            Self::Rename => "rename",
            Self::Delete => "delete",
            Self::DownloadFailed => "download_failed",
            Self::HealthIssue => "health_issue",
            Self::Test => "test",
        }
    }

    pub fn discord_color(&self) -> u32 {
        match self {
            Self::Grab => 0x3B82F6,           // Blue
            Self::Import => 0x10B981,         // Emerald
            Self::Upgrade => 0x8B5CF6,        // Violet
            Self::Rename => 0x06B6D4,         // Cyan
            Self::Delete => 0x64748B,         // Slate
            Self::DownloadFailed => 0xF97316, // Orange
            Self::HealthIssue => 0xEF4444,    // Red
            Self::Test => 0xF59E0B,           // Amber
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct NotificationPayload {
    pub event: NotificationEvent,
    pub title: String,
    pub message: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub details: Option<Value>,
    pub timestamp: DateTime<Utc>,
}

impl NotificationPayload {
    pub fn new(
        event: NotificationEvent,
        title: impl Into<String>,
        message: impl Into<String>,
        details: Option<Value>,
    ) -> Self {
        Self {
            event,
            title: title.into(),
            message: message.into(),
            details,
            timestamp: Utc::now(),
        }
    }
}

/// Non-sensitive per-channel configuration stored in `config_json`.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ChannelPublicConfig {
    /// Target URL for `ntfy`, `gotify`, `webhook`, or optional API base override for `pushover`/`telegram`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
    /// Optional Discord display username override.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub username: Option<String>,
    /// Telegram chat ID (e.g. `-1001234567890`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub chat_id: Option<String>,
    /// Optional ntfy/Gotify priority (1..5 or 1..10).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub priority: Option<i32>,
}

/// Sensitive per-channel credentials stored AEAD-encrypted in `secret_config_enc`.
/// Never returned in API responses.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ChannelSecretConfig {
    /// Discord webhook URL (contains bearer token in path).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub webhook_url: Option<String>,
    /// Bearer/API/Bot/App token (ntfy, Gotify, Pushover, Telegram).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub token: Option<String>,
    /// Pushover user/group key.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub user_key: Option<String>,
    /// Optional HMAC-SHA256 signing secret for generic webhooks (`X-Marquee-Signature-256`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub signing_secret: Option<String>,
}

impl ChannelSecretConfig {
    pub fn is_empty(&self) -> bool {
        self.webhook_url.as_deref().map(str::trim).is_none_or(str::is_empty)
            && self.token.as_deref().map(str::trim).is_none_or(str::is_empty)
            && self.user_key.as_deref().map(str::trim).is_none_or(str::is_empty)
            && self
                .signing_secret
                .as_deref()
                .map(str::trim)
                .is_none_or(str::is_empty)
    }

    /// Merge incoming secret fields on top of an existing secret config.
    /// `Some("")` explicitly clears a secret field; `None` preserves the existing value.
    pub fn merge_from(&mut self, incoming: &ChannelSecretConfig) {
        if let Some(v) = incoming.webhook_url.as_deref().map(str::trim) {
            self.webhook_url = (!v.is_empty()).then(|| v.to_string());
        }
        if let Some(v) = incoming.token.as_deref().map(str::trim) {
            self.token = (!v.is_empty()).then(|| v.to_string());
        }
        if let Some(v) = incoming.user_key.as_deref().map(str::trim) {
            self.user_key = (!v.is_empty()).then(|| v.to_string());
        }
        if let Some(v) = incoming.signing_secret.as_deref().map(str::trim) {
            self.signing_secret = (!v.is_empty()).then(|| v.to_string());
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NotificationChannelView {
    pub id: String,
    pub name: String,
    pub channel_type: String,
    pub enabled: bool,
    pub allow_insecure_tls: bool,
    pub on_grab: bool,
    pub on_import: bool,
    pub on_upgrade: bool,
    pub on_rename: bool,
    pub on_delete: bool,
    pub on_download_failed: bool,
    pub on_health_issue: bool,
    pub config: ChannelPublicConfig,
    pub has_secret: bool,
    pub last_status: Option<String>,
    pub last_error: Option<String>,
    pub last_sent_at: Option<DateTime<Utc>>,
}

impl NotificationChannelView {
    pub fn from_model(m: notification_channels::Model) -> Self {
        let config: ChannelPublicConfig =
            serde_json::from_str(&m.config_json).unwrap_or_default();
        Self {
            id: m.id,
            name: m.name,
            channel_type: m.channel_type,
            enabled: m.enabled,
            allow_insecure_tls: m.allow_insecure_tls,
            on_grab: m.on_grab,
            on_import: m.on_import,
            on_upgrade: m.on_upgrade,
            on_rename: m.on_rename,
            on_delete: m.on_delete,
            on_download_failed: m.on_download_failed,
            on_health_issue: m.on_health_issue,
            config,
            has_secret: m.secret_config_enc.is_some(),
            last_status: m.last_status,
            last_error: m.last_error,
            last_sent_at: m.last_sent_at.map(|dt| dt.with_timezone(&Utc)),
        }
    }
}

/// RFC 2104 HMAC-SHA256 hex digest for signing outbound webhook payloads.
pub fn hmac_sha256_hex(secret: &[u8], data: &[u8]) -> String {
    const BLOCK_SIZE: usize = 64;
    let mut key_block = [0u8; BLOCK_SIZE];
    if secret.len() > BLOCK_SIZE {
        let hashed = Sha256::digest(secret);
        key_block[..32].copy_from_slice(&hashed);
    } else {
        key_block[..secret.len()].copy_from_slice(secret);
    }

    let mut ipad = [0x36u8; BLOCK_SIZE];
    let mut opad = [0x5cu8; BLOCK_SIZE];
    for i in 0..BLOCK_SIZE {
        ipad[i] ^= key_block[i];
        opad[i] ^= key_block[i];
    }

    let mut inner = Sha256::new();
    inner.update(ipad);
    inner.update(data);
    let inner_hash = inner.finalize();

    let mut outer = Sha256::new();
    outer.update(opad);
    outer.update(inner_hash);
    hex::encode(outer.finalize())
}

/// Dispatch a notification payload concurrently to all enabled channels subscribed to `payload.event`.
pub async fn dispatch_notification(
    db: &DatabaseConnection,
    secret_key: &SecretKey,
    http: &HttpClientFactory,
    payload: NotificationPayload,
) {
    let mut query = notification_channels::Entity::find()
        .filter(notification_channels::Column::Enabled.eq(true));

    query = match payload.event {
        NotificationEvent::Grab => query.filter(notification_channels::Column::OnGrab.eq(true)),
        NotificationEvent::Import => query.filter(notification_channels::Column::OnImport.eq(true)),
        NotificationEvent::Upgrade => {
            query.filter(notification_channels::Column::OnUpgrade.eq(true))
        }
        NotificationEvent::Rename => query.filter(notification_channels::Column::OnRename.eq(true)),
        NotificationEvent::Delete => query.filter(notification_channels::Column::OnDelete.eq(true)),
        NotificationEvent::DownloadFailed => {
            query.filter(notification_channels::Column::OnDownloadFailed.eq(true))
        }
        NotificationEvent::HealthIssue => {
            query.filter(notification_channels::Column::OnHealthIssue.eq(true))
        }
        NotificationEvent::Test => query,
    };

    let Ok(channels) = query.all(db).await else {
        return;
    };
    if channels.is_empty() {
        return;
    }

    let futures = channels.into_iter().map(|ch| {
        let payload_ref = payload.clone();
        async move {
            let Some(ct) = ChannelType::parse(&ch.channel_type) else {
                return;
            };
            let pub_cfg: ChannelPublicConfig =
                serde_json::from_str(&ch.config_json).unwrap_or_default();
            let sec_cfg_res: anyhow::Result<ChannelSecretConfig> =
                match ch.secret_config_enc.as_deref() {
                    Some(enc) => match secret_key.decrypt(enc) {
                        Ok(raw) => serde_json::from_str(&raw).map_err(|err| {
                            tracing::warn!(
                                channel_id = %ch.id,
                                channel_name = %ch.name,
                                error = %err,
                                "failed to parse decrypted notification channel secrets"
                            );
                            anyhow::anyhow!(
                                "Failed to parse stored channel credentials — re-enter credentials in Settings → Notifications"
                            )
                        }),
                        Err(err) => {
                            tracing::warn!(
                                channel_id = %ch.id,
                                channel_name = %ch.name,
                                error = %err,
                                "failed to decrypt notification channel secrets — re-enter credentials in Settings → Notifications"
                            );
                            Err(anyhow::anyhow!(
                                "Failed to decrypt stored channel credentials — re-enter credentials in Settings → Notifications"
                            ))
                        }
                    },
                    None => Ok(ChannelSecretConfig::default()),
                };

            let res = match sec_cfg_res {
                Ok(sec_cfg) => {
                    client::send_notification(
                        http,
                        ct,
                        &pub_cfg,
                        &sec_cfg,
                        ch.allow_insecure_tls,
                        &payload_ref,
                    )
                    .await
                }
                Err(err) => Err(err),
            };

            let now = Utc::now().fixed_offset();
            let mut active: notification_channels::ActiveModel = ch.clone().into();
            active.last_sent_at = Set(Some(now));
            active.updated_at = Set(now);

            match res {
                Ok(()) => {
                    active.last_status = Set(Some("ok".to_string()));
                    active.last_error = Set(None);
                }
                Err(err) => {
                    let msg: String = err.to_string().chars().take(500).collect();
                    tracing::warn!(
                        channel_id = %ch.id,
                        channel_name = %ch.name,
                        error = %msg,
                        "notification delivery failed"
                    );
                    active.last_status = Set(Some("error".to_string()));
                    active.last_error = Set(Some(msg));
                }
            }
            let _ = active.update(db).await;
        }
    });

    join_all(futures).await;
}

const HEALTH_ISSUE_COOLDOWN_HOURS: i64 = 6;

fn health_issue_cooldowns() -> &'static Mutex<HashMap<String, DateTime<Utc>>> {
    static MAP: OnceLock<Mutex<HashMap<String, DateTime<Utc>>>> = OnceLock::new();
    MAP.get_or_init(|| Mutex::new(HashMap::new()))
}

fn should_emit_health_issue(issue_key: &str, now: DateTime<Utc>) -> bool {
    let mut guard = health_issue_cooldowns()
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    if let Some(last) = guard.get(issue_key)
        && now - *last < Duration::hours(HEALTH_ISSUE_COOLDOWN_HOURS)
    {
        return false;
    }
    guard.insert(issue_key.to_string(), now);
    true
}

/// Clear a deduplication entry when the underlying subsystem recovers, so a future outage alerts immediately.
pub fn clear_health_issue(issue_key: &str) {
    let mut guard = health_issue_cooldowns()
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    guard.remove(issue_key);
}

/// Dispatch a deduplicated `HealthIssue` notification (at most once per 6 hours per `issue_key`
/// until `clear_health_issue(issue_key)` is called on recovery).
pub async fn dispatch_health_issue(
    db: &DatabaseConnection,
    secret_key: &SecretKey,
    http: &HttpClientFactory,
    issue_key: &str,
    title: impl Into<String>,
    message: impl Into<String>,
    fields: Vec<(&str, String)>,
) {
    if !should_emit_health_issue(issue_key, Utc::now()) {
        return;
    }
    let details = if fields.is_empty() {
        None
    } else {
        let mut map = serde_json::Map::new();
        for (k, v) in fields {
            map.insert(k.to_string(), Value::String(v));
        }
        Some(Value::Object(map))
    };
    let payload = NotificationPayload::new(NotificationEvent::HealthIssue, title, message, details);
    dispatch_notification(db, secret_key, http, payload).await;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hmac_sha256_matches_rfc4231_test_vector_2() {
        let key = b"Jefe";
        let data = b"what do ya want for nothing?";
        assert_eq!(
            hmac_sha256_hex(key, data),
            "5bdcc146bf60754e6a042426089575c75a003f089d2739839dec58b964ec3843"
        );
    }

    #[test]
    fn health_issue_cooldown_deduplicates_and_resets_on_clear() {
        let key = "test:health_issue_dedup";
        clear_health_issue(key);
        let t0 = Utc::now();
        assert!(should_emit_health_issue(key, t0));
        // Second call within 6h cooldown is suppressed
        assert!(!should_emit_health_issue(key, t0 + Duration::minutes(30)));
        // After cooldown expires, it emits again
        assert!(should_emit_health_issue(key, t0 + Duration::hours(7)));
        // Clearing on recovery allows immediate re-alert
        clear_health_issue(key);
        assert!(should_emit_health_issue(key, t0 + Duration::hours(7)));
        clear_health_issue(key);
    }
}

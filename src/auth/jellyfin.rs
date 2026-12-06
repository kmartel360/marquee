use anyhow::{Context, Result};
use sea_orm::DatabaseConnection;
use serde::{Deserialize, Serialize};

use crate::{
    auth::{
        permissions::{ROLE_ADMIN, ROLE_USER},
        provisioning::{ExternalIdentity, ProvisionOptions, resolve_or_provision_user},
    },
    crypto::SecretKey,
    db::{
        entities::users,
        settings_store::{get_setting, set_setting},
    },
    error::AppError,
    http_client::{HttpClientFactory, reject_cloud_metadata_url},
};

pub const SETTING_JELLYFIN_CONFIG: &str = "auth.jellyfin.config";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum MediaServerType {
    #[default]
    Jellyfin,
    Emby,
}

impl MediaServerType {
    pub fn as_provider_str(self) -> &'static str {
        match self {
            Self::Jellyfin => "jellyfin",
            Self::Emby => "emby",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct JellyfinConfig {
    #[serde(default)]
    pub enabled: bool,
    #[serde(default)]
    pub server_type: MediaServerType,
    #[serde(default)]
    pub server_url: String,
    #[serde(default = "default_role")]
    pub default_role: String,
    #[serde(default = "default_true")]
    pub auto_provision: bool,
    #[serde(default)]
    pub allow_insecure_tls: bool,
}

fn default_role() -> String {
    ROLE_USER.to_string()
}

fn default_true() -> bool {
    true
}

impl Default for JellyfinConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            server_type: MediaServerType::Jellyfin,
            server_url: String::new(),
            default_role: default_role(),
            auto_provision: true,
            allow_insecure_tls: false,
        }
    }
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase")]
pub struct PublicServerInfo {
    pub server_name: Option<String>,
    pub version: Option<String>,
    pub id: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct AuthByNameResponse {
    user: JellyfinUser,
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct JellyfinUser {
    id: String,
    name: String,
    #[serde(default)]
    policy: JellyfinUserPolicy,
}

#[derive(Default, Deserialize)]
#[serde(rename_all = "PascalCase")]
struct JellyfinUserPolicy {
    #[serde(default)]
    is_administrator: bool,
    #[serde(default)]
    is_disabled: bool,
}

pub async fn load_config(
    db: &DatabaseConnection,
    secret_key: &SecretKey,
) -> Result<JellyfinConfig> {
    match get_setting(db, secret_key, SETTING_JELLYFIN_CONFIG).await? {
        Some(raw) => serde_json::from_str(&raw).context("Invalid auth.jellyfin.config JSON"),
        None => Ok(JellyfinConfig::default()),
    }
}

pub async fn save_config(
    db: &DatabaseConnection,
    secret_key: &SecretKey,
    cfg: &JellyfinConfig,
) -> Result<()> {
    set_setting(
        db,
        secret_key,
        SETTING_JELLYFIN_CONFIG,
        &serde_json::to_string(cfg)?,
        false,
    )
    .await
}

pub async fn test_connection(
    http: &HttpClientFactory,
    server_url: &str,
    allow_insecure_tls: bool,
) -> Result<PublicServerInfo, AppError> {
    let base = server_url.trim().trim_end_matches('/');
    if base.is_empty() {
        return Err(AppError::BadRequest("Server URL is required".to_string()));
    }

    reject_cloud_metadata_url(base).map_err(|e| AppError::BadRequest(e.to_string()))?;

    let client = http
        .build(allow_insecure_tls, None)
        .map_err(AppError::Internal)?;
    let url = format!("{base}/System/Info/Public");

    let res = client
        .get(&url)
        .send()
        .await
        .map_err(|e| {
            AppError::ServiceUnavailable(format!("Cannot reach media server: {}", e.without_url()))
        })?;

    if !res.status().is_success() {
        return Err(AppError::ServiceUnavailable(format!(
            "Media server returned HTTP {}",
            res.status()
        )));
    }

    res.json::<PublicServerInfo>()
        .await
        .map_err(|e| AppError::Internal(e.into()))
}

pub async fn authenticate(
    db: &DatabaseConnection,
    http: &HttpClientFactory,
    cfg: &JellyfinConfig,
    username: &str,
    password: &str,
) -> Result<users::Model, AppError> {
    let base = cfg.server_url.trim().trim_end_matches('/');
    if base.is_empty() {
        return Err(AppError::ServiceUnavailable(
            "Jellyfin/Emby server URL is not configured".to_string(),
        ));
    }

    reject_cloud_metadata_url(base).map_err(|e| AppError::BadRequest(e.to_string()))?;

    let client = http
        .build_no_redirects(cfg.allow_insecure_tls, None)
        .map_err(AppError::Internal)?;
    let url = format!("{base}/Users/AuthenticateByName");

    let auth_header = format!(
        "MediaBrowser Client=\"Marquee\", Device=\"Web\", DeviceId=\"marquee\", Version=\"{}\"",
        env!("CARGO_PKG_VERSION")
    );

    let res = client
        .post(&url)
        .header("X-Emby-Authorization", auth_header)
        .json(&serde_json::json!({
            "Username": username,
            "Pw": password,
        }))
        .send()
        .await
        .map_err(|e| {
            AppError::ServiceUnavailable(format!("Media server login failed: {}", e.without_url()))
        })?;

    if res.status() == reqwest::StatusCode::UNAUTHORIZED
        || res.status() == reqwest::StatusCode::FORBIDDEN
    {
        return Err(AppError::Unauthorized(
            "Invalid media server username or password".to_string(),
        ));
    }

    if !res.status().is_success() {
        return Err(AppError::ServiceUnavailable(format!(
            "Media server returned HTTP {}",
            res.status()
        )));
    }

    let auth_data: AuthByNameResponse = res
        .json()
        .await
        .map_err(|e| AppError::Internal(e.into()))?;

    if auth_data.user.policy.is_disabled {
        return Err(AppError::Forbidden(
            "This media server account is disabled".to_string(),
        ));
    }

    let desired_roles = if auth_data.user.policy.is_administrator {
        vec![ROLE_ADMIN.to_string()]
    } else {
        vec![cfg.default_role.clone()]
    };

    resolve_or_provision_user(
        db,
        ExternalIdentity {
            provider: cfg.server_type.as_provider_str().to_string(),
            subject: auth_data.user.id,
            username: auth_data.user.name,
            email: None,
            email_verified: false,
            metadata: Some(serde_json::json!({
                "server_type": cfg.server_type,
                "is_administrator": auth_data.user.policy.is_administrator,
            })),
        },
        ProvisionOptions {
            auto_provision: cfg.auto_provision,
            role_source: "jellyfin_default",
            desired_role_names: desired_roles,
            default_role_name: &cfg.default_role,
        },
    )
    .await
}

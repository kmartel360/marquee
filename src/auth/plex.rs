use std::time::Duration;

use anyhow::{Context, Result};
use chrono::Utc;
use moka::future::Cache;
use sea_orm::{ActiveModelTrait, ColumnTrait, DatabaseConnection, EntityTrait, QueryFilter, Set};
use serde::{Deserialize, Serialize};
use url::form_urlencoded;
use uuid::Uuid;

use crate::{
    auth::{
        permissions::{ROLE_ADMIN, ROLE_USER},
        provisioning::{ExternalIdentity, ProvisionOptions, resolve_or_provision_user},
    },
    crypto::SecretKey,
    db::{
        entities::{user_identities, users},
        settings_store::{get_setting, set_setting},
    },
    error::AppError,
    http_client::HttpClientFactory,
};

pub const SETTING_PLEX_CONFIG: &str = "auth.plex.config";
const DEFAULT_PLEX_API_BASE: &str = "https://plex.tv";

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PlexConfig {
    #[serde(default)]
    pub enabled: bool,
    #[serde(default = "default_client_id")]
    pub client_identifier: String,
    #[serde(default)]
    pub server_machine_id: Option<String>,
    #[serde(default)]
    pub server_name: Option<String>,
    #[serde(default)]
    pub allow_shared_users: bool,
    #[serde(default = "default_role")]
    pub default_role: String,
    #[serde(default)]
    pub auto_provision: bool,
    /// Overridable API base URL (defaults to `https://plex.tv`, useful for tests).
    #[serde(default = "default_api_base")]
    pub api_base_url: String,
}

fn default_client_id() -> String {
    format!("marquee-{}", Uuid::new_v4())
}

fn default_role() -> String {
    ROLE_USER.to_string()
}

fn default_api_base() -> String {
    DEFAULT_PLEX_API_BASE.to_string()
}

impl Default for PlexConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            client_identifier: default_client_id(),
            server_machine_id: None,
            server_name: None,
            allow_shared_users: false,
            default_role: default_role(),
            auto_provision: false,
            api_base_url: default_api_base(),
        }
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct PlexPinResponse {
    pub pin_id: i64,
    pub code: String,
    pub auth_url: String,
}

#[derive(Clone)]
pub struct PlexPinStore {
    cache: Cache<i64, String>,
}

impl PlexPinStore {
    pub fn new() -> Self {
        let cache = Cache::builder()
            .max_capacity(2_000)
            .time_to_live(Duration::from_secs(600))
            .build();
        Self { cache }
    }

    pub async fn insert(&self, pin_id: i64, code: String) {
        self.cache.insert(pin_id, code).await;
    }

    pub async fn get(&self, pin_id: i64) -> Option<String> {
        self.cache.get(&pin_id).await
    }

    pub async fn take(&self, pin_id: i64) -> Option<String> {
        self.cache.remove(&pin_id).await
    }
}

impl Default for PlexPinStore {
    fn default() -> Self {
        Self::new()
    }
}

pub async fn load_config(db: &DatabaseConnection, secret_key: &SecretKey) -> Result<PlexConfig> {
    match get_setting(db, secret_key, SETTING_PLEX_CONFIG).await? {
        Some(raw) => serde_json::from_str(&raw).context("Invalid auth.plex.config JSON"),
        None => Ok(PlexConfig::default()),
    }
}

pub async fn save_config(
    db: &DatabaseConnection,
    secret_key: &SecretKey,
    cfg: &PlexConfig,
) -> Result<()> {
    set_setting(
        db,
        secret_key,
        SETTING_PLEX_CONFIG,
        &serde_json::to_string(cfg)?,
        false,
    )
    .await
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct PlexPinApiResponse {
    id: i64,
    code: String,
    auth_token: Option<String>,
}

#[derive(Deserialize)]
struct PlexUserApiResponse {
    id: i64,
    username: Option<String>,
    title: Option<String>,
    email: Option<String>,
    thumb: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct PlexResource {
    client_identifier: String,
    #[serde(default)]
    owned: bool,
}

pub async fn create_pin(
    http: &HttpClientFactory,
    pins: &PlexPinStore,
    cfg: &PlexConfig,
    forward_url: Option<&str>,
) -> Result<PlexPinResponse, AppError> {
    let base = cfg.api_base_url.trim_end_matches('/');
    crate::http_client::reject_cloud_metadata_url(base)
        .map_err(|e| AppError::BadRequest(e.to_string()))?;
    let client = http
        .build_no_redirects(false, None)
        .map_err(AppError::Internal)?;
    let url = format!("{base}/api/v2/pins?strong=true");

    let res = client
        .post(&url)
        .header("Accept", "application/json")
        .header("X-Plex-Product", "Marquee")
        .header("X-Plex-Version", env!("CARGO_PKG_VERSION"))
        .header("X-Plex-Client-Identifier", &cfg.client_identifier)
        .send()
        .await
        .map_err(|e| {
            AppError::ServiceUnavailable(format!("Failed to reach Plex API: {}", e.without_url()))
        })?;

    if !res.status().is_success() {
        return Err(AppError::ServiceUnavailable(format!(
            "Plex PIN creation failed (HTTP {})",
            res.status()
        )));
    }

    let pin: PlexPinApiResponse = res
        .json()
        .await
        .map_err(|e| AppError::Internal(e.into()))?;

    pins.insert(pin.id, pin.code.clone()).await;

    let mut qs = form_urlencoded::Serializer::new(String::new());
    qs.append_pair("clientID", &cfg.client_identifier)
        .append_pair("code", &pin.code)
        .append_pair("context[device][product]", "Marquee");
    if let Some(fwd) = forward_url {
        qs.append_pair("forwardUrl", fwd);
    }

    let auth_url = format!("https://app.plex.tv/auth#?{}", qs.finish());

    Ok(PlexPinResponse {
        pin_id: pin.id,
        code: pin.code,
        auth_url,
    })
}

pub enum PlexPollResult {
    Pending,
    Authenticated(users::Model),
}

pub struct VerifiedPlexAccount {
    pub plex_user_id: String,
    pub username: String,
    pub email: Option<String>,
    pub thumb: Option<String>,
    pub is_owner: bool,
}

pub enum PlexVerifyResult {
    Pending,
    Verified(VerifiedPlexAccount),
}

/// Polls a Plex PIN, verifies the Plex user profile, and enforces Plex Media Server
/// membership (fail-closed if `server_machine_id` is missing or empty).
pub async fn poll_and_verify_user(
    http: &HttpClientFactory,
    pins: &PlexPinStore,
    cfg: &PlexConfig,
    pin_id: i64,
    caller_code: &str,
) -> Result<PlexVerifyResult, AppError> {
    let target_machine_id = cfg
        .server_machine_id
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| {
            AppError::Forbidden(
                "Plex authentication is missing a configured Plex Server Machine ID".to_string(),
            )
        })?;

    let Some(expected_code) = pins.get(pin_id).await else {
        return Err(AppError::BadRequest(
            "Plex login PIN is unknown or expired. Please start again.".to_string(),
        ));
    };

    if caller_code.is_empty() || expected_code != caller_code {
        return Err(AppError::BadRequest(
            "Plex login PIN verification failed. Please start again.".to_string(),
        ));
    }

    let base = cfg.api_base_url.trim_end_matches('/');
    crate::http_client::reject_cloud_metadata_url(base)
        .map_err(|e| AppError::BadRequest(e.to_string()))?;
    let client = http
        .build_no_redirects(false, None)
        .map_err(AppError::Internal)?;
    let pin_url = format!("{base}/api/v2/pins/{pin_id}");

    let pin_res = client
        .get(&pin_url)
        .header("Accept", "application/json")
        .header("X-Plex-Client-Identifier", &cfg.client_identifier)
        .query(&[("code", expected_code.as_str())])
        .send()
        .await
        .map_err(|e| {
            AppError::ServiceUnavailable(format!("Failed to poll Plex PIN: {}", e.without_url()))
        })?;

    if !pin_res.status().is_success() {
        return Err(AppError::ServiceUnavailable(format!(
            "Plex PIN check failed (HTTP {})",
            pin_res.status()
        )));
    }

    let pin_data: PlexPinApiResponse = pin_res
        .json()
        .await
        .map_err(|e| AppError::Internal(e.into()))?;

    let Some(auth_token) = pin_data.auth_token.filter(|t| !t.is_empty()) else {
        return Ok(PlexVerifyResult::Pending);
    };

    // Atomic one-time consumption once authorized so concurrent polls cannot mint duplicate sessions.
    if pins.take(pin_id).await.is_none() {
        return Err(AppError::BadRequest(
            "Plex login PIN has already been consumed. Please start again.".to_string(),
        ));
    }

    // Fetch Plex user profile.
    let user_url = format!("{base}/api/v2/user");
    let user_res = client
        .get(&user_url)
        .header("Accept", "application/json")
        .header("X-Plex-Client-Identifier", &cfg.client_identifier)
        .header("X-Plex-Token", &auth_token)
        .send()
        .await
        .map_err(|e| {
            AppError::ServiceUnavailable(format!("Failed to fetch Plex user: {}", e.without_url()))
        })?;

    if !user_res.status().is_success() {
        return Err(AppError::Unauthorized(format!(
            "Plex user verification failed (HTTP {})",
            user_res.status()
        )));
    }

    let plex_user: PlexUserApiResponse = user_res
        .json()
        .await
        .map_err(|e| AppError::Internal(e.into()))?;

    // Mandatory Plex Media Server access verification (fail-closed).
    let resources_url = format!("{base}/api/v2/resources?includeHttps=1");
    let res = client
        .get(&resources_url)
        .header("Accept", "application/json")
        .header("X-Plex-Client-Identifier", &cfg.client_identifier)
        .header("X-Plex-Token", &auth_token)
        .send()
        .await
        .map_err(|e| {
            AppError::ServiceUnavailable(format!(
                "Failed to verify Plex server access: {}",
                e.without_url()
            ))
        })?;

    if !res.status().is_success() {
        return Err(AppError::Forbidden(
            "Could not verify Plex Media Server access for this account".to_string(),
        ));
    }

    let resources: Vec<PlexResource> = res
        .json()
        .await
        .map_err(|e| AppError::Internal(e.into()))?;

    let matched = resources
        .iter()
        .find(|r| r.client_identifier == target_machine_id);

    let Some(matched_server) = matched else {
        return Err(AppError::Forbidden(
            "Your Plex account does not have access to the configured Plex Media Server"
                .to_string(),
        ));
    };

    let username = plex_user
        .username
        .or(plex_user.title)
        .or_else(|| {
            plex_user
                .email
                .as_deref()
                .and_then(|e| e.split('@').next().map(str::to_string))
        })
        .unwrap_or_else(|| format!("plex_{}", plex_user.id));

    Ok(PlexVerifyResult::Verified(VerifiedPlexAccount {
        plex_user_id: plex_user.id.to_string(),
        username,
        email: plex_user.email,
        thumb: plex_user.thumb,
        is_owner: matched_server.owned,
    }))
}

pub async fn poll_and_authenticate(
    db: &DatabaseConnection,
    http: &HttpClientFactory,
    pins: &PlexPinStore,
    cfg: &PlexConfig,
    pin_id: i64,
    caller_code: &str,
) -> Result<PlexPollResult, AppError> {
    let verified = match poll_and_verify_user(http, pins, cfg, pin_id, caller_code).await? {
        PlexVerifyResult::Pending => return Ok(PlexPollResult::Pending),
        PlexVerifyResult::Verified(v) => v,
    };

    let metadata_json = serde_json::json!({
        "username": verified.username,
        "email": verified.email,
        "thumb": verified.thumb,
    });

    // 1. Explicitly linked/granted Plex accounts are always allowed to sign in (as long as they
    //    still have access to the configured Plex Media Server, verified above), without
    //    requiring `auto_provision` or `allow_shared_users` and without clobbering manual roles.
    if let Some(link) = user_identities::Entity::find()
        .filter(user_identities::Column::Provider.eq("plex"))
        .filter(user_identities::Column::ProviderSubject.eq(&verified.plex_user_id))
        .one(db)
        .await
        .map_err(|e| AppError::Internal(e.into()))?
    {
        let Some(user) = users::Entity::find_by_id(&link.user_id)
            .one(db)
            .await
            .map_err(|e| AppError::Internal(e.into()))?
        else {
            return Err(AppError::Unauthorized(
                "Linked user account not found".to_string(),
            ));
        };
        if user.disabled {
            return Err(AppError::Forbidden("User account is disabled".to_string()));
        }

        let next_meta = Some(metadata_json.to_string());
        if link.metadata != next_meta {
            let mut active: user_identities::ActiveModel = link.into();
            active.metadata = Set(next_meta);
            active.updated_at = Set(Utc::now().fixed_offset());
            let _ = active.update(db).await;
        }
        return Ok(PlexPollResult::Authenticated(user));
    }

    // 2. Unlinked Plex account: blocked by default unless admin explicitly enabled
    //    auto-provisioning (and allow_shared_users for non-owner accounts).
    if !cfg.auto_provision {
        return Err(AppError::Forbidden(
            "Your Plex account has not been granted access to this Marquee instance. Ask an administrator to grant access."
                .to_string(),
        ));
    }

    let assigned_roles = if verified.is_owner {
        vec![ROLE_ADMIN.to_string()]
    } else if cfg.allow_shared_users {
        vec![cfg.default_role.clone()]
    } else {
        return Err(AppError::Forbidden(
            "Shared Plex users are not permitted on this Marquee instance".to_string(),
        ));
    };

    let user = resolve_or_provision_user(
        db,
        ExternalIdentity {
            provider: "plex".to_string(),
            subject: verified.plex_user_id,
            username: verified.username,
            email: verified.email,
            email_verified: false,
            metadata: Some(metadata_json),
        },
        ProvisionOptions {
            auto_provision: cfg.auto_provision,
            role_source: "plex_default",
            desired_role_names: assigned_roles,
            default_role_name: &cfg.default_role,
        },
    )
    .await?;

    Ok(PlexPollResult::Authenticated(user))
}

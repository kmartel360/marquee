use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail};
use sea_orm::DatabaseConnection;
use serde::{Deserialize, Serialize};

use crate::{
    crypto::SecretKey,
    db::settings_store::{delete_setting, get_setting, set_setting},
    http_client::{HttpClientFactory, reject_cloud_metadata_url},
};

pub const SETTING_TVDB_API_KEY: &str = "metadata.tvdb.api_key";
pub const SETTING_TVDB_PIN: &str = "metadata.tvdb.pin";
pub const SETTING_TVDB_BASE_URL: &str = "metadata.tvdb.base_url";
pub const DEFAULT_TVDB_BASE: &str = "https://api4.thetvdb.com/v4";

#[derive(Debug, Clone, Serialize)]
pub struct TvdbTestOutcome {
    pub ok: bool,
    /// `"user_pin"` when authenticated with a TVDB v4 Subscriber PIN, else `"project_key"`.
    pub mode: &'static str,
    pub latency_ms: u64,
}

#[derive(Deserialize)]
struct TvdbLoginResponse {
    data: Option<TvdbLoginData>,
}

#[derive(Deserialize)]
struct TvdbLoginData {
    token: Option<String>,
}

pub async fn load_api_key(
    db: &DatabaseConnection,
    secret_key: &SecretKey,
) -> Result<Option<String>> {
    if let Some(db_key) = get_setting(db, secret_key, SETTING_TVDB_API_KEY)
        .await?
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
    {
        return Ok(Some(db_key));
    }
    if let Ok(env_key) = std::env::var("TVDB_API_KEY") {
        let trimmed = env_key.trim().to_string();
        if !trimmed.is_empty() {
            return Ok(Some(trimmed));
        }
    }
    Ok(None)
}

pub async fn load_pin(
    db: &DatabaseConnection,
    secret_key: &SecretKey,
) -> Result<Option<String>> {
    Ok(get_setting(db, secret_key, SETTING_TVDB_PIN)
        .await?
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty()))
}

pub async fn save_api_key(
    db: &DatabaseConnection,
    secret_key: &SecretKey,
    api_key: &str,
) -> Result<()> {
    let trimmed = api_key.trim();
    if trimmed.is_empty() {
        delete_setting(db, SETTING_TVDB_API_KEY).await
    } else {
        set_setting(db, secret_key, SETTING_TVDB_API_KEY, trimmed, true).await
    }
}

pub async fn save_pin(
    db: &DatabaseConnection,
    secret_key: &SecretKey,
    pin: &str,
) -> Result<()> {
    let trimmed = pin.trim();
    if trimmed.is_empty() {
        delete_setting(db, SETTING_TVDB_PIN).await
    } else {
        set_setting(db, secret_key, SETTING_TVDB_PIN, trimmed, true).await
    }
}

pub async fn load_custom_base_url(
    db: &DatabaseConnection,
    secret_key: &SecretKey,
) -> Option<String> {
    get_setting(db, secret_key, SETTING_TVDB_BASE_URL)
        .await
        .ok()
        .flatten()
        .map(|s| s.trim().trim_end_matches('/').to_string())
        .filter(|s| !s.is_empty() && !s.eq_ignore_ascii_case(DEFAULT_TVDB_BASE))
}

pub async fn load_base_url(db: &DatabaseConnection, secret_key: &SecretKey) -> String {
    load_custom_base_url(db, secret_key)
        .await
        .unwrap_or_else(|| DEFAULT_TVDB_BASE.to_string())
}

pub async fn save_base_url(
    db: &DatabaseConnection,
    secret_key: &SecretKey,
    raw_url: &str,
) -> Result<()> {
    let trimmed = raw_url.trim().trim_end_matches('/');
    if trimmed.is_empty() || trimmed.eq_ignore_ascii_case(DEFAULT_TVDB_BASE) {
        delete_setting(db, SETTING_TVDB_BASE_URL).await
    } else {
        reject_cloud_metadata_url(trimmed)?;
        set_setting(db, secret_key, SETTING_TVDB_BASE_URL, trimmed, false).await
    }
}

/// Verify TVDB v4 credentials via `POST /login` (supports both project key and user-supported PIN).
pub async fn test_connection(
    http: &HttpClientFactory,
    base_url: &str,
    api_key: &str,
    pin: Option<&str>,
) -> Result<TvdbTestOutcome> {
    let trimmed_key = api_key.trim();
    if trimmed_key.is_empty() {
        bail!("TVDB API key is required");
    }
    let clean_pin = pin.map(str::trim).filter(|s| !s.is_empty());
    let clean_base = base_url.trim().trim_end_matches('/');
    reject_cloud_metadata_url(clean_base)?;

    let client = http.default_client()?;
    let url = format!("{clean_base}/login");
    let body = match clean_pin {
        Some(p) => serde_json::json!({ "apikey": trimmed_key, "pin": p }),
        None => serde_json::json!({ "apikey": trimmed_key }),
    };

    let started = Instant::now();
    let res = client
        .post(&url)
        .timeout(Duration::from_secs(10))
        .json(&body)
        .send()
        .await
        .map_err(|e| e.without_url())
        .context("TVDB v4 login request failed")?;
    let latency_ms = started.elapsed().as_millis() as u64;

    if !res.status().is_success() {
        bail!("TVDB v4 returned HTTP {}", res.status());
    }

    let parsed: TvdbLoginResponse = res
        .json()
        .await
        .map_err(|e| e.without_url())
        .context("Invalid TVDB v4 login JSON")?;
    let has_token = parsed
        .data
        .and_then(|d| d.token)
        .is_some_and(|t| !t.trim().is_empty());
    if !has_token {
        bail!("TVDB v4 login succeeded without returning a JWT token");
    }

    Ok(TvdbTestOutcome {
        ok: true,
        mode: if clean_pin.is_some() {
            "user_pin"
        } else {
            "project_key"
        },
        latency_ms,
    })
}

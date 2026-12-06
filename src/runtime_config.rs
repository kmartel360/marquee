use std::net::IpAddr;
use std::sync::{Arc, RwLock};

use anyhow::{Result, bail};
use ipnet::IpNet;
use sea_orm::DatabaseConnection;
use url::Url;

use crate::{
    config::{Config, parse_public_url, parse_trusted_proxies},
    crypto::SecretKey,
    db::settings_store::{get_setting, set_setting},
};

pub const SETTING_PROXY_PUBLIC_URL: &str = "proxy.public_url";
pub const SETTING_PROXY_TRUSTED_PROXIES: &str = "proxy.trusted_proxies";
pub const SETTING_PROXY_FRAME_ANCESTORS: &str = "proxy.frame_ancestors";

#[derive(Debug, Clone)]
pub struct RuntimeProxyConfig {
    pub public_url: Option<Url>,
    pub public_origin: Option<String>,
    pub base_path: String,
    pub trusted_proxies: Vec<IpNet>,
    pub frame_ancestors: String,
}

impl RuntimeProxyConfig {
    pub fn from_env_config(config: &Config) -> Self {
        Self {
            public_url: config.public_url.clone(),
            public_origin: config.public_origin.clone(),
            base_path: config.base_path.clone(),
            trusted_proxies: config.trusted_proxies.clone(),
            frame_ancestors: config.frame_ancestors.clone(),
        }
    }

    pub fn is_trusted_proxy(&self, ip: IpAddr) -> bool {
        let canonical = ip.to_canonical();
        self.trusted_proxies.iter().any(|net| net.contains(&canonical))
    }

    pub fn cookie_path(&self) -> &str {
        if self.base_path.is_empty() {
            "/"
        } else {
            &self.base_path
        }
    }
}

/// Thread-safe, hot-reloadable store for reverse-proxy & security settings.
/// Reads take an uncontended `std::sync::RwLock` read lock; writes validate,
/// persist to the `settings` table, and take effect immediately without restart.
#[derive(Debug, Clone)]
pub struct ProxyConfigStore {
    inner: Arc<RwLock<RuntimeProxyConfig>>,
}

impl ProxyConfigStore {
    pub fn from_env_config(config: &Config) -> Self {
        Self {
            inner: Arc::new(RwLock::new(RuntimeProxyConfig::from_env_config(config))),
        }
    }

    /// Loads any UI-saved overrides from the `settings` table on startup,
    /// falling back to environment variables for any unset key.
    pub async fn load_overrides(
        &self,
        db: &DatabaseConnection,
        secret_key: &SecretKey,
    ) -> Result<()> {
        let saved_url = get_setting(db, secret_key, SETTING_PROXY_PUBLIC_URL).await?;
        let saved_proxies = get_setting(db, secret_key, SETTING_PROXY_TRUSTED_PROXIES).await?;
        let saved_frame = get_setting(db, secret_key, SETTING_PROXY_FRAME_ANCESTORS).await?;

        let mut guard = self.inner.write().expect("proxy config lock poisoned");

        if let Some(raw) = saved_url {
            let trimmed = raw.trim();
            if trimmed.is_empty() {
                guard.public_url = None;
                guard.public_origin = None;
                guard.base_path = String::new();
            } else if let Ok((u, orig, bp)) = parse_public_url(trimmed) {
                guard.public_url = u;
                guard.public_origin = orig;
                guard.base_path = bp;
            }
        }

        if let Some(raw) = saved_proxies {
            if raw.trim().is_empty() {
                guard.trusted_proxies = Vec::new();
            } else if let Ok(nets) = parse_trusted_proxies(&raw) {
                guard.trusted_proxies = nets;
            }
        }

        if let Some(raw) = saved_frame {
            let trimmed = raw.trim();
            if !trimmed.is_empty() && validate_frame_ancestors(trimmed).is_ok() {
                guard.frame_ancestors = trimmed.to_string();
            }
        }

        Ok(())
    }

    pub fn snapshot(&self) -> RuntimeProxyConfig {
        self.inner.read().expect("proxy config lock poisoned").clone()
    }

    pub async fn update(
        &self,
        db: &DatabaseConnection,
        secret_key: &SecretKey,
        public_url_raw: Option<&str>,
        trusted_proxies_raw: &str,
        frame_ancestors_raw: Option<&str>,
    ) -> Result<RuntimeProxyConfig> {
        let (public_url, public_origin, base_path, url_to_store) = match public_url_raw
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            Some(raw) => {
                let (u, orig, bp) = parse_public_url(raw)?;
                (u, orig, bp, raw.trim_end_matches('/').to_string())
            }
            None => (None, None, String::new(), String::new()),
        };

        let proxies_trimmed = trusted_proxies_raw.trim();
        let trusted_proxies = if proxies_trimmed.is_empty() {
            Vec::new()
        } else {
            parse_trusted_proxies(proxies_trimmed)?
        };

        let frame_ancestors = frame_ancestors_raw
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or("'none'")
            .to_string();
        validate_frame_ancestors(&frame_ancestors)?;

        // Persist to settings table first.
        set_setting(db, secret_key, SETTING_PROXY_PUBLIC_URL, &url_to_store, false).await?;
        set_setting(
            db,
            secret_key,
            SETTING_PROXY_TRUSTED_PROXIES,
            proxies_trimmed,
            false,
        )
        .await?;
        set_setting(
            db,
            secret_key,
            SETTING_PROXY_FRAME_ANCESTORS,
            &frame_ancestors,
            false,
        )
        .await?;

        let updated = RuntimeProxyConfig {
            public_url,
            public_origin,
            base_path,
            trusted_proxies,
            frame_ancestors,
        };

        *self.inner.write().expect("proxy config lock poisoned") = updated.clone();
        tracing::info!(
            public_url = ?updated.public_url.as_ref().map(|u| u.as_str()),
            trusted_proxies = updated.trusted_proxies.len(),
            "runtime proxy settings updated"
        );

        Ok(updated)
    }
}

/// Validates a CSP `frame-ancestors` directive value against header/directive injection
/// and unsafe wildcard/scheme values.
pub fn validate_frame_ancestors(value: &str) -> Result<()> {
    if value.is_empty() || value.len() > 512 {
        bail!("frame_ancestors must be between 1 and 512 characters");
    }
    if value
        .chars()
        .any(|c| !c.is_ascii() || c.is_ascii_control() || matches!(c, ';' | ',' | '"' | '\\'))
    {
        bail!("frame_ancestors contains invalid CSP characters");
    }
    let tokens: Vec<&str> = value.split_whitespace().collect();
    if tokens.is_empty() {
        bail!("frame_ancestors must not be empty");
    }
    if tokens.len() > 1 && tokens.iter().any(|t| t.eq_ignore_ascii_case("'none'")) {
        bail!("frame_ancestors cannot combine 'none' with other sources");
    }
    for token in &tokens {
        let lower = token.to_ascii_lowercase();
        if lower == "*" {
            bail!("Wildcard '*' is not permitted in frame_ancestors (disables clickjacking protection)");
        }
        if lower.starts_with("javascript:") || lower.starts_with("data:") {
            bail!("Unsafe scheme in frame_ancestors: {token}");
        }
    }
    Ok(())
}

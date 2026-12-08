use std::collections::HashMap;
use std::time::Duration;

use anyhow::{Context, Result, bail};
use axum::http::HeaderMap;
use jsonwebtoken::{DecodingKey, Validation, decode, decode_header, jwk::JwkSet};
use moka::future::Cache;
use sea_orm::DatabaseConnection;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::{
    auth::{
        permissions::ROLE_USER,
        provisioning::{
            ExternalIdentity, ProvisionOptions, map_groups_to_roles, resolve_or_provision_user,
        },
    },
    crypto::SecretKey,
    db::{
        entities::users,
        settings_store::{SETTING_FORWARD_AUTH_ENABLED, get_bool_setting, get_setting, set_setting},
    },
    error::AppError,
    http_client::HttpClientFactory,
    middleware::proxy::RequestContext,
    runtime_config::RuntimeProxyConfig,
};

pub const SETTING_FORWARD_AUTH_CONFIG: &str = "auth.forward_auth.config";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum ForwardAuthPreset {
    #[default]
    Authelia,
    Authentik,
    Pangolin,
    Tailscale,
    Cloudflare,
    Custom,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ForwardAuthConfig {
    #[serde(default)]
    pub enabled: bool,
    #[serde(default)]
    pub preset: ForwardAuthPreset,
    #[serde(default)]
    pub user_header: String,
    #[serde(default)]
    pub email_header: String,
    #[serde(default)]
    pub groups_header: String,
    #[serde(default = "default_group_delimiter")]
    pub group_delimiter: String,
    #[serde(default)]
    pub group_role_map: HashMap<String, String>,
    #[serde(default = "default_role")]
    pub default_role: String,
    #[serde(default = "default_true")]
    pub auto_provision: bool,
    /// Cloudflare Access team domain (e.g. `https://myteam.cloudflareaccess.com`)
    #[serde(default)]
    pub cf_team_domain: String,
    /// Cloudflare Access Application Audience (AUD) tag
    #[serde(default)]
    pub cf_audience_tag: String,
    /// Verify `Cf-Access-Jwt-Assertion` signature against Cloudflare JWKS
    #[serde(default = "default_true")]
    pub cf_verify_jwt: bool,
}

fn default_group_delimiter() -> String {
    ",".to_string()
}

fn default_role() -> String {
    ROLE_USER.to_string()
}

fn default_true() -> bool {
    true
}

impl Default for ForwardAuthConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            preset: ForwardAuthPreset::Authelia,
            user_header: String::new(),
            email_header: String::new(),
            groups_header: String::new(),
            group_delimiter: default_group_delimiter(),
            group_role_map: HashMap::new(),
            default_role: default_role(),
            auto_provision: true,
            cf_team_domain: String::new(),
            cf_audience_tag: String::new(),
            cf_verify_jwt: true,
        }
    }
}

impl ForwardAuthConfig {
    pub fn resolved_headers(&self) -> (&str, Option<&str>, Option<&str>) {
        match self.preset {
            ForwardAuthPreset::Authelia | ForwardAuthPreset::Pangolin => {
                ("remote-user", Some("remote-email"), Some("remote-groups"))
            }
            ForwardAuthPreset::Authentik => (
                "x-authentik-username",
                Some("x-authentik-email"),
                Some("x-authentik-groups"),
            ),
            ForwardAuthPreset::Tailscale => ("tailscale-user-login", None, None),
            ForwardAuthPreset::Cloudflare => (
                "cf-access-authenticated-user-email",
                Some("cf-access-authenticated-user-email"),
                None,
            ),
            ForwardAuthPreset::Custom => (
                self.user_header.as_str(),
                (!self.email_header.is_empty()).then_some(self.email_header.as_str()),
                (!self.groups_header.is_empty()).then_some(self.groups_header.as_str()),
            ),
        }
    }
}

#[derive(Clone)]
pub struct JwksCache {
    cache: Cache<String, JwkSet>,
    refresh_cooldown: Cache<String, ()>,
}

impl JwksCache {
    pub fn new() -> Self {
        let cache = Cache::builder()
            .max_capacity(64)
            .time_to_live(Duration::from_secs(3600))
            .build();
        let refresh_cooldown = Cache::builder()
            .max_capacity(64)
            .time_to_live(Duration::from_secs(30))
            .build();
        Self {
            cache,
            refresh_cooldown,
        }
    }

    pub async fn get_or_fetch(
        &self,
        http: &HttpClientFactory,
        jwks_url: &str,
    ) -> Result<JwkSet> {
        if let Some(jwks) = self.cache.get(jwks_url).await {
            return Ok(jwks);
        }
        self.refresh(http, jwks_url).await
    }

    pub async fn refresh(&self, http: &HttpClientFactory, jwks_url: &str) -> Result<JwkSet> {
        crate::http_client::reject_cloud_metadata_url(jwks_url)?;
        if self.refresh_cooldown.get(jwks_url).await.is_some()
            && let Some(cached) = self.cache.get(jwks_url).await
        {
            return Ok(cached);
        }
        self.refresh_cooldown
            .insert(jwks_url.to_string(), ())
            .await;

        let client = http.default_client()?;
        let res = client
            .get(jwks_url)
            .send()
            .await
            .map_err(|e| e.without_url())
            .context("Failed to fetch JWKS")?;
        if !res.status().is_success() {
            bail!("JWKS endpoint returned HTTP {}", res.status());
        }
        let jwks: JwkSet = res.json().await.context("Invalid JWKS JSON")?;
        self.cache.insert(jwks_url.to_string(), jwks.clone()).await;
        Ok(jwks)
    }
}

impl Default for JwksCache {
    fn default() -> Self {
        Self::new()
    }
}

pub async fn load_config(
    db: &DatabaseConnection,
    secret_key: &SecretKey,
) -> Result<ForwardAuthConfig> {
    let mut cfg: ForwardAuthConfig =
        match get_setting(db, secret_key, SETTING_FORWARD_AUTH_CONFIG).await? {
            Some(raw) => serde_json::from_str(&raw).context("Invalid auth.forward_auth.config")?,
            None => ForwardAuthConfig::default(),
        };
    let enabled_flag =
        get_bool_setting(db, secret_key, SETTING_FORWARD_AUTH_ENABLED, cfg.enabled).await?;
    cfg.enabled = cfg.enabled && enabled_flag;
    Ok(cfg)
}

pub async fn save_config(
    db: &DatabaseConnection,
    secret_key: &SecretKey,
    proxy_config: &RuntimeProxyConfig,
    cfg: &ForwardAuthConfig,
) -> Result<(), AppError> {
    // Hard guardrail from SPEC.md: cannot be enabled unless TRUSTED_PROXIES is configured.
    if cfg.enabled && proxy_config.trusted_proxies.is_empty() {
        return Err(AppError::BadRequest(
            "Forward-Auth cannot be enabled unless Trusted Proxies are explicitly configured"
                .to_string(),
        ));
    }

    set_setting(
        db,
        secret_key,
        SETTING_FORWARD_AUTH_CONFIG,
        &serde_json::to_string(cfg).map_err(|e| AppError::Internal(e.into()))?,
        false,
    )
    .await
    .map_err(AppError::Internal)?;

    set_setting(
        db,
        secret_key,
        SETTING_FORWARD_AUTH_ENABLED,
        if cfg.enabled { "true" } else { "false" },
        false,
    )
    .await
    .map_err(AppError::Internal)?;

    Ok(())
}

/// Attempts to authenticate a request via Trusted Header / Forward-Auth.
/// Returns `Ok(None)` when Forward-Auth is disabled, peer is untrusted, or no header is present.
pub async fn try_authenticate(
    db: &DatabaseConnection,
    secret_key: &SecretKey,
    proxy_config: &RuntimeProxyConfig,
    http: &HttpClientFactory,
    jwks_cache: &JwksCache,
    ctx: &RequestContext,
    headers: &HeaderMap,
) -> Result<Option<users::Model>, AppError> {
    // Hard guardrail: NEVER trust forward-auth headers unless TRUSTED_PROXIES is configured
    // AND the current TCP peer IP matched it.
    if proxy_config.trusted_proxies.is_empty() || !ctx.is_trusted_proxy {
        return Ok(None);
    }

    let cfg = load_config(db, secret_key)
        .await
        .map_err(AppError::Internal)?;
    if !cfg.enabled {
        return Ok(None);
    }

    let (user_hdr, email_hdr, groups_hdr) = cfg.resolved_headers();
    if user_hdr.is_empty() {
        return Ok(None);
    }

    // Cloudflare Access JWT verification path.
    if cfg.preset == ForwardAuthPreset::Cloudflare && cfg.cf_verify_jwt {
        let Some(jwt) = single_header_value(headers, "cf-access-jwt-assertion")? else {
            return Ok(None);
        };
        let verified_email = verify_cloudflare_jwt(http, jwks_cache, &cfg, &jwt)
            .await
            .map_err(|e| {
                tracing::warn!(error = ?e, "Cloudflare Access JWT verification failed");
                AppError::Unauthorized("Invalid Cloudflare Access JWT".to_string())
            })?;

        let cf_groups: Vec<String> = groups_hdr
            .and_then(|h| header_value(headers, h))
            .map(|raw| {
                let delim = if cfg.group_delimiter.is_empty() {
                    ","
                } else {
                    cfg.group_delimiter.as_str()
                };
                raw.split(delim)
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(str::to_string)
                    .collect()
            })
            .unwrap_or_default();
        let desired_roles = map_groups_to_roles(&cf_groups, &cfg.group_role_map);

        let username = verified_email
            .split('@')
            .next()
            .unwrap_or(&verified_email)
            .to_string();

        let user = resolve_or_provision_user(
            db,
            ExternalIdentity {
                provider: "forward_auth".to_string(),
                subject: format!("cloudflare:{verified_email}"),
                username,
                email: Some(verified_email),
                email_verified: true,
                metadata: Some(serde_json::json!({
                    "preset": "cloudflare",
                    "jwt_verified": true,
                    "groups": cf_groups
                })),
            },
            ProvisionOptions {
                auto_provision: cfg.auto_provision,
                role_source: "forward_auth_group",
                desired_role_names: desired_roles,
                default_role_name: &cfg.default_role,
            },
        )
        .await?;
        return Ok(Some(user));
    }

    let Some(raw_user) = single_header_value(headers, user_hdr)? else {
        return Ok(None);
    };

    let email = match email_hdr {
        Some(h) => single_header_value(headers, h)?,
        None => None,
    }
    .or_else(|| {
        if raw_user.contains('@') {
            Some(raw_user.clone())
        } else {
            None
        }
    });

    let groups: Vec<String> = groups_hdr
        .and_then(|h| header_value(headers, h))
        .map(|raw| {
            let delim = if cfg.group_delimiter.is_empty() {
                if cfg.preset == ForwardAuthPreset::Authentik {
                    "|"
                } else {
                    ","
                }
            } else if cfg.preset == ForwardAuthPreset::Authentik
                && cfg.group_delimiter == ","
                && raw.contains('|')
                && !raw.contains(',')
            {
                "|"
            } else {
                cfg.group_delimiter.as_str()
            };
            raw.split(delim)
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_default();

    let desired_roles = map_groups_to_roles(&groups, &cfg.group_role_map);
    let username = if raw_user.contains('@') {
        raw_user.split('@').next().unwrap_or(&raw_user).to_string()
    } else {
        raw_user.clone()
    };

    let user = resolve_or_provision_user(
        db,
        ExternalIdentity {
            provider: "forward_auth".to_string(),
            subject: format!("{:?}:{}", cfg.preset, raw_user).to_lowercase(),
            username,
            email,
            // Forward-auth proxies assert verified identity when peer is in TRUSTED_PROXIES.
            email_verified: true,
            metadata: Some(serde_json::json!({ "preset": cfg.preset, "groups": groups })),
        },
        ProvisionOptions {
            auto_provision: cfg.auto_provision,
            role_source: "forward_auth_group",
            desired_role_names: desired_roles,
            default_role_name: &cfg.default_role,
        },
    )
    .await?;

    Ok(Some(user))
}

async fn verify_cloudflare_jwt(
    http: &HttpClientFactory,
    jwks_cache: &JwksCache,
    cfg: &ForwardAuthConfig,
    token: &str,
) -> Result<String> {
    let team_domain = cfg.cf_team_domain.trim().trim_end_matches('/');
    if team_domain.is_empty() {
        bail!("Cloudflare Access team domain is not configured");
    }
    let expected_issuer = if team_domain.starts_with("http://") || team_domain.starts_with("https://") {
        team_domain.to_string()
    } else {
        format!("https://{team_domain}")
    };
    let jwks_url = format!("{expected_issuer}/cdn-cgi/access/certs");

    let audience = cfg.cf_audience_tag.trim();
    if audience.is_empty() {
        bail!("Cloudflare Access Application Audience (AUD) tag is required when JWT verification is enabled");
    }

    let mut jwks = jwks_cache.get_or_fetch(http, &jwks_url).await?;
    let header = decode_header(token).context("Malformed Cloudflare JWT header")?;
    let jwk = match header.kid.as_deref() {
        Some(kid) => match jwks.find(kid) {
            Some(found) => found.clone(),
            None => {
                // Key may have rotated; refresh JWKS once before rejecting.
                jwks = jwks_cache.refresh(http, &jwks_url).await?;
                jwks.find(kid)
                    .with_context(|| format!("No Cloudflare JWK matching kid '{kid}'"))?
                    .clone()
            }
        },
        None => jwks
            .keys
            .first()
            .context("Cloudflare JWKS returned no keys")?
            .clone(),
    };

    // Pin validation algorithm to the JWK's declared algorithm when present to prevent
    // JWT algorithm confusion attacks.
    let alg = match jwk.common.key_algorithm {
        Some(key_alg) => {
            let expected = key_alg.to_string();
            let actual = format!("{:?}", header.alg);
            if !expected.eq_ignore_ascii_case(&actual) {
                bail!("Cloudflare JWT algorithm '{actual}' does not match JWK algorithm '{expected}'");
            }
            header.alg
        }
        None => jsonwebtoken::Algorithm::RS256,
    };

    let key = DecodingKey::from_jwk(&jwk).context("Invalid Cloudflare JWK")?;
    let mut validation = Validation::new(alg);
    validation.validate_exp = true;
    validation.set_audience(&[audience]);
    validation.set_issuer(&[expected_issuer.as_str()]);

    let data = decode::<Value>(token, &key, &validation)
        .context("Cloudflare Access JWT signature/claims validation failed")?;

    let email = data
        .claims
        .get("email")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .context("Cloudflare Access JWT missing 'email' claim")?;

    Ok(email.to_lowercase())
}

fn single_header_value(headers: &HeaderMap, name: &str) -> Result<Option<String>, AppError> {
    let mut values = headers
        .get_all(name)
        .iter()
        .filter_map(|v| v.to_str().ok())
        .map(str::trim)
        .filter(|s| !s.is_empty());
    let first = values.next().map(str::to_string);
    if values.next().is_some() {
        return Err(AppError::BadRequest(format!(
            "Duplicate identity header '{name}' is not allowed"
        )));
    }
    Ok(first)
}

fn header_value(headers: &HeaderMap, name: &str) -> Option<String> {
    headers
        .get(name)
        .and_then(|v| v.to_str().ok())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
}

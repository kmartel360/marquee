use std::collections::HashMap;
use std::time::Duration;

use anyhow::{Context, Result, bail};
use base64::{Engine as _, engine::general_purpose::URL_SAFE_NO_PAD};
use jsonwebtoken::{
    DecodingKey, Validation, decode, decode_header,
    jwk::JwkSet,
};
use moka::future::Cache;
use sea_orm::DatabaseConnection;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};
use url::Url;

use crate::{
    auth::{
        permissions::ROLE_USER,
        provisioning::{
            ExternalIdentity, ProvisionOptions, map_groups_to_roles, resolve_or_provision_user,
        },
    },
    crypto::{SecretKey, generate_opaque_token},
    db::{
        entities::users,
        settings_store::{SETTING_OIDC_ENABLED, get_bool_setting, get_setting, set_setting},
    },
    error::AppError,
    http_client::{HttpClientFactory, reject_cloud_metadata_url},
};

pub const SETTING_OIDC_CONFIG: &str = "auth.oidc.config";
pub const SETTING_OIDC_CLIENT_SECRET: &str = "auth.oidc.client_secret";

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OidcConfig {
    #[serde(default)]
    pub enabled: bool,
    #[serde(default)]
    pub issuer_url: String,
    #[serde(default)]
    pub client_id: String,
    #[serde(default = "default_scopes")]
    pub scopes: String,
    #[serde(default = "default_button_label")]
    pub button_label: String,
    #[serde(default = "default_group_claim")]
    pub group_claim: String,
    #[serde(default)]
    pub group_role_map: HashMap<String, String>,
    #[serde(default = "default_role")]
    pub default_role: String,
    #[serde(default = "default_true")]
    pub auto_provision: bool,
    #[serde(default)]
    pub allow_insecure_tls: bool,
}

fn default_scopes() -> String {
    "openid profile email groups".to_string()
}

fn default_button_label() -> String {
    "Sign in with SSO".to_string()
}

fn default_group_claim() -> String {
    "groups".to_string()
}

fn default_role() -> String {
    ROLE_USER.to_string()
}

fn default_true() -> bool {
    true
}

impl Default for OidcConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            issuer_url: String::new(),
            client_id: String::new(),
            scopes: default_scopes(),
            button_label: default_button_label(),
            group_claim: default_group_claim(),
            group_role_map: HashMap::new(),
            default_role: default_role(),
            auto_provision: true,
            allow_insecure_tls: false,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OidcDiscoveryDoc {
    pub issuer: String,
    pub authorization_endpoint: String,
    pub token_endpoint: String,
    pub jwks_uri: String,
    pub userinfo_endpoint: Option<String>,
    #[serde(default)]
    pub scopes_supported: Vec<String>,
}

#[derive(Debug, Clone)]
pub struct PendingOidcFlow {
    pub pkce_verifier: String,
    pub nonce: String,
    pub redirect_uri: String,
}

#[derive(Clone)]
pub struct OidcFlowStore {
    cache: Cache<String, PendingOidcFlow>,
}

impl OidcFlowStore {
    pub fn new() -> Self {
        let cache = Cache::builder()
            .max_capacity(2_000)
            .time_to_live(Duration::from_secs(600))
            .build();
        Self { cache }
    }

    pub async fn insert(&self, state: String, flow: PendingOidcFlow) {
        self.cache.insert(state, flow).await;
    }

    pub async fn take(&self, state: &str) -> Option<PendingOidcFlow> {
        self.cache.remove(state).await
    }
}

impl Default for OidcFlowStore {
    fn default() -> Self {
        Self::new()
    }
}

pub async fn load_config(
    db: &DatabaseConnection,
    secret_key: &SecretKey,
) -> Result<(OidcConfig, Option<String>)> {
    let mut cfg: OidcConfig = match get_setting(db, secret_key, SETTING_OIDC_CONFIG).await? {
        Some(raw) => serde_json::from_str(&raw).context("Invalid auth.oidc.config JSON")?,
        None => OidcConfig::default(),
    };
    // Respect CLI `reset-auth` override stored in SETTING_OIDC_ENABLED.
    let enabled_flag = get_bool_setting(db, secret_key, SETTING_OIDC_ENABLED, cfg.enabled).await?;
    cfg.enabled = cfg.enabled && enabled_flag;

    let client_secret = get_setting(db, secret_key, SETTING_OIDC_CLIENT_SECRET)
        .await?
        .filter(|s| !s.is_empty());

    Ok((cfg, client_secret))
}

pub async fn save_config(
    db: &DatabaseConnection,
    secret_key: &SecretKey,
    cfg: &OidcConfig,
    client_secret: Option<&str>,
) -> Result<()> {
    set_setting(
        db,
        secret_key,
        SETTING_OIDC_CONFIG,
        &serde_json::to_string(cfg)?,
        false,
    )
    .await?;
    set_setting(
        db,
        secret_key,
        SETTING_OIDC_ENABLED,
        if cfg.enabled { "true" } else { "false" },
        false,
    )
    .await?;
    if let Some(secret) = client_secret {
        let trimmed = secret.trim();
        if trimmed.is_empty() {
            use sea_orm::EntityTrait;
            let _ = crate::db::entities::settings::Entity::delete_by_id(SETTING_OIDC_CLIENT_SECRET)
                .exec(db)
                .await?;
        } else {
            set_setting(db, secret_key, SETTING_OIDC_CLIENT_SECRET, trimmed, true).await?;
        }
    }
    Ok(())
}

pub async fn discover(
    http: &HttpClientFactory,
    issuer_url: &str,
    allow_insecure_tls: bool,
) -> Result<OidcDiscoveryDoc> {
    let trimmed = issuer_url.trim().trim_end_matches('/');
    let (expected_issuer, url) = if let Some(prefix) =
        trimmed.strip_suffix("/.well-known/openid-configuration")
    {
        (prefix.trim_end_matches('/'), trimmed.to_string())
    } else {
        (trimmed, format!("{trimmed}/.well-known/openid-configuration"))
    };

    reject_cloud_metadata_url(&url).context("Invalid OIDC discovery URL")?;

    let client = http.build(allow_insecure_tls, None)?;
    let res = client
        .get(&url)
        .send()
        .await
        .map_err(|e| anyhow::anyhow!("Failed to reach OIDC discovery URL: {}", e.without_url()))?;

    if !res.status().is_success() {
        bail!("OIDC discovery returned HTTP {}", res.status());
    }

    let doc: OidcDiscoveryDoc = res
        .json()
        .await
        .context("Invalid OIDC discovery JSON response")?;

    // OIDC Discovery 1.0 §4.3: returned issuer MUST match the configured issuer URL.
    if doc.issuer.trim().trim_end_matches('/') != expected_issuer {
        bail!(
            "OIDC discovery issuer '{}' does not match configured issuer '{expected_issuer}'",
            doc.issuer
        );
    }

    // Validate all discovered endpoints against SSRF/non-HTTP(S) schemes.
    reject_cloud_metadata_url(&doc.authorization_endpoint)
        .context("Invalid authorization_endpoint in OIDC discovery")?;
    reject_cloud_metadata_url(&doc.token_endpoint)
        .context("Invalid token_endpoint in OIDC discovery")?;
    reject_cloud_metadata_url(&doc.jwks_uri)
        .context("Invalid jwks_uri in OIDC discovery")?;
    if let Some(userinfo) = doc.userinfo_endpoint.as_deref() {
        reject_cloud_metadata_url(userinfo)
            .context("Invalid userinfo_endpoint in OIDC discovery")?;
    }

    Ok(doc)
}

pub async fn build_authorization_url(
    http: &HttpClientFactory,
    flows: &OidcFlowStore,
    cfg: &OidcConfig,
    redirect_uri: &str,
) -> Result<(String, String)> {
    let doc = discover(http, &cfg.issuer_url, cfg.allow_insecure_tls).await?;

    let state = generate_opaque_token();
    let nonce = generate_opaque_token();
    let pkce_verifier = generate_opaque_token();
    let pkce_challenge = pkce_s256_challenge(&pkce_verifier);

    flows
        .insert(
            state.clone(),
            PendingOidcFlow {
                pkce_verifier,
                nonce: nonce.clone(),
                redirect_uri: redirect_uri.to_string(),
            },
        )
        .await;

    let mut auth_url = Url::parse(&doc.authorization_endpoint)
        .context("Invalid authorization_endpoint in OIDC discovery")?;
    auth_url
        .query_pairs_mut()
        .append_pair("response_type", "code")
        .append_pair("client_id", &cfg.client_id)
        .append_pair("redirect_uri", redirect_uri)
        .append_pair("scope", &cfg.scopes)
        .append_pair("state", &state)
        .append_pair("nonce", &nonce)
        .append_pair("code_challenge", &pkce_challenge)
        .append_pair("code_challenge_method", "S256");

    Ok((auth_url.to_string(), state))
}

#[derive(Deserialize)]
struct TokenResponse {
    access_token: Option<String>,
    id_token: Option<String>,
}

pub async fn complete_callback(
    db: &DatabaseConnection,
    http: &HttpClientFactory,
    flows: &OidcFlowStore,
    cfg: &OidcConfig,
    client_secret: Option<&str>,
    code: &str,
    state: &str,
) -> Result<users::Model, AppError> {
    let Some(flow) = flows.take(state).await else {
        return Err(AppError::BadRequest(
            "OIDC login state is missing or expired. Please try signing in again.".to_string(),
        ));
    };

    let doc = discover(http, &cfg.issuer_url, cfg.allow_insecure_tls)
        .await
        .map_err(|e| AppError::ServiceUnavailable(format!("OIDC discovery failed: {e}")))?;

    let token_client = http
        .build_no_redirects(cfg.allow_insecure_tls, None)
        .map_err(AppError::Internal)?;
    let client = http
        .build(cfg.allow_insecure_tls, None)
        .map_err(AppError::Internal)?;

    let mut form = vec![
        ("grant_type", "authorization_code"),
        ("code", code),
        ("redirect_uri", flow.redirect_uri.as_str()),
        ("client_id", cfg.client_id.as_str()),
        ("code_verifier", flow.pkce_verifier.as_str()),
    ];
    if let Some(secret) = client_secret {
        form.push(("client_secret", secret));
    }

    let token_res = token_client
        .post(&doc.token_endpoint)
        .form(&form)
        .send()
        .await
        .map_err(|e| {
            AppError::ServiceUnavailable(format!("OIDC token request failed: {}", e.without_url()))
        })?;

    if !token_res.status().is_success() {
        let status = token_res.status();
        let body = token_res.text().await.unwrap_or_default();
        tracing::warn!(%status, %body, "OIDC token endpoint returned error");
        return Err(AppError::Unauthorized(format!(
            "OIDC token exchange failed (HTTP {status})"
        )));
    }

    let token_data: TokenResponse = token_res
        .json()
        .await
        .map_err(|e| AppError::Internal(e.into()))?;

    let id_token = token_data
        .id_token
        .ok_or_else(|| AppError::Unauthorized("OIDC provider did not return an id_token".to_string()))?;

    // Fetch JWKS and verify ID token signature, iss, aud, exp, and nonce.
    let jwks_res = client
        .get(&doc.jwks_uri)
        .send()
        .await
        .map_err(|e| {
            AppError::ServiceUnavailable(format!("Failed to fetch OIDC JWKS: {}", e.without_url()))
        })?;
    if !jwks_res.status().is_success() {
        return Err(AppError::ServiceUnavailable(format!(
            "OIDC JWKS endpoint returned HTTP {}",
            jwks_res.status()
        )));
    }
    let jwks: JwkSet = jwks_res
        .json()
        .await
        .map_err(|e| AppError::Internal(e.into()))?;

    let claims = verify_id_token(&id_token, &jwks, &doc.issuer, &cfg.client_id, &flow.nonce)
        .map_err(|e| AppError::Unauthorized(format!("ID token verification failed: {e}")))?;

    // Optionally enrich claims from userinfo_endpoint if email or groups are missing.
    let mut merged_claims = claims;
    if let (Some(access_token), Some(userinfo_url)) =
        (token_data.access_token.as_deref(), doc.userinfo_endpoint.as_deref())
    {
        let missing_groups = merged_claims.get(&cfg.group_claim).is_none();
        let missing_email = merged_claims.get("email").is_none();
        if (missing_groups || missing_email)
            && let Ok(res) = token_client
                .get(userinfo_url)
                .bearer_auth(access_token)
                .send()
                .await
            && res.status().is_success()
            && let Ok(Value::Object(map)) = res.json::<Value>().await
        {
            // OIDC Core §5.3.4: UserInfo `sub` MUST match the ID token `sub`.
            let id_sub = merged_claims.get("sub").and_then(Value::as_str);
            let ui_sub = map.get("sub").and_then(Value::as_str);
            if id_sub.is_some() && ui_sub == id_sub {
                if let Some(obj) = merged_claims.as_object_mut() {
                    for (k, v) in map {
                        obj.entry(k).or_insert(v);
                    }
                }
            } else {
                tracing::warn!("ignoring OIDC UserInfo response with mismatched or missing 'sub'");
            }
        }
    }

    let subject = merged_claims
        .get("sub")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| AppError::Unauthorized("OIDC ID token missing 'sub' claim".to_string()))?
        .to_string();

    let email = merged_claims
        .get("email")
        .and_then(Value::as_str)
        .map(str::to_string);

    let email_verified = merged_claims
        .get("email_verified")
        .and_then(Value::as_bool)
        .unwrap_or(false);

    let username = merged_claims
        .get("preferred_username")
        .and_then(Value::as_str)
        .or_else(|| merged_claims.get("nickname").and_then(Value::as_str))
        .or_else(|| merged_claims.get("name").and_then(Value::as_str))
        .or_else(|| email.as_deref().and_then(|e| e.split('@').next()))
        .unwrap_or(&subject)
        .to_string();

    let groups = extract_groups(&merged_claims, &cfg.group_claim);
    let desired_roles = map_groups_to_roles(&groups, &cfg.group_role_map);

    resolve_or_provision_user(
        db,
        ExternalIdentity {
            provider: "oidc".to_string(),
            subject,
            username,
            email,
            email_verified,
            metadata: Some(serde_json::json!({ "groups": groups, "issuer": doc.issuer })),
        },
        ProvisionOptions {
            auto_provision: cfg.auto_provision,
            role_source: "oidc_group",
            desired_role_names: desired_roles,
            default_role_name: &cfg.default_role,
        },
    )
    .await
}

fn verify_id_token(
    id_token: &str,
    jwks: &JwkSet,
    expected_issuer: &str,
    expected_audience: &str,
    expected_nonce: &str,
) -> Result<Value> {
    let header = decode_header(id_token).context("Malformed JWT header")?;
    let jwk = match header.kid.as_deref() {
        Some(kid) => jwks
            .find(kid)
            .with_context(|| format!("No matching JWK found for kid '{kid}'"))?,
        None => jwks
            .keys
            .first()
            .context("OIDC JWKS contains no keys")?,
    };

    // Pin validation algorithm to the JWK's declared algorithm when present to prevent
    // JWT algorithm confusion attacks; when the JWK omits `alg`, only allow asymmetric
    // OIDC signing algorithms (never symmetric HS*).
    let alg = match jwk.common.key_algorithm {
        Some(key_alg) => {
            let expected = key_alg.to_string();
            let actual = format!("{:?}", header.alg);
            if !expected.eq_ignore_ascii_case(&actual) {
                bail!("OIDC JWT algorithm '{actual}' does not match JWK algorithm '{expected}'");
            }
            header.alg
        }
        None => match header.alg {
            jsonwebtoken::Algorithm::RS256
            | jsonwebtoken::Algorithm::RS384
            | jsonwebtoken::Algorithm::RS512
            | jsonwebtoken::Algorithm::PS256
            | jsonwebtoken::Algorithm::PS384
            | jsonwebtoken::Algorithm::PS512
            | jsonwebtoken::Algorithm::ES256
            | jsonwebtoken::Algorithm::ES384
            | jsonwebtoken::Algorithm::EdDSA => header.alg,
            other => bail!("Unsupported OIDC JWT signing algorithm without JWK alg: {other:?}"),
        },
    };

    let decoding_key = DecodingKey::from_jwk(jwk).context("Failed to construct JWK decoding key")?;
    let mut validation = Validation::new(alg);
    validation.set_issuer(&[expected_issuer]);
    validation.set_audience(&[expected_audience]);
    validation.validate_exp = true;

    let token_data = decode::<Value>(id_token, &decoding_key, &validation)
        .context("JWT signature or claims validation failed")?;

    // OIDC Core §3.1.3.7: If `aud` contains multiple audiences, `azp` MUST be present and match `client_id`.
    if let Some(Value::Array(auds)) = token_data.claims.get("aud")
        && auds.len() > 1
    {
        let azp = token_data
            .claims
            .get("azp")
            .and_then(Value::as_str)
            .unwrap_or("");
        if azp != expected_audience {
            bail!("OIDC ID token with multiple audiences must have matching 'azp' claim");
        }
    }

    let Some(token_nonce) = token_data
        .claims
        .get("nonce")
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
    else {
        bail!("OIDC ID token missing 'nonce' claim");
    };
    if token_nonce != expected_nonce {
        bail!("OIDC nonce mismatch");
    }

    Ok(token_data.claims)
}

fn extract_groups(claims: &Value, claim_name: &str) -> Vec<String> {
    let Some(val) = claims.get(claim_name) else {
        return Vec::new();
    };
    match val {
        Value::Array(arr) => arr
            .iter()
            .filter_map(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string)
            .collect(),
        Value::String(s) => s
            .split([',', ' '])
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string)
            .collect(),
        _ => Vec::new(),
    }
}

pub fn pkce_s256_challenge(verifier: &str) -> String {
    let mut hasher = Sha256::new();
    hasher.update(verifier.as_bytes());
    URL_SAFE_NO_PAD.encode(hasher.finalize())
}

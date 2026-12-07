use std::{collections::HashMap, time::Duration};

use moka::future::Cache;
use sea_orm::DatabaseConnection;
use serde::{Deserialize, Serialize};
use url::form_urlencoded;
use uuid::Uuid;

use crate::{
    auth::plex::{PlexPinResponse, load_config as load_plex_auth_config},
    crypto::SecretKey,
    error::AppError,
    http_client::HttpClientFactory,
};

#[derive(Clone)]
struct PendingPlexPin {
    user_id: String,
    code: String,
    client_identifier: String,
    api_base_url: String,
}

#[derive(Clone)]
struct DiscoveredPlexSession {
    user_id: String,
    account_auth_token: String,
    /// Map of `machine_id` -> server-specific `access_token` (or account token fallback).
    server_tokens: HashMap<String, String>,
}

/// Short-lived in-memory store for admin Plex PIN OAuth + server discovery.
/// Keeps Plex access tokens on the server side so the browser only handles opaque discovery tokens.
#[derive(Clone)]
pub struct PlexDiscoveryStore {
    pins: Cache<i64, PendingPlexPin>,
    sessions: Cache<String, DiscoveredPlexSession>,
}

impl PlexDiscoveryStore {
    pub fn new() -> Self {
        let pins = Cache::builder()
            .max_capacity(500)
            .time_to_live(Duration::from_secs(600))
            .build();
        let sessions = Cache::builder()
            .max_capacity(500)
            .time_to_live(Duration::from_secs(900))
            .build();
        Self { pins, sessions }
    }

    pub async fn resolve_token(
        &self,
        user_id: &str,
        discovery_token: &str,
        machine_id: Option<&str>,
    ) -> Option<String> {
        let session = self.sessions.get(discovery_token).await?;
        if session.user_id != user_id {
            return None;
        }
        if let Some(mid) = machine_id.map(str::trim).filter(|s| !s.is_empty())
            && let Some(server_tok) = session.server_tokens.get(mid)
        {
            return Some(server_tok.clone());
        }
        Some(session.account_auth_token)
    }
}

impl Default for PlexDiscoveryStore {
    fn default() -> Self {
        Self::new()
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DiscoveredPlexConnection {
    pub uri: String,
    pub local: bool,
    pub relay: bool,
    pub protocol: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DiscoveredPlexServer {
    pub name: String,
    pub machine_id: String,
    pub product_version: String,
    pub owned: bool,
    pub connections: Vec<DiscoveredPlexConnection>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "status", rename_all = "lowercase")]
pub enum PlexDiscoveryPollResponse {
    Pending,
    Authenticated {
        discovery_token: String,
        servers: Vec<DiscoveredPlexServer>,
    },
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct PlexPinApiResponse {
    id: i64,
    code: String,
    auth_token: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct PlexResourceConnectionApi {
    uri: String,
    #[serde(default)]
    local: bool,
    #[serde(default)]
    relay: bool,
    #[serde(default)]
    protocol: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct PlexResourceApi {
    name: String,
    client_identifier: String,
    #[serde(default)]
    provides: String,
    #[serde(default)]
    product_version: String,
    #[serde(default)]
    owned: bool,
    #[serde(default)]
    access_token: Option<String>,
    #[serde(default)]
    connections: Vec<PlexResourceConnectionApi>,
}

/// Start a Plex PIN OAuth flow for discovering and connecting a Plex Media Server.
/// Works independently of whether Plex user login auth is enabled.
pub async fn create_discovery_pin(
    db: &DatabaseConnection,
    secret_key: &SecretKey,
    http: &HttpClientFactory,
    store: &PlexDiscoveryStore,
    user_id: &str,
) -> Result<PlexPinResponse, AppError> {
    let cfg = load_plex_auth_config(db, secret_key)
        .await
        .map_err(AppError::Internal)?;

    let client = http.build_no_redirects(false, None).map_err(AppError::Internal)?;
    let base = cfg.api_base_url.trim_end_matches('/').to_string();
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

    store
        .pins
        .insert(
            pin.id,
            PendingPlexPin {
                user_id: user_id.to_string(),
                code: pin.code.clone(),
                client_identifier: cfg.client_identifier.clone(),
                api_base_url: base,
            },
        )
        .await;

    let mut qs = form_urlencoded::Serializer::new(String::new());
    qs.append_pair("clientID", &cfg.client_identifier)
        .append_pair("code", &pin.code)
        .append_pair("context[device][product]", "Marquee");

    let auth_url = format!("https://app.plex.tv/auth#?{}", qs.finish());

    Ok(PlexPinResponse {
        pin_id: pin.id,
        code: pin.code,
        auth_url,
    })
}

/// Poll a previously created discovery PIN and, once authorized, fetch the user's Plex Media Servers.
pub async fn poll_discovery_pin(
    http: &HttpClientFactory,
    store: &PlexDiscoveryStore,
    user_id: &str,
    pin_id: i64,
) -> Result<PlexDiscoveryPollResponse, AppError> {
    let Some(pending) = store.pins.get(&pin_id).await else {
        return Err(AppError::BadRequest(
            "Plex sign-in PIN is unknown or expired. Please start again.".to_string(),
        ));
    };

    if pending.user_id != user_id {
        return Err(AppError::Forbidden(
            "Plex sign-in PIN belongs to another user".to_string(),
        ));
    }

    let client = http.build_no_redirects(false, None).map_err(AppError::Internal)?;
    let pin_url = format!("{}/api/v2/pins/{pin_id}", pending.api_base_url);

    let pin_res = client
        .get(&pin_url)
        .header("Accept", "application/json")
        .header("X-Plex-Client-Identifier", &pending.client_identifier)
        .query(&[("code", pending.code.as_str())])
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

    let Some(auth_token) = pin_data.auth_token.filter(|t| !t.trim().is_empty()) else {
        return Ok(PlexDiscoveryPollResponse::Pending);
    };

    let resources_url = format!(
        "{}/api/v2/resources?includeHttps=1&includeRelay=1",
        pending.api_base_url
    );
    let res = client
        .get(&resources_url)
        .header("Accept", "application/json")
        .header("X-Plex-Token", &auth_token)
        .header("X-Plex-Client-Identifier", &pending.client_identifier)
        .send()
        .await
        .map_err(|e| {
            AppError::ServiceUnavailable(format!(
                "Failed to discover Plex servers: {}",
                e.without_url()
            ))
        })?;

    if !res.status().is_success() {
        return Err(AppError::ServiceUnavailable(format!(
            "Plex server discovery failed (HTTP {})",
            res.status()
        )));
    }

    let resources: Vec<PlexResourceApi> = res
        .json()
        .await
        .map_err(|e| AppError::Internal(e.into()))?;

    // Consume the PIN only after resource discovery succeeds so transient failures can retry
    // and concurrent poll ticks don't fail prematurely.
    store.pins.invalidate(&pin_id).await;

    let mut server_tokens = HashMap::new();
    let mut servers = Vec::new();

    for resource in resources {
        let is_server = resource
            .provides
            .split(',')
            .any(|p| p.trim().eq_ignore_ascii_case("server"));
        if !is_server {
            continue;
        }

        let effective_token = resource
            .access_token
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or(&auth_token)
            .to_string();
        server_tokens.insert(resource.client_identifier.clone(), effective_token);

        let mut seen_uris = Vec::new();
        let mut connections: Vec<DiscoveredPlexConnection> = Vec::new();
        for conn in resource.connections {
            let uri = conn.uri.trim().trim_end_matches('/').to_string();
            if uri.is_empty() || seen_uris.contains(&uri) {
                continue;
            }
            seen_uris.push(uri.clone());
            let protocol = if conn.protocol.trim().is_empty() {
                if uri.starts_with("https://") {
                    "https".to_string()
                } else {
                    "http".to_string()
                }
            } else {
                conn.protocol.to_ascii_lowercase()
            };
            connections.push(DiscoveredPlexConnection {
                uri,
                local: conn.local,
                relay: conn.relay,
                protocol,
            });
        }

        // Prefer local non-relay connections first, then remote non-relay, then relay.
        connections.sort_by_key(|c| {
            let tier = match (c.local, c.relay) {
                (true, false) => 0u8,
                (false, false) => 1u8,
                (_, true) => 2u8,
            };
            // Slightly prefer http over https for local LAN IPs (often avoids plex.direct DNS rebind issues),
            // and https over http for remote connections.
            let proto_rank = if c.local {
                u8::from(c.protocol == "https")
            } else {
                u8::from(c.protocol != "https")
            };
            (tier, proto_rank)
        });

        servers.push(DiscoveredPlexServer {
            name: resource.name,
            machine_id: resource.client_identifier,
            product_version: resource.product_version,
            owned: resource.owned,
            connections,
        });
    }

    // Owned servers first, then alphabetical by name.
    servers.sort_by(|a, b| {
        b.owned
            .cmp(&a.owned)
            .then_with(|| a.name.to_ascii_lowercase().cmp(&b.name.to_ascii_lowercase()))
    });

    let discovery_token = Uuid::new_v4().to_string();
    store
        .sessions
        .insert(
            discovery_token.clone(),
            DiscoveredPlexSession {
                user_id: user_id.to_string(),
                account_auth_token: auth_token,
                server_tokens,
            },
        )
        .await;

    Ok(PlexDiscoveryPollResponse::Authenticated {
        discovery_token,
        servers,
    })
}

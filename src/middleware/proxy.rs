use std::net::{IpAddr, Ipv4Addr, SocketAddr};

use axum::{
    extract::{ConnectInfo, FromRequestParts, Request, State},
    http::{HeaderMap, request::Parts},
    middleware::Next,
    response::Response,
};
use serde::Serialize;

use crate::{
    config::Config,
    error::AppError,
    runtime_config::{ProxyConfigStore, RuntimeProxyConfig},
};

#[derive(Debug, Clone, Serialize)]
pub struct ObservedProxyHeaders {
    pub host: Option<String>,
    pub x_forwarded_for: Option<String>,
    pub x_forwarded_proto: Option<String>,
    pub x_forwarded_host: Option<String>,
    pub cf_connecting_ip: Option<String>,
}

#[derive(Debug, Clone)]
pub struct RequestContext {
    pub peer_ip: IpAddr,
    pub client_ip: IpAddr,
    pub is_trusted_proxy: bool,
    pub effective_scheme: String,
    pub effective_host: Option<String>,
    pub is_https: bool,
    pub user_agent: Option<String>,
    pub observed_headers: ObservedProxyHeaders,
}

impl RequestContext {
    pub fn effective_origin(&self) -> Option<String> {
        self.effective_host
            .as_ref()
            .map(|host| format!("{}://{host}", self.effective_scheme))
    }

    pub fn from_headers(config: &Config, peer_ip: IpAddr, headers: &HeaderMap) -> Self {
        let runtime = RuntimeProxyConfig::from_env_config(config);
        Self::from_runtime_headers(&runtime, peer_ip, headers)
    }

    pub fn from_runtime_headers(
        config: &RuntimeProxyConfig,
        peer_ip: IpAddr,
        headers: &HeaderMap,
    ) -> Self {
        let peer_ip = peer_ip.to_canonical();
        let is_trusted_proxy = config.is_trusted_proxy(peer_ip);

        let raw_host = header_str(headers, "host");
        let xff = joined_header_str(headers, "x-forwarded-for");
        let xfp = header_str(headers, "x-forwarded-proto");
        let xfh = header_str(headers, "x-forwarded-host");
        let cf_ip = header_str(headers, "cf-connecting-ip");
        let user_agent = header_str(headers, "user-agent");

        let client_ip = if is_trusted_proxy {
            resolve_trusted_client_ip(config, peer_ip, cf_ip.as_deref(), xff.as_deref())
        } else {
            peer_ip
        };

        let effective_scheme = if is_trusted_proxy {
            xfp.as_deref()
                .and_then(|v| v.split(',').next())
                .map(|s| s.trim().to_ascii_lowercase())
                .filter(|s| s == "http" || s == "https")
                .unwrap_or_else(|| "http".to_string())
        } else {
            "http".to_string()
        };

        let effective_host = if is_trusted_proxy {
            xfh.as_deref()
                .and_then(|v| v.split(',').next())
                .and_then(sanitize_host)
                .or_else(|| raw_host.as_deref().and_then(sanitize_host))
        } else {
            raw_host.as_deref().and_then(sanitize_host)
        };

        let is_https = effective_scheme == "https";

        Self {
            peer_ip,
            client_ip,
            is_trusted_proxy,
            effective_scheme,
            effective_host,
            is_https,
            user_agent,
            observed_headers: ObservedProxyHeaders {
                host: raw_host,
                x_forwarded_for: xff,
                x_forwarded_proto: xfp,
                x_forwarded_host: xfh,
                cf_connecting_ip: cf_ip,
            },
        }
    }
}

/// Resolves the true client IP from a trusted proxy.
/// Walks `X-Forwarded-For` right-to-left first, stripping trusted proxy hops and stopping
/// at the first untrusted IP to prevent spoofing (even if an attacker sends a forged
/// `CF-Connecting-IP` header through a non-Cloudflare reverse proxy).
/// Falls back to `CF-Connecting-IP` only when `X-Forwarded-For` is absent.
fn resolve_trusted_client_ip(
    config: &RuntimeProxyConfig,
    peer_ip: IpAddr,
    cf_ip: Option<&str>,
    xff: Option<&str>,
) -> IpAddr {
    if let Some(raw) = xff {
        let parsed: Vec<IpAddr> = raw
            .split(',')
            .filter_map(|s| s.trim().parse::<IpAddr>().ok().map(|ip| ip.to_canonical()))
            .collect();

        for ip in parsed.iter().rev() {
            if !config.is_trusted_proxy(*ip) {
                return *ip;
            }
        }

        if let Some(first) = parsed.first() {
            return *first;
        }
    }

    if let Some(raw) = cf_ip
        && let Ok(ip) = raw.trim().parse::<IpAddr>()
    {
        return ip.to_canonical();
    }

    peer_ip
}

fn sanitize_host(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty()
        || trimmed.len() > 255
        || trimmed.chars().any(|c| {
            !c.is_ascii()
                || c.is_ascii_control()
                || c.is_ascii_whitespace()
                || matches!(c, '/' | '\\' | '@' | '?' | '#')
        })
    {
        return None;
    }
    let parsed = url::Url::parse(&format!("http://{trimmed}")).ok()?;
    if parsed.host_str().is_none() || parsed.path() != "/" || !parsed.username().is_empty() {
        return None;
    }
    Some(trimmed.to_string())
}

fn header_str(headers: &HeaderMap, name: &str) -> Option<String> {
    headers
        .get(name)
        .and_then(|v| v.to_str().ok())
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
}

fn joined_header_str(headers: &HeaderMap, name: &str) -> Option<String> {
    let parts: Vec<&str> = headers
        .get_all(name)
        .iter()
        .filter_map(|v| v.to_str().ok())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .collect();
    if parts.is_empty() {
        None
    } else {
        Some(parts.join(", "))
    }
}

pub async fn proxy_context_middleware(
    State(proxy_config): State<ProxyConfigStore>,
    mut req: Request,
    next: Next,
) -> Response {
    let connect_ip = req
        .extensions()
        .get::<ConnectInfo<SocketAddr>>()
        .map(|ci| ci.0.ip());

    let snapshot = proxy_config.snapshot();
    // Fail closed: if ConnectInfo is absent, never treat the peer as a trusted proxy.
    let ctx = match connect_ip {
        Some(peer_ip) => RequestContext::from_runtime_headers(&snapshot, peer_ip, req.headers()),
        None => {
            let mut untrusted = RequestContext::from_runtime_headers(
                &snapshot,
                IpAddr::V4(Ipv4Addr::UNSPECIFIED),
                req.headers(),
            );
            untrusted.is_trusted_proxy = false;
            untrusted
        }
    };
    req.extensions_mut().insert(ctx);

    next.run(req).await
}

impl<S> FromRequestParts<S> for RequestContext
where
    S: Send + Sync,
{
    type Rejection = AppError;

    async fn from_request_parts(parts: &mut Parts, _state: &S) -> Result<Self, Self::Rejection> {
        parts.extensions.get::<RequestContext>().cloned().ok_or_else(|| {
            AppError::Internal(anyhow::anyhow!(
                "RequestContext missing — proxy_context_middleware not installed"
            ))
        })
    }
}

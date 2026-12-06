use std::collections::BTreeMap;

use axum::http::HeaderMap;
use serde::Serialize;

use crate::{
    config::Config,
    middleware::proxy::RequestContext,
    runtime_config::RuntimeProxyConfig,
};

#[derive(Debug, Serialize)]
pub struct ProxyDiagnostics {
    pub configured_public_url: Option<String>,
    pub configured_base_path: String,
    pub configured_trusted_proxies: Vec<String>,
    pub observed_peer_ip: String,
    pub resolved_client_ip: String,
    pub matched_trusted_proxy: bool,
    pub observed_host: Option<String>,
    pub observed_x_forwarded_host: Option<String>,
    pub observed_x_forwarded_proto: Option<String>,
    pub observed_x_forwarded_for: Option<String>,
    pub observed_cf_connecting_ip: Option<String>,
    pub effective_scheme: String,
    pub effective_origin: Option<String>,
    pub detected_forward_auth_headers: BTreeMap<String, String>,
    pub oidc_callback_url: String,
    pub plex_callback_url: String,
    pub suggestions: Vec<String>,
}

const FORWARD_AUTH_HEADER_NAMES: &[&str] = &[
    "remote-user",
    "remote-email",
    "remote-name",
    "remote-groups",
    "x-authentik-username",
    "x-authentik-email",
    "x-authentik-groups",
    "tailscale-user-login",
    "tailscale-user-name",
    "cf-access-authenticated-user-email",
    "cf-access-jwt-assertion",
];

pub fn build_diagnostics(
    config: &Config,
    proxy: &RuntimeProxyConfig,
    ctx: &RequestContext,
    headers: &HeaderMap,
) -> ProxyDiagnostics {
    let mut detected = BTreeMap::new();
    for &name in FORWARD_AUTH_HEADER_NAMES {
        if let Some(val) = headers
            .get(name)
            .and_then(|v| v.to_str().ok())
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            let display = if name == "cf-access-jwt-assertion" {
                format!("[present, {} chars]", val.len())
            } else {
                val.to_string()
            };
            detected.insert(name.to_string(), display);
        }
    }

    let canonical_base = if let Some(pub_url) = &proxy.public_url {
        pub_url.as_str().trim_end_matches('/').to_string()
    } else {
        let origin = ctx
            .effective_origin()
            .unwrap_or_else(|| format!("http://{}", config.bind_addr));
        format!("{origin}{}", proxy.base_path)
    };

    let mut suggestions = Vec::new();
    let saw_forwarded = ctx.observed_headers.x_forwarded_for.is_some()
        || ctx.observed_headers.x_forwarded_proto.is_some()
        || ctx.observed_headers.x_forwarded_host.is_some()
        || !detected.is_empty();

    if saw_forwarded && !ctx.is_trusted_proxy {
        let cidr_suffix = if ctx.peer_ip.is_ipv6() { 128 } else { 32 };
        suggestions.push(format!(
            "Forwarded headers were detected from peer IP {}, which is not in TRUSTED_PROXIES. Add {}/{} (or your proxy subnet CIDR) to TRUSTED_PROXIES.",
            ctx.peer_ip, ctx.peer_ip, cidr_suffix
        ));
    }
    if proxy.public_url.is_none() {
        suggestions.push(
            "PUBLIC_URL is not set. Set Public URL in Settings → General & Proxy (e.g. https://marquee.example.com) for reliable OIDC/Plex callback URLs behind reverse proxies."
                .to_string(),
        );
    }

    ProxyDiagnostics {
        configured_public_url: proxy.public_url.as_ref().map(|u| u.to_string()),
        configured_base_path: proxy.base_path.clone(),
        configured_trusted_proxies: proxy
            .trusted_proxies
            .iter()
            .map(|n| n.to_string())
            .collect(),
        observed_peer_ip: ctx.peer_ip.to_string(),
        resolved_client_ip: ctx.client_ip.to_string(),
        matched_trusted_proxy: ctx.is_trusted_proxy,
        observed_host: ctx.observed_headers.host.clone(),
        observed_x_forwarded_host: ctx.observed_headers.x_forwarded_host.clone(),
        observed_x_forwarded_proto: ctx.observed_headers.x_forwarded_proto.clone(),
        observed_x_forwarded_for: ctx.observed_headers.x_forwarded_for.clone(),
        observed_cf_connecting_ip: ctx.observed_headers.cf_connecting_ip.clone(),
        effective_scheme: ctx.effective_scheme.clone(),
        effective_origin: ctx.effective_origin(),
        detected_forward_auth_headers: detected,
        oidc_callback_url: format!("{canonical_base}/api/v1/auth/oidc/callback"),
        plex_callback_url: format!("{canonical_base}/login"),
        suggestions,
    }
}

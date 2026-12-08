use std::net::{IpAddr, SocketAddr};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use anyhow::{Context, Result, bail};
use reqwest::dns::{Addrs, Name, Resolve, Resolving};
use reqwest::{Certificate, Client, Proxy};
use url::Url;

/// Returns true if an IP address belongs to cloud instance metadata ranges or link-local ranges
/// (AWS/GCP/Azure `169.254.0.0/16`, Alibaba `100.100.100.200`, AWS IPv6 `fd00:ec2::254`, IPv6 link-local `fe80::/10`).
pub fn is_blocked_metadata_ip(ip: IpAddr) -> bool {
    match ip.to_canonical() {
        IpAddr::V4(v4) => {
            let o = v4.octets();
            (o[0] == 169 && o[1] == 254) || o == [100, 100, 100, 200]
        }
        IpAddr::V6(v6) => {
            v6 == std::net::Ipv6Addr::new(0xfd00, 0x0ec2, 0, 0, 0, 0, 0, 0x0254)
                || (v6.segments()[0] & 0xffc0) == 0xfe80
        }
    }
}

/// Custom DNS resolver that enforces cloud metadata IP blocking on resolved addresses
/// (preventing DNS-rebinding bypasses of `reject_cloud_metadata_url`).
#[derive(Debug, Default)]
struct MetadataSafeDnsResolver;

impl Resolve for MetadataSafeDnsResolver {
    fn resolve(&self, name: Name) -> Resolving {
        let host = name.as_str().to_string();
        Box::pin(async move {
            let addrs: Vec<SocketAddr> = tokio::net::lookup_host((host.as_str(), 0))
                .await?
                .collect();
            for addr in &addrs {
                if is_blocked_metadata_ip(addr.ip()) {
                    return Err(Box::new(std::io::Error::new(
                        std::io::ErrorKind::PermissionDenied,
                        "Resolved address is in a blocked cloud metadata / link-local range",
                    )) as Box<dyn std::error::Error + Send + Sync>);
                }
            }
            let iter: Addrs = Box::new(addrs.into_iter());
            Ok(iter)
        })
    }
}

/// Rejects URLs targeting cloud instance metadata endpoints (AWS/GCP/Azure/OpenStack/Alibaba)
/// or non-HTTP(S) schemes while still allowing normal homelab LAN/Docker addresses.
pub fn reject_cloud_metadata_url(raw_url: &str) -> Result<()> {
    let parsed = Url::parse(raw_url.trim()).context("Invalid URL")?;
    match parsed.scheme() {
        "http" | "https" => {}
        other => bail!("Unsupported URL scheme '{other}'; expected http or https"),
    }

    let host = parsed
        .host_str()
        .context("URL is missing a host")?
        .trim_start_matches('[')
        .trim_end_matches(']')
        .trim_end_matches('.')
        .to_ascii_lowercase();

    if matches!(
        host.as_str(),
        "169.254.169.254"
            | "169.254.170.2"
            | "100.100.100.200"
            | "metadata.google.internal"
            | "metadata.goog"
            | "fd00:ec2::254"
    ) {
        bail!("Requests to cloud metadata endpoints are blocked");
    }

    if let Ok(ip) = host.parse::<IpAddr>()
        && is_blocked_metadata_ip(ip)
    {
        bail!("Requests to cloud metadata / link-local addresses are blocked");
    }

    Ok(())
}

/// Returns true iff both URLs parse cleanly and share the exact same scheme, host, and effective port.
/// Used to prevent test endpoints from sending stored encrypted secrets to an overridden destination host.
pub fn same_url_origin(a: &str, b: &str) -> bool {
    let (Ok(ua), Ok(ub)) = (Url::parse(a.trim()), Url::parse(b.trim())) else {
        return false;
    };
    ua.scheme().eq_ignore_ascii_case(ub.scheme())
        && ua.host_str().map(str::to_ascii_lowercase) == ub.host_str().map(str::to_ascii_lowercase)
        && ua.port_or_known_default() == ub.port_or_known_default()
}

/// Shared outbound HTTP client factory supporting:
/// - Standard `HTTP_PROXY` / `HTTPS_PROXY` / `ALL_PROXY` (including SOCKS5 for Gluetun/VPN)
/// - Automatic loading of custom CA certificates (`.pem` / `.crt`) from `$CONFIG_DIR/certs/`
/// - Per-integration TLS verification override for self-signed homelab services
#[derive(Debug, Clone)]
pub struct HttpClientFactory {
    certs_dir: PathBuf,
    custom_certs: Vec<Certificate>,
    loaded_cert_files: Vec<String>,
    cached_default: Option<Client>,
}

impl HttpClientFactory {
    pub fn from_config_dir(config_dir: &Path) -> Self {
        let certs_dir = config_dir.join("certs");
        let (custom_certs, loaded_cert_files) = load_custom_certs(&certs_dir);
        if !loaded_cert_files.is_empty() {
            tracing::info!(
                count = loaded_cert_files.len(),
                files = ?loaded_cert_files,
                "loaded custom CA certificates"
            );
        }
        let mut factory = Self {
            certs_dir,
            custom_certs,
            loaded_cert_files,
            cached_default: None,
        };
        factory.cached_default = factory.build(false, None).ok();
        factory
    }

    pub fn certs_dir(&self) -> &Path {
        &self.certs_dir
    }

    pub fn loaded_cert_files(&self) -> &[String] {
        &self.loaded_cert_files
    }

    pub fn build(&self, allow_insecure_tls: bool, explicit_proxy: Option<&str>) -> Result<Client> {
        self.build_with_redirect_policy(
            allow_insecure_tls,
            explicit_proxy,
            reqwest::redirect::Policy::custom(|attempt| {
                if attempt.previous().len() >= 10 {
                    return attempt.error("Too many redirects");
                }
                if let Err(err) = reject_cloud_metadata_url(attempt.url().as_str()) {
                    return attempt.error(err);
                }
                attempt.follow()
            }),
        )
    }

    /// Builds an outbound HTTP client that refuses to follow redirects.
    /// Use for credential-bearing requests (OIDC token exchange, Jellyfin/Emby
    /// password auth, etc.) so secrets are never forwarded across 3xx redirects.
    pub fn build_no_redirects(
        &self,
        allow_insecure_tls: bool,
        explicit_proxy: Option<&str>,
    ) -> Result<Client> {
        self.build_with_redirect_policy(
            allow_insecure_tls,
            explicit_proxy,
            reqwest::redirect::Policy::none(),
        )
    }

    fn build_with_redirect_policy(
        &self,
        allow_insecure_tls: bool,
        explicit_proxy: Option<&str>,
        redirect_policy: reqwest::redirect::Policy,
    ) -> Result<Client> {
        let mut builder = Client::builder()
            .user_agent(format!("Marquee/{}", env!("CARGO_PKG_VERSION")))
            .timeout(Duration::from_secs(20))
            .connect_timeout(Duration::from_secs(10))
            .dns_resolver(Arc::new(MetadataSafeDnsResolver))
            .redirect(redirect_policy);

        for cert in &self.custom_certs {
            builder = builder.add_root_certificate(cert.clone());
        }

        if allow_insecure_tls {
            builder = builder.danger_accept_invalid_certs(true);
        }

        if let Some(proxy_url) = explicit_proxy.map(str::trim).filter(|s| !s.is_empty()) {
            let proxy = Proxy::all(proxy_url).context("Invalid outbound proxy URL")?;
            builder = builder.proxy(proxy);
        }

        builder.build().context("Failed to build outbound HTTP client")
    }

    pub fn default_client(&self) -> Result<Client> {
        if let Some(client) = &self.cached_default {
            return Ok(client.clone());
        }
        self.build(false, None)
    }
}

fn load_custom_certs(certs_dir: &Path) -> (Vec<Certificate>, Vec<String>) {
    let mut certs = Vec::new();
    let mut names = Vec::new();

    let Ok(entries) = std::fs::read_dir(certs_dir) else {
        return (certs, names);
    };

    for entry in entries.flatten() {
        let path = entry.path();
        let ext = path
            .extension()
            .and_then(|e| e.to_str())
            .map(str::to_ascii_lowercase);

        if !matches!(ext.as_deref(), Some("pem" | "crt" | "cer")) {
            continue;
        }

        match std::fs::read(&path) {
            Ok(bytes) => {
                // Support both PEM bundles (multiple certs per file) and single DER/PEM certs.
                match Certificate::from_pem_bundle(&bytes) {
                    Ok(bundle) if !bundle.is_empty() => {
                        certs.extend(bundle);
                        if let Some(name) = path.file_name().and_then(|n| n.to_str()) {
                            names.push(name.to_string());
                        }
                    }
                    _ => match Certificate::from_pem(&bytes).or_else(|_| Certificate::from_der(&bytes)) {
                        Ok(cert) => {
                            certs.push(cert);
                            if let Some(name) = path.file_name().and_then(|n| n.to_str()) {
                                names.push(name.to_string());
                            }
                        }
                        Err(err) => {
                            tracing::warn!(path = %path.display(), error = ?err, "skipping invalid CA certificate file");
                        }
                    },
                }
            }
            Err(err) => {
                tracing::warn!(path = %path.display(), error = ?err, "failed to read CA certificate file");
            }
        }
    }

    (certs, names)
}

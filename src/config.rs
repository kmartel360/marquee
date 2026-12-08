use std::net::{IpAddr, SocketAddr};
use std::path::PathBuf;

use anyhow::{Context, Result, bail};
use ipnet::IpNet;
use url::Url;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LogFormat {
    Pretty,
    Json,
}

#[derive(Debug, Clone)]
pub struct Config {
    pub config_dir: PathBuf,
    pub database_url: Option<String>,
    pub bind_addr: SocketAddr,
    pub public_url: Option<Url>,
    pub public_origin: Option<String>,
    pub base_path: String,
    pub trusted_proxies: Vec<IpNet>,
    pub secret_key_env: Option<String>,
    pub frame_ancestors: String,
    pub log_format: LogFormat,
    /// When set via `MARQUEE_READ_ONLY=true`, hard-locks Read-Only Safe Mode on.
    pub read_only_mode: bool,
}

impl Config {
    pub fn from_env() -> Result<Self> {
        let config_dir = match std::env::var("CONFIG_DIR") {
            Ok(val) if !val.trim().is_empty() => PathBuf::from(val),
            _ => default_config_dir(),
        };

        let database_url = std::env::var("DATABASE_URL")
            .ok()
            .map(|v| v.trim().to_string())
            .filter(|v| !v.is_empty());

        let bind_raw = std::env::var("MARQUEE_BIND")
            .ok()
            .filter(|v| !v.trim().is_empty())
            .unwrap_or_else(|| "0.0.0.0:9898".to_string());

        let bind_addr: SocketAddr = bind_raw
            .parse()
            .with_context(|| format!("Invalid MARQUEE_BIND address: {bind_raw}"))?;

        let public_url_raw = std::env::var("PUBLIC_URL")
            .ok()
            .map(|v| v.trim().trim_end_matches('/').to_string())
            .filter(|v| !v.is_empty());

        let (public_url, public_origin, base_path) = match public_url_raw {
            Some(raw) => parse_public_url(&raw)?,
            None => (None, None, String::new()),
        };

        let trusted_proxies = match std::env::var("TRUSTED_PROXIES") {
            Ok(raw) if !raw.trim().is_empty() => parse_trusted_proxies(&raw)?,
            _ => Vec::new(),
        };

        let secret_key_env = std::env::var("MARQUEE_SECRET_KEY")
            .ok()
            .map(|v| v.trim().to_string())
            .filter(|v| !v.is_empty());

        let frame_ancestors = std::env::var("FRAME_ANCESTORS")
            .ok()
            .map(|v| v.trim().to_string())
            .filter(|v| !v.is_empty())
            .unwrap_or_else(|| "'none'".to_string());
        crate::runtime_config::validate_frame_ancestors(&frame_ancestors)
            .with_context(|| format!("Invalid FRAME_ANCESTORS value: {frame_ancestors}"))?;

        let log_format = match std::env::var("LOG_FORMAT")
            .unwrap_or_else(|_| "pretty".to_string())
            .to_lowercase()
            .as_str()
        {
            "json" => LogFormat::Json,
            _ => LogFormat::Pretty,
        };

        let read_only_mode = matches!(
            std::env::var("MARQUEE_READ_ONLY")
                .unwrap_or_default()
                .trim()
                .to_ascii_lowercase()
                .as_str(),
            "1" | "true" | "yes" | "on"
        );

        Ok(Self {
            config_dir,
            database_url,
            bind_addr,
            public_url,
            public_origin,
            base_path,
            trusted_proxies,
            secret_key_env,
            frame_ancestors,
            log_format,
            read_only_mode,
        })
    }

    pub fn resolved_database_url(&self) -> String {
        if let Some(url) = &self.database_url {
            return url.clone();
        }
        let db_path = self.config_dir.join("marquee.db");
        let normalized = db_path.to_string_lossy().replace('\\', "/");
        format!("sqlite://{normalized}?mode=rwc")
    }

    pub fn cookie_path(&self) -> &str {
        if self.base_path.is_empty() {
            "/"
        } else {
            &self.base_path
        }
    }

    pub fn is_trusted_proxy(&self, ip: IpAddr) -> bool {
        let canonical = ip.to_canonical();
        self.trusted_proxies.iter().any(|net| net.contains(&canonical))
    }

    pub fn is_postgres(&self) -> bool {
        self.database_url
            .as_deref()
            .is_some_and(|u| u.starts_with("postgres://") || u.starts_with("postgresql://"))
    }
}

pub fn parse_public_url(raw: &str) -> Result<(Option<Url>, Option<String>, String)> {
    let trimmed = raw.trim().trim_end_matches('/');
    if let Some((_, rest)) = trimmed.split_once("://")
        && let Some((_, raw_path)) = rest.split_once('/')
        && raw_path.split('/').any(|seg| seg == "..")
    {
        bail!("PUBLIC_URL path must not contain '..' segments");
    }
    let parsed = Url::parse(trimmed)
        .with_context(|| format!("Invalid PUBLIC_URL: {raw}"))?;

    match parsed.scheme() {
        "http" | "https" => {}
        other => bail!("PUBLIC_URL scheme must be http or https, got: {other}"),
    }

    if !parsed.username().is_empty() || parsed.password().is_some() {
        bail!("PUBLIC_URL must not contain embedded credentials");
    }
    if parsed.query().is_some() || parsed.fragment().is_some() {
        bail!("PUBLIC_URL must not contain a query string or fragment");
    }

    let origin = parsed.origin().ascii_serialization();
    if origin == "null" {
        bail!("PUBLIC_URL must include a valid host: {raw}");
    }

    let path = parsed.path().trim_end_matches('/');
    let base_path = if path.is_empty() || path == "/" {
        String::new()
    } else {
        path.to_string()
    };

    Ok((Some(parsed), Some(origin), base_path))
}

pub fn parse_trusted_proxies(raw: &str) -> Result<Vec<IpNet>> {
    let mut nets = Vec::new();
    for part in raw.split(',').map(str::trim).filter(|s| !s.is_empty()) {
        if let Ok(net) = part.parse::<IpNet>() {
            if net.prefix_len() == 0 {
                bail!(
                    "Wildcard CIDR '{part}' is not permitted in TRUSTED_PROXIES (allows header spoofing from any IP)"
                );
            }
            nets.push(net);
        } else if let Ok(ip) = part.parse::<IpAddr>() {
            nets.push(IpNet::from(ip));
        } else {
            bail!("Invalid TRUSTED_PROXIES entry (expected IP or CIDR): {part}");
        }
    }
    Ok(nets)
}

fn default_config_dir() -> PathBuf {
    let container_default = PathBuf::from("/config");
    if container_default.is_dir() {
        container_default
    } else {
        PathBuf::from("./config")
    }
}

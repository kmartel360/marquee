use std::path::{Path, PathBuf};
use std::time::Duration;

use anyhow::{Context, Result};
use reqwest::{Certificate, Client, Proxy};

/// Shared outbound HTTP client factory supporting:
/// - Standard `HTTP_PROXY` / `HTTPS_PROXY` / `ALL_PROXY` (including SOCKS5 for Gluetun/VPN)
/// - Automatic loading of custom CA certificates (`.pem` / `.crt`) from `$CONFIG_DIR/certs/`
/// - Per-integration TLS verification override for self-signed homelab services
#[derive(Debug, Clone)]
pub struct HttpClientFactory {
    certs_dir: PathBuf,
    custom_certs: Vec<Certificate>,
    loaded_cert_files: Vec<String>,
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
        Self {
            certs_dir,
            custom_certs,
            loaded_cert_files,
        }
    }

    pub fn certs_dir(&self) -> &Path {
        &self.certs_dir
    }

    pub fn loaded_cert_files(&self) -> &[String] {
        &self.loaded_cert_files
    }

    pub fn build(&self, allow_insecure_tls: bool, explicit_proxy: Option<&str>) -> Result<Client> {
        let mut builder = Client::builder()
            .user_agent(format!("Marquee/{}", env!("CARGO_PKG_VERSION")))
            .timeout(Duration::from_secs(20))
            .connect_timeout(Duration::from_secs(10));

        for cert in &self.custom_certs {
            builder = builder.add_root_certificate(cert.clone());
        }

        if allow_insecure_tls {
            builder = builder.danger_accept_invalid_certs(true);
        }

        if let Some(proxy_url) = explicit_proxy.map(str::trim).filter(|s| !s.is_empty()) {
            let proxy = Proxy::all(proxy_url)
                .with_context(|| format!("Invalid outbound proxy URL: {proxy_url}"))?;
            builder = builder.proxy(proxy);
        }

        builder.build().context("Failed to build outbound HTTP client")
    }

    pub fn default_client(&self) -> Result<Client> {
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

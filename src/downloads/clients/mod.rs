pub mod blackhole;
pub mod deluge;
pub mod nzbget;
pub mod qbittorrent;
pub mod rtorrent;
pub mod sabnzbd;
pub mod transmission;

use std::time::Duration;

use anyhow::Result;
use reqwest::header::LOCATION;
use url::Url;

use crate::http_client::HttpClientFactory;

const MAX_TORRENT_BYTES: usize = 16 * 1024 * 1024;
const MAX_REDIRECT_HOPS: usize = 5;
const PREFETCH_TIMEOUT: Duration = Duration::from_secs(10);

#[derive(Debug, Clone)]
pub enum ResolvedTorrentPayload {
    /// Final URL to hand to the download client (typically a `magnet:` URI or fallback HTTP URL).
    Url(String),
    /// Raw bencoded `.torrent` file bytes fetched directly by Marquee.
    TorrentBytes(Vec<u8>),
}

/// Resolves an HTTP/HTTPS torrent download URL (such as a Prowlarr proxy download link) on the
/// Marquee server before handing it to a torrent client:
/// - Enforces cloud-metadata SSRF checks on every redirect hop (returning `Err` if blocked).
/// - Follows HTTP redirects up to 5 hops; if any redirect targets a `magnet:` URI, returns it directly.
/// - Streams up to 16 MiB; if the response is a valid bencoded `.torrent` file, returns the raw bytes
///   so clients behind VPNs/separate networks receive the file directly without reaching Prowlarr.
/// - On transient fetch failure or non-torrent response, logs a warning and falls back to the original URL.
pub async fn resolve_torrent_payload(
    http_factory: &HttpClientFactory,
    download_url: &str,
    allow_insecure_tls: bool,
) -> Result<ResolvedTorrentPayload> {
    let trimmed = download_url.trim();
    if trimmed.len() >= 7 && trimmed[..7].eq_ignore_ascii_case("magnet:") {
        return Ok(ResolvedTorrentPayload::Url(trimmed.to_string()));
    }
    let is_http = (trimmed.len() >= 7 && trimmed[..7].eq_ignore_ascii_case("http://"))
        || (trimmed.len() >= 8 && trimmed[..8].eq_ignore_ascii_case("https://"));
    if !is_http {
        return Ok(ResolvedTorrentPayload::Url(trimmed.to_string()));
    }

    let Ok(client) = http_factory.build_no_redirects(allow_insecure_tls, None) else {
        return Ok(ResolvedTorrentPayload::Url(trimmed.to_string()));
    };

    let mut current_url = trimmed.to_string();
    for _ in 0..=MAX_REDIRECT_HOPS {
        crate::http_client::reject_cloud_metadata_url(&current_url)?;
        let mut res = match client
            .get(&current_url)
            .header("User-Agent", "Marquee/0.1")
            .timeout(PREFETCH_TIMEOUT)
            .send()
            .await
        {
            Ok(r) => r,
            Err(err) => {
                let err_detail = format!("{:#}", anyhow::Error::from(err.without_url()));
                tracing::warn!(
                    url = %crate::indexers::client::redact_url_secrets(&current_url),
                    error = %err_detail,
                    "failed to pre-fetch torrent payload from indexer; falling back to passing URL to client"
                );
                return Ok(ResolvedTorrentPayload::Url(trimmed.to_string()));
            }
        };

        if res.status().is_redirection() {
            let Some(loc_raw) = res.headers().get(LOCATION).and_then(|v| v.to_str().ok()) else {
                break;
            };
            let loc = loc_raw.trim();
            if loc.len() >= 7 && loc[..7].eq_ignore_ascii_case("magnet:") {
                return Ok(ResolvedTorrentPayload::Url(loc.to_string()));
            }
            let next_url = if let Ok(base) = Url::parse(&current_url) {
                base.join(loc)
                    .map(|u| u.to_string())
                    .unwrap_or_else(|_| loc.to_string())
            } else {
                loc.to_string()
            };
            crate::http_client::reject_cloud_metadata_url(&next_url)?;
            current_url = next_url;
            continue;
        }

        if !res.status().is_success() {
            tracing::warn!(
                url = %crate::indexers::client::redact_url_secrets(&current_url),
                status = %res.status(),
                "indexer torrent download URL returned non-success status; falling back to passing URL to client"
            );
            return Ok(ResolvedTorrentPayload::Url(trimmed.to_string()));
        }

        if let Some(len) = res.content_length()
            && len > MAX_TORRENT_BYTES as u64
        {
            tracing::warn!(
                url = %crate::indexers::client::redact_url_secrets(&current_url),
                len,
                "pre-fetched torrent payload exceeds 16 MiB limit; falling back to passing URL to client"
            );
            return Ok(ResolvedTorrentPayload::Url(trimmed.to_string()));
        }

        let mut buf: Vec<u8> = Vec::new();
        loop {
            match res.chunk().await {
                Ok(Some(chunk)) => {
                    if buf.len().saturating_add(chunk.len()) > MAX_TORRENT_BYTES {
                        tracing::warn!(
                            url = %crate::indexers::client::redact_url_secrets(&current_url),
                            "pre-fetched torrent payload exceeded 16 MiB streaming limit; falling back to passing URL to client"
                        );
                        return Ok(ResolvedTorrentPayload::Url(trimmed.to_string()));
                    }
                    buf.extend_from_slice(&chunk);
                }
                Ok(None) => break,
                Err(err) => {
                    tracing::warn!(
                        url = %crate::indexers::client::redact_url_secrets(&current_url),
                        error = %err.without_url(),
                        "failed reading torrent payload bytes; falling back to passing URL to client"
                    );
                    return Ok(ResolvedTorrentPayload::Url(trimmed.to_string()));
                }
            }
        }

        if !buf.is_empty() && buf[0] == b'd' {
            return Ok(ResolvedTorrentPayload::TorrentBytes(buf));
        }
        tracing::warn!(
            url = %crate::indexers::client::redact_url_secrets(&current_url),
            len = buf.len(),
            "pre-fetched payload was not a valid bencoded .torrent file; falling back to passing URL to client"
        );
        return Ok(ResolvedTorrentPayload::Url(trimmed.to_string()));
    }

    Ok(ResolvedTorrentPayload::Url(trimmed.to_string()))
}

/// Extract a lowercase hex BitTorrent infohash from a `magnet:` URI when present.
/// Supports 40-char SHA1 hex, 32-char SHA1 base32 (`xt=urn:btih:...`), and 64-char SHA256 hex (`xt=urn:btmh:1220...`).
pub fn extract_magnet_infohash(raw_url: &str) -> Option<String> {
    let trimmed = raw_url.trim();
    if trimmed.len() < 7 || !trimmed[..7].eq_ignore_ascii_case("magnet:") {
        return None;
    }
    let query = trimmed.split_once('?')?.1;
    for pair in query.split('&') {
        let Some((k, v)) = pair.split_once('=') else {
            continue;
        };
        if !k.eq_ignore_ascii_case("xt") {
            continue;
        }
        let decoded = url::form_urlencoded::parse(format!("v={v}").as_bytes())
            .next()
            .map(|(_, val)| val.into_owned())
            .unwrap_or_else(|| v.to_string());
        let lower = decoded.to_ascii_lowercase();
        if let Some(rest) = lower.strip_prefix("urn:btih:") {
            let hash = rest.trim();
            if hash.len() == 40 && hash.bytes().all(|b| b.is_ascii_hexdigit()) {
                return Some(hash.to_string());
            }
            if hash.len() == 32
                && let Some(bytes) = decode_base32(hash)
                && bytes.len() == 20
            {
                return Some(bytes.iter().map(|b| format!("{b:02x}")).collect());
            }
        } else if let Some(rest) = lower.strip_prefix("urn:btmh:1220") {
            let hash = rest.trim();
            if hash.len() == 64 && hash.bytes().all(|b| b.is_ascii_hexdigit()) {
                return Some(hash.to_string());
            }
        }
    }
    None
}

fn decode_base32(input: &str) -> Option<Vec<u8>> {
    let mut out = Vec::with_capacity((input.len() * 5) / 8);
    let mut buffer: u32 = 0;
    let mut bits: u8 = 0;
    for b in input.bytes() {
        let val = match b {
            b'a'..=b'z' => b - b'a',
            b'A'..=b'Z' => b - b'A',
            b'2'..=b'7' => b - b'2' + 26,
            _ => return None,
        };
        buffer = (buffer << 5) | u32::from(val);
        bits += 5;
        if bits >= 8 {
            bits -= 8;
            out.push((buffer >> bits) as u8);
            buffer &= (1 << bits) - 1;
        }
    }
    Some(out)
}

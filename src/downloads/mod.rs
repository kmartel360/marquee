pub mod clients;
pub mod manager;

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use url::Url;

use crate::db::entities::{download_clients, remote_path_mappings};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ClientType {
    Qbittorrent,
    Transmission,
    Deluge,
    Rtorrent,
    TorrentBlackhole,
    Sabnzbd,
    Nzbget,
    UsenetBlackhole,
}

impl ClientType {
    pub fn parse(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "qbittorrent" | "qbit" => Some(Self::Qbittorrent),
            "transmission" => Some(Self::Transmission),
            "deluge" => Some(Self::Deluge),
            "rtorrent" | "rutorrent" => Some(Self::Rtorrent),
            "torrent_blackhole" | "torrentblackhole" => Some(Self::TorrentBlackhole),
            "sabnzbd" | "sab" => Some(Self::Sabnzbd),
            "nzbget" => Some(Self::Nzbget),
            "usenet_blackhole" | "usenetblackhole" => Some(Self::UsenetBlackhole),
            _ => None,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Qbittorrent => "qbittorrent",
            Self::Transmission => "transmission",
            Self::Deluge => "deluge",
            Self::Rtorrent => "rtorrent",
            Self::TorrentBlackhole => "torrent_blackhole",
            Self::Sabnzbd => "sabnzbd",
            Self::Nzbget => "nzbget",
            Self::UsenetBlackhole => "usenet_blackhole",
        }
    }

    pub fn protocol(self) -> &'static str {
        match self {
            Self::Qbittorrent
            | Self::Transmission
            | Self::Deluge
            | Self::Rtorrent
            | Self::TorrentBlackhole => "torrent",
            Self::Sabnzbd | Self::Nzbget | Self::UsenetBlackhole => "usenet",
        }
    }

    pub fn is_blackhole(self) -> bool {
        matches!(self, Self::TorrentBlackhole | Self::UsenetBlackhole)
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DownloadClientView {
    pub id: String,
    pub name: String,
    pub client_type: String,
    pub protocol: String,
    pub base_url: String,
    pub username: Option<String>,
    pub has_secret: bool,
    pub category_movies: String,
    pub category_tv: String,
    pub category_anime: String,
    pub tags: Vec<String>,
    pub priority: i32,
    pub enabled: bool,
    pub remove_completed: bool,
    pub remove_failed: bool,
    pub add_paused: bool,
    pub ignore_tls_errors: bool,
    pub seed_relocate_path: Option<String>,
    pub last_error: Option<String>,
    pub last_checked_at: Option<DateTime<Utc>>,
}

impl DownloadClientView {
    pub fn from_model(m: download_clients::Model) -> Self {
        let tags: Vec<String> = serde_json::from_str(&m.tags_json).unwrap_or_default();
        Self {
            id: m.id,
            name: m.name,
            client_type: m.client_type,
            protocol: m.protocol,
            base_url: m.base_url,
            username: m.username,
            has_secret: m.secret_enc.is_some(),
            category_movies: m.category_movies,
            category_tv: m.category_tv,
            category_anime: m.category_anime,
            tags,
            priority: m.priority,
            enabled: m.enabled,
            remove_completed: m.remove_completed,
            remove_failed: m.remove_failed,
            add_paused: m.add_paused,
            ignore_tls_errors: m.ignore_tls_errors,
            seed_relocate_path: m.seed_relocate_path,
            last_error: m.last_error,
            last_checked_at: m.last_checked_at.map(|dt| dt.with_timezone(&Utc)),
        }
    }

    /// Redact connection details for non-admin (`queue.view`) callers who lack `system.settings`.
    pub fn redacted(mut self) -> Self {
        self.base_url = String::new();
        self.username = None;
        self.seed_relocate_path = None;
        self.last_error = None;
        self
    }
}

#[derive(Clone)]
pub struct ClientConnection {
    pub client_type: ClientType,
    pub base_url: String,
    pub username: Option<String>,
    pub secret: Option<String>,
    pub ignore_tls_errors: bool,
    /// Used by Blackhole clients as the completed downloads folder (stored in `seed_relocate_path`).
    pub completed_path: Option<String>,
}

impl std::fmt::Debug for ClientConnection {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ClientConnection")
            .field("client_type", &self.client_type)
            .field("base_url", &crate::indexers::client::redact_url_secrets(&self.base_url))
            .field("username", &self.username)
            .field("secret", &self.secret.as_ref().map(|_| "[REDACTED]"))
            .field("ignore_tls_errors", &self.ignore_tls_errors)
            .field("completed_path", &self.completed_path)
            .finish()
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct ClientTestResult {
    pub ok: bool,
    pub client_type: String,
    pub version: Option<String>,
    pub message: String,
}

#[derive(Debug, Clone)]
pub struct AddDownloadRequest {
    pub download_url: String,
    /// Optional raw `.torrent` file bytes pre-fetched by Marquee (e.g. from Prowlarr)
    /// so download clients behind VPNs/separate networks do not have to reach the indexer.
    pub torrent_bytes: Option<Vec<u8>>,
    pub title: String,
    pub category: String,
    pub tags: Vec<String>,
    pub paused: bool,
    pub seed_ratio_limit: Option<f64>,
    pub seed_time_limit_mins: Option<i32>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TorrentFileEntry {
    pub path: String,
    pub size_bytes: u64,
}

#[derive(Debug, Clone, Serialize)]
pub struct QueueItem {
    pub client_id: String,
    pub client_name: String,
    pub client_type: String,
    pub protocol: String,
    pub external_id: String,
    pub title: String,
    pub category: Option<String>,
    /// Multi-value labels/tags reported by clients that store category and tags together (e.g. Transmission).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub labels: Vec<String>,
    /// `queued` | `downloading` | `paused` | `verifying` | `repairing` | `unpacking` | `moving` | `seeding` | `completed` | `failed`
    pub status: String,
    /// Optional human-readable sub-stage detail (e.g. SABnzbd `action_line` or NZBGet `PostInfoText`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub status_detail: Option<String>,
    pub size_bytes: u64,
    pub remaining_bytes: u64,
    pub progress_pct: f64,
    pub download_speed_bps: u64,
    pub eta_seconds: Option<i64>,
    pub seed_ratio: Option<f64>,
    pub seed_time_secs: Option<i64>,
    pub is_metadata_stalled: bool,
    pub is_stalled: bool,
    pub seeder_count: Option<i32>,
    pub remote_output_path: Option<String>,
    pub mapped_output_path: Option<String>,
    pub error_message: Option<String>,
}

/// Apply the most specific matching Remote Path Mapping for a client URL/host.
pub fn apply_remote_path_mappings(
    client_base_url: &str,
    client_id: &str,
    remote_path: &str,
    mappings: &[remote_path_mappings::Model],
) -> String {
    let parsed_url = Url::parse(client_base_url).ok();
    let client_host = parsed_url
        .as_ref()
        .and_then(|u| u.host_str().map(str::to_ascii_lowercase))
        .unwrap_or_default();
    let client_host_port = parsed_url.as_ref().and_then(|u| {
        let host = u.host_str()?;
        u.port().map(|p| format!("{host}:{p}").to_ascii_lowercase())
    });

    let norm_remote = normalize_slashes(remote_path);
    let is_windows_remote = is_windows_drive_path(&norm_remote);

    let mut best: Option<(&remote_path_mappings::Model, usize, bool)> = None;
    for m in mappings {
        let host_matches = m.host == "*"
            || m.host.eq_ignore_ascii_case(&client_host)
            || client_host_port
                .as_deref()
                .is_some_and(|hp| m.host.eq_ignore_ascii_case(hp))
            || m.host == client_id
            || m.host.eq_ignore_ascii_case(client_base_url);
        if !host_matches {
            continue;
        }

        let prefix = normalize_slashes(&m.remote_path);
        let prefix_trimmed = prefix.trim_end_matches('/');
        if prefix_trimmed.is_empty() {
            continue;
        }

        let matches_prefix = if is_windows_remote && is_windows_drive_path(prefix_trimmed) {
            norm_remote.eq_ignore_ascii_case(prefix_trimmed)
                || (norm_remote.len() > prefix_trimmed.len()
                    && norm_remote.is_char_boundary(prefix_trimmed.len())
                    && norm_remote[..prefix_trimmed.len()].eq_ignore_ascii_case(prefix_trimmed)
                    && norm_remote[prefix_trimmed.len()..].starts_with('/'))
        } else {
            norm_remote == prefix_trimmed
                || norm_remote
                    .strip_prefix(prefix_trimmed)
                    .is_some_and(|rest| rest.starts_with('/'))
        };

        if matches_prefix {
            let len = prefix_trimmed.len();
            let is_specific = m.host != "*";
            if best.is_none_or(|(_, best_len, best_specific)| {
                len > best_len || (len == best_len && is_specific && !best_specific)
            }) {
                best = Some((m, len, is_specific));
            }
        }
    }

    if let Some((mapping, prefix_len, _)) = best {
        let local_prefix = normalize_slashes(&mapping.local_path);
        let local_trimmed = local_prefix.trim_end_matches('/');
        let remainder = &norm_remote[prefix_len..];
        if local_trimmed.is_empty() && remainder.is_empty() {
            return "/".to_string();
        }
        return format!("{local_trimmed}{remainder}");
    }

    remote_path.to_string()
}

fn is_windows_drive_path(p: &str) -> bool {
    let bytes = p.as_bytes();
    bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':'
}

fn normalize_slashes(p: &str) -> String {
    p.trim().replace('\\', "/")
}

/// Trim, drop empty entries, and deduplicate download client tags case-insensitively.
pub fn normalize_client_tags(tags: &[String]) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for raw in tags {
        let trimmed = raw.trim();
        if !trimmed.is_empty() && !out.iter().any(|existing| existing.eq_ignore_ascii_case(trimmed))
        {
            out.push(trimmed.to_string());
        }
    }
    out
}

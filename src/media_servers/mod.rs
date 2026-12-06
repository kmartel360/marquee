pub mod client;
pub mod plex_discovery;

pub use plex_discovery::PlexDiscoveryStore;

use anyhow::Result;
use chrono::{DateTime, Utc};
use futures::future::join_all;
use sea_orm::{ActiveModelTrait, ColumnTrait, DatabaseConnection, EntityTrait, QueryFilter, Set};
use serde::{Deserialize, Serialize};

use crate::{
    crypto::SecretKey,
    db::entities::media_servers,
    http_client::HttpClientFactory,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum MediaServerType {
    Plex,
    Jellyfin,
    Emby,
}

impl MediaServerType {
    pub fn parse(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "plex" => Some(Self::Plex),
            "jellyfin" => Some(Self::Jellyfin),
            "emby" => Some(Self::Emby),
            _ => None,
        }
    }

    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Plex => "plex",
            Self::Jellyfin => "jellyfin",
            Self::Emby => "emby",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum MediaServerEvent {
    Import,
    Upgrade,
    Rename,
    Delete,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct PathMapping {
    pub local_prefix: String,
    pub remote_prefix: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RemoteLibraryInfo {
    pub id: String,
    pub name: String,
    pub media_type: String,
    pub locations: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MediaServerTestResult {
    pub server_name: String,
    pub server_version: String,
    pub libraries: Vec<RemoteLibraryInfo>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MediaServerRefreshResult {
    pub server_id: String,
    pub server_name: String,
    pub server_type: String,
    pub status: String,
    pub detail: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MediaServerView {
    pub id: String,
    pub name: String,
    pub server_type: String,
    pub base_url: String,
    pub has_api_token: bool,
    pub allow_insecure_tls: bool,
    pub enabled: bool,
    pub notify_on_import: bool,
    pub notify_on_upgrade: bool,
    pub notify_on_rename: bool,
    pub notify_on_delete: bool,
    pub path_mappings: Vec<PathMapping>,
    pub server_name: Option<String>,
    pub server_version: Option<String>,
    pub last_status: Option<String>,
    pub last_error: Option<String>,
    pub last_synced_at: Option<DateTime<Utc>>,
}

impl MediaServerView {
    pub fn from_model(m: media_servers::Model) -> Self {
        let path_mappings: Vec<PathMapping> =
            serde_json::from_str(&m.path_mappings_json).unwrap_or_default();
        Self {
            id: m.id,
            name: m.name,
            server_type: m.server_type,
            base_url: m.base_url,
            has_api_token: m.api_token_enc.is_some(),
            allow_insecure_tls: m.allow_insecure_tls,
            enabled: m.enabled,
            notify_on_import: m.notify_on_import,
            notify_on_upgrade: m.notify_on_upgrade,
            notify_on_rename: m.notify_on_rename,
            notify_on_delete: m.notify_on_delete,
            path_mappings,
            server_name: m.server_name,
            server_version: m.server_version,
            last_status: m.last_status,
            last_error: m.last_error,
            last_synced_at: m.last_synced_at.map(|dt| dt.with_timezone(&Utc)),
        }
    }
}

/// Translate a local Marquee filesystem path to the media server's remote mount path
/// using longest-prefix matching.
pub fn apply_path_mappings(local_path: &str, mappings: &[PathMapping]) -> String {
    let normalized = local_path.replace('\\', "/");
    let mut best: Option<(&PathMapping, usize)> = None;

    for mapping in mappings {
        let lp = mapping.local_prefix.trim().replace('\\', "/");
        let lp_trimmed = lp.trim_end_matches('/');
        if lp_trimmed.is_empty() {
            continue;
        }
        let matches = normalized == lp_trimmed
            || normalized.starts_with(&format!("{lp_trimmed}/"));
        if matches && best.is_none_or(|(_, len)| lp_trimmed.len() > len) {
            best = Some((mapping, lp_trimmed.len()));
        }
    }

    if let Some((mapping, prefix_len)) = best {
        let rp = mapping
            .remote_prefix
            .trim()
            .replace('\\', "/")
            .trim_end_matches('/')
            .to_string();
        let rest = &normalized[prefix_len..];
        format!("{rp}{rest}")
    } else {
        normalized
    }
}

/// Trigger a targeted (or full) refresh on a single media server and persist its status.
pub async fn refresh_single_server(
    db: &DatabaseConnection,
    secret_key: &SecretKey,
    http: &HttpClientFactory,
    server: &media_servers::Model,
    local_path: Option<&str>,
    event: MediaServerEvent,
) -> Result<MediaServerRefreshResult> {
    let server_type = MediaServerType::parse(&server.server_type)
        .ok_or_else(|| anyhow::anyhow!("Unsupported media server type: {}", server.server_type))?;

    let token_res: Result<String> = match server.api_token_enc.as_deref() {
        Some(enc) => secret_key.decrypt(enc).map_err(|err| {
            tracing::warn!(
                server_id = %server.id,
                server_name = %server.name,
                error = %err,
                "failed to decrypt media server API token — re-enter credentials in Settings → Media Servers"
            );
            anyhow::anyhow!(
                "Failed to decrypt stored API token — re-enter credentials in Settings → Media Servers"
            )
        }),
        None => Ok(String::new()),
    };

    let mappings: Vec<PathMapping> =
        serde_json::from_str(&server.path_mappings_json).unwrap_or_default();
    let mapped_path = local_path.map(|p| apply_path_mappings(p, &mappings));

    let res = match token_res {
        Ok(token) => {
            client::refresh_library(
                http,
                server_type,
                &server.base_url,
                &token,
                server.allow_insecure_tls,
                mapped_path.as_deref(),
                event,
            )
            .await
        }
        Err(err) => Err(err),
    };

    let now = Utc::now().fixed_offset();
    let mut active: media_servers::ActiveModel = server.clone().into();
    active.last_synced_at = Set(Some(now));
    active.updated_at = Set(now);

    match res {
        Ok(detail) => {
            active.last_status = Set(Some("ok".to_string()));
            active.last_error = Set(None);
            let _ = active.update(db).await;
            crate::notifications::clear_health_issue(&format!("media_server:{}", server.id));
            Ok(MediaServerRefreshResult {
                server_id: server.id.clone(),
                server_name: server.name.clone(),
                server_type: server.server_type.clone(),
                status: "ok".to_string(),
                detail,
            })
        }
        Err(err) => {
            let msg: String = err.to_string().chars().take(500).collect();
            active.last_status = Set(Some("error".to_string()));
            active.last_error = Set(Some(msg.clone()));
            let _ = active.update(db).await;
            crate::notifications::dispatch_health_issue(
                db,
                secret_key,
                http,
                &format!("media_server:{}", server.id),
                format!("Media server refresh failed: {}", server.name),
                msg,
                vec![
                    ("Server", server.name.clone()),
                    ("Type", server.server_type.clone()),
                ],
            )
            .await;
            Err(err)
        }
    }
}

/// Fan out library refresh notifications to all enabled media servers matching the event type.
/// Designed to run asynchronously after import/upgrade/rename/delete without blocking the caller.
pub async fn notify_media_servers_on_event(
    db: &DatabaseConnection,
    secret_key: &SecretKey,
    http: &HttpClientFactory,
    local_path: Option<&str>,
    event: MediaServerEvent,
) -> Vec<MediaServerRefreshResult> {
    let mut query = media_servers::Entity::find().filter(media_servers::Column::Enabled.eq(true));
    query = match event {
        MediaServerEvent::Import => query.filter(media_servers::Column::NotifyOnImport.eq(true)),
        MediaServerEvent::Upgrade => query.filter(media_servers::Column::NotifyOnUpgrade.eq(true)),
        MediaServerEvent::Rename => query.filter(media_servers::Column::NotifyOnRename.eq(true)),
        MediaServerEvent::Delete => query.filter(media_servers::Column::NotifyOnDelete.eq(true)),
    };

    let Ok(servers) = query.all(db).await else {
        return Vec::new();
    };
    if servers.is_empty() {
        return Vec::new();
    }

    let futures = servers.into_iter().map(|srv| async move {
        match refresh_single_server(db, secret_key, http, &srv, local_path, event).await {
            Ok(outcome) => outcome,
            Err(err) => {
                tracing::warn!(
                    server_id = %srv.id,
                    server_name = %srv.name,
                    error = %err,
                    "media server library refresh failed"
                );
                MediaServerRefreshResult {
                    server_id: srv.id,
                    server_name: srv.name,
                    server_type: srv.server_type,
                    status: "error".to_string(),
                    detail: err.to_string(),
                }
            }
        }
    });

    join_all(futures).await
}

/// Convenience wrapper for import/upgrade callers.
pub async fn notify_media_servers_on_import(
    db: &DatabaseConnection,
    secret_key: &SecretKey,
    http: &HttpClientFactory,
    local_path: Option<&str>,
    is_upgrade: bool,
) -> Vec<MediaServerRefreshResult> {
    let event = if is_upgrade {
        MediaServerEvent::Upgrade
    } else {
        MediaServerEvent::Import
    };
    notify_media_servers_on_event(db, secret_key, http, local_path, event).await
}

/// Trigger a full library refresh on every enabled media server.
pub async fn refresh_all_enabled_servers(
    db: &DatabaseConnection,
    secret_key: &SecretKey,
    http: &HttpClientFactory,
) -> Vec<MediaServerRefreshResult> {
    let Ok(servers) = media_servers::Entity::find()
        .filter(media_servers::Column::Enabled.eq(true))
        .all(db)
        .await
    else {
        return Vec::new();
    };
    if servers.is_empty() {
        return Vec::new();
    }

    let futures = servers.into_iter().map(|srv| async move {
        match refresh_single_server(db, secret_key, http, &srv, None, MediaServerEvent::Import)
            .await
        {
            Ok(outcome) => outcome,
            Err(err) => MediaServerRefreshResult {
                server_id: srv.id,
                server_name: srv.name,
                server_type: srv.server_type,
                status: "error".to_string(),
                detail: err.to_string(),
            },
        }
    });

    join_all(futures).await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn path_mapping_prefers_longest_prefix() {
        let mappings = vec![
            PathMapping {
                local_prefix: "/data".to_string(),
                remote_prefix: "/media".to_string(),
            },
            PathMapping {
                local_prefix: "/data/movies".to_string(),
                remote_prefix: "/plex-movies".to_string(),
            },
        ];

        assert_eq!(
            apply_path_mappings("/data/movies/Dune (2024)/Dune.mkv", &mappings),
            "/plex-movies/Dune (2024)/Dune.mkv"
        );
        assert_eq!(
            apply_path_mappings("/data/tv/Show/S01E01.mkv", &mappings),
            "/media/tv/Show/S01E01.mkv"
        );
        assert_eq!(
            apply_path_mappings("/other/file.mkv", &mappings),
            "/other/file.mkv"
        );
    }
}

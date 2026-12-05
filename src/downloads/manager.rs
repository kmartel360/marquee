use anyhow::{Context, Result, bail};
use chrono::Utc;
use futures::future::join_all;
use sea_orm::{ActiveModelTrait, ColumnTrait, DatabaseConnection, EntityTrait, QueryFilter, QueryOrder, Set};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::{
    crypto::SecretKey,
    db::entities::{download_blocklist, download_clients, remote_path_mappings},
    http_client::HttpClientFactory,
};

use super::{
    AddDownloadRequest, ClientConnection, ClientTestResult, ClientType, QueueItem,
    apply_remote_path_mappings, clients,
};

#[derive(Debug, Clone, Deserialize)]
pub struct GrabReleaseRequest {
    /// `torrent` | `usenet` | `torznab` | `newznab`
    #[serde(default)]
    pub protocol: String,
    /// Optional server-side opaque token returned by interactive search (preferred over `download_url`).
    #[serde(default)]
    pub release_token: Option<String>,
    #[serde(default)]
    pub download_url: String,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub media_type: Option<String>,
    #[serde(default)]
    pub client_id: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct GrabReleaseResponse {
    pub client_id: String,
    pub client_name: String,
    pub client_type: String,
    pub category: String,
    pub external_id: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct ClientQueueHealth {
    pub client_id: String,
    pub client_name: String,
    pub client_type: String,
    pub ok: bool,
    pub items_count: usize,
    pub error: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct AggregatedQueueResponse {
    pub clients: Vec<ClientQueueHealth>,
    pub items: Vec<QueueItem>,
}

pub fn connection_from_model(
    m: &download_clients::Model,
    secret_key: &SecretKey,
) -> Result<ClientConnection> {
    let client_type = ClientType::parse(&m.client_type)
        .with_context(|| format!("Unsupported download client type '{}'", m.client_type))?;
    let secret = match m.secret_enc.as_deref() {
        Some(enc) => Some(secret_key.decrypt(enc)?),
        None => None,
    };
    Ok(ClientConnection {
        client_type,
        base_url: m.base_url.clone(),
        username: m.username.clone(),
        secret,
        ignore_tls_errors: m.ignore_tls_errors,
    })
}

pub async fn test_connection(
    http_factory: &HttpClientFactory,
    conn: &ClientConnection,
) -> Result<ClientTestResult> {
    let http = http_factory.build(conn.ignore_tls_errors, None)?;
    match conn.client_type {
        ClientType::Qbittorrent => clients::qbittorrent::test(&http, conn).await,
        ClientType::Transmission => clients::transmission::test(&http, conn).await,
        ClientType::Deluge => clients::deluge::test(&http, conn).await,
        ClientType::Sabnzbd => clients::sabnzbd::test(&http, conn).await,
        ClientType::Nzbget => clients::nzbget::test(&http, conn).await,
    }
}

pub async fn grab_release(
    db: &DatabaseConnection,
    secret_key: &SecretKey,
    http_factory: &HttpClientFactory,
    req: GrabReleaseRequest,
) -> Result<GrabReleaseResponse> {
    if req.download_url.trim().is_empty() {
        bail!("Download URL is required");
    }

    let protocol = match req.protocol.trim().to_ascii_lowercase().as_str() {
        "torrent" | "torznab" => "torrent",
        "usenet" | "newznab" => "usenet",
        other => bail!("Unsupported download protocol '{other}'"),
    };

    let client_row = if let Some(cid) = req.client_id.as_deref().filter(|s| !s.is_empty()) {
        download_clients::Entity::find_by_id(cid)
            .one(db)
            .await?
            .with_context(|| format!("Download client '{cid}' not found"))?
    } else {
        download_clients::Entity::find()
            .filter(download_clients::Column::Enabled.eq(true))
            .filter(download_clients::Column::Protocol.eq(protocol))
            .order_by_asc(download_clients::Column::Priority)
            .one(db)
            .await?
            .with_context(|| {
                format!(
                    "No enabled '{protocol}' download client configured. Add one in Settings → Download Clients."
                )
            })?
    };

    let conn = connection_from_model(&client_row, secret_key)?;
    let http = http_factory.build(conn.ignore_tls_errors, None)?;

    let category = match req.media_type.as_deref().unwrap_or("movies") {
        "tv" | "series" => client_row.category_tv.clone(),
        "anime" => client_row.category_anime.clone(),
        _ => client_row.category_movies.clone(),
    };
    let tags: Vec<String> = serde_json::from_str(&client_row.tags_json).unwrap_or_default();

    let add_req = AddDownloadRequest {
        download_url: req.download_url.trim().to_string(),
        title: req.title.trim().to_string(),
        category: category.clone(),
        tags,
        paused: client_row.add_paused,
    };

    let external_id = match conn.client_type {
        ClientType::Qbittorrent => clients::qbittorrent::add_download(&http, &conn, &add_req).await?,
        ClientType::Transmission => clients::transmission::add_download(&http, &conn, &add_req).await?,
        ClientType::Deluge => clients::deluge::add_download(&http, &conn, &add_req).await?,
        ClientType::Sabnzbd => clients::sabnzbd::add_download(&http, &conn, &add_req).await?,
        ClientType::Nzbget => clients::nzbget::add_download(&http, &conn, &add_req).await?,
    };

    Ok(GrabReleaseResponse {
        client_id: client_row.id,
        client_name: client_row.name,
        client_type: client_row.client_type,
        category,
        external_id,
    })
}

pub async fn fetch_all_queues(
    db: &DatabaseConnection,
    secret_key: &SecretKey,
    http_factory: &HttpClientFactory,
) -> Result<AggregatedQueueResponse> {
    let enabled_clients = download_clients::Entity::find()
        .filter(download_clients::Column::Enabled.eq(true))
        .order_by_asc(download_clients::Column::Priority)
        .all(db)
        .await?;

    let mappings = remote_path_mappings::Entity::find().all(db).await?;

    let futures = enabled_clients.into_iter().map(|row| {
        let secret_key = secret_key.clone();
        let http_factory = http_factory.clone();
        async move {
            let conn = match connection_from_model(&row, &secret_key) {
                Ok(c) => c,
                Err(e) => return (row, Err(e)),
            };
            let http = match http_factory.build(conn.ignore_tls_errors, None) {
                Ok(h) => h,
                Err(e) => return (row, Err(e)),
            };
            let res = match conn.client_type {
                ClientType::Qbittorrent => {
                    clients::qbittorrent::fetch_queue(&http, &conn, &row.id, &row.name).await
                }
                ClientType::Transmission => {
                    clients::transmission::fetch_queue(&http, &conn, &row.id, &row.name).await
                }
                ClientType::Deluge => {
                    clients::deluge::fetch_queue(&http, &conn, &row.id, &row.name).await
                }
                ClientType::Sabnzbd => {
                    clients::sabnzbd::fetch_queue(&http, &conn, &row.id, &row.name).await
                }
                ClientType::Nzbget => {
                    clients::nzbget::fetch_queue(&http, &conn, &row.id, &row.name).await
                }
            };
            (row, res)
        }
    });

    let results = join_all(futures).await;
    let mut client_health = Vec::new();
    let mut all_items = Vec::new();
    let now = Utc::now().fixed_offset();

    for (row, res) in results {
        let mut active: download_clients::ActiveModel = row.clone().into();
        active.last_checked_at = Set(Some(now));
        active.updated_at = Set(now);

        match res {
            Ok(mut items) => {
                for item in &mut items {
                    if let Some(ref remote) = item.remote_output_path {
                        item.mapped_output_path = Some(apply_remote_path_mappings(
                            &row.base_url,
                            &row.id,
                            remote,
                            &mappings,
                        ));
                    }
                }
                let count = items.len();
                active.last_error = Set(None);
                let _ = active.update(db).await;

                client_health.push(ClientQueueHealth {
                    client_id: row.id,
                    client_name: row.name,
                    client_type: row.client_type,
                    ok: true,
                    items_count: count,
                    error: None,
                });
                all_items.extend(items);
            }
            Err(err) => {
                let msg = err.to_string();
                active.last_error = Set(Some(msg.chars().take(500).collect()));
                let _ = active.update(db).await;

                client_health.push(ClientQueueHealth {
                    client_id: row.id,
                    client_name: row.name,
                    client_type: row.client_type,
                    ok: false,
                    items_count: 0,
                    error: Some(msg),
                });
            }
        }
    }

    Ok(AggregatedQueueResponse {
        clients: client_health,
        items: all_items,
    })
}

#[allow(clippy::too_many_arguments)]
pub async fn remove_queue_item(
    db: &DatabaseConnection,
    secret_key: &SecretKey,
    http_factory: &HttpClientFactory,
    client_id: &str,
    external_id: &str,
    delete_files: bool,
    blocklist: bool,
    release_title: Option<String>,
    reason: Option<String>,
) -> Result<()> {
    let client_row = download_clients::Entity::find_by_id(client_id)
        .one(db)
        .await?
        .with_context(|| format!("Download client '{client_id}' not found"))?;

    let conn = connection_from_model(&client_row, secret_key)?;
    let http = http_factory.build(conn.ignore_tls_errors, None)?;

    match conn.client_type {
        ClientType::Qbittorrent => {
            clients::qbittorrent::remove_download(&http, &conn, external_id, delete_files).await?
        }
        ClientType::Transmission => {
            clients::transmission::remove_download(&http, &conn, external_id, delete_files).await?
        }
        ClientType::Deluge => {
            clients::deluge::remove_download(&http, &conn, external_id, delete_files).await?
        }
        ClientType::Sabnzbd => {
            clients::sabnzbd::remove_download(&http, &conn, external_id, delete_files).await?
        }
        ClientType::Nzbget => {
            clients::nzbget::remove_download(&http, &conn, external_id, delete_files).await?
        }
    }

    if blocklist {
        download_blocklist::ActiveModel {
            id: Set(Uuid::new_v4().to_string()),
            media_item_id: Set(None),
            indexer_name: Set(None),
            protocol: Set(client_row.protocol),
            release_title: Set(release_title.unwrap_or_else(|| external_id.to_string())),
            download_id: Set(Some(external_id.to_string())),
            reason: Set(reason.unwrap_or_else(|| "manual_blocklist".to_string())),
            created_at: Set(Utc::now().fixed_offset()),
        }
        .insert(db)
        .await?;
    }

    Ok(())
}

use anyhow::{Context, Result, bail};
use chrono::Utc;
use futures::future::join_all;
use sea_orm::{ActiveModelTrait, ColumnTrait, DatabaseConnection, EntityTrait, QueryFilter, QueryOrder, Set};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::{
    automation::config::load_automation_config,
    crypto::SecretKey,
    db::entities::{
        activity_history, download_blocklist, download_clients, indexers, remote_path_mappings,
        tracked_downloads,
    },
    events::{AppEvent, EventBus},
    http_client::HttpClientFactory,
    notifications::{NotificationEvent, NotificationPayload, dispatch_notification},
};

use super::{
    AddDownloadRequest, ClientConnection, ClientTestResult, ClientType, QueueItem,
    TorrentFileEntry, apply_remote_path_mappings, clients,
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
    #[serde(default)]
    pub media_item_id: Option<String>,
    #[serde(default)]
    pub version_target_id: Option<String>,
    #[serde(default)]
    pub episode_ids: Vec<String>,
    #[serde(default)]
    pub indexer_id: Option<String>,
    #[serde(default)]
    pub indexer_name: Option<String>,
    #[serde(default)]
    pub quality: Option<String>,
    #[serde(default)]
    pub custom_format_score: Option<i32>,
    #[serde(default)]
    pub size_bytes: Option<i64>,
}

#[derive(Debug, Clone, Serialize)]
pub struct GrabReleaseResponse {
    pub tracked_download_id: String,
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
        completed_path: m.seed_relocate_path.clone(),
    })
}

pub async fn test_connection(
    http_factory: &HttpClientFactory,
    conn: &ClientConnection,
) -> Result<ClientTestResult> {
    let http = http_factory.build_no_redirects(conn.ignore_tls_errors, None)?;
    match conn.client_type {
        ClientType::Qbittorrent => clients::qbittorrent::test(&http, conn).await,
        ClientType::Transmission => clients::transmission::test(&http, conn).await,
        ClientType::Deluge => clients::deluge::test(&http, conn).await,
        ClientType::Rtorrent => clients::rtorrent::test(&http, conn).await,
        ClientType::TorrentBlackhole | ClientType::UsenetBlackhole => {
            clients::blackhole::test(conn).await
        }
        ClientType::Sabnzbd => clients::sabnzbd::test(&http, conn).await,
        ClientType::Nzbget => clients::nzbget::test(&http, conn).await,
    }
}

pub async fn grab_release(
    db: &DatabaseConnection,
    secret_key: &SecretKey,
    http_factory: &HttpClientFactory,
    events: Option<&EventBus>,
    req: GrabReleaseRequest,
) -> Result<GrabReleaseResponse> {
    if req.download_url.trim().is_empty() {
        bail!("Download URL is required");
    }

    let protocol = match req.protocol.trim().to_ascii_lowercase().as_str() {
        "torrent" | "torznab" | "torrent_rss" => "torrent",
        "usenet" | "newznab" => "usenet",
        other => bail!("Unsupported download protocol '{other}'"),
    };

    // Resolve per-indexer Download Client override when caller did not specify an explicit client_id.
    let mut preferred_client_id = req
        .client_id
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string);
    if preferred_client_id.is_none()
        && let Some(idx_id) = req.indexer_id.as_deref().filter(|s| !s.is_empty())
        && let Ok(Some(idx_row)) = indexers::Entity::find_by_id(idx_id).one(db).await
        && let Some(override_cid) = idx_row
            .download_client_id
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
    {
        // Only apply override if the target client still exists, is enabled, and matches protocol.
        if let Ok(Some(target_client)) = download_clients::Entity::find_by_id(override_cid)
            .one(db)
            .await
            && target_client.enabled
            && target_client.protocol == protocol
        {
            preferred_client_id = Some(target_client.id);
        }
    }

    let client_row = if let Some(cid) = preferred_client_id.as_deref() {
        let row = download_clients::Entity::find_by_id(cid)
            .one(db)
            .await?
            .with_context(|| format!("Download client '{cid}' not found"))?;
        if !row.enabled {
            bail!("Download client '{}' is disabled", row.name);
        }
        if row.protocol != protocol {
            bail!(
                "Download client '{}' uses protocol '{}' and cannot handle '{}' downloads",
                row.name,
                row.protocol,
                protocol
            );
        }
        row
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
    let http = http_factory.build_no_redirects(conn.ignore_tls_errors, None)?;

    let category = match req.media_type.as_deref().unwrap_or("movies") {
        "tv" | "series" => client_row.category_tv.clone(),
        "anime" => client_row.category_anime.clone(),
        _ => client_row.category_movies.clone(),
    };
    let tags: Vec<String> = serde_json::from_str(&client_row.tags_json).unwrap_or_default();

    // Resolve effective torrent seed limits: indexer override -> global fallback -> None
    let mut indexer_name = req
        .indexer_name
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string);
    let mut seed_ratio_limit: Option<f64> = None;
    let mut seed_time_limit_mins: Option<i32> = None;
    let mut indexer_allow_insecure_tls = false;

    let clean_title = req.title.trim().to_string();
    let is_tv_season_pack = req.episode_ids.len() > 1
        || (matches!(req.media_type.as_deref(), Some("tv" | "series" | "anime"))
            && looks_like_season_pack(&clean_title));

    if let Some(idx_id) = req.indexer_id.as_deref().filter(|s| !s.is_empty())
        && let Ok(Some(idx_row)) = indexers::Entity::find_by_id(idx_id).one(db).await
    {
        indexer_allow_insecure_tls = idx_row.allow_insecure_tls;
        if indexer_name.is_none() {
            indexer_name = Some(idx_row.name);
        }
        if protocol == "torrent" {
            seed_ratio_limit = idx_row.seed_ratio_limit;
            seed_time_limit_mins = if is_tv_season_pack {
                idx_row
                    .season_pack_seed_time_mins
                    .or(idx_row.seed_time_limit_mins)
            } else {
                idx_row.seed_time_limit_mins
            };
        }
    }

    if protocol == "torrent" && (seed_ratio_limit.is_none() || seed_time_limit_mins.is_none()) {
        let auto_cfg = load_automation_config(db, secret_key)
            .await
            .unwrap_or_default();
        if seed_ratio_limit.is_none() {
            seed_ratio_limit = auto_cfg.default_seed_ratio_limit;
        }
        if seed_time_limit_mins.is_none() {
            seed_time_limit_mins = auto_cfg.default_seed_time_limit_mins;
        }
    }

    let trimmed_download_url = req.download_url.trim();
    if !trimmed_download_url.to_ascii_lowercase().starts_with("magnet:") {
        crate::http_client::reject_cloud_metadata_url(trimmed_download_url)?;
    }

    let (resolved_url, torrent_bytes) = if protocol == "torrent" {
        match clients::resolve_torrent_payload(
            http_factory,
            trimmed_download_url,
            indexer_allow_insecure_tls,
        )
        .await?
        {
            clients::ResolvedTorrentPayload::Url(u) => (u, None),
            clients::ResolvedTorrentPayload::TorrentBytes(bytes) => {
                (trimmed_download_url.to_string(), Some(bytes))
            }
        }
    } else {
        (trimmed_download_url.to_string(), None)
    };

    let add_req = AddDownloadRequest {
        download_url: resolved_url,
        torrent_bytes,
        title: clean_title.clone(),
        category: category.clone(),
        tags,
        paused: client_row.add_paused,
        seed_ratio_limit,
        seed_time_limit_mins,
    };

    let external_id = match conn.client_type {
        ClientType::Qbittorrent => clients::qbittorrent::add_download(&http, &conn, &add_req).await?,
        ClientType::Transmission => clients::transmission::add_download(&http, &conn, &add_req).await?,
        ClientType::Deluge => clients::deluge::add_download(&http, &conn, &add_req).await?,
        ClientType::Rtorrent => clients::rtorrent::add_download(&http, &conn, &add_req).await?,
        ClientType::TorrentBlackhole | ClientType::UsenetBlackhole => {
            // Blackhole follows redirects manually so it can enforce per-hop SSRF checks
            // and capture HTTP -> magnet: redirects.
            let bh_http = http_factory.build_no_redirects(conn.ignore_tls_errors, None)?;
            clients::blackhole::add_download(&bh_http, &conn, &add_req).await?
        }
        ClientType::Sabnzbd => clients::sabnzbd::add_download(&http, &conn, &add_req).await?,
        ClientType::Nzbget => clients::nzbget::add_download(&http, &conn, &add_req).await?,
    };

    let now = Utc::now().fixed_offset();
    let tracked_id = Uuid::new_v4().to_string();
    let episode_ids_json =
        serde_json::to_string(&req.episode_ids).unwrap_or_else(|_| "[]".to_string());

    tracked_downloads::ActiveModel {
        id: Set(tracked_id.clone()),
        client_id: Set(client_row.id.clone()),
        external_id: Set(external_id.clone()),
        protocol: Set(protocol.to_string()),
        category: Set(Some(category.clone()).filter(|c| !c.is_empty())),
        release_title: Set(clean_title.clone()),
        indexer_id: Set(req.indexer_id.clone()),
        indexer_name: Set(indexer_name.clone()),
        media_item_id: Set(req.media_item_id.clone()),
        version_target_id: Set(req.version_target_id.clone()),
        episode_ids_json: Set(episode_ids_json.clone()),
        quality: Set(req.quality.clone()),
        custom_format_score: Set(req.custom_format_score),
        size_bytes: Set(req.size_bytes),
        state: Set("queued".to_string()),
        status_message: Set(None),
        retry_count: Set(0),
        fallback_triggered: Set(false),
        files_checked: Set(false),
        stalled_since: Set(None),
        grabbed_at: Set(now),
        imported_at: Set(None),
        updated_at: Set(now),
    }
    .insert(db)
    .await?;

    let details_json = serde_json::json!({
        "client_id": client_row.id,
        "client_type": client_row.client_type,
        "category": category,
        "external_id": external_id,
        "seed_ratio_limit": seed_ratio_limit,
        "seed_time_limit_mins": seed_time_limit_mins,
    })
    .to_string();

    let first_episode_id = req.episode_ids.first().cloned();
    activity_history::ActiveModel {
        id: Set(Uuid::new_v4().to_string()),
        event_type: Set("grabbed".to_string()),
        media_item_id: Set(req.media_item_id),
        version_target_id: Set(req.version_target_id.clone()),
        episode_id: Set(first_episode_id),
        tracked_download_id: Set(Some(tracked_id.clone())),
        source_title: Set(clean_title.clone()),
        quality: Set(req.quality),
        custom_format_score: Set(req.custom_format_score),
        protocol: Set(Some(protocol.to_string())),
        indexer_name: Set(indexer_name),
        download_client_name: Set(Some(client_row.name.clone())),
        details_json: Set(details_json),
        created_at: Set(now),
    }
    .insert(db)
    .await?;

    // Cancel any stale pending delayed grabs for the same slot so they won't double-grab later.
    if let Some(vt_id) = req.version_target_id.as_deref().filter(|s| !s.is_empty()) {
        let _ = crate::automation::delay::supersede_pending_for_slot(db, vt_id, &episode_ids_json)
            .await;
    }

    let payload = NotificationPayload::new(
        NotificationEvent::Grab,
        format!("Grabbed: {clean_title}"),
        format!("Sent release to {}.", client_row.name),
        Some(serde_json::json!({
            "title": clean_title,
            "client_name": client_row.name,
            "protocol": protocol,
            "tracked_download_id": tracked_id,
        })),
    );
    let notif_db = db.clone();
    let notif_key = secret_key.clone();
    let notif_http = http_factory.clone();
    tokio::spawn(async move {
        dispatch_notification(&notif_db, &notif_key, &notif_http, payload).await;
    });

    if let Some(bus) = events {
        bus.publish(AppEvent::QueueUpdated);
    }

    Ok(GrabReleaseResponse {
        tracked_download_id: tracked_id,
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
            let http = match http_factory.build_no_redirects(conn.ignore_tls_errors, None) {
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
                ClientType::Rtorrent => {
                    clients::rtorrent::fetch_queue(&http, &conn, &row.id, &row.name).await
                }
                ClientType::TorrentBlackhole | ClientType::UsenetBlackhole => {
                    clients::blackhole::fetch_queue(&conn, &row.id, &row.name).await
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
        let prev_error = row.last_error.clone();
        let last_checked_stale = row
            .last_checked_at
            .is_none_or(|dt| (now.signed_duration_since(dt)).num_seconds() >= 60);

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
                if prev_error.is_some() || last_checked_stale {
                    let mut active: download_clients::ActiveModel = row.clone().into();
                    active.last_checked_at = Set(Some(now));
                    active.updated_at = Set(now);
                    active.last_error = Set(None);
                    let _ = active.update(db).await;
                }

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
                let msg = crate::indexers::client::redact_url_secrets(&err.to_string());
                let truncated: String = msg.chars().take(500).collect();
                if prev_error.as_deref() != Some(truncated.as_str()) || last_checked_stale {
                    let mut active: download_clients::ActiveModel = row.clone().into();
                    active.last_checked_at = Set(Some(now));
                    active.updated_at = Set(now);
                    active.last_error = Set(Some(truncated));
                    let _ = active.update(db).await;
                }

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

/// Remove a completed or failed download from the underlying download client only,
/// without mutating `tracked_downloads` or inserting a duplicate `"removed"` row in
/// `activity_history` (used by automated CDH post-import and failure cleanup).
pub async fn cleanup_queue_item_in_client(
    db: &DatabaseConnection,
    secret_key: &SecretKey,
    http_factory: &HttpClientFactory,
    client_id: &str,
    external_id: &str,
    delete_files: bool,
) -> Result<download_clients::Model> {
    let client_row = download_clients::Entity::find_by_id(client_id)
        .one(db)
        .await?
        .with_context(|| format!("Download client '{client_id}' not found"))?;

    let conn = connection_from_model(&client_row, secret_key)?;
    let http = http_factory.build_no_redirects(conn.ignore_tls_errors, None)?;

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
        ClientType::Rtorrent => {
            clients::rtorrent::remove_download(&http, &conn, external_id, delete_files).await?
        }
        ClientType::TorrentBlackhole | ClientType::UsenetBlackhole => {
            clients::blackhole::remove_download(&conn, external_id, delete_files).await?
        }
        ClientType::Sabnzbd => {
            clients::sabnzbd::remove_download(&http, &conn, external_id, delete_files).await?
        }
        ClientType::Nzbget => {
            clients::nzbget::remove_download(&http, &conn, external_id, delete_files).await?
        }
    }

    Ok(client_row)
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
    let client_row = cleanup_queue_item_in_client(
        db,
        secret_key,
        http_factory,
        client_id,
        external_id,
        delete_files,
    )
    .await?;

    // Mark any matching active/stuck tracked_downloads row as removed so it stops
    // consuming max_active_downloads, clears stale Needs Manual Import banners,
    // and no longer blocks automated re-grabs.
    let mut active_rows = tracked_downloads::Entity::find()
        .filter(tracked_downloads::Column::ClientId.eq(client_id))
        .filter(tracked_downloads::Column::ExternalId.eq(external_id))
        .filter(tracked_downloads::Column::State.is_in([
            "queued",
            "downloading",
            "relocating",
            "importing",
            "needs_manual_import",
        ]))
        .all(db)
        .await?;
    // Fallback for clients (e.g. qBittorrent / rTorrent HTTP .torrent adds) where external_id
    // hasn't been backfilled by CDH yet: match unlinked rows for this client by release_title.
    if active_rows.is_empty()
        && let Some(title) = release_title.as_deref().map(str::trim).filter(|s| !s.is_empty())
    {
        let unlinked = tracked_downloads::Entity::find()
            .filter(tracked_downloads::Column::ClientId.eq(client_id))
            .filter(tracked_downloads::Column::ExternalId.is_null())
            .filter(tracked_downloads::Column::State.is_in([
                "queued",
                "downloading",
                "relocating",
                "importing",
                "needs_manual_import",
                "failed",
            ]))
            .all(db)
            .await?;
        active_rows = unlinked
            .into_iter()
            .filter(|r| r.release_title.trim().eq_ignore_ascii_case(title))
            .collect();
    }
    let first_media_item_id = active_rows
        .iter()
        .find_map(|r| r.media_item_id.clone());
    let first_version_target_id = active_rows
        .iter()
        .find_map(|r| r.version_target_id.clone());
    let first_indexer_name = active_rows
        .iter()
        .find_map(|r| r.indexer_name.clone());
    let first_quality = active_rows.iter().find_map(|r| r.quality.clone());
    let first_tracked_title = active_rows
        .iter()
        .find_map(|r| {
            let t = r.release_title.trim();
            (!t.is_empty()).then(|| t.to_string())
        });
    let now_fixed = Utc::now().fixed_offset();
    for row in active_rows {
        let mut active: tracked_downloads::ActiveModel = row.into();
        active.state = Set("removed".to_string());
        active.status_message = Set(Some(
            reason
                .clone()
                .unwrap_or_else(|| "Removed from download client".to_string()),
        ));
        active.updated_at = Set(now_fixed);
        let _ = active.update(db).await;
    }

    let resolved_title = release_title
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .or(first_tracked_title)
        .unwrap_or_else(|| external_id.to_string());
    let resolved_reason = reason
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or(if blocklist {
            "manual_blocklist"
        } else {
            "Removed from download client"
        })
        .to_string();

    if blocklist {
        let existing_bl = download_blocklist::Entity::find()
            .all(db)
            .await
            .unwrap_or_default();
        let already_blocked = existing_bl.iter().any(|b| {
            b.download_id.as_deref() == Some(external_id)
                || b.release_title.trim().eq_ignore_ascii_case(&resolved_title)
        });
        if !already_blocked {
            download_blocklist::ActiveModel {
                id: Set(Uuid::new_v4().to_string()),
                media_item_id: Set(first_media_item_id.clone()),
                indexer_name: Set(first_indexer_name.clone()),
                protocol: Set(client_row.protocol.clone()),
                release_title: Set(resolved_title.clone()),
                download_id: Set(Some(external_id.to_string())),
                reason: Set(resolved_reason.clone()),
                created_at: Set(now_fixed),
            }
            .insert(db)
            .await?;
        }
    }

    let _ = activity_history::ActiveModel {
        id: Set(Uuid::new_v4().to_string()),
        event_type: Set(if blocklist { "blocklisted" } else { "removed" }.to_string()),
        media_item_id: Set(first_media_item_id),
        version_target_id: Set(first_version_target_id),
        episode_id: Set(None),
        tracked_download_id: Set(None),
        source_title: Set(resolved_title),
        quality: Set(first_quality),
        custom_format_score: Set(None),
        protocol: Set(Some(client_row.protocol)),
        indexer_name: Set(first_indexer_name),
        download_client_name: Set(Some(client_row.name)),
        details_json: Set(serde_json::json!({
            "external_id": external_id,
            "delete_files": delete_files,
            "blocklist": blocklist,
            "reason": resolved_reason,
        })
        .to_string()),
        created_at: Set(now_fixed),
    }
    .insert(db)
    .await;

    Ok(())
}

pub async fn relocate_queue_item(
    db: &DatabaseConnection,
    secret_key: &SecretKey,
    http_factory: &HttpClientFactory,
    client_id: &str,
    external_id: &str,
    destination_path: &str,
) -> Result<()> {
    let client_row = download_clients::Entity::find_by_id(client_id)
        .one(db)
        .await?
        .with_context(|| format!("Download client '{client_id}' not found"))?;

    let conn = connection_from_model(&client_row, secret_key)?;
    let http = http_factory.build_no_redirects(conn.ignore_tls_errors, None)?;

    match conn.client_type {
        ClientType::Qbittorrent => {
            clients::qbittorrent::relocate_download(&http, &conn, external_id, destination_path)
                .await
        }
        ClientType::Transmission => {
            clients::transmission::relocate_download(&http, &conn, external_id, destination_path)
                .await
        }
        ClientType::Deluge => {
            clients::deluge::relocate_download(&http, &conn, external_id, destination_path).await
        }
        ClientType::Rtorrent => {
            clients::rtorrent::relocate_download(&http, &conn, external_id, destination_path).await
        }
        ClientType::Sabnzbd
        | ClientType::Nzbget
        | ClientType::TorrentBlackhole
        | ClientType::UsenetBlackhole => {
            bail!("Seed relocation is only supported for RPC torrent download clients")
        }
    }
}

pub async fn fetch_torrent_files(
    db: &DatabaseConnection,
    secret_key: &SecretKey,
    http_factory: &HttpClientFactory,
    client_id: &str,
    external_id: &str,
) -> Result<Vec<TorrentFileEntry>> {
    let client_row = download_clients::Entity::find_by_id(client_id)
        .one(db)
        .await?
        .with_context(|| format!("Download client '{client_id}' not found"))?;

    let conn = connection_from_model(&client_row, secret_key)?;
    let http = http_factory.build_no_redirects(conn.ignore_tls_errors, None)?;

    match conn.client_type {
        ClientType::Qbittorrent => {
            clients::qbittorrent::fetch_torrent_files(&http, &conn, external_id).await
        }
        ClientType::Transmission => {
            clients::transmission::fetch_torrent_files(&http, &conn, external_id).await
        }
        ClientType::Deluge => {
            clients::deluge::fetch_torrent_files(&http, &conn, external_id).await
        }
        ClientType::Rtorrent => {
            clients::rtorrent::fetch_torrent_files(&http, &conn, external_id).await
        }
        ClientType::Sabnzbd
        | ClientType::Nzbget
        | ClientType::TorrentBlackhole
        | ClientType::UsenetBlackhole => Ok(Vec::new()),
    }
}

fn looks_like_season_pack(title: &str) -> bool {
    let parsed = crate::library::parser::parse_release_name(title);
    if parsed.season.is_some() && parsed.episode.is_none() {
        return true;
    }
    let lower = title.to_ascii_lowercase();
    lower.contains("complete.series")
        || lower.contains("complete series")
        || lower.contains("season.pack")
        || lower.contains("season pack")
}

use anyhow::{Context, Result, bail};
use reqwest::header::{COOKIE, SET_COOKIE};
use serde::Deserialize;

use crate::downloads::{
    AddDownloadRequest, ClientConnection, ClientTestResult, QueueItem, TorrentFileEntry,
};

#[derive(Deserialize)]
struct QbitTorrentFile {
    name: String,
    #[serde(default)]
    size: u64,
}

#[derive(Deserialize)]
struct QbitTorrentInfo {
    hash: String,
    name: String,
    #[serde(default)]
    category: String,
    #[serde(default)]
    state: String,
    #[serde(default)]
    size: i64,
    #[serde(default)]
    amount_left: i64,
    #[serde(default)]
    progress: f64,
    #[serde(default)]
    dlspeed: i64,
    #[serde(default)]
    eta: i64,
    #[serde(default)]
    ratio: Option<f64>,
    #[serde(default)]
    seeding_time: Option<i64>,
    #[serde(default)]
    num_seeds: Option<i32>,
    #[serde(default)]
    content_path: String,
    #[serde(default)]
    save_path: String,
}

async fn login(http: &reqwest::Client, conn: &ClientConnection) -> Result<Option<String>> {
    let username = conn.username.as_deref().unwrap_or("").trim();
    let password = conn.secret.as_deref().unwrap_or("");
    if username.is_empty() && password.is_empty() {
        return Ok(None);
    }

    let url = format!("{}/api/v2/auth/login", conn.base_url.trim_end_matches('/'));
    let res = http
        .post(&url)
        .form(&[("username", username), ("password", password)])
        .send()
        .await
        .map_err(|e| e.without_url())
        .with_context(|| format!("qBittorrent login request failed at {}", crate::indexers::client::redact_url_secrets(&url)))?;

    if !res.status().is_success() {
        bail!("qBittorrent login returned HTTP {}", res.status());
    }

    let cookie = res
        .headers()
        .get_all(SET_COOKIE)
        .iter()
        .filter_map(|v| v.to_str().ok())
        .filter_map(|s| s.split(';').next())
        .find(|pair| pair.starts_with("SID="))
        .map(str::to_string);

    let body = res.text().await.unwrap_or_default();
    if body.trim().eq_ignore_ascii_case("Fails.") {
        bail!("qBittorrent rejected credentials");
    }

    Ok(cookie)
}

pub async fn test(http: &reqwest::Client, conn: &ClientConnection) -> Result<ClientTestResult> {
    let cookie = login(http, conn).await?;
    let url = format!("{}/api/v2/app/version", conn.base_url.trim_end_matches('/'));
    let mut req = http.get(&url);
    if let Some(c) = &cookie {
        req = req.header(COOKIE, c);
    }

    let res = req
        .send()
        .await
        .map_err(|e| e.without_url())
        .context("qBittorrent version probe failed")?;
    if !res.status().is_success() {
        bail!("qBittorrent version endpoint returned HTTP {}", res.status());
    }
    let version = res.text().await.unwrap_or_default().trim().to_string();
    Ok(ClientTestResult {
        ok: true,
        client_type: "qbittorrent".to_string(),
        version: Some(version.clone()),
        message: format!("Connected to qBittorrent {version}"),
    })
}

pub async fn add_download(
    http: &reqwest::Client,
    conn: &ClientConnection,
    add: &AddDownloadRequest,
) -> Result<Option<String>> {
    let cookie = login(http, conn).await?;
    let url = format!("{}/api/v2/torrents/add", conn.base_url.trim_end_matches('/'));

    let mut form: Vec<(&str, String)> = vec![("urls", add.download_url.clone())];
    if !add.category.trim().is_empty() {
        form.push(("category", add.category.clone()));
    }
    let clean_tags = crate::downloads::normalize_client_tags(&add.tags);
    if !clean_tags.is_empty() {
        form.push(("tags", clean_tags.join(",")));
    }
    if add.paused {
        form.push(("paused", "true".to_string()));
    }
    if let Some(ratio) = add.seed_ratio_limit.filter(|r| *r >= 0.0) {
        form.push(("ratioLimit", format!("{ratio:.2}")));
    }
    if let Some(mins) = add.seed_time_limit_mins.filter(|m| *m >= 0) {
        form.push(("seedingTimeLimit", mins.to_string()));
    }

    let mut req = http.post(&url).form(&form);
    if let Some(c) = &cookie {
        req = req.header(COOKIE, c);
    }
    let res = req
        .send()
        .await
        .map_err(|e| e.without_url())
        .context("qBittorrent add torrent failed")?;
    if !res.status().is_success() {
        bail!("qBittorrent add returned HTTP {}", res.status());
    }
    let body = res.text().await.unwrap_or_default();
    if body.trim().eq_ignore_ascii_case("Fails.") {
        bail!("qBittorrent rejected torrent URL");
    }
    Ok(None)
}

pub async fn fetch_queue(
    http: &reqwest::Client,
    conn: &ClientConnection,
    client_id: &str,
    client_name: &str,
) -> Result<Vec<QueueItem>> {
    let cookie = login(http, conn).await?;
    let url = format!("{}/api/v2/torrents/info", conn.base_url.trim_end_matches('/'));
    let mut req = http.get(&url);
    if let Some(c) = &cookie {
        req = req.header(COOKIE, c);
    }

    let res = req
        .send()
        .await
        .map_err(|e| e.without_url())
        .context("qBittorrent queue fetch failed")?;
    if !res.status().is_success() {
        bail!("qBittorrent torrents/info returned HTTP {}", res.status());
    }
    let rows: Vec<QbitTorrentInfo> = res.json().await.context("Invalid qBittorrent JSON")?;

    Ok(rows
        .into_iter()
        .map(|t| {
            let is_metadata_stalled = t.state == "metaDL";
            let is_stalled = t.state == "stalledDL";
            let status = map_state(&t.state, t.progress);
            let output_path = if !t.content_path.is_empty() {
                Some(t.content_path)
            } else if !t.save_path.is_empty() {
                Some(t.save_path)
            } else {
                None
            };
            let error_message = if status == "failed" {
                Some(format!("qBittorrent state: {}", t.state))
            } else {
                None
            };
            QueueItem {
                client_id: client_id.to_string(),
                client_name: client_name.to_string(),
                client_type: "qbittorrent".to_string(),
                protocol: "torrent".to_string(),
                external_id: t.hash,
                title: t.name,
                category: if t.category.is_empty() {
                    None
                } else {
                    Some(t.category)
                },
                labels: Vec::new(),
                status: status.to_string(),
                size_bytes: t.size.max(0) as u64,
                remaining_bytes: t.amount_left.max(0) as u64,
                progress_pct: (t.progress * 100.0).clamp(0.0, 100.0),
                download_speed_bps: t.dlspeed.max(0) as u64,
                eta_seconds: if t.eta > 0 && t.eta < 8_640_000 {
                    Some(t.eta)
                } else {
                    None
                },
                seed_ratio: t.ratio.filter(|r| *r >= 0.0),
                seed_time_secs: t.seeding_time.filter(|s| *s >= 0),
                is_metadata_stalled,
                is_stalled,
                seeder_count: t.num_seeds.filter(|s| *s >= 0),
                remote_output_path: output_path,
                mapped_output_path: None,
                error_message,
            }
        })
        .collect())
}

pub async fn remove_download(
    http: &reqwest::Client,
    conn: &ClientConnection,
    external_id: &str,
    delete_files: bool,
) -> Result<()> {
    let cookie = login(http, conn).await?;
    let url = format!("{}/api/v2/torrents/delete", conn.base_url.trim_end_matches('/'));
    let mut req = http.post(&url).form(&[
        ("hashes", external_id),
        ("deleteFiles", if delete_files { "true" } else { "false" }),
    ]);
    if let Some(c) = &cookie {
        req = req.header(COOKIE, c);
    }
    let res = req
        .send()
        .await
        .map_err(|e| e.without_url())
        .context("qBittorrent delete failed")?;
    if !res.status().is_success() {
        bail!("qBittorrent delete returned HTTP {}", res.status());
    }
    Ok(())
}

pub async fn fetch_torrent_files(
    http: &reqwest::Client,
    conn: &ClientConnection,
    external_id: &str,
) -> Result<Vec<TorrentFileEntry>> {
    let cookie = login(http, conn).await?;
    let url = format!(
        "{}/api/v2/torrents/files",
        conn.base_url.trim_end_matches('/')
    );
    let mut req = http.get(&url).query(&[("hash", external_id)]);
    if let Some(c) = &cookie {
        req = req.header(COOKIE, c);
    }
    let res = req
        .send()
        .await
        .map_err(|e| e.without_url())
        .context("qBittorrent torrents/files request failed")?;
    if !res.status().is_success() {
        bail!("qBittorrent torrents/files returned HTTP {}", res.status());
    }
    let rows: Vec<QbitTorrentFile> = res
        .json()
        .await
        .context("Invalid qBittorrent files JSON")?;
    Ok(rows
        .into_iter()
        .map(|f| TorrentFileEntry {
            path: f.name,
            size_bytes: f.size,
        })
        .collect())
}

pub async fn relocate_download(
    http: &reqwest::Client,
    conn: &ClientConnection,
    external_id: &str,
    destination_path: &str,
) -> Result<()> {
    let cookie = login(http, conn).await?;
    let url = format!(
        "{}/api/v2/torrents/setLocation",
        conn.base_url.trim_end_matches('/')
    );
    let mut req = http
        .post(&url)
        .form(&[("hashes", external_id), ("location", destination_path)]);
    if let Some(c) = &cookie {
        req = req.header(COOKIE, c);
    }
    let res = req
        .send()
        .await
        .map_err(|e| e.without_url())
        .context("qBittorrent setLocation failed")?;
    if !res.status().is_success() {
        bail!("qBittorrent setLocation returned HTTP {}", res.status());
    }
    Ok(())
}

fn map_state(state: &str, progress: f64) -> &'static str {
    match state {
        "error" | "missingFiles" => "failed",
        "moving" => "moving",
        "pausedDL" | "stoppedDL" => "paused",
        "pausedUP" | "stoppedUP" => "completed",
        "uploading" | "stalledUP" | "forcedUP" | "queuedUP" => "seeding",
        "queuedDL" | "checkingDL" | "metaDL" | "allocating" => "queued",
        "downloading" | "forcedDL" | "stalledDL" => "downloading",
        _ if progress >= 1.0 => "completed",
        _ => "downloading",
    }
}

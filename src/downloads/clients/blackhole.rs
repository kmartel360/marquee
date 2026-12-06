use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};

use crate::downloads::{
    AddDownloadRequest, ClientConnection, ClientTestResult, ClientType, QueueItem,
};
use crate::library::fs::inspect_path;

const MAX_BLACKHOLE_FILE_BYTES: usize = 16 * 1024 * 1024;

fn sanitize_filename_stem(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    for ch in raw.chars() {
        if ch.is_control() || matches!(ch, '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|') {
            out.push('_');
        } else {
            out.push(ch);
        }
    }
    let trimmed = out.trim().trim_matches('.');
    let truncated: String = trimmed.chars().take(180).collect();
    if truncated.is_empty() {
        "marquee-download".to_string()
    } else {
        truncated
    }
}

pub async fn test(conn: &ClientConnection) -> Result<ClientTestResult> {
    let watch_raw = conn.base_url.trim();
    if watch_raw.is_empty() {
        bail!("Watch folder path is required");
    }
    let watch_health = inspect_path(watch_raw);
    if !watch_health.exists || !watch_health.is_dir {
        bail!("Watch folder does not exist or is not a directory: {watch_raw}");
    }
    if !watch_health.writable {
        bail!("Watch folder is not writable: {watch_raw}");
    }

    if let Some(completed_raw) = conn
        .completed_path
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        let comp_health = inspect_path(completed_raw);
        if !comp_health.exists || !comp_health.is_dir {
            bail!("Completed folder does not exist or is not a directory: {completed_raw}");
        }
        if !comp_health.readable {
            bail!("Completed folder is not readable: {completed_raw}");
        }
    }

    let label = match conn.client_type {
        ClientType::TorrentBlackhole => "Torrent Blackhole",
        ClientType::UsenetBlackhole => "Usenet Blackhole",
        _ => "Blackhole",
    };

    Ok(ClientTestResult {
        ok: true,
        client_type: conn.client_type.as_str().to_string(),
        version: None,
        message: format!("{label} watch folder ready: {watch_raw}"),
    })
}

pub async fn add_download(
    http: &reqwest::Client,
    conn: &ClientConnection,
    add: &AddDownloadRequest,
) -> Result<Option<String>> {
    let watch_dir = Path::new(conn.base_url.trim());
    if !watch_dir.is_dir() {
        bail!(
            "Blackhole watch folder does not exist: {}",
            watch_dir.display()
        );
    }

    let target_dir: PathBuf = if !add.category.trim().is_empty() {
        let cat_dir = watch_dir.join(sanitize_filename_stem(add.category.trim()));
        if cat_dir.is_dir() {
            cat_dir
        } else {
            watch_dir.to_path_buf()
        }
    } else {
        watch_dir.to_path_buf()
    };

    let stem = sanitize_filename_stem(&add.title);
    let url = add.download_url.trim();

    let (ext, bytes): (&str, Vec<u8>) =
        if conn.client_type == ClientType::TorrentBlackhole && url.starts_with("magnet:") {
            ("magnet", url.as_bytes().to_vec())
        } else {
            let res = http
                .get(url)
                .send()
                .await
                .map_err(|e| e.without_url())
                .context("Failed to fetch release file for Blackhole")?;
            if !res.status().is_success() {
                bail!("Release download returned HTTP {}", res.status());
            }
            let data = res
                .bytes()
                .await
                .map_err(|e| e.without_url())
                .context("Failed to read release file bytes")?;
            if data.len() > MAX_BLACKHOLE_FILE_BYTES {
                bail!("Release file exceeds 16 MB Blackhole limit");
            }
            let ext = match conn.client_type {
                ClientType::UsenetBlackhole => "nzb",
                _ => "torrent",
            };
            (ext, data.to_vec())
        };

    let dest_path = target_dir.join(format!("{stem}.{ext}"));
    let tmp_path = target_dir.join(format!(".{stem}.{ext}.tmp"));
    tokio::fs::write(&tmp_path, &bytes)
        .await
        .with_context(|| format!("Failed to write Blackhole temp file {}", tmp_path.display()))?;
    tokio::fs::rename(&tmp_path, &dest_path)
        .await
        .with_context(|| format!("Failed to finalize Blackhole file {}", dest_path.display()))?;

    Ok(Some(stem))
}

pub async fn fetch_queue(
    conn: &ClientConnection,
    client_id: &str,
    client_name: &str,
) -> Result<Vec<QueueItem>> {
    let Some(completed_raw) = conn
        .completed_path
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    else {
        return Ok(Vec::new());
    };

    let completed_dir = Path::new(completed_raw);
    if !completed_dir.is_dir() {
        bail!("Blackhole completed folder does not exist: {completed_raw}");
    }

    let mut entries = tokio::fs::read_dir(completed_dir)
        .await
        .with_context(|| format!("Failed to read completed folder {completed_raw}"))?;
    let mut items = Vec::new();

    while let Some(entry) = entries.next_entry().await? {
        let name = entry.file_name().to_string_lossy().to_string();
        if name.starts_with('.') {
            continue;
        }
        let lower = name.to_ascii_lowercase();
        if lower.ends_with(".part")
            || lower.ends_with(".tmp")
            || lower.ends_with(".!qb")
            || lower.ends_with(".torrent")
            || lower.ends_with(".nzb")
            || lower.ends_with(".magnet")
        {
            continue;
        }

        let path = entry.path();
        let size_bytes = entry
            .metadata()
            .await
            .map(|m| if m.is_file() { m.len() } else { 0 })
            .unwrap_or(0);

        items.push(QueueItem {
            client_id: client_id.to_string(),
            client_name: client_name.to_string(),
            client_type: conn.client_type.as_str().to_string(),
            protocol: conn.client_type.protocol().to_string(),
            external_id: name.clone(),
            title: name,
            category: None,
            labels: Vec::new(),
            status: "completed".to_string(),
            size_bytes,
            remaining_bytes: 0,
            progress_pct: 100.0,
            download_speed_bps: 0,
            eta_seconds: None,
            seed_ratio: None,
            seed_time_secs: None,
            is_metadata_stalled: false,
            is_stalled: false,
            seeder_count: None,
            remote_output_path: Some(path.to_string_lossy().to_string()),
            mapped_output_path: None,
            error_message: None,
        });
    }

    Ok(items)
}

pub async fn remove_download(
    conn: &ClientConnection,
    external_id: &str,
    delete_files: bool,
) -> Result<()> {
    if !delete_files {
        return Ok(());
    }
    let Some(completed_raw) = conn
        .completed_path
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    else {
        return Ok(());
    };

    let base = tokio::fs::canonicalize(completed_raw).await?;
    let candidate = base.join(external_id);
    if !candidate.exists() {
        return Ok(());
    }
    let resolved = tokio::fs::canonicalize(&candidate).await?;
    if !resolved.starts_with(&base) || resolved == base {
        bail!("Refusing to delete path outside Blackhole completed folder");
    }

    if resolved.is_dir() {
        tokio::fs::remove_dir_all(&resolved).await?;
    } else {
        tokio::fs::remove_file(&resolved).await?;
    }
    Ok(())
}

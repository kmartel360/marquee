use anyhow::{Context, Result, bail};
use serde_json::Value;

use crate::downloads::{AddDownloadRequest, ClientConnection, ClientTestResult, QueueItem};

fn api_url(base_url: &str) -> String {
    let trimmed = base_url.trim().trim_end_matches('/');
    if trimmed.ends_with("/api") {
        trimmed.to_string()
    } else {
        format!("{trimmed}/api")
    }
}

async fn sab_get(
    http: &reqwest::Client,
    conn: &ClientConnection,
    params: &[(&str, String)],
) -> Result<Value> {
    let url = api_url(&conn.base_url);
    let mut query: Vec<(&str, String)> = vec![("output", "json".to_string())];
    if let Some(key) = conn.secret.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        query.push(("apikey", key.to_string()));
    }
    query.extend_from_slice(params);

    let res = http
        .get(&url)
        .query(&query)
        .send()
        .await
        .map_err(|e| e.without_url())
        .with_context(|| format!("SABnzbd request failed at {}", crate::indexers::client::redact_url_secrets(&url)))?;
    if !res.status().is_success() {
        bail!("SABnzbd returned HTTP {}", res.status());
    }

    let val: Value = res
        .json()
        .await
        .map_err(|e| e.without_url())
        .context("Invalid SABnzbd JSON")?;
    if let Some(err) = val.get("error").and_then(Value::as_str) {
        bail!("SABnzbd error: {err}");
    }
    Ok(val)
}

pub async fn test(http: &reqwest::Client, conn: &ClientConnection) -> Result<ClientTestResult> {
    let val = sab_get(http, conn, &[("mode", "version".to_string())]).await?;
    let version = val
        .get("version")
        .and_then(Value::as_str)
        .unwrap_or("unknown")
        .to_string();

    // `mode=version` is unauthenticated in SABnzbd and succeeds even with an invalid API key.
    // Probe `mode=queue` (limit=1) so Test Connection actually validates the Full API Key.
    let q_val = sab_get(
        http,
        conn,
        &[("mode", "queue".to_string()), ("limit", "1".to_string())],
    )
    .await
    .context("SABnzbd reachable, but authenticated queue check failed (check Full API Key)")?;
    if q_val.get("queue").is_none() {
        bail!("SABnzbd queue response missing 'queue' object (check Full API Key)");
    }

    Ok(ClientTestResult {
        ok: true,
        client_type: "sabnzbd".to_string(),
        version: Some(version.clone()),
        message: format!("Connected to SABnzbd {version}"),
    })
}

pub async fn add_download(
    http: &reqwest::Client,
    conn: &ClientConnection,
    add: &AddDownloadRequest,
) -> Result<Option<String>> {
    let mut params = vec![
        ("mode", "addurl".to_string()),
        ("name", add.download_url.clone()),
        ("nzbname", add.title.clone()),
    ];
    if !add.category.trim().is_empty() {
        params.push(("cat", add.category.clone()));
    }
    if add.paused {
        params.push(("priority", "-2".to_string()));
    }

    let val = sab_get(http, conn, &params).await?;
    if val.get("status").and_then(Value::as_bool) == Some(false) {
        bail!("SABnzbd rejected NZB URL");
    }
    let nzo_id = val
        .get("nzo_ids")
        .and_then(Value::as_array)
        .and_then(|arr| arr.first())
        .and_then(Value::as_str)
        .map(str::to_string);
    Ok(nzo_id)
}

pub async fn fetch_queue(
    http: &reqwest::Client,
    conn: &ClientConnection,
    client_id: &str,
    client_name: &str,
) -> Result<Vec<QueueItem>> {
    let mut items = Vec::new();

    // 1. Active queue
    let q_val = sab_get(http, conn, &[("mode", "queue".to_string())]).await?;
    let speed_bps = q_val
        .get("queue")
        .and_then(|q| q.get("kbpersec"))
        .and_then(parse_f64_field)
        .map(|kb| (kb * 1024.0) as u64)
        .unwrap_or(0);

    if let Some(slots) = q_val
        .get("queue")
        .and_then(|q| q.get("slots"))
        .and_then(Value::as_array)
    {
        // SABnzbd reports one aggregate download speed (`queue.kbpersec`) across the client.
        // Assign it only to the first actively downloading slot so multi-slot sums don't multiply it.
        let mut assigned_speed = false;
        for s in slots {
            let nzo_id = s
                .get("nzo_id")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string();
            let mb = s.get("mb").and_then(parse_f64_field).unwrap_or(0.0);
            let mbleft = s.get("mbleft").and_then(parse_f64_field).unwrap_or(0.0);
            let pct = s.get("percentage").and_then(parse_f64_field).unwrap_or(0.0);
            let raw_status = s.get("status").and_then(Value::as_str).unwrap_or("");
            let status = match raw_status {
                "Paused" => "paused",
                "Queued" => "queued",
                _ => "downloading",
            };
            let slot_speed = if status == "downloading" && !assigned_speed {
                assigned_speed = true;
                speed_bps
            } else {
                0
            };
            let eta_seconds = s
                .get("timeleft")
                .and_then(Value::as_str)
                .and_then(parse_sab_timeleft)
                .filter(|&secs| secs > 0);

            items.push(QueueItem {
                client_id: client_id.to_string(),
                client_name: client_name.to_string(),
                client_type: "sabnzbd".to_string(),
                protocol: "usenet".to_string(),
                external_id: nzo_id,
                title: s
                    .get("filename")
                    .and_then(Value::as_str)
                    .unwrap_or("Unknown")
                    .to_string(),
                category: s.get("cat").and_then(Value::as_str).map(str::to_string),
                labels: Vec::new(),
                status: status.to_string(),
                size_bytes: (mb.max(0.0) * 1024.0 * 1024.0) as u64,
                remaining_bytes: (mbleft.max(0.0) * 1024.0 * 1024.0) as u64,
                progress_pct: pct.clamp(0.0, 100.0),
                download_speed_bps: slot_speed,
                eta_seconds,
                seed_ratio: None,
                seed_time_secs: None,
                is_metadata_stalled: false,
                is_stalled: false,
                seeder_count: None,
                remote_output_path: None,
                mapped_output_path: None,
                error_message: None,
            });
        }
    }

    // 2. Recent history (completed & failed jobs)
    if let Ok(h_val) = sab_get(
        http,
        conn,
        &[("mode", "history".to_string()), ("limit", "30".to_string())],
    )
    .await
        && let Some(slots) = h_val
            .get("history")
            .and_then(|h| h.get("slots"))
            .and_then(Value::as_array)
    {
        for s in slots {
            let nzo_id = s
                .get("nzo_id")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string();
            let raw_status = s.get("status").and_then(Value::as_str).unwrap_or("");
            let status = if raw_status.eq_ignore_ascii_case("Failed") {
                "failed"
            } else if raw_status.eq_ignore_ascii_case("Completed") {
                "completed"
            } else {
                // History items in Verifying / Repairing / Extracting / Moving have finished downloading.
                "unpacking"
            };
            let fail_msg = s
                .get("fail_message")
                .and_then(Value::as_str)
                .filter(|m| !m.is_empty())
                .map(str::to_string);
            let bytes = s.get("bytes").and_then(Value::as_u64).unwrap_or(0);

            items.push(QueueItem {
                client_id: client_id.to_string(),
                client_name: client_name.to_string(),
                client_type: "sabnzbd".to_string(),
                protocol: "usenet".to_string(),
                external_id: nzo_id,
                title: s
                    .get("name")
                    .and_then(Value::as_str)
                    .unwrap_or("Unknown")
                    .to_string(),
                category: s.get("category").and_then(Value::as_str).map(str::to_string),
                labels: Vec::new(),
                status: status.to_string(),
                size_bytes: bytes,
                remaining_bytes: 0,
                progress_pct: if status == "failed" { 0.0 } else { 100.0 },
                download_speed_bps: 0,
                eta_seconds: None,
                seed_ratio: None,
                seed_time_secs: None,
                is_metadata_stalled: false,
                is_stalled: false,
                seeder_count: None,
                remote_output_path: s
                    .get("storage")
                    .and_then(Value::as_str)
                    .filter(|p| !p.is_empty())
                    .map(str::to_string),
                mapped_output_path: None,
                error_message: fail_msg,
            });
        }
    }

    Ok(items)
}

pub async fn remove_download(
    http: &reqwest::Client,
    conn: &ClientConnection,
    external_id: &str,
    delete_files: bool,
) -> Result<()> {
    let del_files = if delete_files { "1" } else { "0" };
    let queue_res = sab_get(
        http,
        conn,
        &[
            ("mode", "queue".to_string()),
            ("name", "delete".to_string()),
            ("value", external_id.to_string()),
            ("del_files", del_files.to_string()),
        ],
    )
    .await;
    let hist_res = sab_get(
        http,
        conn,
        &[
            ("mode", "history".to_string()),
            ("name", "delete".to_string()),
            ("value", external_id.to_string()),
            ("del_files", del_files.to_string()),
        ],
    )
    .await;
    let queue_ok = queue_res
        .as_ref()
        .ok()
        .and_then(|v| v.get("status").and_then(Value::as_bool))
        .unwrap_or(false);
    let hist_ok = hist_res
        .as_ref()
        .ok()
        .and_then(|v| v.get("status").and_then(Value::as_bool))
        .unwrap_or(false);
    if !queue_ok && !hist_ok {
        queue_res?;
        hist_res?;
        bail!("SABnzbd did not delete item '{external_id}' from queue or history");
    }
    Ok(())
}

fn parse_f64_field(v: &Value) -> Option<f64> {
    v.as_f64()
        .or_else(|| v.as_str().and_then(|s| s.parse::<f64>().ok()))
}

/// Parses SABnzbd's `timeleft` string (`HH:MM:SS` or `D:HH:MM:SS`) into total seconds.
fn parse_sab_timeleft(raw: &str) -> Option<i64> {
    let parts: Vec<i64> = raw
        .trim()
        .split(':')
        .map(|p| p.trim().parse::<i64>().ok())
        .collect::<Option<Vec<_>>>()?;
    match parts.as_slice() {
        [h, m, s] => Some(h.saturating_mul(3600) + m.saturating_mul(60) + s),
        [d, h, m, s] => {
            Some(d.saturating_mul(86400) + h.saturating_mul(3600) + m.saturating_mul(60) + s)
        }
        _ => None,
    }
}

use anyhow::{Context, Result, bail};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::downloads::{AddDownloadRequest, ClientConnection, ClientTestResult, QueueItem};

#[derive(Deserialize)]
struct NzbgetRpcResponse {
    result: Option<Value>,
    error: Option<Value>,
}

fn rpc_url(base_url: &str) -> String {
    let trimmed = base_url.trim().trim_end_matches('/');
    if trimmed.ends_with("/jsonrpc") {
        trimmed.to_string()
    } else {
        format!("{trimmed}/jsonrpc")
    }
}

async fn rpc_call(
    http: &reqwest::Client,
    conn: &ClientConnection,
    method: &str,
    params: Value,
) -> Result<Value> {
    let url = rpc_url(&conn.base_url);
    let mut req = http.post(&url).json(&json!({
        "version": "1.1",
        "method": method,
        "params": params
    }));
    if let Some(u) = conn.username.as_deref().filter(|s| !s.is_empty()) {
        req = req.basic_auth(u, conn.secret.as_deref());
    }

    let res = req
        .send()
        .await
        .map_err(|e| e.without_url())
        .with_context(|| format!("NZBGet RPC '{method}' failed"))?;
    if !res.status().is_success() {
        bail!("NZBGet RPC '{method}' returned HTTP {}", res.status());
    }

    let parsed: NzbgetRpcResponse = res
        .json()
        .await
        .map_err(|e| e.without_url())
        .context("Invalid NZBGet JSON")?;
    if let Some(err) = parsed.error {
        bail!("NZBGet RPC '{method}' error: {err}");
    }
    Ok(parsed.result.unwrap_or(Value::Null))
}

pub async fn test(http: &reqwest::Client, conn: &ClientConnection) -> Result<ClientTestResult> {
    let val = rpc_call(http, conn, "version", json!([])).await?;
    let version = val.as_str().unwrap_or("unknown").to_string();
    Ok(ClientTestResult {
        ok: true,
        client_type: "nzbget".to_string(),
        version: Some(version.clone()),
        message: format!("Connected to NZBGet {version}"),
    })
}

pub async fn add_download(
    http: &reqwest::Client,
    conn: &ClientConnection,
    add: &AddDownloadRequest,
) -> Result<Option<String>> {
    let filename = if add.title.ends_with(".nzb") {
        add.title.clone()
    } else {
        format!("{}.nzb", add.title)
    };
    let val = rpc_call(
        http,
        conn,
        "append",
        json!([
            filename,
            add.download_url,
            add.category,
            0,
            false,
            add.paused,
            "",
            0,
            "SCORE",
            []
        ]),
    )
    .await?;

    let id = val
        .as_i64()
        .filter(|&n| n > 0)
        .map(|n| n.to_string());
    Ok(id)
}

pub async fn fetch_queue(
    http: &reqwest::Client,
    conn: &ClientConnection,
    client_id: &str,
    client_name: &str,
) -> Result<Vec<QueueItem>> {
    let mut items = Vec::new();

    // 1. Active queue via listgroups (propagate connectivity/auth errors)
    let groups_val = rpc_call(http, conn, "listgroups", json!([0])).await?;
    if let Some(groups) = groups_val.as_array() {
        for g in groups {
            let nzb_id = g
                .get("NZBID")
                .and_then(Value::as_i64)
                .unwrap_or(0)
                .to_string();
            let total_mb = g.get("FileSizeMB").and_then(Value::as_u64).unwrap_or(0);
            let rem_mb = g.get("RemainingSizeMB").and_then(Value::as_u64).unwrap_or(0);
            let pct = if total_mb > 0 {
                ((total_mb.saturating_sub(rem_mb)) as f64 / total_mb as f64) * 100.0
            } else {
                0.0
            };
            let raw_status = g.get("Status").and_then(Value::as_str).unwrap_or("");
            let status = match raw_status {
                "PAUSED" => "paused",
                "QUEUED" => "queued",
                _ => "downloading",
            };

            items.push(QueueItem {
                client_id: client_id.to_string(),
                client_name: client_name.to_string(),
                client_type: "nzbget".to_string(),
                protocol: "usenet".to_string(),
                external_id: nzb_id,
                title: g
                    .get("NZBName")
                    .and_then(Value::as_str)
                    .unwrap_or("Unknown")
                    .to_string(),
                category: g
                    .get("Category")
                    .and_then(Value::as_str)
                    .filter(|s| !s.is_empty())
                    .map(str::to_string),
                labels: Vec::new(),
                status: status.to_string(),
                size_bytes: total_mb * 1024 * 1024,
                remaining_bytes: rem_mb * 1024 * 1024,
                progress_pct: pct.clamp(0.0, 100.0),
                download_speed_bps: 0,
                eta_seconds: None,
                seed_ratio: None,
                seed_time_secs: None,
                is_metadata_stalled: false,
                is_stalled: false,
                seeder_count: None,
                remote_output_path: g
                    .get("DestDir")
                    .and_then(Value::as_str)
                    .filter(|s| !s.is_empty())
                    .map(str::to_string),
                mapped_output_path: None,
                error_message: None,
            });
        }
    }

    // 2. History (completed & failed)
    if let Ok(hist_val) = rpc_call(http, conn, "history", json!([false])).await
        && let Some(hist) = hist_val.as_array()
    {
        for h in hist.iter().take(30) {
            let nzb_id = h
                .get("NZBID")
                .and_then(Value::as_i64)
                .unwrap_or(0)
                .to_string();
            let raw_status = h.get("Status").and_then(Value::as_str).unwrap_or("");
            if raw_status.starts_with("DELETED") {
                continue;
            }
            let status = if raw_status.starts_with("FAILURE") {
                "failed"
            } else if raw_status.starts_with("SUCCESS") {
                "completed"
            } else {
                "queued"
            };
            let total_mb = h.get("FileSizeMB").and_then(Value::as_u64).unwrap_or(0);

            items.push(QueueItem {
                client_id: client_id.to_string(),
                client_name: client_name.to_string(),
                client_type: "nzbget".to_string(),
                protocol: "usenet".to_string(),
                external_id: nzb_id,
                title: h
                    .get("Name")
                    .and_then(Value::as_str)
                    .unwrap_or("Unknown")
                    .to_string(),
                category: h
                    .get("Category")
                    .and_then(Value::as_str)
                    .filter(|s| !s.is_empty())
                    .map(str::to_string),
                labels: Vec::new(),
                status: status.to_string(),
                size_bytes: total_mb * 1024 * 1024,
                remaining_bytes: 0,
                progress_pct: if status == "completed" { 100.0 } else { 0.0 },
                download_speed_bps: 0,
                eta_seconds: None,
                seed_ratio: None,
                seed_time_secs: None,
                is_metadata_stalled: false,
                is_stalled: false,
                seeder_count: None,
                remote_output_path: h
                    .get("FinalDir")
                    .and_then(Value::as_str)
                    .filter(|s| !s.is_empty())
                    .or_else(|| {
                        h.get("DestDir")
                            .and_then(Value::as_str)
                            .filter(|s| !s.is_empty())
                    })
                    .map(str::to_string),
                mapped_output_path: None,
                error_message: if status == "failed" {
                    Some(format!("NZBGet status: {raw_status}"))
                } else {
                    None
                },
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
    let id_num: i64 = external_id
        .parse()
        .context("NZBGet external_id must be a numeric NZBID")?;
    let (group_cmd, hist_cmd) = if delete_files {
        ("GroupFinalDelete", "HistoryFinalDelete")
    } else {
        ("GroupDelete", "HistoryDelete")
    };
    let group_res = rpc_call(http, conn, "editqueue", json!([group_cmd, "", [id_num]])).await;
    let hist_res = rpc_call(http, conn, "editqueue", json!([hist_cmd, "", [id_num]])).await;
    let group_ok = matches!(&group_res, Ok(v) if v.as_bool() == Some(true));
    let hist_ok = matches!(&hist_res, Ok(v) if v.as_bool() == Some(true));
    if !group_ok && !hist_ok {
        group_res?;
        hist_res?;
        bail!("NZBGet editqueue returned false for NZBID {id_num}");
    }
    Ok(())
}

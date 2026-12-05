use anyhow::{Context, Result, bail};
use reqwest::StatusCode;
use serde::Deserialize;
use serde_json::{Value, json};

use crate::downloads::{AddDownloadRequest, ClientConnection, ClientTestResult, QueueItem};

const SESSION_HEADER: &str = "X-Transmission-Session-Id";

#[derive(Deserialize)]
struct RpcResponse {
    result: String,
    #[serde(default)]
    arguments: Value,
}

fn rpc_url(base_url: &str) -> String {
    let trimmed = base_url.trim().trim_end_matches('/');
    if trimmed.ends_with("/transmission/rpc") {
        trimmed.to_string()
    } else {
        format!("{trimmed}/transmission/rpc")
    }
}

async fn rpc_call(
    http: &reqwest::Client,
    conn: &ClientConnection,
    method: &str,
    arguments: Value,
) -> Result<Value> {
    let url = rpc_url(&conn.base_url);
    let payload = json!({ "method": method, "arguments": arguments });

    let send = |session_id: Option<&str>| {
        let mut req = http.post(&url).json(&payload);
        if let Some(u) = conn.username.as_deref().filter(|s| !s.is_empty()) {
            req = req.basic_auth(u, conn.secret.as_deref());
        }
        if let Some(sid) = session_id {
            req = req.header(SESSION_HEADER, sid);
        }
        req.send()
    };

    let mut res = send(None)
        .await
        .map_err(|e| e.without_url())
        .context("Transmission RPC request failed")?;
    if res.status() == StatusCode::CONFLICT {
        let sid = res
            .headers()
            .get(SESSION_HEADER)
            .and_then(|v| v.to_str().ok())
            .map(str::to_string)
            .context("Transmission 409 missing X-Transmission-Session-Id header")?;
        res = send(Some(&sid))
            .await
            .map_err(|e| e.without_url())
            .context("Transmission RPC retry failed")?;
    }

    if !res.status().is_success() {
        bail!("Transmission RPC returned HTTP {}", res.status());
    }

    let parsed: RpcResponse = res.json().await.context("Invalid Transmission JSON")?;
    if parsed.result != "success" {
        bail!("Transmission RPC error: {}", parsed.result);
    }
    Ok(parsed.arguments)
}

pub async fn test(http: &reqwest::Client, conn: &ClientConnection) -> Result<ClientTestResult> {
    let args = rpc_call(http, conn, "session-get", json!({})).await?;
    let version = args
        .get("version")
        .and_then(Value::as_str)
        .unwrap_or("unknown")
        .to_string();
    Ok(ClientTestResult {
        ok: true,
        client_type: "transmission".to_string(),
        version: Some(version.clone()),
        message: format!("Connected to Transmission {version}"),
    })
}

pub async fn add_download(
    http: &reqwest::Client,
    conn: &ClientConnection,
    add: &AddDownloadRequest,
) -> Result<Option<String>> {
    let mut args = json!({
        "filename": add.download_url,
        "paused": add.paused,
    });
    let mut labels = add.tags.clone();
    if !add.category.trim().is_empty() && !labels.contains(&add.category) {
        labels.push(add.category.clone());
    }
    if !labels.is_empty() {
        args["labels"] = json!(labels);
    }

    let resp = rpc_call(http, conn, "torrent-add", args).await?;
    let hash = resp
        .get("torrent-added")
        .or_else(|| resp.get("torrent-duplicate"))
        .and_then(|t| t.get("hashString"))
        .and_then(Value::as_str)
        .map(str::to_string);
    Ok(hash)
}

pub async fn fetch_queue(
    http: &reqwest::Client,
    conn: &ClientConnection,
    client_id: &str,
    client_name: &str,
) -> Result<Vec<QueueItem>> {
    let args = rpc_call(
        http,
        conn,
        "torrent-get",
        json!({
            "fields": [
                "id", "hashString", "name", "status", "totalSize",
                "leftUntilDone", "percentDone", "rateDownload", "eta",
                "downloadDir", "error", "errorString", "labels"
            ]
        }),
    )
    .await?;

    let torrents = args
        .get("torrents")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();

    Ok(torrents
        .into_iter()
        .map(|t| {
            let hash = t
                .get("hashString")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string();
            let name = t
                .get("name")
                .and_then(Value::as_str)
                .unwrap_or("Unknown")
                .to_string();
            let err_code = t.get("error").and_then(Value::as_i64).unwrap_or(0);
            let err_str = t
                .get("errorString")
                .and_then(Value::as_str)
                .filter(|s| !s.is_empty())
                .map(str::to_string);
            let status_num = t.get("status").and_then(Value::as_i64).unwrap_or(0);
            let pct = t.get("percentDone").and_then(Value::as_f64).unwrap_or(0.0);
            let status = if err_code > 0 {
                "failed"
            } else {
                match status_num {
                    0 if pct >= 1.0 => "completed",
                    0 => "paused",
                    1..=3 => "queued",
                    4 => "downloading",
                    5 | 6 => "seeding",
                    _ => "downloading",
                }
            };
            let category = t
                .get("labels")
                .and_then(Value::as_array)
                .and_then(|arr| arr.first())
                .and_then(Value::as_str)
                .map(str::to_string);
            let download_dir = t
                .get("downloadDir")
                .and_then(Value::as_str)
                .filter(|s| !s.is_empty())
                .map(|dir| format!("{}/{}", dir.trim_end_matches('/'), name));
            let eta = t.get("eta").and_then(Value::as_i64).filter(|&e| e >= 0);

            QueueItem {
                client_id: client_id.to_string(),
                client_name: client_name.to_string(),
                client_type: "transmission".to_string(),
                protocol: "torrent".to_string(),
                external_id: hash,
                title: name,
                category,
                status: status.to_string(),
                size_bytes: t.get("totalSize").and_then(Value::as_u64).unwrap_or(0),
                remaining_bytes: t.get("leftUntilDone").and_then(Value::as_u64).unwrap_or(0),
                progress_pct: (pct * 100.0).clamp(0.0, 100.0),
                download_speed_bps: t.get("rateDownload").and_then(Value::as_u64).unwrap_or(0),
                eta_seconds: eta,
                remote_output_path: download_dir,
                mapped_output_path: None,
                error_message: err_str,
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
    rpc_call(
        http,
        conn,
        "torrent-remove",
        json!({
            "ids": [external_id],
            "delete-local-data": delete_files
        }),
    )
    .await?;
    Ok(())
}

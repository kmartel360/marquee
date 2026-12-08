use std::collections::{HashMap, HashSet};

use anyhow::{Context, Result, bail};
use chrono::{DateTime, Utc};
use sea_orm::{ActiveModelTrait, DatabaseConnection, EntityTrait, Set};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use uuid::Uuid;

use crate::{
    crypto::SecretKey,
    db::{
        entities::{download_clients, indexers},
        settings_store::{delete_setting, get_bool_setting, get_setting, set_setting},
    },
    downloads::ClientType,
    http_client::{HttpClientFactory, reject_cloud_metadata_url},
};

const KEY_PROWLARR_URL: &str = "prowlarr.base_url";
const KEY_PROWLARR_API_KEY: &str = "prowlarr.api_key";
const KEY_PROWLARR_SYNC_INDEXERS: &str = "prowlarr.sync_indexers";
const KEY_PROWLARR_SYNC_CLIENTS: &str = "prowlarr.sync_download_clients";
const KEY_PROWLARR_ALLOW_INSECURE_TLS: &str = "prowlarr.allow_insecure_tls";
const KEY_PROWLARR_AUTO_SYNC: &str = "prowlarr.auto_sync";
const KEY_PROWLARR_PRUNE_REMOVED: &str = "prowlarr.prune_removed_indexers";
const KEY_PROWLARR_LAST_SYNC_AT: &str = "prowlarr.last_sync_at";
const KEY_PROWLARR_LAST_SYNC_SUMMARY: &str = "prowlarr.last_sync_summary";

#[derive(Debug, Clone, Serialize)]
pub struct ProwlarrConfigView {
    pub base_url: String,
    pub has_api_key: bool,
    pub sync_indexers: bool,
    pub sync_download_clients: bool,
    pub allow_insecure_tls: bool,
    pub auto_sync: bool,
    pub prune_removed_indexers: bool,
    pub last_sync_at: Option<DateTime<Utc>>,
    pub last_sync_summary: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct SaveProwlarrConfigRequest {
    pub base_url: String,
    #[serde(default)]
    pub api_key: Option<String>,
    #[serde(default = "default_true")]
    pub sync_indexers: bool,
    #[serde(default = "default_true")]
    pub sync_download_clients: bool,
    #[serde(default)]
    pub allow_insecure_tls: bool,
    #[serde(default)]
    pub auto_sync: bool,
    #[serde(default)]
    pub prune_removed_indexers: bool,
}

#[derive(Debug, Clone, Deserialize)]
pub struct TestProwlarrRequest {
    #[serde(default)]
    pub base_url: Option<String>,
    #[serde(default)]
    pub api_key: Option<String>,
    #[serde(default)]
    pub allow_insecure_tls: Option<bool>,
}

#[derive(Debug, Clone, Deserialize, Default)]
pub struct SyncProwlarrRequest {
    #[serde(default)]
    pub sync_indexers: Option<bool>,
    #[serde(default)]
    pub sync_download_clients: Option<bool>,
    #[serde(default)]
    pub allow_insecure_tls: Option<bool>,
    #[serde(default)]
    pub prune_removed_indexers: Option<bool>,
}

#[derive(Debug, Clone, Serialize)]
pub struct ProwlarrTestResult {
    pub ok: bool,
    pub app_name: String,
    pub version: String,
    pub indexers_count: usize,
    pub download_clients_count: usize,
    pub message: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct ProwlarrSyncResult {
    pub indexers_created: usize,
    pub indexers_updated: usize,
    pub indexers_removed: usize,
    pub indexers_skipped: usize,
    pub clients_created: usize,
    pub clients_updated: usize,
    pub clients_skipped: usize,
    pub warnings: Vec<String>,
    pub summary: String,
    pub synced_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize)]
pub struct ProwlarrDeleteResult {
    pub removed_indexers: usize,
}

fn default_true() -> bool {
    true
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct ProwlarrStatus {
    #[serde(default)]
    app_name: String,
    #[serde(default)]
    version: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct ProwlarrTag {
    id: i64,
    label: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct ProwlarrField {
    name: String,
    #[serde(default)]
    value: Value,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct ProwlarrCategory {
    id: i32,
}

#[derive(Debug, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
struct ProwlarrCapabilities {
    #[serde(default)]
    categories: Vec<ProwlarrCategory>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct ProwlarrIndexer {
    id: i64,
    name: String,
    #[serde(default)]
    enable: bool,
    #[serde(default)]
    protocol: String,
    #[serde(default = "default_indexer_priority")]
    priority: i32,
    #[serde(default)]
    tags: Vec<i64>,
    #[serde(default)]
    fields: Vec<ProwlarrField>,
    #[serde(default)]
    capabilities: ProwlarrCapabilities,
}

fn default_indexer_priority() -> i32 {
    25
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct ProwlarrDownloadClient {
    name: String,
    #[serde(default)]
    enable: bool,
    #[serde(default)]
    implementation: String,
    #[serde(default = "default_client_priority")]
    priority: i32,
    #[serde(default)]
    tags: Vec<i64>,
    #[serde(default)]
    fields: Vec<ProwlarrField>,
}

fn default_client_priority() -> i32 {
    1
}

pub async fn load_config(
    db: &DatabaseConnection,
    secret_key: &SecretKey,
) -> Result<ProwlarrConfigView> {
    let base_url = get_setting(db, secret_key, KEY_PROWLARR_URL)
        .await?
        .unwrap_or_default();
    let has_api_key = get_setting(db, secret_key, KEY_PROWLARR_API_KEY)
        .await?
        .is_some_and(|k| !k.trim().is_empty());
    let sync_indexers = get_bool_setting(db, secret_key, KEY_PROWLARR_SYNC_INDEXERS, true).await?;
    let sync_download_clients =
        get_bool_setting(db, secret_key, KEY_PROWLARR_SYNC_CLIENTS, true).await?;
    let allow_insecure_tls =
        get_bool_setting(db, secret_key, KEY_PROWLARR_ALLOW_INSECURE_TLS, false).await?;
    let auto_sync = get_bool_setting(db, secret_key, KEY_PROWLARR_AUTO_SYNC, false).await?;
    let prune_removed_indexers =
        get_bool_setting(db, secret_key, KEY_PROWLARR_PRUNE_REMOVED, false).await?;
    let last_sync_at = get_setting(db, secret_key, KEY_PROWLARR_LAST_SYNC_AT)
        .await?
        .and_then(|s| DateTime::parse_from_rfc3339(&s).ok())
        .map(|dt| dt.with_timezone(&Utc));
    let last_sync_summary = get_setting(db, secret_key, KEY_PROWLARR_LAST_SYNC_SUMMARY).await?;

    Ok(ProwlarrConfigView {
        base_url,
        has_api_key,
        sync_indexers,
        sync_download_clients,
        allow_insecure_tls,
        auto_sync,
        prune_removed_indexers,
        last_sync_at,
        last_sync_summary,
    })
}

pub async fn save_config(
    db: &DatabaseConnection,
    secret_key: &SecretKey,
    req: SaveProwlarrConfigRequest,
) -> Result<ProwlarrConfigView> {
    let url = req.base_url.trim().trim_end_matches('/').to_string();
    if !url.is_empty() {
        reject_cloud_metadata_url(&url)?;
    }

    set_setting(db, secret_key, KEY_PROWLARR_URL, &url, false).await?;
    if let Some(raw_key) = req.api_key.as_deref() {
        let trimmed = raw_key.trim();
        if trimmed.is_empty() {
            let _ = crate::db::entities::settings::Entity::delete_by_id(KEY_PROWLARR_API_KEY)
                .exec(db)
                .await?;
        } else {
            set_setting(db, secret_key, KEY_PROWLARR_API_KEY, trimmed, true).await?;
        }
    }
    set_setting(
        db,
        secret_key,
        KEY_PROWLARR_SYNC_INDEXERS,
        if req.sync_indexers { "true" } else { "false" },
        false,
    )
    .await?;
    set_setting(
        db,
        secret_key,
        KEY_PROWLARR_SYNC_CLIENTS,
        if req.sync_download_clients { "true" } else { "false" },
        false,
    )
    .await?;
    set_setting(
        db,
        secret_key,
        KEY_PROWLARR_ALLOW_INSECURE_TLS,
        if req.allow_insecure_tls { "true" } else { "false" },
        false,
    )
    .await?;
    set_setting(
        db,
        secret_key,
        KEY_PROWLARR_AUTO_SYNC,
        if req.auto_sync { "true" } else { "false" },
        false,
    )
    .await?;
    set_setting(
        db,
        secret_key,
        KEY_PROWLARR_PRUNE_REMOVED,
        if req.prune_removed_indexers {
            "true"
        } else {
            "false"
        },
        false,
    )
    .await?;

    load_config(db, secret_key).await
}

pub fn is_prowlarr_synced_indexer(
    model: &indexers::Model,
    prowlarr_base_url: Option<&str>,
) -> bool {
    let tags: Vec<String> = serde_json::from_str(&model.tags_json).unwrap_or_default();
    if tags.iter().any(|t| t.eq_ignore_ascii_case("prowlarr")) {
        return true;
    }

    if let Some(base) = prowlarr_base_url
        .map(str::trim)
        .map(|s| s.trim_end_matches('/'))
        .filter(|s| !s.is_empty())
    {
        let lower_url = model.base_url.to_ascii_lowercase();
        let lower_prefix = format!("{}/", base.to_ascii_lowercase());
        if let Some(rest) = lower_url.strip_prefix(&lower_prefix)
            && let Some(middle) = rest.strip_suffix("/api")
            && !middle.is_empty()
            && middle.chars().all(|c| c.is_ascii_digit())
        {
            return true;
        }
    }

    false
}

pub async fn delete_config(
    db: &DatabaseConnection,
    secret_key: &SecretKey,
    remove_synced_indexers: bool,
) -> Result<ProwlarrDeleteResult> {
    let prowlarr_url = get_setting(db, secret_key, KEY_PROWLARR_URL)
        .await?
        .map(|s| s.trim().trim_end_matches('/').to_string())
        .filter(|s| !s.is_empty());

    let mut removed_indexers = 0;
    if remove_synced_indexers {
        let all_indexers = indexers::Entity::find().all(db).await?;
        for idx in all_indexers {
            if is_prowlarr_synced_indexer(&idx, prowlarr_url.as_deref()) {
                let res = indexers::Entity::delete_by_id(&idx.id).exec(db).await?;
                removed_indexers += res.rows_affected as usize;
            }
        }
    }

    for key in [
        KEY_PROWLARR_URL,
        KEY_PROWLARR_API_KEY,
        KEY_PROWLARR_SYNC_INDEXERS,
        KEY_PROWLARR_SYNC_CLIENTS,
        KEY_PROWLARR_ALLOW_INSECURE_TLS,
        KEY_PROWLARR_AUTO_SYNC,
        KEY_PROWLARR_PRUNE_REMOVED,
        KEY_PROWLARR_LAST_SYNC_AT,
        KEY_PROWLARR_LAST_SYNC_SUMMARY,
    ] {
        delete_setting(db, key).await?;
    }

    Ok(ProwlarrDeleteResult { removed_indexers })
}

async fn resolve_credentials(
    db: &DatabaseConnection,
    secret_key: &SecretKey,
    override_url: Option<&str>,
    override_key: Option<&str>,
) -> Result<(String, String)> {
    let stored_url = get_setting(db, secret_key, KEY_PROWLARR_URL)
        .await?
        .map(|s| s.trim().trim_end_matches('/').to_string())
        .filter(|s| !s.is_empty());

    let url = match override_url.map(str::trim).filter(|s| !s.is_empty()) {
        Some(u) => u.trim_end_matches('/').to_string(),
        None => stored_url
            .clone()
            .context("Prowlarr URL is not configured")?,
    };
    reject_cloud_metadata_url(&url)?;

    let api_key = match override_key.map(str::trim).filter(|s| !s.is_empty()) {
        Some(k) => k.to_string(),
        None => {
            if let Some(ref saved) = stored_url
                && !crate::http_client::same_url_origin(&url, saved)
            {
                bail!("Provide the Prowlarr API key explicitly when testing a different host");
            }
            get_setting(db, secret_key, KEY_PROWLARR_API_KEY)
                .await?
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
                .context("Prowlarr API key is not configured")?
        }
    };

    Ok((url, api_key))
}

async fn prowlarr_get_json<T: serde::de::DeserializeOwned>(
    http: &HttpClientFactory,
    base_url: &str,
    api_key: &str,
    path: &str,
    allow_insecure_tls: bool,
) -> Result<T> {
    let client = http.build_no_redirects(allow_insecure_tls, None)?;
    let url = format!("{base_url}{path}");
    let res = client
        .get(&url)
        .header("X-Api-Key", api_key)
        .header("User-Agent", "Marquee/0.1")
        .send()
        .await
        .map_err(|e| e.without_url())
        .with_context(|| {
            format!(
                "Failed to reach Prowlarr at {}",
                crate::indexers::client::redact_url_secrets(&url)
            )
        })?;

    if !res.status().is_success() {
        bail!("Prowlarr returned HTTP {} for {path}", res.status());
    }

    res.json::<T>()
        .await
        .map_err(|e| e.without_url())
        .with_context(|| format!("Failed to parse Prowlarr response for {path}"))
}

pub async fn test_connection(
    db: &DatabaseConnection,
    secret_key: &SecretKey,
    http: &HttpClientFactory,
    req: TestProwlarrRequest,
) -> Result<ProwlarrTestResult> {
    let (base_url, api_key) = resolve_credentials(
        db,
        secret_key,
        req.base_url.as_deref(),
        req.api_key.as_deref(),
    )
    .await?;
    let allow_insecure_tls = match req.allow_insecure_tls {
        Some(v) => v,
        None => get_bool_setting(db, secret_key, KEY_PROWLARR_ALLOW_INSECURE_TLS, false).await?,
    };

    let status: ProwlarrStatus = prowlarr_get_json(
        http,
        &base_url,
        &api_key,
        "/api/v1/system/status",
        allow_insecure_tls,
    )
    .await?;
    let idx_list: Vec<ProwlarrIndexer> = prowlarr_get_json(
        http,
        &base_url,
        &api_key,
        "/api/v1/indexer",
        allow_insecure_tls,
    )
    .await
    .unwrap_or_default();
    let dc_list: Vec<ProwlarrDownloadClient> = prowlarr_get_json(
        http,
        &base_url,
        &api_key,
        "/api/v1/downloadclient",
        allow_insecure_tls,
    )
    .await
    .unwrap_or_default();

    let app_name = if status.app_name.is_empty() {
        "Prowlarr".to_string()
    } else {
        status.app_name
    };
    let version = if status.version.is_empty() {
        "unknown".to_string()
    } else {
        status.version
    };
    let message = format!(
        "Connected to {app_name} v{version} — found {} indexer(s) and {} download client(s).",
        idx_list.len(),
        dc_list.len()
    );

    Ok(ProwlarrTestResult {
        ok: true,
        app_name,
        version,
        indexers_count: idx_list.len(),
        download_clients_count: dc_list.len(),
        message,
    })
}

pub async fn sync_from_prowlarr(
    db: &DatabaseConnection,
    secret_key: &SecretKey,
    http: &HttpClientFactory,
    req: SyncProwlarrRequest,
) -> Result<ProwlarrSyncResult> {
    let (base_url, api_key) = resolve_credentials(db, secret_key, None, None).await?;
    let do_indexers = match req.sync_indexers {
        Some(v) => v,
        None => get_bool_setting(db, secret_key, KEY_PROWLARR_SYNC_INDEXERS, true).await?,
    };
    let do_clients = match req.sync_download_clients {
        Some(v) => v,
        None => get_bool_setting(db, secret_key, KEY_PROWLARR_SYNC_CLIENTS, true).await?,
    };
    let allow_insecure_tls = match req.allow_insecure_tls {
        Some(v) => v,
        None => get_bool_setting(db, secret_key, KEY_PROWLARR_ALLOW_INSECURE_TLS, false).await?,
    };
    let do_prune = match req.prune_removed_indexers {
        Some(v) => v,
        None => get_bool_setting(db, secret_key, KEY_PROWLARR_PRUNE_REMOVED, false).await?,
    };

    let tags_map: HashMap<i64, String> = prowlarr_get_json::<Vec<ProwlarrTag>>(
        http,
        &base_url,
        &api_key,
        "/api/v1/tag",
        allow_insecure_tls,
    )
    .await
    .unwrap_or_default()
    .into_iter()
    .map(|t| (t.id, t.label))
    .collect();

    let mut warnings = Vec::new();
    let mut indexers_created = 0;
    let mut indexers_updated = 0;
    let mut indexers_removed = 0;
    let mut indexers_skipped = 0;
    let mut clients_created = 0;
    let mut clients_updated = 0;
    let mut clients_skipped = 0;

    let now = Utc::now();
    let now_fixed = now.fixed_offset();

    if do_indexers {
        let remote_indexers: Vec<ProwlarrIndexer> = prowlarr_get_json(
            http,
            &base_url,
            &api_key,
            "/api/v1/indexer",
            allow_insecure_tls,
        )
        .await?;
        let existing_indexers = indexers::Entity::find().all(db).await?;
        let encrypted_key = secret_key.encrypt(&api_key)?;
        let mut seen_indexer_ids: HashSet<String> = HashSet::new();

        for remote in remote_indexers {
            let protocol = match remote.protocol.to_ascii_lowercase().as_str() {
                "usenet" => "newznab",
                "torrent" => "torznab",
                other => {
                    indexers_skipped += 1;
                    warnings.push(format!(
                        "Skipped indexer '{}': unsupported protocol '{other}'.",
                        remote.name
                    ));
                    continue;
                }
            };

            let proxy_url = format!("{base_url}/{}/api", remote.id);
            let mut categories: Vec<i32> = remote
                .capabilities
                .categories
                .iter()
                .map(|c| c.id)
                .filter(|id| (2000..3000).contains(id) || (5000..6000).contains(id))
                .collect();
            categories.sort_unstable();
            categories.dedup();
            if categories.is_empty() {
                categories = vec![2000, 5000];
            }

            let min_seeders = field_i32(&remote.fields, "minimumSeeders")
                .unwrap_or(if protocol == "torznab" { 1 } else { 0 })
                .max(0);

            // Prowlarr indexer tags (e.g. `flaresolverr`, proxy tags) are Prowlarr-internal
            // and must NOT be imported as Marquee media-routing tags — otherwise those indexers
            // get excluded from every Movie/TV search that doesn't carry the same tag.
            let prowlarr_remote_labels: Vec<String> = remote
                .tags
                .iter()
                .filter_map(|tid| tags_map.get(tid).cloned())
                .filter(|t| !t.eq_ignore_ascii_case("prowlarr"))
                .collect();
            let tags: Vec<String> = vec!["prowlarr".to_string()];

            let matched = existing_indexers
                .iter()
                .find(|e| e.base_url.eq_ignore_ascii_case(&proxy_url))
                .or_else(|| {
                    existing_indexers.iter().find(|e| {
                        is_prowlarr_synced_indexer(e, Some(&base_url))
                            && e.name.eq_ignore_ascii_case(remote.name.trim())
                    })
                });

            if let Some(existing) = matched {
                seen_indexer_ids.insert(existing.id.clone());
                // Preserve any Marquee-local routing tags while stripping previously imported
                // Prowlarr-internal tags (e.g. `flaresolverr`) and keeping the `"prowlarr"` provenance tag.
                let mut merged_tags: Vec<String> =
                    serde_json::from_str::<Vec<String>>(&existing.tags_json)
                        .unwrap_or_default()
                        .into_iter()
                        .filter(|t| {
                            !prowlarr_remote_labels
                                .iter()
                                .any(|p| p.eq_ignore_ascii_case(t))
                        })
                        .collect();
                if !merged_tags.iter().any(|m| m.eq_ignore_ascii_case("prowlarr")) {
                    merged_tags.push("prowlarr".to_string());
                }
                let mut active: indexers::ActiveModel = existing.clone().into();
                active.name = Set(remote.name.trim().to_string());
                active.protocol = Set(protocol.to_string());
                active.base_url = Set(proxy_url);
                active.api_key_enc = Set(Some(encrypted_key.clone()));
                active.categories_json = Set(serde_json::to_string(&categories)?);
                active.enabled = Set(remote.enable);
                active.priority = Set(remote.priority.clamp(1, 50));
                active.minimum_seeders = Set(min_seeders);
                active.allow_insecure_tls = Set(allow_insecure_tls);
                active.tags_json = Set(serde_json::to_string(&merged_tags)?);
                active.updated_at = Set(now_fixed);
                match active.update(db).await {
                    Ok(_) => indexers_updated += 1,
                    Err(err) => {
                        indexers_skipped += 1;
                        warnings.push(format!(
                            "Skipped updating indexer '{}': {err}",
                            remote.name
                        ));
                    }
                }
            } else {
                let model = indexers::ActiveModel {
                    id: Set(Uuid::new_v4().to_string()),
                    name: Set(remote.name.trim().to_string()),
                    protocol: Set(protocol.to_string()),
                    base_url: Set(proxy_url),
                    api_key_enc: Set(Some(encrypted_key.clone())),
                    categories_json: Set(serde_json::to_string(&categories)?),
                    enabled: Set(remote.enable),
                    enable_rss: Set(true),
                    enable_interactive_search: Set(true),
                    enable_automatic_search: Set(true),
                    priority: Set(remote.priority.clamp(1, 50)),
                    rate_limit_per_min: Set(30),
                    minimum_seeders: Set(min_seeders),
                    use_proxy: Set(false),
                    tags_json: Set(serde_json::to_string(&tags)?),
                    download_client_id: Set(None),
                    api_path: Set("/api".to_string()),
                    additional_params: Set(None),
                    retention_days: Set(None),
                    allow_insecure_tls: Set(allow_insecure_tls),
                    total_queries: Set(0),
                    total_failures: Set(0),
                    consecutive_failures: Set(0),
                    avg_response_ms: Set(0),
                    last_error: Set(None),
                    backoff_until: Set(None),
                    last_checked_at: Set(None),
                    seed_ratio_limit: Set(None),
                    seed_time_limit_mins: Set(None),
                    season_pack_seed_time_mins: Set(None),
                    freeleech_mode: Set("none".to_string()),
                    skip_stalled_strikes: Set(false),
                    last_rss_guid: Set(None),
                    last_rss_pub_date: Set(None),
                    created_at: Set(now_fixed),
                    updated_at: Set(now_fixed),
                };
                match model.insert(db).await {
                    Ok(inserted) => {
                        seen_indexer_ids.insert(inserted.id);
                        indexers_created += 1;
                    }
                    Err(err) => {
                        indexers_skipped += 1;
                        warnings.push(format!(
                            "Skipped creating indexer '{}': {err}",
                            remote.name
                        ));
                    }
                }
            }
        }

        if do_prune {
            for existing in &existing_indexers {
                if !seen_indexer_ids.contains(&existing.id)
                    && is_prowlarr_synced_indexer(existing, Some(&base_url))
                {
                    let res = indexers::Entity::delete_by_id(&existing.id)
                        .exec(db)
                        .await?;
                    indexers_removed += res.rows_affected as usize;
                }
            }
        }
    }

    if do_clients {
        let remote_clients: Vec<ProwlarrDownloadClient> = prowlarr_get_json(
            http,
            &base_url,
            &api_key,
            "/api/v1/downloadclient",
            allow_insecure_tls,
        )
        .await?;
        let existing_clients = download_clients::Entity::find().all(db).await?;

        for remote in remote_clients {
            let Some(client_type) = map_prowlarr_client_type(&remote.implementation) else {
                clients_skipped += 1;
                warnings.push(format!(
                    "Skipped download client '{}': unsupported implementation '{}'.",
                    remote.name, remote.implementation
                ));
                continue;
            };

            let Some(client_url) = build_client_url(&remote.fields, client_type) else {
                clients_skipped += 1;
                warnings.push(format!(
                    "Skipped download client '{}': missing host field.",
                    remote.name
                ));
                continue;
            };
            if !client_type.is_blackhole()
                && let Err(err) = crate::http_client::reject_cloud_metadata_url(&client_url)
            {
                clients_skipped += 1;
                warnings.push(format!(
                    "Skipped download client '{}': {err}",
                    remote.name
                ));
                continue;
            }

            let username = field_str(&remote.fields, "username");
            let raw_secret = field_str(&remote.fields, "apiKey")
                .or_else(|| field_str(&remote.fields, "password"));
            let usable_secret = raw_secret
                .as_deref()
                .filter(|s| !is_masked_secret(s))
                .map(str::to_string);
            let secret_was_masked = raw_secret.as_deref().is_some_and(is_masked_secret);

            let explicit_movie_cat = field_str(&remote.fields, "movieCategory");
            let explicit_tv_cat = field_str(&remote.fields, "tvCategory");
            let explicit_anime_cat = field_str(&remote.fields, "animeCategory");
            let shared_cat = field_str(&remote.fields, "category")
                .or_else(|| explicit_movie_cat.clone())
                .or_else(|| explicit_tv_cat.clone());
            let cat_movies = explicit_movie_cat
                .clone()
                .or_else(|| shared_cat.clone())
                .unwrap_or_else(|| "marquee-movies".to_string());
            let cat_tv = explicit_tv_cat
                .clone()
                .or_else(|| shared_cat.clone())
                .unwrap_or_else(|| "marquee-tv".to_string());
            let cat_anime = explicit_anime_cat
                .clone()
                .or_else(|| shared_cat.clone())
                .unwrap_or_else(|| "marquee-anime".to_string());

            let add_paused = field_bool(&remote.fields, "addPaused").unwrap_or(false);

            let mut tags: Vec<String> = remote
                .tags
                .iter()
                .filter_map(|tid| tags_map.get(tid).cloned())
                .collect();
            if !tags.iter().any(|t| t.eq_ignore_ascii_case("prowlarr")) {
                tags.push("prowlarr".to_string());
            }

            let matched = existing_clients
                .iter()
                .find(|c| {
                    c.client_type == client_type.as_str()
                        && c.base_url.eq_ignore_ascii_case(&client_url)
                })
                .or_else(|| {
                    existing_clients
                        .iter()
                        .find(|c| c.name.eq_ignore_ascii_case(remote.name.trim()))
                });

            if let Some(existing) = matched {
                let mut active: download_clients::ActiveModel = existing.clone().into();
                active.name = Set(remote.name.trim().to_string());
                active.client_type = Set(client_type.as_str().to_string());
                active.protocol = Set(client_type.protocol().to_string());
                active.base_url = Set(client_url);
                active.username = Set(username);
                if let Some(sec) = usable_secret {
                    active.secret_enc = Set(Some(secret_key.encrypt(&sec)?));
                }
                // Preserve per-media-type categories customized in Marquee unless Prowlarr
                // explicitly specifies a media-type category or the existing field is empty.
                if let Some(mc) = explicit_movie_cat {
                    active.category_movies = Set(mc);
                } else if existing.category_movies.trim().is_empty() {
                    active.category_movies = Set(cat_movies);
                }
                if let Some(tc) = explicit_tv_cat {
                    active.category_tv = Set(tc);
                } else if existing.category_tv.trim().is_empty() {
                    active.category_tv = Set(cat_tv);
                }
                if let Some(ac) = explicit_anime_cat {
                    active.category_anime = Set(ac);
                } else if existing.category_anime.trim().is_empty() {
                    active.category_anime = Set(cat_anime);
                }
                active.tags_json = Set(serde_json::to_string(&tags)?);
                active.priority = Set(remote.priority.clamp(1, 50));
                active.enabled = Set(remote.enable);
                active.add_paused = Set(add_paused);
                active.ignore_tls_errors = Set(allow_insecure_tls);
                active.updated_at = Set(now_fixed);
                match active.update(db).await {
                    Ok(_) => clients_updated += 1,
                    Err(err) => {
                        clients_skipped += 1;
                        warnings.push(format!(
                            "Skipped updating download client '{}': {err}",
                            remote.name
                        ));
                    }
                }
            } else {
                let secret_enc = match usable_secret {
                    Some(sec) => Some(secret_key.encrypt(&sec)?),
                    None => None,
                };
                if secret_was_masked {
                    warnings.push(format!(
                        "Download client '{}' had a masked secret in Prowlarr — edit it in Settings → Download Clients to enter its password/API key.",
                        remote.name
                    ));
                }

                let model = download_clients::ActiveModel {
                    id: Set(Uuid::new_v4().to_string()),
                    name: Set(remote.name.trim().to_string()),
                    client_type: Set(client_type.as_str().to_string()),
                    protocol: Set(client_type.protocol().to_string()),
                    base_url: Set(client_url),
                    username: Set(username),
                    secret_enc: Set(secret_enc),
                    category_movies: Set(cat_movies),
                    category_tv: Set(cat_tv),
                    category_anime: Set(cat_anime),
                    tags_json: Set(serde_json::to_string(&tags)?),
                    priority: Set(remote.priority.clamp(1, 50)),
                    enabled: Set(remote.enable),
                    remove_completed: Set(true),
                    remove_failed: Set(true),
                    add_paused: Set(add_paused),
                    ignore_tls_errors: Set(allow_insecure_tls),
                    seed_relocate_path: Set(None),
                    last_error: Set(None),
                    last_checked_at: Set(None),
                    created_at: Set(now_fixed),
                    updated_at: Set(now_fixed),
                };
                match model.insert(db).await {
                    Ok(_) => clients_created += 1,
                    Err(err) => {
                        clients_skipped += 1;
                        warnings.push(format!(
                            "Skipped creating download client '{}': {err}",
                            remote.name
                        ));
                    }
                }
            }
        }
    }

    let mut parts = Vec::new();
    if do_indexers {
        parts.push(format!(
            "Indexers: {indexers_created} added, {indexers_updated} updated{}{}",
            if indexers_removed > 0 {
                format!(", {indexers_removed} removed")
            } else {
                String::new()
            },
            if indexers_skipped > 0 {
                format!(", {indexers_skipped} skipped")
            } else {
                String::new()
            }
        ));
    }
    if do_clients {
        parts.push(format!(
            "Download Clients: {clients_created} added, {clients_updated} updated{}",
            if clients_skipped > 0 {
                format!(", {clients_skipped} skipped")
            } else {
                String::new()
            }
        ));
    }
    let summary = if parts.is_empty() {
        "Nothing selected to sync.".to_string()
    } else {
        parts.join(" · ")
    };

    let _ = set_setting(db, secret_key, KEY_PROWLARR_LAST_SYNC_AT, &now.to_rfc3339(), false).await;
    let _ = set_setting(db, secret_key, KEY_PROWLARR_LAST_SYNC_SUMMARY, &summary, false).await;

    Ok(ProwlarrSyncResult {
        indexers_created,
        indexers_updated,
        indexers_removed,
        indexers_skipped,
        clients_created,
        clients_updated,
        clients_skipped,
        warnings,
        summary,
        synced_at: now,
    })
}

/// Entry point for the scheduled `prowlarr_sync` background task.
pub async fn run_scheduled_sync(
    db: &DatabaseConnection,
    secret_key: &SecretKey,
    http: &HttpClientFactory,
) -> Result<String> {
    let cfg = load_config(db, secret_key).await?;
    if !cfg.auto_sync || cfg.base_url.trim().is_empty() || !cfg.has_api_key {
        return Ok("Skipped (Prowlarr auto-sync is disabled or not configured).".to_string());
    }
    let result = sync_from_prowlarr(db, secret_key, http, SyncProwlarrRequest::default()).await?;
    Ok(result.summary)
}

fn map_prowlarr_client_type(implementation: &str) -> Option<ClientType> {
    match implementation.trim().to_ascii_lowercase().as_str() {
        "qbittorrent" => Some(ClientType::Qbittorrent),
        "transmission" => Some(ClientType::Transmission),
        "deluge" => Some(ClientType::Deluge),
        "rtorrent" => Some(ClientType::Rtorrent),
        "torrentblackhole" => Some(ClientType::TorrentBlackhole),
        "sabnzbd" => Some(ClientType::Sabnzbd),
        "nzbget" => Some(ClientType::Nzbget),
        "usenetblackhole" => Some(ClientType::UsenetBlackhole),
        _ => None,
    }
}

fn build_client_url(fields: &[ProwlarrField], client_type: ClientType) -> Option<String> {
    if client_type == ClientType::TorrentBlackhole {
        return field_str(fields, "torrentFolder")
            .or_else(|| field_str(fields, "watchFolder"))
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty());
    }
    if client_type == ClientType::UsenetBlackhole {
        return field_str(fields, "nzbFolder")
            .or_else(|| field_str(fields, "watchFolder"))
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty());
    }

    let host = field_str(fields, "host")?;
    let host = host.trim();
    if host.is_empty() {
        return None;
    }

    if host.starts_with("http://") || host.starts_with("https://") {
        return Some(host.trim_end_matches('/').to_string());
    }

    let use_ssl = field_bool(fields, "useSsl").unwrap_or(false);
    let scheme = if use_ssl { "https" } else { "http" };
    let default_port = match client_type {
        ClientType::Qbittorrent | ClientType::Sabnzbd | ClientType::Rtorrent => 8080,
        ClientType::Transmission => 9091,
        ClientType::Deluge => 8112,
        ClientType::Nzbget => 6789,
        ClientType::TorrentBlackhole | ClientType::UsenetBlackhole => 80,
    };
    let port = field_i32(fields, "port").unwrap_or(default_port);
    let url_base = field_str(fields, "urlBase")
        .map(|s| s.trim().trim_matches('/').to_string())
        .filter(|s| !s.is_empty())
        .or_else(|| (client_type == ClientType::Rtorrent).then(|| "RPC2".to_string()));

    let mut url = format!("{scheme}://{host}:{port}");
    if let Some(base) = url_base {
        url.push('/');
        url.push_str(&base);
    }
    Some(url)
}

fn is_masked_secret(s: &str) -> bool {
    let trimmed = s.trim();
    !trimmed.is_empty() && trimmed.chars().all(|c| c == '*')
}

fn find_field<'a>(fields: &'a [ProwlarrField], name: &str) -> Option<&'a Value> {
    fields
        .iter()
        .find(|f| f.name.eq_ignore_ascii_case(name))
        .map(|f| &f.value)
}

fn field_str(fields: &[ProwlarrField], name: &str) -> Option<String> {
    match find_field(fields, name)? {
        Value::String(s) => {
            let trimmed = s.trim();
            if trimmed.is_empty() {
                None
            } else {
                Some(trimmed.to_string())
            }
        }
        _ => None,
    }
}

fn field_i32(fields: &[ProwlarrField], name: &str) -> Option<i32> {
    match find_field(fields, name)? {
        Value::Number(n) => n.as_i64().map(|v| v as i32),
        Value::String(s) => s.trim().parse::<i32>().ok(),
        _ => None,
    }
}

fn field_bool(fields: &[ProwlarrField], name: &str) -> Option<bool> {
    match find_field(fields, name)? {
        Value::Bool(b) => Some(*b),
        Value::String(s) => match s.trim().to_ascii_lowercase().as_str() {
            "true" | "1" | "yes" => Some(true),
            "false" | "0" | "no" => Some(false),
            _ => None,
        },
        _ => None,
    }
}

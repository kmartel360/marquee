use std::sync::OnceLock;
use std::time::Duration;

use anyhow::{Context, Result};
use moka::future::Cache;
use sea_orm::DatabaseConnection;
use serde::{Deserialize, Serialize};

use crate::{
    crypto::SecretKey,
    db::settings_store::get_setting,
    http_client::{HttpClientFactory, reject_cloud_metadata_url},
    library::parser::ParsedRelease,
};

pub const SETTING_SEADEX_BASE_URL: &str = "metadata.anime.seadex_base_url";
pub const DEFAULT_SEADEX_BASE_URL: &str = "https://seadex.moe";

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SeaDexRelease {
    pub id: String,
    pub release_group: String,
    pub info_hash: Option<String>,
    pub url: Option<String>,
    pub is_best: bool,
    pub dual_audio: bool,
    pub tracker: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SeaDexEntry {
    pub anilist_id: i32,
    pub notes: Option<String>,
    pub releases: Vec<SeaDexRelease>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct SeaDexMatch {
    pub is_best: bool,
    pub dual_audio: bool,
    pub release_group: Option<String>,
    /// `"infohash"` | `"group"`
    pub matched_by: String,
    pub notes: Option<String>,
}

#[derive(Deserialize)]
struct PocketBaseListResponse {
    #[serde(default)]
    items: Vec<SeaDexEntryRaw>,
}

#[derive(Deserialize)]
struct SeaDexEntryRaw {
    #[serde(rename = "alID")]
    al_id: i32,
    #[serde(default)]
    notes: Option<String>,
    #[serde(default)]
    expand: Option<SeaDexExpandRaw>,
}

#[derive(Deserialize)]
struct SeaDexExpandRaw {
    #[serde(default)]
    trs: Vec<SeaDexTorrentRaw>,
}

#[derive(Deserialize)]
struct SeaDexTorrentRaw {
    #[serde(default)]
    id: String,
    #[serde(rename = "releaseGroup", default)]
    release_group: String,
    #[serde(rename = "infoHash", default)]
    info_hash: Option<String>,
    #[serde(default)]
    url: Option<String>,
    #[serde(rename = "isBest", default)]
    is_best: bool,
    #[serde(rename = "dualAudio", default)]
    dual_audio: bool,
    #[serde(default)]
    tracker: Option<String>,
}

static SEADEX_CACHE: OnceLock<Cache<String, Option<SeaDexEntry>>> = OnceLock::new();

fn seadex_cache() -> &'static Cache<String, Option<SeaDexEntry>> {
    SEADEX_CACHE.get_or_init(|| {
        Cache::builder()
            .max_capacity(2_000)
            .time_to_live(Duration::from_secs(6 * 3600))
            .build()
    })
}

pub async fn load_seadex_base_url(
    db: &DatabaseConnection,
    secret_key: &SecretKey,
) -> Result<String> {
    Ok(get_setting(db, secret_key, SETTING_SEADEX_BASE_URL)
        .await?
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| DEFAULT_SEADEX_BASE_URL.to_string()))
}

/// Fetch SeaDex curated release recommendations for an AniList ID (cached in memory for 6 hours).
pub async fn fetch_seadex_entry(
    db: &DatabaseConnection,
    secret_key: &SecretKey,
    http: &HttpClientFactory,
    anilist_id: i32,
) -> Result<Option<SeaDexEntry>> {
    if anilist_id <= 0 {
        return Ok(None);
    }
    let base_url = load_seadex_base_url(db, secret_key).await?;
    let cache_key = format!("{}::{anilist_id}", base_url.trim_end_matches('/'));
    if let Some(cached) = seadex_cache().get(&cache_key).await {
        return Ok(cached);
    }

    let entry = fetch_seadex_entry_live(http, &base_url, anilist_id).await?;
    seadex_cache().insert(cache_key, entry.clone()).await;
    Ok(entry)
}

async fn fetch_seadex_entry_live(
    http: &HttpClientFactory,
    base_url: &str,
    anilist_id: i32,
) -> Result<Option<SeaDexEntry>> {
    reject_cloud_metadata_url(base_url)?;
    let client = http.default_client()?;
    let url = format!(
        "{}/api/collections/entries/records",
        base_url.trim_end_matches('/')
    );
    let res = client
        .get(&url)
        .timeout(Duration::from_secs(6))
        .query(&[
            ("filter", format!("(alID={anilist_id})")),
            ("expand", "trs".to_string()),
        ])
        .send()
        .await
        .map_err(|e| e.without_url())
        .context("SeaDex API request failed")?;

    if !res.status().is_success() {
        return Ok(None);
    }

    let parsed: PocketBaseListResponse = res
        .json()
        .await
        .map_err(|e| e.without_url())
        .context("Invalid SeaDex JSON")?;
    let Some(first) = parsed.items.into_iter().next() else {
        return Ok(None);
    };

    let releases: Vec<SeaDexRelease> = first
        .expand
        .map(|e| {
            e.trs
                .into_iter()
                .filter(|t| !t.release_group.trim().is_empty() || t.info_hash.is_some())
                .map(|t| SeaDexRelease {
                    id: t.id,
                    release_group: t.release_group.trim().to_string(),
                    info_hash: t
                        .info_hash
                        .map(|h| h.trim().to_ascii_lowercase())
                        .filter(|h| !h.is_empty()),
                    url: t.url.filter(|u| !u.trim().is_empty()),
                    is_best: t.is_best,
                    dual_audio: t.dual_audio,
                    tracker: t.tracker.filter(|s| !s.trim().is_empty()),
                })
                .collect()
        })
        .unwrap_or_default();

    Ok(Some(SeaDexEntry {
        anilist_id: first.al_id,
        notes: first.notes.filter(|s| !s.trim().is_empty()),
        releases,
    }))
}

/// Match a candidate release (by infohash first, then release group) against a SeaDex entry.
pub fn match_release_to_seadex(
    entry: &SeaDexEntry,
    info_hash: Option<&str>,
    parsed: &ParsedRelease,
) -> Option<SeaDexMatch> {
    if let Some(hash) = info_hash.map(str::trim).filter(|s| !s.is_empty()) {
        let lower = hash.to_ascii_lowercase();
        if let Some(hit) = entry
            .releases
            .iter()
            .find(|r| r.info_hash.as_deref() == Some(lower.as_str()))
        {
            return Some(SeaDexMatch {
                is_best: hit.is_best,
                dual_audio: hit.dual_audio,
                release_group: (!hit.release_group.is_empty())
                    .then(|| hit.release_group.clone()),
                matched_by: "infohash".to_string(),
                notes: entry.notes.clone(),
            });
        }
    }

    if let Some(group) = parsed
        .release_group
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        // Prefer `is_best` match if the same group appears in multiple rows
        let best_hit = entry
            .releases
            .iter()
            .filter(|r| r.release_group.eq_ignore_ascii_case(group))
            .max_by_key(|r| (r.is_best, r.dual_audio));
        if let Some(hit) = best_hit {
            return Some(SeaDexMatch {
                is_best: hit.is_best,
                dual_audio: hit.dual_audio,
                release_group: Some(hit.release_group.clone()),
                matched_by: "group".to_string(),
                notes: entry.notes.clone(),
            });
        }
    }

    None
}

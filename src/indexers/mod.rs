pub mod client;
pub mod prowlarr;
pub mod search;

use std::time::Duration;

use anyhow::Result;
use chrono::{DateTime, Duration as ChronoDuration, Utc};
use moka::future::Cache;
use sea_orm::{ActiveModelTrait, DatabaseConnection, EntityTrait, Set};
use serde::{Deserialize, Serialize};

use crate::{crypto::generate_opaque_token, db::entities::indexers};

/// Server-side cached release download target keyed by an opaque token so raw indexer
/// download URLs (which often contain `apikey` / `passkey`) never need to be exposed to browsers.
#[derive(Debug, Clone)]
pub struct CachedReleaseTarget {
    pub indexer_id: String,
    pub protocol: String,
    pub title: String,
    pub raw_download_url: String,
    pub raw_guid: String,
}

#[derive(Clone)]
pub struct ReleaseTokenStore {
    cache: Cache<String, CachedReleaseTarget>,
}

impl ReleaseTokenStore {
    pub fn new() -> Self {
        let cache = Cache::builder()
            .max_capacity(10_000)
            .time_to_live(Duration::from_secs(1800))
            .build();
        Self { cache }
    }

    pub async fn insert(&self, target: CachedReleaseTarget) -> String {
        let token = generate_opaque_token();
        self.cache.insert(token.clone(), target).await;
        token
    }

    pub async fn resolve(&self, token: &str) -> Option<CachedReleaseTarget> {
        self.cache.get(token).await
    }
}

impl Default for ReleaseTokenStore {
    fn default() -> Self {
        Self::new()
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct IndexerView {
    pub id: String,
    pub name: String,
    pub protocol: String,
    pub base_url: String,
    pub has_api_key: bool,
    pub categories: Vec<i32>,
    pub enabled: bool,
    pub enable_rss: bool,
    pub enable_interactive_search: bool,
    pub enable_automatic_search: bool,
    pub priority: i32,
    pub rate_limit_per_min: i32,
    pub minimum_seeders: i32,
    pub use_proxy: bool,
    pub tags: Vec<String>,
    pub download_client_id: Option<String>,
    pub api_path: String,
    pub additional_params: Option<String>,
    pub retention_days: Option<i32>,
    pub allow_insecure_tls: bool,
    pub prowlarr_synced: bool,
    pub seed_ratio_limit: Option<f64>,
    pub seed_time_limit_mins: Option<i32>,
    pub season_pack_seed_time_mins: Option<i32>,
    pub freeleech_mode: String,
    pub skip_stalled_strikes: bool,
    pub total_queries: i64,
    pub total_failures: i64,
    pub consecutive_failures: i32,
    pub avg_response_ms: i32,
    pub last_error: Option<String>,
    pub backoff_until: Option<DateTime<Utc>>,
    pub last_checked_at: Option<DateTime<Utc>>,
    pub healthy: bool,
}

impl IndexerView {
    pub fn from_model(m: indexers::Model) -> Self {
        let categories: Vec<i32> = serde_json::from_str(&m.categories_json).unwrap_or_default();
        let tags: Vec<String> = serde_json::from_str(&m.tags_json).unwrap_or_default();
        let prowlarr_synced = tags.iter().any(|t| t.eq_ignore_ascii_case("prowlarr"));
        let backoff_until = m.backoff_until.map(|dt| dt.with_timezone(&Utc));
        let last_checked_at = m.last_checked_at.map(|dt| dt.with_timezone(&Utc));
        let in_backoff = backoff_until.is_some_and(|b| b > Utc::now());

        Self {
            id: m.id,
            name: m.name,
            protocol: m.protocol,
            base_url: m.base_url,
            has_api_key: m.api_key_enc.is_some(),
            categories,
            enabled: m.enabled,
            enable_rss: m.enable_rss,
            enable_interactive_search: m.enable_interactive_search,
            enable_automatic_search: m.enable_automatic_search,
            priority: m.priority,
            rate_limit_per_min: m.rate_limit_per_min,
            minimum_seeders: m.minimum_seeders,
            use_proxy: m.use_proxy,
            tags,
            download_client_id: m.download_client_id,
            api_path: m.api_path,
            additional_params: m.additional_params,
            retention_days: m.retention_days,
            allow_insecure_tls: m.allow_insecure_tls,
            prowlarr_synced,
            seed_ratio_limit: m.seed_ratio_limit,
            seed_time_limit_mins: m.seed_time_limit_mins,
            season_pack_seed_time_mins: m.season_pack_seed_time_mins,
            freeleech_mode: m.freeleech_mode,
            skip_stalled_strikes: m.skip_stalled_strikes,
            total_queries: m.total_queries,
            total_failures: m.total_failures,
            consecutive_failures: m.consecutive_failures,
            avg_response_ms: m.avg_response_ms,
            last_error: m.last_error,
            backoff_until,
            last_checked_at,
            healthy: !in_backoff && m.consecutive_failures == 0,
        }
    }

    /// Redact credentials embedded in `base_url` (e.g. `torrent_rss?passkey=...`) and
    /// sensitive keys in `additional_params` for non-admin callers.
    pub fn redacted(mut self) -> Self {
        self.base_url = client::redact_url_secrets(&self.base_url);
        self.additional_params = self
            .additional_params
            .as_deref()
            .map(client::redact_additional_params);
        self
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct IndexerCategory {
    pub id: i32,
    pub name: String,
}

/// Maps an indexer or release protocol (`newznab`, `torznab`, `torrent_rss`, `usenet`, `torrent`)
/// to the canonical download client protocol (`"usenet"` or `"torrent"`).
pub fn download_protocol_for_indexer(protocol: &str) -> Option<&'static str> {
    match protocol.trim().to_ascii_lowercase().as_str() {
        "torrent" | "torznab" | "torrent_rss" => Some("torrent"),
        "usenet" | "newznab" => Some("usenet"),
        _ => None,
    }
}

/// Returns `true` if an indexer with `indexer_tags` is eligible for a media item/target
/// whose combined tags are `media_tags`.
/// The `"prowlarr"` system provenance tag is ignored for routing so Prowlarr-synced indexers
/// without explicit routing tags continue matching all media.
/// Untagged indexers match all media; tagged indexers require at least one overlapping tag (case-insensitive).
pub fn indexer_matches_tags(indexer_tags: &[String], media_tags: &[String]) -> bool {
    let routing_tags: Vec<&String> = indexer_tags
        .iter()
        .filter(|t| !t.eq_ignore_ascii_case("prowlarr"))
        .collect();
    if routing_tags.is_empty() {
        return true;
    }
    routing_tags
        .iter()
        .any(|it| media_tags.iter().any(|mt| mt.eq_ignore_ascii_case(it)))
}

#[cfg(test)]
mod tag_tests {
    use super::indexer_matches_tags;

    #[test]
    fn untagged_indexer_matches_everything_and_tagged_requires_overlap() {
        assert!(indexer_matches_tags(&[], &[]));
        assert!(indexer_matches_tags(&[], &["4k".into()]));
        assert!(indexer_matches_tags(&["prowlarr".into()], &[]));
        assert!(!indexer_matches_tags(&["prowlarr".into(), "anime".into()], &[]));
        assert!(indexer_matches_tags(
            &["prowlarr".into(), "anime".into()],
            &["ANIME".into()]
        ));
        assert!(!indexer_matches_tags(&["anime".into()], &[]));
        assert!(!indexer_matches_tags(&["anime".into()], &["4k".into()]));
        assert!(indexer_matches_tags(
            &["anime".into(), "4k".into()],
            &["4K".into()]
        ));
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct IndexerCapabilities {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub server_title: Option<String>,
    pub search_available: bool,
    pub movie_search_available: bool,
    pub tv_search_available: bool,
    pub categories: Vec<IndexerCategory>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct SearchQueryParams {
    /// `search` | `movie` | `tvsearch`
    pub search_type: String,
    pub query: Option<String>,
    pub year: Option<i32>,
    pub imdb_id: Option<String>,
    pub tmdb_id: Option<i32>,
    pub tvdb_id: Option<i32>,
    pub season: Option<i32>,
    pub episode: Option<i32>,
    pub categories: Vec<i32>,
    pub limit: Option<usize>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RawRelease {
    pub indexer_id: String,
    pub indexer_name: String,
    pub protocol: String,
    pub title: String,
    pub guid: String,
    pub download_url: String,
    pub info_url: Option<String>,
    pub size_bytes: Option<u64>,
    pub publish_date: Option<String>,
    /// Age in hours computed from `publish_date` (when parseable).
    pub age_hours: Option<f64>,
    pub categories: Vec<i32>,
    pub seeders: Option<i32>,
    pub peers: Option<i32>,
    pub download_volume_factor: Option<f64>,
    pub is_freeleech: bool,
    #[serde(default)]
    pub indexer_flags: Vec<String>,
    pub language: Option<String>,
    pub imdb_id: Option<String>,
    pub tmdb_id: Option<i32>,
    pub tvdb_id: Option<i32>,
}

/// Record a successful indexer query, updating rolling average latency and clearing backoff.
pub async fn record_success(db: &DatabaseConnection, indexer_id: &str, elapsed_ms: i32) -> Result<()> {
    let Some(row) = indexers::Entity::find_by_id(indexer_id).one(db).await? else {
        return Ok(());
    };
    let now = Utc::now().fixed_offset();
    let new_total = row.total_queries + 1;
    let new_avg = if row.avg_response_ms <= 0 {
        elapsed_ms
    } else {
        ((row.avg_response_ms as i64 * 4 + elapsed_ms as i64) / 5) as i32
    };

    let mut active: indexers::ActiveModel = row.into();
    active.total_queries = Set(new_total);
    active.consecutive_failures = Set(0);
    active.avg_response_ms = Set(new_avg.max(1));
    active.last_error = Set(None);
    active.backoff_until = Set(None);
    active.last_checked_at = Set(Some(now));
    active.updated_at = Set(now);
    active.update(db).await?;
    Ok(())
}

/// Record a failed indexer query and apply exponential backoff (1m, 2m, 5m, 15m, 60m).
pub async fn record_failure(db: &DatabaseConnection, indexer_id: &str, err: &str) -> Result<()> {
    let Some(row) = indexers::Entity::find_by_id(indexer_id).one(db).await? else {
        return Ok(());
    };
    let now = Utc::now();
    let failures = row.consecutive_failures + 1;
    let backoff_mins = match failures {
        1 => 1,
        2 => 2,
        3 => 5,
        4 => 15,
        _ => 60,
    };
    let backoff_until = (now + ChronoDuration::minutes(backoff_mins)).fixed_offset();

    let mut active: indexers::ActiveModel = row.into();
    active.total_queries = Set(active.total_queries.unwrap() + 1);
    active.total_failures = Set(active.total_failures.unwrap() + 1);
    active.consecutive_failures = Set(failures);
    active.last_error = Set(Some(err.chars().take(500).collect()));
    active.backoff_until = Set(Some(backoff_until));
    active.last_checked_at = Set(Some(now.fixed_offset()));
    active.updated_at = Set(now.fixed_offset());
    active.update(db).await?;
    Ok(())
}

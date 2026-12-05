use std::collections::{HashMap, HashSet};
use std::time::Instant;

use anyhow::Result;
use chrono::Utc;
use futures::future::join_all;
use sea_orm::{ColumnTrait, DatabaseConnection, EntityTrait, QueryFilter, QueryOrder};
use serde::{Deserialize, Serialize};

use crate::{
    crypto::SecretKey,
    db::entities::{custom_formats, indexers, media_items, quality_profiles, version_targets},
    http_client::HttpClientFactory,
    quality::{
        CustomFormat, QualityProfile,
        scorer::{ReleaseEvaluation, score_release},
    },
};

use super::{
    CachedReleaseTarget, RawRelease, ReleaseTokenStore, SearchQueryParams, client, record_failure,
    record_success,
};

#[derive(Debug, Clone, Deserialize)]
pub struct InteractiveSearchRequest {
    #[serde(default)]
    pub query: Option<String>,
    #[serde(default)]
    pub media_item_id: Option<String>,
    /// `search` | `movie` | `tvsearch`
    #[serde(default)]
    pub search_type: Option<String>,
    #[serde(default)]
    pub season: Option<i32>,
    #[serde(default)]
    pub episode: Option<i32>,
    #[serde(default)]
    pub quality_profile_id: Option<String>,
    #[serde(default)]
    pub edition: Option<String>,
    #[serde(default)]
    pub categories: Vec<i32>,
    #[serde(default)]
    pub limit: Option<usize>,
}

#[derive(Debug, Clone, Serialize)]
pub struct IndexerSearchStatus {
    pub indexer_id: String,
    pub indexer_name: String,
    pub protocol: String,
    pub status: String,
    pub results_count: usize,
    pub elapsed_ms: i32,
    pub error: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct ScoredRelease {
    /// Opaque server-side token referencing the raw download URL (valid for 30 minutes).
    pub release_token: String,
    pub release: RawRelease,
    pub indexer_priority: i32,
    pub evaluation: Option<ReleaseEvaluation>,
    pub edition_match: Option<bool>,
    pub accepted: bool,
    pub rejection_reasons: Vec<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct InteractiveSearchResponse {
    pub query_used: String,
    pub profile_id: Option<String>,
    pub profile_name: Option<String>,
    pub indexer_statuses: Vec<IndexerSearchStatus>,
    pub releases: Vec<ScoredRelease>,
}

pub async fn run_interactive_search(
    db: &DatabaseConnection,
    secret_key: &SecretKey,
    http: &HttpClientFactory,
    release_tokens: &ReleaseTokenStore,
    req: InteractiveSearchRequest,
) -> Result<InteractiveSearchResponse> {
    let mut params = SearchQueryParams {
        search_type: req.search_type.clone().unwrap_or_else(|| "search".to_string()),
        query: req.query.clone(),
        season: req.season,
        episode: req.episode,
        categories: req.categories.clone(),
        limit: req.limit.or(Some(100)),
        ..Default::default()
    };

    let mut runtime_mins: Option<i32> = None;
    let mut resolved_profile_id = req.quality_profile_id.clone();

    // Enrich search params from media_item if provided
    if let Some(item_id) = req.media_item_id.as_deref().filter(|s| !s.is_empty())
        && let Some(item) = media_items::Entity::find_by_id(item_id).one(db).await?
    {
        if params.query.as_deref().unwrap_or("").trim().is_empty() {
            params.query = Some(item.title.clone());
        }
        params.imdb_id = item.imdb_id.clone();
        params.tmdb_id = item.tmdb_id;
        params.tvdb_id = item.tvdb_id;
        runtime_mins = item.runtime_mins;

        if req.search_type.is_none() {
            params.search_type = match item.media_type.as_str() {
                "movies" => "movie".to_string(),
                "tv" | "anime" => "tvsearch".to_string(),
                _ => "search".to_string(),
            };
        }

        if resolved_profile_id.is_none()
            && let Some(vt) = version_targets::Entity::find()
                .filter(version_targets::Column::MediaItemId.eq(&item.id))
                .one(db)
                .await?
        {
            resolved_profile_id = vt.quality_profile_id;
        }
    }

    // Load Quality Profile + Custom Formats (fall back to first profile if requested ID missing)
    let profile: Option<QualityProfile> = if let Some(pid) = &resolved_profile_id {
        quality_profiles::Entity::find_by_id(pid)
            .one(db)
            .await?
            .map(QualityProfile::from_model)
    } else {
        None
    };

    let formats: Vec<CustomFormat> = if profile.is_some() {
        custom_formats::Entity::find()
            .all(db)
            .await?
            .into_iter()
            .map(CustomFormat::from_model)
            .collect()
    } else {
        Vec::new()
    };

    // Load enabled interactive indexers
    let active_indexers = indexers::Entity::find()
        .filter(indexers::Column::Enabled.eq(true))
        .filter(indexers::Column::EnableInteractiveSearch.eq(true))
        .order_by_asc(indexers::Column::Priority)
        .all(db)
        .await?;

    let now = Utc::now();
    let mut statuses = Vec::new();
    let mut runnable = Vec::new();
    let mut min_seeders_by_indexer: HashMap<String, i32> = HashMap::new();
    let mut priority_by_indexer: HashMap<String, i32> = HashMap::new();

    for idx in active_indexers {
        min_seeders_by_indexer.insert(idx.id.clone(), idx.minimum_seeders);
        priority_by_indexer.insert(idx.id.clone(), idx.priority);

        if let Some(backoff) = idx.backoff_until
            && backoff.with_timezone(&Utc) > now
        {
            statuses.push(IndexerSearchStatus {
                indexer_id: idx.id.clone(),
                indexer_name: idx.name.clone(),
                protocol: idx.protocol.clone(),
                status: "skipped_backoff".to_string(),
                results_count: 0,
                elapsed_ms: 0,
                error: Some(format!(
                    "In backoff until {}",
                    backoff.with_timezone(&Utc).to_rfc3339()
                )),
            });
            continue;
        }

        let api_key = match idx.api_key_enc.as_deref() {
            Some(enc) => secret_key.decrypt(enc).ok(),
            None => None,
        };
        runnable.push((idx, api_key));
    }

    // Fan out concurrently across all runnable indexers
    let futures = runnable.into_iter().map(|(idx, api_key)| {
        let http_ref = http.clone();
        let params_clone = params.clone();
        async move {
            let start = Instant::now();
            let res = client::search_indexer(&http_ref, &idx, api_key.as_deref(), &params_clone).await;
            let elapsed_ms = start.elapsed().as_millis().min(i32::MAX as u128) as i32;
            (idx, elapsed_ms, res)
        }
    });

    let results = join_all(futures).await;
    let mut all_raw: Vec<RawRelease> = Vec::new();

    for (idx, elapsed_ms, res) in results {
        match res {
            Ok(releases) => {
                let count = releases.len();
                let _ = record_success(db, &idx.id, elapsed_ms).await;
                statuses.push(IndexerSearchStatus {
                    indexer_id: idx.id,
                    indexer_name: idx.name,
                    protocol: idx.protocol,
                    status: "ok".to_string(),
                    results_count: count,
                    elapsed_ms,
                    error: None,
                });
                all_raw.extend(releases);
            }
            Err(err) => {
                let msg = err.to_string();
                let _ = record_failure(db, &idx.id, &msg).await;
                statuses.push(IndexerSearchStatus {
                    indexer_id: idx.id,
                    indexer_name: idx.name,
                    protocol: idx.protocol,
                    status: "error".to_string(),
                    results_count: 0,
                    elapsed_ms,
                    error: Some(msg),
                });
            }
        }
    }

    // Deduplicate & score releases
    let mut seen: HashSet<(String, String)> = HashSet::new();
    let mut scored: Vec<ScoredRelease> = Vec::new();

    for rel in all_raw {
        let dedup_key = (rel.indexer_id.clone(), rel.guid.clone());
        if !seen.insert(dedup_key) {
            continue;
        }

        let indexer_priority = priority_by_indexer
            .get(&rel.indexer_id)
            .copied()
            .unwrap_or(25);
        let min_seeders = min_seeders_by_indexer
            .get(&rel.indexer_id)
            .copied()
            .unwrap_or(0);

        let mut rejection_reasons = Vec::new();
        if rel.protocol == "torznab"
            && min_seeders > 0
            && let Some(seeders) = rel.seeders
            && seeders < min_seeders
        {
            rejection_reasons.push(format!(
                "Only {seeders} seeder(s); minimum required is {min_seeders}"
            ));
        }

        let evaluation = profile.as_ref().map(|p| {
            let eval = score_release(&rel.title, rel.size_bytes, runtime_mins, p, &formats);
            rejection_reasons.extend(eval.rejection_reasons.clone());
            eval
        });

        let expected_edition = req
            .edition
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty());
        let edition_match = expected_edition.map(|ed| {
            let matched = crate::library::lifecycle::release_matches_edition(&rel.title, ed);
            if !matched {
                rejection_reasons.push(format!("Edition mismatch: expected '{ed}'"));
            }
            matched
        });

        let accepted = rejection_reasons.is_empty();
        let release_token = release_tokens
            .insert(CachedReleaseTarget {
                indexer_id: rel.indexer_id.clone(),
                protocol: rel.protocol.clone(),
                title: rel.title.clone(),
                raw_download_url: rel.download_url.clone(),
                raw_guid: rel.guid.clone(),
            })
            .await;

        let mut sanitized = rel;
        sanitized.download_url = client::redact_url_secrets(&sanitized.download_url);
        sanitized.guid = client::redact_url_secrets(&sanitized.guid);
        sanitized.info_url = sanitized
            .info_url
            .as_deref()
            .map(client::redact_url_secrets);
        scored.push(ScoredRelease {
            release_token,
            release: sanitized,
            indexer_priority,
            evaluation,
            edition_match,
            accepted,
            rejection_reasons,
        });
    }

    // Sort: Edition match -> Accepted -> Quality Tier Rank (lower is better) -> CF Score (higher) -> Indexer Priority (lower) -> Seeders (higher) -> Size (higher)
    scored.sort_by(|a, b| {
        b.edition_match
            .unwrap_or(false)
            .cmp(&a.edition_match.unwrap_or(false))
            .then_with(|| b.accepted.cmp(&a.accepted))
            .then_with(|| {
                let rank_a = a
                    .evaluation
                    .as_ref()
                    .and_then(|e| e.quality_rank)
                    .unwrap_or(usize::MAX);
                let rank_b = b
                    .evaluation
                    .as_ref()
                    .and_then(|e| e.quality_rank)
                    .unwrap_or(usize::MAX);
                rank_a.cmp(&rank_b)
            })
            .then_with(|| {
                let score_a = a.evaluation.as_ref().map(|e| e.custom_format_score).unwrap_or(0);
                let score_b = b.evaluation.as_ref().map(|e| e.custom_format_score).unwrap_or(0);
                score_b.cmp(&score_a)
            })
            .then_with(|| a.indexer_priority.cmp(&b.indexer_priority))
            .then_with(|| b.release.seeders.unwrap_or(0).cmp(&a.release.seeders.unwrap_or(0)))
            .then_with(|| b.release.size_bytes.unwrap_or(0).cmp(&a.release.size_bytes.unwrap_or(0)))
    });

    Ok(InteractiveSearchResponse {
        query_used: params.query.unwrap_or_default(),
        profile_id: profile.as_ref().map(|p| p.id.clone()),
        profile_name: profile.as_ref().map(|p| p.name.clone()),
        indexer_statuses: statuses,
        releases: scored,
    })
}

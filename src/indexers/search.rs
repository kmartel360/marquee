use std::collections::{HashMap, HashSet};
use std::time::Instant;

use anyhow::Result;
use chrono::Utc;
use futures::future::join_all;
use sea_orm::{ColumnTrait, DatabaseConnection, EntityTrait, QueryFilter, QueryOrder};
use serde::{Deserialize, Serialize};

use crate::{
    automation::config::load_automation_config,
    crypto::SecretKey,
    db::entities::{
        custom_formats, download_blocklist, download_clients, episodes, indexers, media_files,
        media_items, quality_profiles, version_targets,
    },
    downloads::manager::{GrabReleaseRequest, grab_release},
    events::EventBus,
    http_client::HttpClientFactory,
    library::parser::{ParsedRelease, parse_release_name},
    quality::{
        CustomFormat, QualityProfile, resolve_quality_name,
        scorer::{ReleaseEvaluation, is_upgrade, score_release_with_bad_groups},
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
    #[serde(default)]
    pub version_target_id: Option<String>,
    #[serde(default)]
    pub episode_ids: Vec<String>,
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
    pub parsed: ParsedRelease,
    pub quality: String,
    pub languages: Vec<String>,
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

#[derive(Debug, Clone, Serialize)]
pub struct AutoSearchGrabResult {
    pub tracked_download_id: String,
    pub title: String,
    pub indexer_name: String,
    pub protocol: String,
    pub quality: String,
    pub custom_format_score: i32,
    pub size_bytes: Option<u64>,
    pub client_id: String,
    pub client_name: String,
    pub client_type: String,
    pub category: String,
    pub external_id: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct AutoSearchResponse {
    pub query_used: String,
    pub profile_id: Option<String>,
    pub profile_name: Option<String>,
    pub indexer_statuses: Vec<IndexerSearchStatus>,
    pub total_found: usize,
    pub accepted_count: usize,
    pub grabbed: Option<AutoSearchGrabResult>,
    pub message: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SearchMode {
    Interactive,
    Automatic,
}

pub async fn run_interactive_search(
    db: &DatabaseConnection,
    secret_key: &SecretKey,
    http: &HttpClientFactory,
    release_tokens: &ReleaseTokenStore,
    req: InteractiveSearchRequest,
) -> Result<InteractiveSearchResponse> {
    run_search_internal(db, secret_key, http, release_tokens, req, SearchMode::Interactive).await
}

pub async fn run_automatic_search(
    db: &DatabaseConnection,
    secret_key: &SecretKey,
    http: &HttpClientFactory,
    release_tokens: &ReleaseTokenStore,
    events: Option<&EventBus>,
    req: InteractiveSearchRequest,
) -> Result<AutoSearchResponse> {
    let media_item_id = req.media_item_id.clone();
    let episode_ids = req.episode_ids.clone();
    let mut resolved_version_target_id = req.version_target_id.clone();

    let mut slot_runtime_mins: Option<i32> = None;
    let media_type = if let Some(item_id) = req.media_item_id.as_deref().filter(|s| !s.is_empty()) {
        if resolved_version_target_id.is_none()
            && let Some(vt) = version_targets::Entity::find()
                .filter(version_targets::Column::MediaItemId.eq(item_id))
                .one(db)
                .await?
        {
            resolved_version_target_id = Some(vt.id);
        }
        let item = media_items::Entity::find_by_id(item_id).one(db).await?;
        slot_runtime_mins = item.as_ref().and_then(|m| m.runtime_mins);
        item.map(|m| m.media_type)
    } else {
        None
    }
    .unwrap_or_else(|| match req.search_type.as_deref() {
        Some("tvsearch") => "tv".to_string(),
        _ => "movies".to_string(),
    });

    if episode_ids.len() == 1
        && let Some(ep) = episodes::Entity::find_by_id(&episode_ids[0]).one(db).await?
        && ep.runtime_mins.is_some()
    {
        slot_runtime_mins = ep.runtime_mins;
    }

    let search = run_search_internal(db, secret_key, http, release_tokens, req, SearchMode::Automatic).await?;
    let total_found = search.releases.len();
    let accepted_count = search.releases.iter().filter(|r| r.accepted).count();
    let queried_count = search
        .indexer_statuses
        .iter()
        .filter(|s| s.status != "skipped_no_client")
        .count();
    let skipped_no_client_count = search
        .indexer_statuses
        .iter()
        .filter(|s| s.status == "skipped_no_client")
        .count();

    // If a file already exists on disk for this target slot (movie or single episode),
    // only grab a candidate that is a genuine upgrade according to the quality profile.
    // This prevents upgrade sweeps and automatic searches from re-downloading the same
    // or lower quality/CF score in an infinite loop.
    let existing_upgrade_ctx: Option<(ReleaseEvaluation, QualityProfile)> =
        if let (Some(vt_id), Some(pid)) =
            (resolved_version_target_id.as_deref(), search.profile_id.as_deref())
        {
            let existing_file = if episode_ids.len() == 1 {
                media_files::Entity::find()
                    .filter(media_files::Column::VersionTargetId.eq(vt_id))
                    .filter(media_files::Column::EpisodeId.eq(&episode_ids[0]))
                    .one(db)
                    .await?
            } else if episode_ids.is_empty() && media_type == "movies" {
                media_files::Entity::find()
                    .filter(media_files::Column::VersionTargetId.eq(vt_id))
                    .filter(media_files::Column::EpisodeId.is_null())
                    .one(db)
                    .await?
            } else {
                None
            };

            if let Some(existing) = existing_file {
                let global_limits = crate::quality::load_global_size_limits(db, secret_key)
                    .await
                    .unwrap_or_else(|_| crate::quality::preset_size_limits("trash"));
                if let Some(prof_model) = quality_profiles::Entity::find_by_id(pid).one(db).await? {
                    let simple_map = crate::quality::simple::load_simple_profile_configs(db, secret_key)
                        .await
                        .unwrap_or_default();
                    let bad_groups = crate::quality::simple::load_bad_groups_feed(db, secret_key)
                        .await
                        .unwrap_or_default();
                    let mut profile =
                        QualityProfile::from_model(prof_model).with_global_size_limits(&global_limits);
                    let simple_cfg = simple_map
                        .get(&profile.id)
                        .cloned()
                        .unwrap_or_else(|| {
                            crate::quality::simple::SimpleProfileConfig::for_profile(
                                &profile.source,
                                !profile.format_scores.is_empty(),
                            )
                        });
                    profile.simple_config = Some(simple_cfg);
                    let formats: Vec<CustomFormat> = custom_formats::Entity::find()
                        .all(db)
                        .await?
                        .into_iter()
                        .map(CustomFormat::from_model)
                        .collect();
                    let fname = existing
                        .original_filename
                        .as_deref()
                        .unwrap_or(&existing.relative_path);
                    let current_eval = score_release_with_bad_groups(
                        fname,
                        Some(existing.size_bytes.max(0) as u64),
                        slot_runtime_mins,
                        &profile,
                        &formats,
                        &bad_groups.groups,
                    );
                    Some((current_eval, profile))
                } else {
                    None
                }
            } else {
                None
            }
        } else {
            None
        };

    let best = match &existing_upgrade_ctx {
        Some((current_eval, profile)) => search.releases.iter().find(|r| {
            r.accepted
                && r.evaluation
                    .as_ref()
                    .is_some_and(|cand| is_upgrade(current_eval, cand, profile).should_upgrade)
        }),
        None => search.releases.iter().find(|r| r.accepted),
    };

    let Some(best) = best else {
        let message = if queried_count == 0 && skipped_no_client_count > 0 {
            format!(
                "Skipped {skipped_no_client_count} indexer(s) because no enabled download client is configured for their protocol. Add one in Settings → Download Clients."
            )
        } else if queried_count == 0 {
            "No indexers enabled for automatic search.".to_string()
        } else if total_found == 0 {
            format!("No releases found across {queried_count} indexer(s).")
        } else if let Some((current_eval, _)) = &existing_upgrade_ctx
            && accepted_count > 0
        {
            format!(
                "Found {total_found} release(s) across {queried_count} indexer(s), but none were an upgrade over the existing file ({}, CF {}).",
                current_eval.quality, current_eval.custom_format_score
            )
        } else {
            format!(
                "Found {total_found} release(s) across {queried_count} indexer(s), but none met your quality profile or edition requirements."
            )
        };
        return Ok(AutoSearchResponse {
            query_used: search.query_used,
            profile_id: search.profile_id,
            profile_name: search.profile_name,
            indexer_statuses: search.indexer_statuses,
            total_found,
            accepted_count,
            grabbed: None,
            message,
        });
    };

    let target = release_tokens
        .resolve(&best.release_token)
        .await
        .ok_or_else(|| anyhow::anyhow!("Failed to resolve release download target"))?;

    let cf_score = best
        .evaluation
        .as_ref()
        .map(|e| e.custom_format_score)
        .unwrap_or(0);

    let grab_res = grab_release(
        db,
        secret_key,
        http,
        events,
        GrabReleaseRequest {
            protocol: target.protocol.clone(),
            release_token: Some(best.release_token.clone()),
            download_url: target.raw_download_url,
            title: best.release.title.clone(),
            media_type: Some(media_type),
            client_id: None,
            media_item_id,
            version_target_id: resolved_version_target_id,
            episode_ids,
            indexer_id: Some(best.release.indexer_id.clone()),
            indexer_name: Some(best.release.indexer_name.clone()),
            quality: Some(best.quality.clone()),
            custom_format_score: Some(cf_score),
            size_bytes: best.release.size_bytes.and_then(|s| i64::try_from(s).ok()),
        },
    )
    .await?;

    let message = format!(
        "Grabbed '{}' ({}) from {} → {}.",
        best.release.title, best.quality, best.release.indexer_name, grab_res.client_name
    );

    Ok(AutoSearchResponse {
        query_used: search.query_used,
        profile_id: search.profile_id,
        profile_name: search.profile_name,
        indexer_statuses: search.indexer_statuses,
        total_found,
        accepted_count,
        grabbed: Some(AutoSearchGrabResult {
            tracked_download_id: grab_res.tracked_download_id,
            title: best.release.title.clone(),
            indexer_name: best.release.indexer_name.clone(),
            protocol: best.release.protocol.clone(),
            quality: best.quality.clone(),
            custom_format_score: cf_score,
            size_bytes: best.release.size_bytes,
            client_id: grab_res.client_id,
            client_name: grab_res.client_name,
            client_type: grab_res.client_type,
            category: grab_res.category,
            external_id: grab_res.external_id,
        }),
        message,
    })
}

async fn run_search_internal(
    db: &DatabaseConnection,
    secret_key: &SecretKey,
    http: &HttpClientFactory,
    release_tokens: &ReleaseTokenStore,
    req: InteractiveSearchRequest,
    mode: SearchMode,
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
    let mut resolved_edition = req
        .edition
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string);
    let mut media_tags: Vec<String> = Vec::new();
    let mut has_media_context = false;
    let mut expected_item_title: Option<String> = None;
    let mut expected_item_year: Option<i32> = None;
    let mut expected_item_media_type: Option<String> = None;
    let mut expected_abs_episode: Option<i32> = None;

    // Enrich search params from media_item if provided
    if let Some(item_id) = req.media_item_id.as_deref().filter(|s| !s.is_empty())
        && let Some(item) = media_items::Entity::find_by_id(item_id).one(db).await?
    {
        has_media_context = true;
        expected_item_title = Some(item.title.clone());
        expected_item_year = item.year;
        expected_item_media_type = Some(item.media_type.clone());
        media_tags.extend(crate::library::lifecycle::parse_tags_json(&item.tags_json));
        if params.query.as_deref().unwrap_or("").trim().is_empty() {
            params.query = Some(item.title.clone());
        }
        params.year = item.year;
        params.imdb_id = item.imdb_id.clone();
        params.tmdb_id = item.tmdb_id;
        params.tvdb_id = item.tvdb_id;
        runtime_mins = item.runtime_mins;
        if req.episode_ids.len() == 1
            && let Some(ep) = episodes::Entity::find_by_id(&req.episode_ids[0]).one(db).await?
        {
            if ep.runtime_mins.is_some() {
                runtime_mins = ep.runtime_mins;
            }
            expected_abs_episode = ep.absolute_number;
        } else if let (Some(s_num), Some(e_num)) = (req.season, req.episode)
            && let Some(ep) = episodes::Entity::find()
                .filter(episodes::Column::MediaItemId.eq(&item.id))
                .filter(episodes::Column::SeasonNumber.eq(s_num))
                .filter(episodes::Column::EpisodeNumber.eq(e_num))
                .one(db)
                .await?
        {
            if ep.runtime_mins.is_some() {
                runtime_mins = ep.runtime_mins;
            }
            expected_abs_episode = ep.absolute_number;
        }

        if req.search_type.is_none() {
            params.search_type = match item.media_type.as_str() {
                "movies" => "movie".to_string(),
                "tv" | "anime" => "tvsearch".to_string(),
                _ => "search".to_string(),
            };
        }

        let resolved_vt = if let Some(vt_id) =
            req.version_target_id.as_deref().filter(|s| !s.is_empty())
        {
            version_targets::Entity::find_by_id(vt_id).one(db).await?
        } else {
            version_targets::Entity::find()
                .filter(version_targets::Column::MediaItemId.eq(&item.id))
                .one(db)
                .await?
        };
        if let Some(vt) = resolved_vt {
            media_tags.extend(crate::library::lifecycle::parse_tags_json(&vt.tags_json));
            if resolved_profile_id.is_none() {
                resolved_profile_id = vt.quality_profile_id;
            }
            if resolved_edition.is_none() {
                resolved_edition = vt
                    .edition
                    .as_deref()
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(str::to_string);
            }
        }
    }

    // Load blocklisted releases so neither interactive nor automatic/fallback searches re-grab them
    let blocklist_rows = download_blocklist::Entity::find().all(db).await?;
    let blocklisted_titles: HashSet<String> = blocklist_rows
        .into_iter()
        .filter(|entry| match (&req.media_item_id, &entry.media_item_id) {
            (Some(req_mid), Some(entry_mid)) => req_mid == entry_mid,
            _ => true,
        })
        .map(|entry| entry.release_title.trim().to_ascii_lowercase())
        .collect();

    // Load Quality Profile + Global Size Limits + Custom Formats
    let global_limits = crate::quality::load_global_size_limits(db, secret_key)
        .await
        .unwrap_or_else(|_| crate::quality::preset_size_limits("trash"));
    let simple_map = crate::quality::simple::load_simple_profile_configs(db, secret_key)
        .await
        .unwrap_or_default();
    let bad_groups = crate::quality::simple::load_bad_groups_feed(db, secret_key)
        .await
        .unwrap_or_default();
    let profile: Option<QualityProfile> = if let Some(pid) = &resolved_profile_id {
        quality_profiles::Entity::find_by_id(pid)
            .one(db)
            .await?
            .map(|m| {
                let mut p = QualityProfile::from_model(m).with_global_size_limits(&global_limits);
                let cfg = simple_map
                    .get(&p.id)
                    .cloned()
                    .unwrap_or_else(|| {
                        crate::quality::simple::SimpleProfileConfig::for_profile(
                            &p.source,
                            !p.format_scores.is_empty(),
                        )
                    });
                p.simple_config = Some(cfg);
                p
            })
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

    // Load enabled indexers for the requested search mode
    let mut indexer_query = indexers::Entity::find().filter(indexers::Column::Enabled.eq(true));
    indexer_query = match mode {
        SearchMode::Interactive => {
            indexer_query.filter(indexers::Column::EnableInteractiveSearch.eq(true))
        }
        SearchMode::Automatic => {
            indexer_query.filter(indexers::Column::EnableAutomaticSearch.eq(true))
        }
    };
    let active_indexers = indexer_query
        .order_by_asc(indexers::Column::Priority)
        .all(db)
        .await?;

    let auto_cfg = load_automation_config(db, secret_key)
        .await
        .unwrap_or_default();
    let protocol_pref = auto_cfg.protocol_preference.as_str();

    let enabled_clients = download_clients::Entity::find()
        .filter(download_clients::Column::Enabled.eq(true))
        .all(db)
        .await?;
    let has_usenet_client = enabled_clients
        .iter()
        .any(|c| c.protocol.eq_ignore_ascii_case("usenet"));
    let has_torrent_client = enabled_clients
        .iter()
        .any(|c| c.protocol.eq_ignore_ascii_case("torrent"));
    let has_any_client = has_usenet_client || has_torrent_client;
    let has_client_for = |proto: &str| match super::download_protocol_for_indexer(proto) {
        Some("usenet") => has_usenet_client,
        Some("torrent") => has_torrent_client,
        _ => false,
    };

    let now = Utc::now();
    let mut statuses = Vec::new();
    let mut runnable = Vec::new();
    let mut min_seeders_by_indexer: HashMap<String, i32> = HashMap::new();
    let mut priority_by_indexer: HashMap<String, i32> = HashMap::new();
    let mut freeleech_mode_by_indexer: HashMap<String, String> = HashMap::new();

    for idx in active_indexers {
        if idx.protocol.eq_ignore_ascii_case("torrent_rss") {
            continue;
        }
        if has_media_context {
            let idx_tags: Vec<String> = serde_json::from_str(&idx.tags_json).unwrap_or_default();
            if !super::indexer_matches_tags(&idx_tags, &media_tags) {
                continue;
            }
        }
        if matches!(mode, SearchMode::Automatic) && !has_client_for(&idx.protocol) {
            let dl_proto = super::download_protocol_for_indexer(&idx.protocol)
                .unwrap_or(idx.protocol.as_str());
            statuses.push(IndexerSearchStatus {
                indexer_id: idx.id.clone(),
                indexer_name: idx.name.clone(),
                protocol: idx.protocol.clone(),
                status: "skipped_no_client".to_string(),
                results_count: 0,
                elapsed_ms: 0,
                error: Some(format!(
                    "No enabled '{dl_proto}' download client configured"
                )),
            });
            continue;
        }

        min_seeders_by_indexer.insert(idx.id.clone(), idx.minimum_seeders);
        priority_by_indexer.insert(idx.id.clone(), idx.priority);
        freeleech_mode_by_indexer.insert(idx.id.clone(), idx.freeleech_mode.clone());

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
                let is_local_rate_limit = msg.starts_with("Indexer rate limit reached");
                if !is_local_rate_limit {
                    let _ = record_failure(db, &idx.id, &msg).await;
                }
                statuses.push(IndexerSearchStatus {
                    indexer_id: idx.id,
                    indexer_name: idx.name,
                    protocol: idx.protocol,
                    status: if is_local_rate_limit {
                        "skipped_rate_limit".to_string()
                    } else {
                        "error".to_string()
                    },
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
        if (matches!(mode, SearchMode::Automatic) || has_any_client)
            && !has_client_for(&rel.protocol)
        {
            let dl_proto = super::download_protocol_for_indexer(&rel.protocol)
                .unwrap_or(rel.protocol.as_str());
            rejection_reasons.push(format!(
                "No enabled '{dl_proto}' download client configured"
            ));
        }
        if blocklisted_titles.contains(&rel.title.trim().to_ascii_lowercase()) {
            rejection_reasons.push("Release is blocklisted".to_string());
        }
        if rel.protocol == "torznab"
            && min_seeders > 0
            && let Some(seeders) = rel.seeders
            && seeders < min_seeders
        {
            rejection_reasons.push(format!(
                "Only {seeders} seeder(s); minimum required is {min_seeders}"
            ));
        }

        let fl_mode = freeleech_mode_by_indexer
            .get(&rel.indexer_id)
            .map(String::as_str)
            .unwrap_or("none");
        if rel.protocol == "torznab" && fl_mode == "only" && !rel.is_freeleech {
            rejection_reasons.push(
                "Non-freeleech release skipped (indexer set to Freeleech Only)".to_string(),
            );
        }

        let pre_parsed = parse_release_name(&rel.title);
        let is_season_pack_search =
            req.season.is_some() && req.episode.is_none() && req.episode_ids.len() > 1;
        let effective_runtime_mins = if is_season_pack_search && pre_parsed.episode.is_none() {
            runtime_mins.map(|r| r.saturating_mul(req.episode_ids.len() as i32))
        } else {
            runtime_mins
        };

        let evaluation = profile.as_ref().map(|p| {
            let eval = score_release_with_bad_groups(
                &rel.title,
                rel.size_bytes,
                effective_runtime_mins,
                p,
                &formats,
                &bad_groups.groups,
            );
            rejection_reasons.extend(eval.rejection_reasons.clone());
            eval
        });

        let parsed = evaluation
            .as_ref()
            .map(|e| e.parsed.clone())
            .unwrap_or(pre_parsed);

        // Verify returned release actually matches the requested media item (prevents wrong-movie/
        // wrong-show grabs on text fallback searches).
        if has_media_context {
            let mut id_matched = false;
            let mut id_conflicted = false;
            if let (Some(req_tmdb), Some(rel_tmdb)) = (params.tmdb_id, rel.tmdb_id) {
                if req_tmdb == rel_tmdb {
                    id_matched = true;
                } else {
                    id_conflicted = true;
                    rejection_reasons.push(format!(
                        "TMDB ID mismatch (release #{rel_tmdb}, expected #{req_tmdb})"
                    ));
                }
            }
            if let (Some(req_imdb), Some(rel_imdb)) =
                (params.imdb_id.as_deref(), rel.imdb_id.as_deref())
            {
                if req_imdb.eq_ignore_ascii_case(rel_imdb) {
                    id_matched = true;
                } else {
                    id_conflicted = true;
                    rejection_reasons.push(format!(
                        "IMDb ID mismatch (release {rel_imdb}, expected {req_imdb})"
                    ));
                }
            }
            if let (Some(req_tvdb), Some(rel_tvdb)) = (params.tvdb_id, rel.tvdb_id) {
                if req_tvdb == rel_tvdb {
                    id_matched = true;
                } else {
                    id_conflicted = true;
                    rejection_reasons.push(format!(
                        "TVDB ID mismatch (release #{rel_tvdb}, expected #{req_tvdb})"
                    ));
                }
            }

            if !id_matched && !id_conflicted {
                if let Some(exp_title) = expected_item_title.as_deref()
                    && !release_title_matches_expected(&parsed.title, exp_title)
                {
                    rejection_reasons.push(format!(
                        "Title mismatch: '{}' does not match '{}'",
                        parsed.title, exp_title
                    ));
                }
                if expected_item_media_type.as_deref() == Some("movies")
                    && let (Some(exp_yr), Some(rel_yr)) = (expected_item_year, parsed.year)
                    && (exp_yr - rel_yr).abs() > 1
                {
                    rejection_reasons.push(format!(
                        "Year mismatch: release is {rel_yr}, expected {exp_yr}"
                    ));
                }
            }
        }

        if let Some(req_season) = req.season {
            if let Some(req_ep) = req.episode {
                let has_explicit_se = parsed.season.is_some() || !parsed.episodes.is_empty();
                if has_explicit_se {
                    if parsed.season != Some(req_season) || !parsed.episodes.contains(&req_ep) {
                        rejection_reasons.push(format!(
                            "Release does not match S{req_season:02}E{req_ep:02}"
                        ));
                    }
                } else {
                    let expected_abs = expected_abs_episode.or((req_season == 1).then_some(req_ep));
                    if parsed.absolute_episode.is_none() || parsed.absolute_episode != expected_abs {
                        rejection_reasons.push(format!(
                            "Release does not match S{req_season:02}E{req_ep:02}"
                        ));
                    }
                }
            } else {
                // Season-only search: always enforce matching season number, and reject
                // single-episode releases during season pack searches.
                if is_season_pack_search && !parsed.episodes.is_empty() {
                    rejection_reasons.push(
                        "Single-episode release skipped during season pack search".to_string(),
                    );
                } else if parsed.season != Some(req_season) {
                    rejection_reasons.push(format!(
                        "Release does not match Season {req_season:02}"
                    ));
                }
            }
        }
        let quality = evaluation
            .as_ref()
            .map(|e| e.quality.clone())
            .unwrap_or_else(|| resolve_quality_name(&parsed));
        let languages = resolve_release_languages(rel.language.as_deref(), &parsed);

        let expected_edition = resolved_edition.as_deref();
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
            parsed,
            quality,
            languages,
            indexer_priority,
            evaluation,
            edition_match,
            accepted,
            rejection_reasons,
        });
    }

    // Sort: Edition match -> Accepted -> Quality Tier Rank (lower is better) -> CF Score (higher) -> Protocol Preference -> Freeleech Prefer -> Indexer Priority (lower) -> Seeders (higher) -> Size (higher)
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
            .then_with(|| {
                let pa = protocol_rank(&a.release.protocol, protocol_pref);
                let pb = protocol_rank(&b.release.protocol, protocol_pref);
                pa.cmp(&pb)
            })
            .then_with(|| {
                let fl_a = a.release.is_freeleech
                    && freeleech_mode_by_indexer
                        .get(&a.release.indexer_id)
                        .is_some_and(|m| m == "prefer");
                let fl_b = b.release.is_freeleech
                    && freeleech_mode_by_indexer
                        .get(&b.release.indexer_id)
                        .is_some_and(|m| m == "prefer");
                fl_b.cmp(&fl_a)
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

fn protocol_rank(protocol: &str, preference: &str) -> u8 {
    let is_usenet = matches!(protocol.to_ascii_lowercase().as_str(), "usenet" | "newznab");
    let is_torrent = matches!(protocol.to_ascii_lowercase().as_str(), "torrent" | "torznab");
    match preference {
        "usenet_first" => {
            if is_usenet {
                0
            } else {
                1
            }
        }
        "torrent_first" => {
            if is_torrent {
                0
            } else {
                1
            }
        }
        _ => 0,
    }
}

fn resolve_release_languages(indexer_lang: Option<&str>, parsed: &ParsedRelease) -> Vec<String> {
    let mut langs: Vec<String> = Vec::new();
    if let Some(raw) = indexer_lang.map(str::trim).filter(|s| !s.is_empty()) {
        for part in raw.split([',', '/', '|']) {
            let cleaned = part.trim();
            if !cleaned.is_empty() && !langs.iter().any(|l| l.eq_ignore_ascii_case(cleaned)) {
                langs.push(cleaned.to_string());
            }
        }
    }
    if langs.is_empty() {
        langs = parsed.languages.clone();
    } else {
        for lang in &parsed.languages {
            if !lang.eq_ignore_ascii_case("English")
                && !langs.iter().any(|l| l.eq_ignore_ascii_case(lang))
            {
                langs.push(lang.clone());
            }
        }
    }
    if langs.is_empty() {
        langs.push("English".to_string());
    }
    langs
}

/// Compare a release's parsed title against the expected library item's title.
/// Normalizes punctuation, `&`/`and`, leading articles, and strips trailing edition/release
/// markers so `Dune: Part Two` matches `Dune.Part.Two.2024.IMAX` while rejecting `Dune` (1984).
fn release_title_matches_expected(parsed_title: &str, expected_title: &str) -> bool {
    const TRAILING_NOISE: &[&str] = &[
        "extended", "unrated", "theatrical", "uncut", "remastered", "redux", "hybrid", "imax",
        "enhanced", "directors", "director", "final", "ultimate", "special", "collectors",
        "anniversary", "criterion", "collection", "edition", "cut", "open", "matte", "proper",
        "repack", "internal", "limited", "complete", "pack",
    ];
    let tokenize = |raw: &str| -> Vec<String> {
        let sort = crate::library::parser::make_sort_title(raw);
        let replaced = sort.replace('&', " and ").replace(['\'', '’'], "");
        replaced
            .split(|c: char| !c.is_alphanumeric())
            .filter(|w| !w.is_empty())
            .map(str::to_string)
            .collect()
    };
    let exp = tokenize(expected_title);
    if exp.is_empty() {
        return true;
    }
    let mut act = tokenize(parsed_title);
    if act.is_empty() {
        return false;
    }
    if act == exp {
        return true;
    }
    while act.len() > exp.len()
        && act
            .last()
            .is_some_and(|w| TRAILING_NOISE.contains(&w.as_str()))
    {
        act.pop();
    }
    act == exp
}

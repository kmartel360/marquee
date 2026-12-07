use std::collections::{HashMap, HashSet};

use anyhow::Result;
use chrono::{DateTime, Duration, Utc};
use sea_orm::{ActiveModelTrait, ColumnTrait, EntityTrait, QueryFilter, QueryOrder, Set};

use crate::{
    automation::{
        config::load_automation_config,
        delay::{
            DelayCandidate, DelayDecision, DelayTargetContext, HoldGrabInput, evaluate_delay,
            resolve_delay_profile, supersede_pending_for_slot, upsert_pending_delayed_grab,
        },
    },
    db::entities::{
        custom_formats, delay_profiles, download_blocklist, episodes, indexers, media_files,
        media_items, quality_profiles, tracked_downloads, version_target_episodes,
        version_targets,
    },
    downloads::manager::{GrabReleaseRequest, grab_release},
    events::AppEvent,
    indexers::{RawRelease, SearchQueryParams, client, record_failure, record_success},
    library::{lifecycle::release_matches_edition, parser::parse_release_name},
    quality::{
        CustomFormat, QualityProfile, load_global_size_limits, preset_size_limits,
        resolve_quality_name,
        scorer::{is_upgrade, score_release_with_bad_groups},
    },
    tasks::TaskDeps,
};

#[derive(Debug, Default, Clone)]
pub struct RssSyncSummary {
    pub disabled: bool,
    pub indexers_polled: usize,
    pub releases_seen: usize,
    pub matched: usize,
    pub delayed: usize,
    pub grabbed: usize,
    pub skipped_backpressure: bool,
}

impl RssSyncSummary {
    pub fn to_message(&self) -> String {
        if self.disabled {
            return "RSS Sync is disabled in settings.".to_string();
        }
        let bp = if self.skipped_backpressure {
            " (paused grabbing due to queue/hourly cap)"
        } else {
            ""
        };
        format!(
            "Polled {} indexer(s): {} new release(s), {} matched, {} grabbed, {} delayed{bp}.",
            self.indexers_polled, self.releases_seen, self.matched, self.grabbed, self.delayed
        )
    }
}

struct CandidateGrab {
    release: RawRelease,
    media_item_id: String,
    media_type: String,
    version_target_id: String,
    episode_id: Option<String>,
    quality: String,
    quality_rank: usize,
    meets_cutoff: bool,
    cutoff_quality_name: Option<String>,
    custom_format_score: i32,
    prefer_freeleech_bonus: bool,
    indexer_priority: i32,
    broadcast_type: Option<String>,
    episode_air_timestamp: Option<DateTime<Utc>>,
    item_tags: Vec<String>,
    published_at: DateTime<Utc>,
}

pub async fn run_rss_sync(deps: &TaskDeps) -> Result<RssSyncSummary> {
    let cfg = load_automation_config(&deps.db, &deps.secret_key)
        .await
        .unwrap_or_default();

    if !cfg.rss_enabled {
        return Ok(RssSyncSummary {
            disabled: true,
            ..Default::default()
        });
    }

    let now = Utc::now();
    let active_indexers = indexers::Entity::find()
        .filter(indexers::Column::Enabled.eq(true))
        .filter(indexers::Column::EnableRss.eq(true))
        .order_by_asc(indexers::Column::Priority)
        .all(&deps.db)
        .await?;

    let enabled_clients = crate::db::entities::download_clients::Entity::find()
        .filter(crate::db::entities::download_clients::Column::Enabled.eq(true))
        .all(&deps.db)
        .await?;
    let has_usenet_client = enabled_clients.iter().any(|c| {
        c.protocol.eq_ignore_ascii_case("usenet")
            || matches!(
                c.client_type.as_str(),
                "sabnzbd" | "nzbget" | "usenet_blackhole"
            )
    });
    let has_torrent_client = enabled_clients.iter().any(|c| {
        c.protocol.eq_ignore_ascii_case("torrent")
            || matches!(
                c.client_type.as_str(),
                "qbittorrent" | "transmission" | "deluge" | "rtorrent" | "torrent_blackhole"
            )
    });
    let has_client_for = |proto: &str| match crate::indexers::download_protocol_for_indexer(proto) {
        Some("usenet") => has_usenet_client,
        Some("torrent") => has_torrent_client,
        _ => false,
    };

    let mut summary = RssSyncSummary::default();
    let mut new_releases: Vec<(RawRelease, i32, i32, String, Vec<String>)> = Vec::new();

    for idx in active_indexers {
        if !has_client_for(&idx.protocol) {
            continue;
        }
        if let Some(backoff) = idx.backoff_until
            && backoff.with_timezone(&Utc) > now
        {
            continue;
        }

        let categories: Vec<i32> =
            serde_json::from_str(&idx.categories_json).unwrap_or_default();
        let api_key = idx
            .api_key_enc
            .as_deref()
            .and_then(|enc| deps.secret_key.decrypt(enc).ok());

        let params = SearchQueryParams {
            search_type: "search".to_string(),
            query: None,
            categories,
            limit: Some(100),
            ..Default::default()
        };

        let start = std::time::Instant::now();
        let res = client::search_indexer(&deps.http_client, &idx, api_key.as_deref(), &params).await;
        let elapsed_ms = start.elapsed().as_millis().min(i32::MAX as u128) as i32;
        summary.indexers_polled += 1;

        let releases = match res {
            Ok(list) => {
                let _ = record_success(&deps.db, &idx.id, elapsed_ms).await;
                crate::notifications::clear_health_issue(&format!("indexer:{}", idx.id));
                list
            }
            Err(err) => {
                let err_msg = err.to_string();
                let _ = record_failure(&deps.db, &idx.id, &err_msg).await;
                crate::notifications::dispatch_health_issue(
                    &deps.db,
                    &deps.secret_key,
                    &deps.http_client,
                    &format!("indexer:{}", idx.id),
                    format!("Indexer failing: {}", idx.name),
                    err_msg,
                    vec![("Indexer", idx.name.clone())],
                )
                .await;
                continue;
            }
        };

        let last_guid = idx.last_rss_guid.as_deref();
        let last_pub = idx.last_rss_pub_date.map(|d| d.with_timezone(&Utc));

        let newest_guid = releases.first().map(|r| r.guid.clone());
        let max_pub = releases
            .iter()
            .filter_map(|r| r.publish_date.as_deref().and_then(parse_pub_date))
            .max();

        let idx_tags: Vec<String> = serde_json::from_str(&idx.tags_json).unwrap_or_default();
        for rel in releases {
            if last_guid.is_some_and(|g| !g.is_empty() && g == rel.guid) {
                break;
            }
            if let (Some(lp), Some(rp)) = (
                last_pub,
                rel.publish_date.as_deref().and_then(parse_pub_date),
            ) && rp < lp
            {
                // Skip items older than the high-water timestamp without breaking,
                // so unsorted / Prowlarr-aggregated feeds and same-second timestamps aren't dropped.
                continue;
            }
            new_releases.push((
                rel,
                idx.priority,
                idx.minimum_seeders,
                idx.freeleech_mode.clone(),
                idx_tags.clone(),
            ));
        }

        // Advance RSS high-water cursor
        let next_pub = match (last_pub, max_pub) {
            (Some(lp), Some(mp)) => Some(lp.max(mp)),
            (None, Some(mp)) => Some(mp),
            _ => None,
        };
        if newest_guid.is_some() || next_pub.is_some() {
            let mut active: indexers::ActiveModel = idx.into();
            if let Some(g) = newest_guid {
                active.last_rss_guid = Set(Some(g));
            }
            if let Some(p) = next_pub {
                active.last_rss_pub_date = Set(Some(p.fixed_offset()));
            }
            active.updated_at = Set(Utc::now().fixed_offset());
            let _ = active.update(&deps.db).await;
        }
    }

    summary.releases_seen = new_releases.len();
    if new_releases.is_empty() {
        return Ok(summary);
    }

    // Load library & quality context (skip targets in disabled libraries)
    let enabled_library_ids: HashSet<String> = crate::db::entities::libraries::Entity::find()
        .filter(crate::db::entities::libraries::Column::Enabled.eq(true))
        .all(&deps.db)
        .await?
        .into_iter()
        .map(|l| l.id)
        .collect();
    let targets: Vec<version_targets::Model> = version_targets::Entity::find()
        .filter(version_targets::Column::Monitored.eq(true))
        .all(&deps.db)
        .await?
        .into_iter()
        .filter(|t| enabled_library_ids.contains(&t.library_id))
        .collect();
    if targets.is_empty() {
        return Ok(summary);
    }

    let items: HashMap<String, media_items::Model> = media_items::Entity::find()
        .all(&deps.db)
        .await?
        .into_iter()
        .map(|m| (m.id.clone(), m))
        .collect();

    let all_episodes = episodes::Entity::find().all(&deps.db).await?;
    let mut episodes_by_item: HashMap<String, Vec<episodes::Model>> = HashMap::new();
    for ep in all_episodes {
        episodes_by_item
            .entry(ep.media_item_id.clone())
            .or_default()
            .push(ep);
    }

    let episode_monitored_overrides: HashMap<(String, String), bool> =
        version_target_episodes::Entity::find()
            .all(&deps.db)
            .await?
            .into_iter()
            .map(|r| ((r.version_target_id, r.episode_id), r.monitored))
            .collect();

    let all_files = media_files::Entity::find().all(&deps.db).await?;
    let mut files_by_slot: HashMap<(String, Option<String>), media_files::Model> = HashMap::new();
    for f in all_files {
        files_by_slot.insert((f.version_target_id.clone(), f.episode_id.clone()), f);
    }

    let global_limits = load_global_size_limits(&deps.db, &deps.secret_key)
        .await
        .unwrap_or_else(|_| preset_size_limits("trash"));
    let simple_map = crate::quality::simple::load_simple_profile_configs(&deps.db, &deps.secret_key)
        .await
        .unwrap_or_default();
    let bad_groups = crate::quality::simple::load_bad_groups_feed(&deps.db, &deps.secret_key)
        .await
        .unwrap_or_default();
    let profiles: HashMap<String, QualityProfile> = quality_profiles::Entity::find()
        .all(&deps.db)
        .await?
        .into_iter()
        .map(|m| {
            let id = m.id.clone();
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
            (id, p)
        })
        .collect();
    let formats: Vec<CustomFormat> = custom_formats::Entity::find()
        .all(&deps.db)
        .await?
        .into_iter()
        .map(CustomFormat::from_model)
        .collect();

    let blocklisted_titles: HashSet<String> = download_blocklist::Entity::find()
        .all(&deps.db)
        .await?
        .into_iter()
        .map(|b| b.release_title.trim().to_ascii_lowercase())
        .collect();

    let active_tracked = tracked_downloads::Entity::find()
        .filter(tracked_downloads::Column::State.is_in([
            "queued",
            "downloading",
            "relocating",
            "importing",
        ]))
        .all(&deps.db)
        .await?;

    let mut active_count = active_tracked.len();
    let mut active_slots: HashSet<(String, Option<String>)> = HashSet::new();
    for t in &active_tracked {
        if let Some(vt_id) = &t.version_target_id {
            let ep_ids: Vec<String> =
                serde_json::from_str(&t.episode_ids_json).unwrap_or_default();
            if ep_ids.is_empty() {
                active_slots.insert((vt_id.clone(), None));
            } else {
                for eid in ep_ids {
                    active_slots.insert((vt_id.clone(), Some(eid)));
                }
            }
        }
    }

    let one_hour_ago = (now - Duration::hours(1)).fixed_offset();
    let mut recent_grabs = tracked_downloads::Entity::find()
        .filter(tracked_downloads::Column::GrabbedAt.gte(one_hour_ago))
        .all(&deps.db)
        .await?
        .len();

    let all_delay_profiles = delay_profiles::Entity::find().all(&deps.db).await?;

    let today_str = now.format("%Y-%m-%d").to_string();

    // Group best candidate per (version_target_id, episode_id)
    let mut best_by_slot: HashMap<(String, Option<String>), CandidateGrab> = HashMap::new();

    // Check availability / air date
    for (rel, indexer_priority, min_seeders, freeleech_mode, idx_tags) in new_releases {
        if !has_client_for(&rel.protocol) {
            continue;
        }
        if blocklisted_titles.contains(&rel.title.trim().to_ascii_lowercase()) {
            continue;
        }
        let is_torrent = matches!(rel.protocol.as_str(), "torznab" | "torrent_rss");
        if is_torrent
            && min_seeders > 0
            && rel.seeders.is_some_and(|s| s < min_seeders)
        {
            continue;
        }
        if is_torrent && freeleech_mode == "only" && !rel.is_freeleech {
            continue;
        }

        let parsed = parse_release_name(&rel.title);
        let Some(item) = match_release_to_media_item(&rel, &parsed, &items) else {
            continue;
        };

        // Check availability / air date
        let (matched_episode_id, matched_episode_air_ts, matched_episode_runtime): (
            Option<String>,
            Option<DateTime<Utc>>,
            Option<i32>,
        ) = if item.media_type == "movies" {
            // Movie availability is checked per version_target below so per-target overrides work.
            (None, None, None)
        } else {
                let Some(item_eps) = episodes_by_item.get(&item.id) else {
                    continue;
                };
                let ep = if let (Some(s), Some(e)) = (parsed.season, parsed.episode) {
                    item_eps
                        .iter()
                        .find(|ep| ep.season_number == s && ep.episode_number == e)
                } else if let Some(abs) = parsed.absolute_episode {
                    item_eps.iter().find(|ep| ep.absolute_number == Some(abs))
                } else {
                    None
                };
                let Some(ep) = ep else {
                    continue;
                };
                let air_ts = ep.air_timestamp.map(|d| d.with_timezone(&Utc));
                // Unconditionally enforce broadcast pre-air guard (even if no delay profile is active).
                if cfg.broadcast_pre_air_guard_enabled
                    && item.broadcast_type.as_deref() != Some("streaming")
                {
                    if let Some(ts) = air_ts {
                        if ts > now {
                            continue;
                        }
                    } else if let Some(air) = ep.air_date.as_deref().filter(|s| !s.is_empty())
                        && air > today_str.as_str()
                    {
                        continue;
                    }
                }
                (Some(ep.id.clone()), air_ts, ep.runtime_mins)
            };

        let item_tags: Vec<String> = serde_json::from_str(&item.tags_json).unwrap_or_default();
        let published_at = rel
            .publish_date
            .as_deref()
            .and_then(parse_pub_date)
            .unwrap_or(now);

        // Evaluate against each monitored version_target of this media_item
        for target in targets.iter().filter(|t| t.media_item_id == item.id) {
            let mut combined_tags = item_tags.clone();
            combined_tags.extend(crate::library::lifecycle::parse_tags_json(&target.tags_json));
            if !idx_tags.is_empty()
                && !crate::indexers::indexer_matches_tags(&idx_tags, &combined_tags)
            {
                continue;
            }
            if item.media_type == "movies"
                && !super::movie_is_available(
                    item,
                    target.minimum_availability.as_deref(),
                    &today_str,
                )
            {
                continue;
            }
            if let Some(ref ep_id) = matched_episode_id
                && episode_monitored_overrides
                    .get(&(target.id.clone(), ep_id.clone()))
                    .copied()
                    == Some(false)
            {
                continue;
            }
            let slot_key = (target.id.clone(), matched_episode_id.clone());
            if active_slots.contains(&slot_key) {
                continue;
            }

            if let Some(ed) = target.edition.as_deref().map(str::trim).filter(|s| !s.is_empty())
                && !release_matches_edition(&rel.title, ed)
            {
                continue;
            }

            let profile = target
                .quality_profile_id
                .as_deref()
                .and_then(|pid| profiles.get(pid));

            let (quality, quality_rank, cf_score, meets_cutoff, cutoff_quality_name) =
                if let Some(prof) = profile {
                    let effective_runtime = matched_episode_runtime.or(item.runtime_mins);
                    let cand_eval = score_release_with_bad_groups(
                        &rel.title,
                        rel.size_bytes,
                        effective_runtime,
                        prof,
                        &formats,
                        &bad_groups.groups,
                    );
                    if !cand_eval.accepted {
                        continue;
                    }

                    if let Some(existing_file) = files_by_slot.get(&slot_key) {
                        let existing_name = existing_file
                            .original_filename
                            .as_deref()
                            .unwrap_or(&existing_file.relative_path);
                        let cur_eval = score_release_with_bad_groups(
                            existing_name,
                            Some(existing_file.size_bytes.max(0) as u64),
                            effective_runtime,
                            prof,
                            &formats,
                            &bad_groups.groups,
                        );
                        let decision = is_upgrade(&cur_eval, &cand_eval, prof);
                        if !decision.should_upgrade {
                            continue;
                        }
                    }

                    let cutoff_rank = prof
                        .qualities
                        .iter()
                        .position(|q| q.name.eq_ignore_ascii_case(&prof.cutoff_quality));
                    let cand_rank = cand_eval.quality_rank.unwrap_or(usize::MAX);
                    let meets_q = cutoff_rank.is_some_and(|c| cand_rank <= c);
                    let meets_cf = cand_eval.custom_format_score >= prof.cutoff_format_score;

                    (
                        cand_eval.quality,
                        cand_rank,
                        cand_eval.custom_format_score,
                        meets_q && meets_cf,
                        Some(prof.cutoff_quality.clone()),
                    )
                } else {
                    // Without a quality profile, only grab if missing (don't blindly upgrade)
                    if files_by_slot.contains_key(&slot_key) {
                        continue;
                    }
                    (resolve_quality_name(&parsed), usize::MAX, 0, true, None)
                };

            summary.matched += 1;

            let cand = CandidateGrab {
                release: rel.clone(),
                media_item_id: item.id.clone(),
                media_type: item.media_type.clone(),
                version_target_id: target.id.clone(),
                episode_id: matched_episode_id.clone(),
                quality,
                quality_rank,
                meets_cutoff,
                cutoff_quality_name,
                custom_format_score: cf_score,
                prefer_freeleech_bonus: freeleech_mode == "prefer" && rel.is_freeleech,
                indexer_priority,
                broadcast_type: item.broadcast_type.clone(),
                episode_air_timestamp: matched_episode_air_ts,
                item_tags: combined_tags.clone(),
                published_at,
            };

            let effective_proto_pref = if cfg.protocol_preference == "score_only" {
                match resolve_delay_profile(&combined_tags, &all_delay_profiles)
                    .map(|dp| dp.preferred_protocol.as_str())
                {
                    Some("usenet") if has_usenet_client => "usenet_first",
                    Some("torrent") if has_torrent_client => "torrent_first",
                    _ => cfg.protocol_preference.as_str(),
                }
            } else {
                cfg.protocol_preference.as_str()
            };

            let replace = match best_by_slot.get(&slot_key) {
                None => true,
                Some(prev) => is_better_candidate(&cand, prev, effective_proto_pref),
            };
            if replace {
                best_by_slot.insert(slot_key, cand);
            }
        }
    }

    // Evaluate delay profiles and grab (or hold) the best eligible candidate per slot
    for (slot_key, cand) in best_by_slot {
        let episode_ids: Vec<String> = cand.episode_id.clone().into_iter().collect();
        let episode_ids_json =
            serde_json::to_string(&episode_ids).unwrap_or_else(|_| "[]".to_string());

        if let Some(delay_profile) = resolve_delay_profile(&cand.item_tags, &all_delay_profiles) {
            let mut effective_dp = delay_profile.clone();
            // Do not delay a fallback protocol waiting for a preferred protocol that has no enabled download client.
            if (effective_dp.preferred_protocol == "usenet" && !has_usenet_client)
                || (effective_dp.preferred_protocol == "torrent" && !has_torrent_client)
            {
                effective_dp.fallback_protocol_delay_mins = 0;
            }
            let decision = evaluate_delay(
                &DelayCandidate {
                    protocol: &cand.release.protocol,
                    quality: &cand.quality,
                    meets_cutoff: cand.meets_cutoff,
                    custom_format_score: cand.custom_format_score,
                    published_at: cand.published_at,
                },
                &DelayTargetContext {
                    broadcast_type: cand.broadcast_type.as_deref(),
                    episode_air_timestamp: cand.episode_air_timestamp,
                    cutoff_quality_name: cand.cutoff_quality_name.as_deref(),
                },
                &effective_dp,
                &cfg,
                now,
            );

            match decision {
                DelayDecision::RejectPreAir { reason } => {
                    tracing::debug!(
                        title = %cand.release.title,
                        reason = %reason,
                        "RSS candidate rejected by broadcast pre-air guard"
                    );
                    continue;
                }
                DelayDecision::Hold {
                    grab_after_at,
                    reason,
                } => {
                    if let Ok(inserted) = upsert_pending_delayed_grab(
                        &deps.db,
                        &deps.secret_key,
                        HoldGrabInput {
                            delay_profile_id: Some(delay_profile.id.clone()),
                            preferred_protocol: delay_profile.preferred_protocol.clone(),
                            media_item_id: cand.media_item_id.clone(),
                            version_target_id: cand.version_target_id.clone(),
                            episode_ids_json,
                            indexer_id: Some(cand.release.indexer_id.clone()),
                            indexer_name: Some(cand.release.indexer_name.clone()),
                            protocol: cand.release.protocol.clone(),
                            release_title: cand.release.title.clone(),
                            raw_download_url: cand.release.download_url.clone(),
                            quality: Some(cand.quality.clone()),
                            custom_format_score: Some(cand.custom_format_score),
                            size_bytes: cand.release.size_bytes.map(|s| s as i64),
                            reason,
                            published_at: cand.published_at,
                            grab_after_at,
                        },
                    )
                    .await
                        && inserted
                    {
                        summary.delayed += 1;
                        deps.events.publish(AppEvent::QueueUpdated);
                    }
                    continue;
                }
                DelayDecision::GrabNow => {}
            }
        }

        if active_count >= cfg.max_active_downloads || recent_grabs >= cfg.max_auto_grabs_per_hour {
            summary.skipped_backpressure = true;
            continue;
        }

        match grab_release(
            &deps.db,
            &deps.secret_key,
            &deps.http_client,
            Some(&deps.events),
            GrabReleaseRequest {
                protocol: cand.release.protocol,
                release_token: None,
                download_url: cand.release.download_url,
                title: cand.release.title,
                media_type: Some(cand.media_type),
                client_id: None,
                media_item_id: Some(cand.media_item_id),
                version_target_id: Some(cand.version_target_id.clone()),
                episode_ids,
                indexer_id: Some(cand.release.indexer_id),
                indexer_name: Some(cand.release.indexer_name),
                quality: Some(cand.quality),
                custom_format_score: Some(cand.custom_format_score),
                size_bytes: cand.release.size_bytes.map(|s| s as i64),
            },
        )
        .await
        {
            Ok(_) => {
                let _ = supersede_pending_for_slot(
                    &deps.db,
                    &cand.version_target_id,
                    &episode_ids_json,
                )
                .await;
                summary.grabbed += 1;
                active_count += 1;
                recent_grabs += 1;
                active_slots.insert(slot_key);
            }
            Err(err) => {
                tracing::warn!(error = %err, "RSS sync grab failed");
            }
        }
    }

    tracing::info!(
        indexers_polled = summary.indexers_polled,
        releases_seen = summary.releases_seen,
        matched = summary.matched,
        grabbed = summary.grabbed,
        delayed = summary.delayed,
        "RSS sync completed"
    );

    Ok(summary)
}

fn is_better_candidate(a: &CandidateGrab, b: &CandidateGrab, protocol_pref: &str) -> bool {
    let proto_rank = |p: &str| -> u8 {
        let norm = crate::indexers::download_protocol_for_indexer(p);
        let is_usenet = norm == Some("usenet");
        let is_torrent = norm == Some("torrent");
        match protocol_pref {
            "usenet_first" => u8::from(!is_usenet),
            "torrent_first" => u8::from(!is_torrent),
            _ => 0,
        }
    };
    (
        a.quality_rank,
        std::cmp::Reverse(a.custom_format_score),
        proto_rank(&a.release.protocol),
        std::cmp::Reverse(a.prefer_freeleech_bonus),
        a.indexer_priority,
        std::cmp::Reverse(a.release.seeders.unwrap_or(0)),
    ) < (
        b.quality_rank,
        std::cmp::Reverse(b.custom_format_score),
        proto_rank(&b.release.protocol),
        std::cmp::Reverse(b.prefer_freeleech_bonus),
        b.indexer_priority,
        std::cmp::Reverse(b.release.seeders.unwrap_or(0)),
    )
}

fn match_release_to_media_item<'a>(
    rel: &RawRelease,
    parsed: &crate::library::parser::ParsedRelease,
    items: &'a HashMap<String, media_items::Model>,
) -> Option<&'a media_items::Model> {
    let has_tv_signal = parsed.season.is_some()
        || parsed.episode.is_some()
        || parsed.absolute_episode.is_some()
        || rel.tvdb_id.is_some()
        || rel.categories.iter().any(|c| (5000..=5999).contains(c));
    let has_movie_cat = rel.categories.iter().any(|c| (2000..=2999).contains(c));
    let expect_tv: Option<bool> = if has_tv_signal {
        Some(true)
    } else if has_movie_cat {
        Some(false)
    } else {
        None
    };

    let type_matches = |m: &media_items::Model| -> bool {
        match expect_tv {
            Some(true) => m.media_type != "movies",
            Some(false) => m.media_type == "movies",
            None => true,
        }
    };

    // 1. External ID matching first (TMDB / IMDb / TVDB), scoped by media_type so
    // TMDB movie IDs and TV IDs never collide across namespaces.
    if let Some(tmdb) = rel.tmdb_id
        && let Some(item) = items
            .values()
            .find(|m| m.tmdb_id == Some(tmdb) && type_matches(m))
    {
        return Some(item);
    }
    if let Some(ref imdb) = rel.imdb_id {
        let norm_imdb = normalize_imdb(imdb);
        if !norm_imdb.is_empty()
            && let Some(item) = items.values().find(|m| {
                type_matches(m)
                    && m.imdb_id
                        .as_deref()
                        .is_some_and(|id| normalize_imdb(id) == norm_imdb)
            })
        {
            return Some(item);
        }
    }
    if let Some(tvdb) = rel.tvdb_id
        && let Some(item) = items
            .values()
            .find(|m| m.tvdb_id == Some(tvdb) && m.media_type != "movies")
    {
        return Some(item);
    }

    // 2. Fallback: parsed title + year (deterministic: prefer exact year match, then lowest id)
    let rel_title_norm = normalize_match_title(&parsed.title);
    if rel_title_norm.is_empty() {
        return None;
    }

    let mut candidates: Vec<&media_items::Model> = items
        .values()
        .filter(|m| {
            if !type_matches(m) || normalize_match_title(&m.title) != rel_title_norm {
                return false;
            }
            match (parsed.year, m.year) {
                (Some(ry), Some(my)) => (ry - my).abs() <= 1,
                _ => true,
            }
        })
        .collect();
    candidates.sort_by(|a, b| {
        let a_exact = parsed.year.is_some() && a.year == parsed.year;
        let b_exact = parsed.year.is_some() && b.year == parsed.year;
        b_exact.cmp(&a_exact).then_with(|| a.id.cmp(&b.id))
    });
    candidates.into_iter().next()
}

fn parse_pub_date(raw: &str) -> Option<DateTime<Utc>> {
    DateTime::parse_from_rfc2822(raw)
        .or_else(|_| DateTime::parse_from_rfc3339(raw))
        .ok()
        .map(|dt| dt.with_timezone(&Utc))
}

fn normalize_imdb(raw: &str) -> String {
    raw.trim()
        .trim_start_matches("tt")
        .trim_start_matches("TT")
        .to_string()
}

fn normalize_match_title(raw: &str) -> String {
    raw.chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .map(|c| c.to_ascii_lowercase())
        .collect()
}

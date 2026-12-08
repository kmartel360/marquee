use std::collections::{BTreeMap, HashMap, HashSet};

use anyhow::Result;
use chrono::{DateTime, Duration, Utc};
use sea_orm::{ActiveModelTrait, ColumnTrait, EntityTrait, QueryFilter, QueryOrder, Set};

use crate::{
    automation::config::load_automation_config,
    db::{
        entities::{
            custom_formats, episodes, media_files, media_items, quality_profiles,
            tracked_downloads, version_target_episodes, version_targets,
        },
        settings_store,
    },
    indexers::search::{InteractiveSearchRequest, run_automatic_search},
    quality::{
        CustomFormat, QualityProfile, effective_quality_rank, load_global_size_limits,
        preset_size_limits,
        scorer::{ScoreContext, score_release_with_context},
    },
    tasks::TaskDeps,
};

const SETTING_SWEEP_LAST_SEARCHED: &str = "automation.sweep_last_searched";

#[derive(Debug, Default, Clone)]
pub struct SweepSummary {
    pub disabled: bool,
    pub backpressure_reason: Option<String>,
    pub candidates_evaluated: usize,
    pub searched: usize,
    pub grabbed: usize,
}

impl SweepSummary {
    pub fn to_message(&self) -> String {
        if self.disabled {
            return "Missing & Upgrade Sweep is disabled in settings.".to_string();
        }
        if let Some(ref reason) = self.backpressure_reason {
            return format!("Sweep skipped: {reason}");
        }
        format!(
            "Swept {} of {} eligible target(s): {} release(s) grabbed.",
            self.searched, self.candidates_evaluated, self.grabbed
        )
    }
}

pub async fn run_missing_upgrade_sweep(deps: &TaskDeps) -> Result<SweepSummary> {
    let cfg = load_automation_config(&deps.db, &deps.secret_key)
        .await
        .unwrap_or_default();

    if !cfg.sweep_enabled && !cfg.upgrade_sweep_enabled {
        return Ok(SweepSummary {
            disabled: true,
            ..Default::default()
        });
    }

    if crate::library::media_management::is_read_only_effective(
        &deps.db,
        &deps.secret_key,
        deps.config.read_only_mode,
    )
    .await
    {
        tracing::info!("skipping missing/upgrade sweep because Read-Only Safe Mode is active");
        return Ok(SweepSummary {
            backpressure_reason: Some("Read-Only Safe Mode is active".to_string()),
            ..Default::default()
        });
    }

    // Check queue backpressure & rolling 1-hour grab cap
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
    if active_count >= cfg.max_active_downloads {
        return Ok(SweepSummary {
            backpressure_reason: Some(format!(
                "active downloads ({active_count}) reached cap ({})",
                cfg.max_active_downloads
            )),
            ..Default::default()
        });
    }

    let one_hour_ago = (Utc::now() - Duration::hours(1)).fixed_offset();
    let mut recent_grabs = tracked_downloads::Entity::find()
        .filter(tracked_downloads::Column::GrabbedAt.gte(one_hour_ago))
        .all(&deps.db)
        .await?
        .len();
    if recent_grabs >= cfg.max_auto_grabs_per_hour {
        return Ok(SweepSummary {
            backpressure_reason: Some(format!(
                "hourly automated grabs ({recent_grabs}) reached cap ({})",
                cfg.max_auto_grabs_per_hour
            )),
            ..Default::default()
        });
    }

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

    // Load monitored version targets belonging to enabled libraries, ordered fairly by least-recently-updated
    let enabled_library_ids: HashSet<String> = crate::db::entities::libraries::Entity::find()
        .filter(crate::db::entities::libraries::Column::Enabled.eq(true))
        .all(&deps.db)
        .await?
        .into_iter()
        .map(|l| l.id)
        .collect();
    let targets: Vec<version_targets::Model> = version_targets::Entity::find()
        .filter(version_targets::Column::Monitored.eq(true))
        .order_by_asc(version_targets::Column::UpdatedAt)
        .all(&deps.db)
        .await?
        .into_iter()
        .filter(|t| enabled_library_ids.contains(&t.library_id))
        .collect();

    if targets.is_empty() {
        return Ok(SweepSummary::default());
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

    let ep_monitored_overrides: HashMap<(String, String), bool> =
        version_target_episodes::Entity::find()
            .all(&deps.db)
            .await?
            .into_iter()
            .map(|r| ((r.version_target_id, r.episode_id), r.monitored))
            .collect();

    let all_files = media_files::Entity::find().all(&deps.db).await?;
    let mut files_by_target: HashMap<String, Vec<media_files::Model>> = HashMap::new();
    for f in all_files {
        files_by_target
            .entry(f.version_target_id.clone())
            .or_default()
            .push(f);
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

    enum SweepWork {
        Movie {
            target: version_targets::Model,
        },
        TvSeason {
            target: version_targets::Model,
            season: i32,
            episodes: Vec<(String, i32)>,
        },
        TvEpisode {
            target: version_targets::Model,
            season: i32,
            episode: i32,
            episode_id: String,
        },
    }

    let now = Utc::now();
    let today_str = now.format("%Y-%m-%d").to_string();
    let cooldown = Duration::hours(cfg.sweep_cooldown_hours as i64);

    // Load per-target search cooldown timestamps and prune expired entries.
    let mut last_searched_map: HashMap<String, DateTime<Utc>> =
        settings_store::get_setting(&deps.db, &deps.secret_key, SETTING_SWEEP_LAST_SEARCHED)
            .await
            .ok()
            .flatten()
            .and_then(|raw| serde_json::from_str::<HashMap<String, String>>(&raw).ok())
            .map(|m| {
                m.into_iter()
                    .filter_map(|(k, v)| {
                        DateTime::parse_from_rfc3339(&v)
                            .ok()
                            .map(|dt| (k, dt.with_timezone(&Utc)))
                    })
                    .filter(|(_, ts)| cfg.sweep_cooldown_hours > 0 && now - *ts < cooldown)
                    .collect()
            })
            .unwrap_or_default();

    // Select missing or cutoff-unmet targets / episodes
    let mut work_queue: Vec<SweepWork> = Vec::new();
    for target in targets {
        if cfg.sweep_cooldown_hours > 0
            && last_searched_map
                .get(&target.id)
                .is_some_and(|ts| now - *ts < cooldown)
        {
            continue;
        }
        let Some(item) = items.get(&target.media_item_id) else {
            continue;
        };

        let existing = files_by_target
            .get(&target.id)
            .map(Vec::as_slice)
            .unwrap_or(&[]);

        if item.media_type == "movies" {
            if !super::movie_is_available(item, target.minimum_availability.as_deref(), &today_str) {
                continue;
            }
            if active_slots.contains(&(target.id.clone(), None)) {
                continue;
            }
            let needs_search = if existing.is_empty() {
                cfg.sweep_enabled
            } else if cfg.upgrade_sweep_enabled
                && let Some(prof) = target
                    .quality_profile_id
                    .as_deref()
                    .and_then(|pid| profiles.get(pid))
            {
                if !prof.upgrade_allowed {
                    false
                } else {
                    let cutoff_rank =
                        effective_quality_rank(&prof.qualities, &prof.cutoff_quality);
                    existing.iter().any(|f| {
                        let fname = f.original_filename.as_deref().unwrap_or(&f.relative_path);
                        let ctx = ScoreContext {
                            size_bytes: Some(f.size_bytes.max(0) as u64),
                            runtime_mins: item.runtime_mins,
                            indexer_flags: &[],
                            original_language: item.original_language.as_deref(),
                            community_bad_groups: &bad_groups.groups,
                        seadex_match: None,
                        };
                        let eval = score_release_with_context(fname, prof, &formats, &ctx);
                        let cur_rank = eval.quality_rank.unwrap_or(usize::MAX);
                        let below_quality_cutoff = cutoff_rank.is_some_and(|c| cur_rank > c);
                        let below_cf_cutoff =
                            eval.custom_format_score < prof.effective_cutoff_format_score();
                        below_quality_cutoff || below_cf_cutoff
                    })
                }
            } else {
                false
            };

            if needs_search {
                work_queue.push(SweepWork::Movie { target });
            }
        } else {
            let Some(item_eps) = episodes_by_item.get(&item.id) else {
                continue;
            };
            let owned_files_by_ep: HashMap<&str, &media_files::Model> = existing
                .iter()
                .filter_map(|f| f.episode_id.as_deref().map(|eid| (eid, f)))
                .collect();

            if cfg.sweep_enabled {
                let mut missing_by_season: BTreeMap<i32, Vec<&episodes::Model>> = BTreeMap::new();
                for ep in item_eps {
                    if ep.season_number < 0
                        || owned_files_by_ep.contains_key(ep.id.as_str())
                        || active_slots.contains(&(target.id.clone(), Some(ep.id.clone())))
                    {
                        continue;
                    }
                    // Specials (Season 0) default to unmonitored unless explicitly monitored via override.
                    let default_monitored = ep.season_number > 0;
                    let is_monitored = ep_monitored_overrides
                        .get(&(target.id.clone(), ep.id.clone()))
                        .copied()
                        .unwrap_or(default_monitored);
                    if !is_monitored {
                        continue;
                    }
                    let is_aired = super::episode_is_sweep_eligible(
                        item,
                        ep,
                        cfg.broadcast_pre_air_guard_enabled,
                        now,
                        &today_str,
                    );
                    if is_aired {
                        missing_by_season
                            .entry(ep.season_number)
                            .or_default()
                            .push(ep);
                    }
                }

                for (season_num, mut eps) in missing_by_season {
                    eps.sort_by_key(|e| e.episode_number);
                    if eps.len() == 1 {
                        let ep = eps[0];
                        work_queue.push(SweepWork::TvEpisode {
                            target: target.clone(),
                            season: season_num,
                            episode: ep.episode_number,
                            episode_id: ep.id.clone(),
                        });
                    } else {
                        work_queue.push(SweepWork::TvSeason {
                            target: target.clone(),
                            season: season_num,
                            episodes: eps
                                .into_iter()
                                .map(|e| (e.id.clone(), e.episode_number))
                                .collect(),
                        });
                    }
                }
            }

            if cfg.upgrade_sweep_enabled
                && let Some(prof) = target
                    .quality_profile_id
                    .as_deref()
                    .and_then(|pid| profiles.get(pid))
                && prof.upgrade_allowed
            {
                let cutoff_rank =
                    effective_quality_rank(&prof.qualities, &prof.cutoff_quality);
                for ep in item_eps {
                    if ep.season_number < 0
                        || active_slots.contains(&(target.id.clone(), Some(ep.id.clone())))
                    {
                        continue;
                    }
                    let default_monitored = ep.season_number > 0;
                    let is_monitored = ep_monitored_overrides
                        .get(&(target.id.clone(), ep.id.clone()))
                        .copied()
                        .unwrap_or(default_monitored);
                    if !is_monitored {
                        continue;
                    }
                    let Some(existing_file) = owned_files_by_ep.get(ep.id.as_str()) else {
                        continue;
                    };
                    let fname = existing_file
                        .original_filename
                        .as_deref()
                        .unwrap_or(&existing_file.relative_path);
                    let ctx = ScoreContext {
                        size_bytes: Some(existing_file.size_bytes.max(0) as u64),
                        runtime_mins: ep.runtime_mins.or(item.runtime_mins),
                        indexer_flags: &[],
                        original_language: item.original_language.as_deref(),
                        community_bad_groups: &bad_groups.groups,
                        seadex_match: None,
                    };
                    let eval = score_release_with_context(fname, prof, &formats, &ctx);
                    let cur_rank = eval.quality_rank.unwrap_or(usize::MAX);
                    let below_quality_cutoff = cutoff_rank.is_some_and(|c| cur_rank > c);
                    let below_cf_cutoff =
                        eval.custom_format_score < prof.effective_cutoff_format_score();
                    if below_quality_cutoff || below_cf_cutoff {
                        work_queue.push(SweepWork::TvEpisode {
                            target: target.clone(),
                            season: ep.season_number,
                            episode: ep.episode_number,
                            episode_id: ep.id.clone(),
                        });
                    }
                }
            }
        }
    }

    let mut summary = SweepSummary {
        candidates_evaluated: work_queue.len(),
        ..Default::default()
    };

    let mut pending_work_by_target: HashMap<String, usize> = HashMap::new();
    for w in &work_queue {
        let tid = match w {
            SweepWork::Movie { target }
            | SweepWork::TvSeason { target, .. }
            | SweepWork::TvEpisode { target, .. } => &target.id,
        };
        *pending_work_by_target.entry(tid.clone()).or_insert(0) += 1;
    }

    let batch_limit = cfg.sweep_batch_size.max(1);
    let mut touched_targets: HashSet<String> = HashSet::new();
    let mut completed_targets: HashSet<String> = HashSet::new();
    for work in work_queue {
        if summary.searched >= batch_limit
            || active_count >= cfg.max_active_downloads
            || recent_grabs >= cfg.max_auto_grabs_per_hour
        {
            break;
        }

        let target_id = match &work {
            SweepWork::Movie { target }
            | SweepWork::TvSeason { target, .. }
            | SweepWork::TvEpisode { target, .. } => target.id.clone(),
        };
        let target_ref = match &work {
            SweepWork::Movie { target }
            | SweepWork::TvSeason { target, .. }
            | SweepWork::TvEpisode { target, .. } => target,
        };
        if touched_targets.insert(target_id.clone()) {
            // Touch updated_at so fair rotation moves this target to the back of the queue
            let mut active_vt: version_targets::ActiveModel = target_ref.clone().into();
            active_vt.updated_at = Set(Utc::now().fixed_offset());
            let _ = active_vt.update(&deps.db).await;
        }

        let mut interrupted = false;
        match work {
            SweepWork::Movie { target } => {
                let req = InteractiveSearchRequest {
                    query: None,
                    media_item_id: Some(target.media_item_id.clone()),
                    version_target_id: Some(target.id.clone()),
                    episode_ids: Vec::new(),
                    search_type: Some("movie".to_string()),
                    season: None,
                    episode: None,
                    quality_profile_id: target.quality_profile_id.clone(),
                    edition: target.edition.clone(),
                    categories: Vec::new(),
                    limit: Some(50),
                };
                summary.searched += 1;
                match run_automatic_search(
                    &deps.db,
                    &deps.secret_key,
                    &deps.http_client,
                    &deps.release_tokens,
                    Some(&deps.events),
                    req,
                )
                .await
                {
                    Ok(resp) if resp.grabbed.is_some() => {
                        summary.grabbed += 1;
                        active_count += 1;
                        recent_grabs += 1;
                    }
                    Ok(_) => {}
                    Err(err) => {
                        tracing::warn!(
                            version_target_id = %target.id,
                            error = %err,
                            "missing/upgrade sweep movie search failed"
                        );
                    }
                }
                tokio::time::sleep(std::time::Duration::from_millis(200)).await;
            }
            SweepWork::TvEpisode {
                target,
                season,
                episode,
                episode_id,
            } => {
                let req = InteractiveSearchRequest {
                    query: None,
                    media_item_id: Some(target.media_item_id.clone()),
                    version_target_id: Some(target.id.clone()),
                    episode_ids: vec![episode_id],
                    search_type: Some("tvsearch".to_string()),
                    season: Some(season),
                    episode: Some(episode),
                    quality_profile_id: target.quality_profile_id.clone(),
                    edition: target.edition.clone(),
                    categories: Vec::new(),
                    limit: Some(50),
                };
                summary.searched += 1;
                match run_automatic_search(
                    &deps.db,
                    &deps.secret_key,
                    &deps.http_client,
                    &deps.release_tokens,
                    Some(&deps.events),
                    req,
                )
                .await
                {
                    Ok(resp) if resp.grabbed.is_some() => {
                        summary.grabbed += 1;
                        active_count += 1;
                        recent_grabs += 1;
                    }
                    Ok(_) => {}
                    Err(err) => {
                        tracing::warn!(
                            version_target_id = %target.id,
                            season,
                            episode,
                            error = %err,
                            "missing/upgrade sweep episode search failed"
                        );
                    }
                }
                tokio::time::sleep(std::time::Duration::from_millis(200)).await;
            }
            SweepWork::TvSeason {
                target,
                season,
                episodes: season_eps,
            } => {
                let pack_req = InteractiveSearchRequest {
                    query: None,
                    media_item_id: Some(target.media_item_id.clone()),
                    version_target_id: Some(target.id.clone()),
                    episode_ids: season_eps.iter().map(|(id, _)| id.clone()).collect(),
                    search_type: Some("tvsearch".to_string()),
                    season: Some(season),
                    episode: None,
                    quality_profile_id: target.quality_profile_id.clone(),
                    edition: target.edition.clone(),
                    categories: Vec::new(),
                    limit: Some(50),
                };
                summary.searched += 1;
                let pack_grabbed = match run_automatic_search(
                    &deps.db,
                    &deps.secret_key,
                    &deps.http_client,
                    &deps.release_tokens,
                    Some(&deps.events),
                    pack_req,
                )
                .await
                {
                    Ok(resp) => resp.grabbed.is_some(),
                    Err(err) => {
                        tracing::warn!(
                            version_target_id = %target.id,
                            season,
                            error = %err,
                            "missing/upgrade sweep season search failed"
                        );
                        false
                    }
                };
                tokio::time::sleep(std::time::Duration::from_millis(200)).await;
                if pack_grabbed {
                    summary.grabbed += 1;
                    active_count += 1;
                    recent_grabs += 1;
                } else {
                    // Fall back to individual missing episodes in this season
                    for (ep_id, ep_num) in season_eps {
                        if summary.searched >= batch_limit
                            || active_count >= cfg.max_active_downloads
                            || recent_grabs >= cfg.max_auto_grabs_per_hour
                        {
                            interrupted = true;
                            break;
                        }
                        let ep_req = InteractiveSearchRequest {
                            query: None,
                            media_item_id: Some(target.media_item_id.clone()),
                            version_target_id: Some(target.id.clone()),
                            episode_ids: vec![ep_id],
                            search_type: Some("tvsearch".to_string()),
                            season: Some(season),
                            episode: Some(ep_num),
                            quality_profile_id: target.quality_profile_id.clone(),
                            edition: target.edition.clone(),
                            categories: Vec::new(),
                            limit: Some(50),
                        };
                        summary.searched += 1;
                        match run_automatic_search(
                            &deps.db,
                            &deps.secret_key,
                            &deps.http_client,
                            &deps.release_tokens,
                            Some(&deps.events),
                            ep_req,
                        )
                        .await
                        {
                            Ok(resp) if resp.grabbed.is_some() => {
                                summary.grabbed += 1;
                                active_count += 1;
                                recent_grabs += 1;
                            }
                            Ok(_) => {}
                            Err(err) => {
                                tracing::warn!(
                                    version_target_id = %target.id,
                                    season,
                                    episode = ep_num,
                                    error = %err,
                                    "missing/upgrade sweep episode fallback failed"
                                );
                            }
                        }
                        tokio::time::sleep(std::time::Duration::from_millis(200)).await;
                    }
                }
            }
        }

        if !interrupted && let Some(rem) = pending_work_by_target.get_mut(&target_id) {
            *rem = rem.saturating_sub(1);
            if *rem == 0 {
                completed_targets.insert(target_id);
            }
        }
    }

    if cfg.sweep_cooldown_hours > 0 && !completed_targets.is_empty() {
        for tid in completed_targets {
            last_searched_map.insert(tid, now);
        }
        let serialized: HashMap<String, String> = last_searched_map
            .into_iter()
            .map(|(k, ts)| (k, ts.to_rfc3339()))
            .collect();
        if let Ok(json) = serde_json::to_string(&serialized) {
            let _ = settings_store::set_setting(
                &deps.db,
                &deps.secret_key,
                SETTING_SWEEP_LAST_SEARCHED,
                &json,
                false,
            )
            .await;
        }
    }

    tracing::info!(
        candidates_evaluated = summary.candidates_evaluated,
        searched = summary.searched,
        grabbed = summary.grabbed,
        "missing/upgrade sweep completed"
    );

    Ok(summary)
}

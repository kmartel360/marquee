use std::collections::{HashMap, HashSet};

use anyhow::Result;
use chrono::{DateTime, Duration, Utc};
use sea_orm::{ActiveModelTrait, ColumnTrait, DatabaseConnection, EntityTrait, QueryFilter, Set};
use uuid::Uuid;

use crate::{
    automation::{BlocklistIndex, config::AutomationConfig},
    crypto::SecretKey,
    db::entities::{
        custom_formats, delay_profiles, download_blocklist, media_files, media_items,
        pending_delayed_grabs, quality_profiles, tracked_downloads, version_targets,
    },
    downloads::manager::{GrabReleaseRequest, grab_release},
    events::AppEvent,
    quality::{
        CustomFormat, QualityProfile, effective_quality_rank, load_global_size_limits,
        preset_size_limits,
        scorer::{ScoreContext, is_upgrade, score_release_with_context},
    },
    tasks::TaskDeps,
};

#[derive(Debug, Clone)]
pub struct DelayCandidate<'a> {
    /// `"usenet"` | `"torrent"`
    pub protocol: &'a str,
    pub quality: &'a str,
    pub meets_cutoff: bool,
    pub custom_format_score: i32,
    pub published_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Default)]
pub struct DelayTargetContext<'a> {
    /// `"broadcast"` | `"streaming"` | `None`
    pub broadcast_type: Option<&'a str>,
    pub episode_air_timestamp: Option<DateTime<Utc>>,
    pub cutoff_quality_name: Option<&'a str>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DelayDecision {
    RejectPreAir { reason: String },
    GrabNow,
    Hold {
        grab_after_at: DateTime<Utc>,
        reason: String,
    },
}

/// Normalize protocol names (`newznab` -> `usenet`, `torznab` -> `torrent`).
pub fn canonical_protocol(raw: &str) -> &'static str {
    match raw.trim().to_ascii_lowercase().as_str() {
        "usenet" | "newznab" => "usenet",
        _ => "torrent",
    }
}

/// Pure delay evaluation engine used by passive RSS Sync.
/// Manual interactive/automatic searches bypass this engine and grab immediately.
pub fn evaluate_delay(
    candidate: &DelayCandidate<'_>,
    target_ctx: &DelayTargetContext<'_>,
    profile: &delay_profiles::Model,
    cfg: &AutomationConfig,
    now: DateTime<Utc>,
) -> DelayDecision {
    // Rule 1: Broadcast Pre-Air Guard (TVMaze network vs. webChannel)
    if cfg.broadcast_pre_air_guard_enabled
        && target_ctx.broadcast_type == Some("broadcast")
        && let Some(air_ts) = target_ctx.episode_air_timestamp
        && now < air_ts
    {
        return DelayDecision::RejectPreAir {
            reason: format!(
                "Broadcast episode has not aired yet (airs at {})",
                air_ts.to_rfc3339()
            ),
        };
    }

    if !profile.enabled {
        return DelayDecision::GrabNow;
    }

    let proto = canonical_protocol(candidate.protocol);
    let mut best_hold: Option<(DateTime<Utc>, String)> = None;

    let mut consider = |ready_at: DateTime<Utc>, reason: String| {
        if ready_at > now {
            match &best_hold {
                None => best_hold = Some((ready_at, reason)),
                Some((cur_at, _)) if ready_at > *cur_at => best_hold = Some((ready_at, reason)),
                _ => {}
            }
        }
    };

    // Clamp future-dated RSS pubDates to `now` so a skewed clock can't hold a grab indefinitely.
    let published_at = candidate.published_at.min(now);

    // Rule 2: Usenet propagation & anti-spam age buffer
    if proto == "usenet" && profile.min_usenet_age_mins > 0 {
        let ready = published_at + Duration::minutes(i64::from(profile.min_usenet_age_mins));
        consider(ready, "Usenet propagation buffer".to_string());
    }

    // Rule 3: Protocol priority fallback wait window
    let pref = profile.preferred_protocol.trim().to_ascii_lowercase();
    if (pref == "usenet" || pref == "torrent")
        && proto != pref
        && profile.fallback_protocol_delay_mins > 0
    {
        let ready = published_at
            + Duration::minutes(i64::from(profile.fallback_protocol_delay_mins));
        let reason = if pref == "usenet" {
            "Waiting for Paid NZB".to_string()
        } else {
            "Waiting for Torrent".to_string()
        };
        consider(ready, reason);
    }

    // Rule 4: Quality patience wait (bypassed if release meets cutoff or CF threshold)
    let qual_delay = if proto == "usenet" {
        profile.usenet_delay_mins
    } else {
        profile.torrent_delay_mins
    };
    let bypassed = (profile.bypass_if_highest_quality && candidate.meets_cutoff)
        || profile
            .bypass_if_above_cf_score
            .is_some_and(|threshold| candidate.custom_format_score >= threshold);

    if qual_delay > 0 && !bypassed {
        let ready = published_at + Duration::minutes(i64::from(qual_delay));
        let reason = match target_ctx.cutoff_quality_name.filter(|s| !s.is_empty()) {
            Some(q) => format!("Waiting for {q}"),
            None => "Waiting for higher quality".to_string(),
        };
        consider(ready, reason);
    }

    match best_hold {
        Some((grab_after_at, reason)) => DelayDecision::Hold {
            grab_after_at,
            reason,
        },
        None => DelayDecision::GrabNow,
    }
}

/// Resolve the highest-priority matching DelayProfile for a media item's tags,
/// falling back to the default profile.
pub fn resolve_delay_profile<'a>(
    item_tags: &[String],
    profiles: &'a [delay_profiles::Model],
) -> Option<&'a delay_profiles::Model> {
    let mut enabled: Vec<&delay_profiles::Model> =
        profiles.iter().filter(|p| p.enabled).collect();
    enabled.sort_by_key(|p| (p.is_default, p.priority));

    // 1. First tag-scoped profile whose tags intersect item_tags
    if !item_tags.is_empty() {
        for p in &enabled {
            let p_tags: Vec<String> = serde_json::from_str(&p.tags_json).unwrap_or_default();
            if !p_tags.is_empty()
                && p_tags
                    .iter()
                    .any(|pt| item_tags.iter().any(|it| it.eq_ignore_ascii_case(pt)))
            {
                return Some(*p);
            }
        }
    }

    // 2. Fallback to default profile (or first enabled untagged profile)
    enabled
        .iter()
        .copied()
        .find(|p| p.is_default)
        .or_else(|| {
            enabled.into_iter().find(|p| {
                serde_json::from_str::<Vec<String>>(&p.tags_json)
                    .unwrap_or_default()
                    .is_empty()
            })
        })
}

pub struct HoldGrabInput {
    pub delay_profile_id: Option<String>,
    pub preferred_protocol: String,
    pub media_item_id: String,
    pub version_target_id: String,
    pub episode_ids_json: String,
    pub indexer_id: Option<String>,
    pub indexer_name: Option<String>,
    pub protocol: String,
    pub release_title: String,
    pub raw_download_url: String,
    pub quality: Option<String>,
    pub custom_format_score: Option<i32>,
    pub size_bytes: Option<i64>,
    pub reason: String,
    pub published_at: DateTime<Utc>,
    pub grab_after_at: DateTime<Utc>,
}

/// Insert or replace a `pending_delayed_grabs` row for `(version_target_id, episode_ids_json)`.
/// Encrypts `download_url_enc` via ChaCha20-Poly1305.
pub async fn upsert_pending_delayed_grab(
    db: &DatabaseConnection,
    secret_key: &SecretKey,
    input: HoldGrabInput,
) -> Result<bool> {
    let existing = pending_delayed_grabs::Entity::find()
        .filter(pending_delayed_grabs::Column::VersionTargetId.eq(&input.version_target_id))
        .filter(pending_delayed_grabs::Column::EpisodeIdsJson.eq(&input.episode_ids_json))
        .filter(pending_delayed_grabs::Column::State.eq("pending"))
        .all(db)
        .await?;

    // Resolve the target's QualityProfile so pending grabs are ranked using the profile's
    // custom tier order and Quality Groups (falling back to global canonical rank if unset).
    let target_profile_tiers: Option<Vec<crate::quality::QualityTierConfig>> =
        if let Some(vt) = version_targets::Entity::find_by_id(&input.version_target_id)
            .one(db)
            .await?
            && let Some(pid) = vt.quality_profile_id
            && let Some(pm) = quality_profiles::Entity::find_by_id(&pid).one(db).await?
        {
            Some(QualityProfile::from_model(pm).qualities)
        } else {
            None
        };
    let rank_quality = |q: Option<&str>| -> usize {
        let Some(name) = q else {
            return usize::MAX;
        };
        if let Some(tiers) = &target_profile_tiers {
            effective_quality_rank(tiers, name)
                .unwrap_or_else(|| crate::library::lifecycle::quality_rank(name))
        } else {
            crate::library::lifecycle::quality_rank(name)
        }
    };

    let now = Utc::now().fixed_offset();
    let new_proto = canonical_protocol(&input.protocol);
    let pref_proto = canonical_protocol(&input.preferred_protocol);
    let new_is_pref = new_proto == pref_proto;
    let new_cf = input.custom_format_score.unwrap_or(0);
    let new_q_rank = rank_quality(input.quality.as_deref());

    // Resolve indexer priority (lower = higher priority, default 25) so higher-priority
    // indexers win ties on equal protocol + quality + CF score.
    let indexer_priorities: std::collections::HashMap<String, i32> = if !existing.is_empty() {
        crate::db::entities::indexers::Entity::find()
            .all(db)
            .await
            .unwrap_or_default()
            .into_iter()
            .map(|i| (i.id, i.priority))
            .collect()
    } else {
        std::collections::HashMap::new()
    };
    let resolve_priority = |idx_id: Option<&str>| -> i32 {
        idx_id
            .and_then(|id| indexer_priorities.get(id).copied())
            .unwrap_or(25)
    };
    let new_priority = resolve_priority(input.indexer_id.as_deref());

    for row in &existing {
        if row
            .release_title
            .trim()
            .eq_ignore_ascii_case(input.release_title.trim())
        {
            return Ok(false);
        }
        let cur_is_pref = canonical_protocol(&row.protocol) == pref_proto;
        let cur_q_rank = rank_quality(row.quality.as_deref());
        let cur_cf = row.custom_format_score.unwrap_or(0);
        let cur_priority = resolve_priority(row.indexer_id.as_deref());
        // Keep existing pending grab if it is strictly better on preferred protocol,
        // or same protocol with strictly higher quality tier (lower rank index),
        // or same protocol + quality with strictly higher CF score,
        // or same protocol + quality + CF with strictly higher indexer priority (lower number),
        // or fully tied with earlier-or-equal grab_after_at.
        let cur_wins = (cur_is_pref && !new_is_pref)
            || (cur_is_pref == new_is_pref && cur_q_rank < new_q_rank)
            || (cur_is_pref == new_is_pref && cur_q_rank == new_q_rank && cur_cf > new_cf)
            || (cur_is_pref == new_is_pref
                && cur_q_rank == new_q_rank
                && cur_cf == new_cf
                && cur_priority < new_priority)
            || (cur_is_pref == new_is_pref
                && cur_q_rank == new_q_rank
                && cur_cf == new_cf
                && cur_priority == new_priority
                && row.grab_after_at.with_timezone(&Utc) <= input.grab_after_at);
        if cur_wins {
            return Ok(false);
        }
    }

    // Supersede worse existing pending rows for this slot
    for row in existing {
        let mut active: pending_delayed_grabs::ActiveModel = row.into();
        active.state = Set("superseded".to_string());
        active.updated_at = Set(now);
        let _ = active.update(db).await;
    }

    let download_url_enc = secret_key.encrypt(input.raw_download_url.trim())?;
    pending_delayed_grabs::ActiveModel {
        id: Set(Uuid::new_v4().to_string()),
        delay_profile_id: Set(input.delay_profile_id),
        media_item_id: Set(input.media_item_id),
        version_target_id: Set(input.version_target_id),
        episode_ids_json: Set(input.episode_ids_json),
        indexer_id: Set(input.indexer_id),
        indexer_name: Set(input.indexer_name),
        protocol: Set(new_proto.to_string()),
        release_title: Set(input.release_title),
        download_url_enc: Set(download_url_enc),
        quality: Set(input.quality),
        custom_format_score: Set(input.custom_format_score),
        size_bytes: Set(input.size_bytes),
        reason: Set(input.reason),
        published_at: Set(input.published_at.fixed_offset()),
        grab_after_at: Set(input.grab_after_at.fixed_offset()),
        state: Set("pending".to_string()),
        created_at: Set(now),
        updated_at: Set(now),
    }
    .insert(db)
    .await?;

    Ok(true)
}

/// Mark any pending delayed grabs for `version_target_id` whose episode set overlaps
/// `episode_ids_json` (or matches when both are empty, e.g. movies) as `superseded`.
pub async fn supersede_pending_for_slot(
    db: &DatabaseConnection,
    version_target_id: &str,
    episode_ids_json: &str,
) -> Result<()> {
    let target_eps: HashSet<String> =
        serde_json::from_str::<Vec<String>>(episode_ids_json)
            .unwrap_or_default()
            .into_iter()
            .collect();
    let rows = pending_delayed_grabs::Entity::find()
        .filter(pending_delayed_grabs::Column::VersionTargetId.eq(version_target_id))
        .filter(pending_delayed_grabs::Column::State.eq("pending"))
        .all(db)
        .await?;

    let now = Utc::now().fixed_offset();
    for row in rows {
        let row_eps: HashSet<String> =
            serde_json::from_str::<Vec<String>>(&row.episode_ids_json)
                .unwrap_or_default()
                .into_iter()
                .collect();
        let overlaps = if target_eps.is_empty() && row_eps.is_empty() {
            true
        } else {
            !target_eps.is_empty() && row_eps.iter().any(|ep| target_eps.contains(ep))
        };
        if !overlaps {
            continue;
        }
        let mut active: pending_delayed_grabs::ActiveModel = row.into();
        active.state = Set("superseded".to_string());
        active.updated_at = Set(now);
        let _ = active.update(db).await;
    }
    Ok(())
}

/// Process all `pending_delayed_grabs` whose `grab_after_at <= now`.
/// Invoked on every 60s CDH tick.
pub async fn process_due_delayed_grabs(deps: &TaskDeps) -> Result<usize> {
    if crate::library::media_management::is_read_only_effective(
        &deps.db,
        &deps.secret_key,
        deps.config.read_only_mode,
    )
    .await
    {
        tracing::info!("skipping due delayed grabs because Read-Only Safe Mode is active");
        return Ok(0);
    }

    let now = Utc::now().fixed_offset();
    let due = pending_delayed_grabs::Entity::find()
        .filter(pending_delayed_grabs::Column::State.eq("pending"))
        .filter(pending_delayed_grabs::Column::GrabAfterAt.lte(now))
        .all(&deps.db)
        .await?;

    if due.is_empty() {
        return Ok(0);
    }

    let cfg = crate::automation::config::load_automation_config(&deps.db, &deps.secret_key)
        .await
        .unwrap_or_default();

    let blocklist = BlocklistIndex::from_models(
        download_blocklist::Entity::find().all(&deps.db).await?,
    );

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
    let one_hour_ago = (Utc::now() - Duration::hours(1)).fixed_offset();
    let mut recent_grabs = tracked_downloads::Entity::find()
        .filter(tracked_downloads::Column::GrabbedAt.gte(one_hour_ago))
        .all(&deps.db)
        .await?
        .len();

    // Track active queued downloads per individual episode_id (or "" for movies/whole-target)
    // so QueueSpecification can compare overlapping active downloads against due delayed grabs.
    let mut active_by_slot: HashMap<(String, String), Vec<tracked_downloads::Model>> =
        HashMap::new();
    for t in active_tracked {
        if let Some(vt) = t.version_target_id.clone() {
            let eps: Vec<String> = serde_json::from_str(&t.episode_ids_json).unwrap_or_default();
            if eps.is_empty() {
                active_by_slot
                    .entry((vt, String::new()))
                    .or_default()
                    .push(t);
            } else {
                for ep in eps {
                    active_by_slot
                        .entry((vt.clone(), ep))
                        .or_default()
                        .push(t.clone());
                }
            }
        }
    }

    let items_map: HashMap<String, media_items::Model> = media_items::Entity::find()
        .all(&deps.db)
        .await?
        .into_iter()
        .map(|m| (m.id.clone(), m))
        .collect();
    let targets_map: HashMap<String, version_targets::Model> = version_targets::Entity::find()
        .all(&deps.db)
        .await?
        .into_iter()
        .map(|t| (t.id.clone(), t))
        .collect();
    let mut files_by_slot: HashMap<(String, Option<String>), media_files::Model> = HashMap::new();
    for f in media_files::Entity::find().all(&deps.db).await? {
        files_by_slot.insert((f.version_target_id.clone(), f.episode_id.clone()), f);
    }

    let global_limits = load_global_size_limits(&deps.db, &deps.secret_key)
        .await
        .unwrap_or_else(|_| preset_size_limits("trash"));
    let simple_map =
        crate::quality::simple::load_simple_profile_configs(&deps.db, &deps.secret_key)
            .await
            .unwrap_or_default();
    let bad_groups = crate::quality::simple::load_bad_groups_feed(&deps.db, &deps.secret_key)
        .await
        .unwrap_or_default();
    let profiles_map: HashMap<String, QualityProfile> = quality_profiles::Entity::find()
        .all(&deps.db)
        .await?
        .into_iter()
        .map(|m| {
            let id = m.id.clone();
            let mut p = QualityProfile::from_model(m).with_global_size_limits(&global_limits);
            let sc = simple_map.get(&p.id).cloned().unwrap_or_else(|| {
                crate::quality::simple::SimpleProfileConfig::for_profile(
                    &p.source,
                    !p.format_scores.is_empty(),
                )
            });
            p.simple_config = Some(sc);
            (id, p)
        })
        .collect();
    let formats: Vec<CustomFormat> = custom_formats::Entity::find()
        .all(&deps.db)
        .await?
        .into_iter()
        .map(CustomFormat::from_model)
        .collect();

    let mut grabbed_count = 0usize;

    for row in due {
        if active_count >= cfg.max_active_downloads || recent_grabs >= cfg.max_auto_grabs_per_hour {
            break;
        }
        let Ok(raw_url) = deps.secret_key.decrypt(&row.download_url_enc) else {
            tracing::warn!(
                delayed_id = %row.id,
                "failed to decrypt pending delayed grab URL; cancelling"
            );
            let mut active: pending_delayed_grabs::ActiveModel = row.into();
            active.state = Set("cancelled".to_string());
            active.updated_at = Set(Utc::now().fixed_offset());
            let _ = active.update(&deps.db).await;
            continue;
        };

        if blocklist.is_blocked(&row.release_title, None, Some(&raw_url)) {
            let mut active: pending_delayed_grabs::ActiveModel = row.into();
            active.state = Set("cancelled".to_string());
            active.updated_at = Set(Utc::now().fixed_offset());
            let _ = active.update(&deps.db).await;
            continue;
        }

        let row_eps: Vec<String> = serde_json::from_str(&row.episode_ids_json).unwrap_or_default();
        let item_opt = items_map.get(&row.media_item_id);
        let profile_opt = targets_map
            .get(&row.version_target_id)
            .and_then(|vt| vt.quality_profile_id.as_deref())
            .and_then(|pid| profiles_map.get(pid));
        let item_orig_lang = item_opt.and_then(|i| i.original_language.as_deref());
        let item_runtime = item_opt.and_then(|i| i.runtime_mins);
        let effective_runtime = if row_eps.len() > 1 {
            item_runtime.map(|r| r.saturating_mul(row_eps.len() as i32))
        } else {
            item_runtime
        };

        // Collect overlapping active queued downloads
        let mut overlapping_queued: Vec<&tracked_downloads::Model> = Vec::new();
        if row_eps.is_empty() {
            if let Some(list) = active_by_slot.get(&(row.version_target_id.clone(), String::new()))
            {
                overlapping_queued.extend(list.iter());
            }
        } else {
            for ep in &row_eps {
                if let Some(list) = active_by_slot.get(&(row.version_target_id.clone(), ep.clone()))
                {
                    for td in list {
                        if !overlapping_queued.iter().any(|e| e.id == td.id) {
                            overlapping_queued.push(td);
                        }
                    }
                }
            }
        }

        // Re-evaluate against active queue AND on-disk files in case the slot was filled/upgraded
        // while this grab was waiting in the delay window.
        let still_needed = if let Some(prof) = profile_opt {
            let cand_ctx = ScoreContext {
                size_bytes: row.size_bytes.map(|s| s.max(0) as u64),
                runtime_mins: effective_runtime,
                indexer_flags: &[],
                original_language: item_orig_lang,
                community_bad_groups: &bad_groups.groups,
                seadex_match: None,
            };
            let cand_eval =
                score_release_with_context(&row.release_title, prof, &formats, &cand_ctx);

            let blocked_by_queue = overlapping_queued.iter().any(|queued| {
                let q_ctx = ScoreContext {
                    size_bytes: queued.size_bytes.map(|s| s.max(0) as u64),
                    runtime_mins: effective_runtime,
                    indexer_flags: &[],
                    original_language: item_orig_lang,
                    community_bad_groups: &bad_groups.groups,
                seadex_match: None,
                };
                let q_eval =
                    score_release_with_context(&queued.release_title, prof, &formats, &q_ctx);
                !is_upgrade(&q_eval, &cand_eval, prof).should_upgrade
            });

            if blocked_by_queue || !cand_eval.accepted {
                false
            } else if row_eps.is_empty() {
                match files_by_slot.get(&(row.version_target_id.clone(), None)) {
                    None => true,
                    Some(existing_file) => {
                        let fname = existing_file
                            .original_filename
                            .as_deref()
                            .unwrap_or(&existing_file.relative_path);
                        let cur_ctx = ScoreContext {
                            size_bytes: Some(existing_file.size_bytes.max(0) as u64),
                            runtime_mins: effective_runtime,
                            indexer_flags: &[],
                            original_language: item_orig_lang,
                            community_bad_groups: &bad_groups.groups,
                seadex_match: None,
                        };
                        let cur_eval =
                            score_release_with_context(fname, prof, &formats, &cur_ctx);
                        is_upgrade(&cur_eval, &cand_eval, prof).should_upgrade
                    }
                }
            } else {
                row_eps.iter().any(|ep_id| {
                    match files_by_slot.get(&(row.version_target_id.clone(), Some(ep_id.clone()))) {
                        None => true,
                        Some(existing_file) => {
                            let fname = existing_file
                                .original_filename
                                .as_deref()
                                .unwrap_or(&existing_file.relative_path);
                            let cur_ctx = ScoreContext {
                                size_bytes: Some(existing_file.size_bytes.max(0) as u64),
                                runtime_mins: item_runtime,
                                indexer_flags: &[],
                                original_language: item_orig_lang,
                                community_bad_groups: &bad_groups.groups,
                seadex_match: None,
                            };
                            let cur_eval =
                                score_release_with_context(fname, prof, &formats, &cur_ctx);
                            is_upgrade(&cur_eval, &cand_eval, prof).should_upgrade
                        }
                    }
                })
            }
        } else if !overlapping_queued.is_empty() {
            false
        } else if row_eps.is_empty() {
            !files_by_slot.contains_key(&(row.version_target_id.clone(), None))
        } else {
            row_eps.iter().any(|ep_id| {
                !files_by_slot.contains_key(&(row.version_target_id.clone(), Some(ep_id.clone())))
            })
        };

        if !still_needed {
            let mut active: pending_delayed_grabs::ActiveModel = row.into();
            active.state = Set("superseded".to_string());
            active.updated_at = Set(Utc::now().fixed_offset());
            let _ = active.update(&deps.db).await;
            continue;
        }

        // Atomically claim this pending row so a concurrent `grab_delayed_now` or tick cannot double-grab it.
        let claimed = pending_delayed_grabs::Entity::update_many()
            .col_expr(
                pending_delayed_grabs::Column::State,
                sea_orm::sea_query::Expr::value("grabbing"),
            )
            .col_expr(
                pending_delayed_grabs::Column::UpdatedAt,
                sea_orm::sea_query::Expr::value(Utc::now().fixed_offset()),
            )
            .filter(pending_delayed_grabs::Column::Id.eq(&row.id))
            .filter(pending_delayed_grabs::Column::State.eq("pending"))
            .exec(&deps.db)
            .await?;
        if claimed.rows_affected != 1 {
            continue;
        }

        let episode_ids = row_eps.clone();
        let media_type = item_opt
            .map(|i| i.media_type.clone())
            .unwrap_or_else(|| "movies".to_string());

        match grab_release(
            &deps.db,
            &deps.secret_key,
            &deps.http_client,
            Some(&deps.events),
            GrabReleaseRequest {
                protocol: row.protocol.clone(),
                release_token: None,
                download_url: raw_url,
                title: row.release_title.clone(),
                media_type: Some(media_type),
                client_id: None,
                media_item_id: Some(row.media_item_id.clone()),
                version_target_id: Some(row.version_target_id.clone()),
                episode_ids,
                indexer_id: row.indexer_id.clone(),
                indexer_name: row.indexer_name.clone(),
                quality: row.quality.clone(),
                custom_format_score: row.custom_format_score,
                size_bytes: row.size_bytes,
            },
        )
        .await
        {
            Ok(grabbed_res) => {
                let vt_id = row.version_target_id.clone();
                let tracked_stub = tracked_downloads::Model {
                    id: grabbed_res.tracked_download_id,
                    client_id: grabbed_res.client_id,
                    external_id: grabbed_res.external_id,
                    protocol: row.protocol.clone(),
                    category: None,
                    release_title: row.release_title.clone(),
                    indexer_id: row.indexer_id.clone(),
                    indexer_name: row.indexer_name.clone(),
                    media_item_id: Some(row.media_item_id.clone()),
                    version_target_id: Some(vt_id.clone()),
                    episode_ids_json: row.episode_ids_json.clone(),
                    quality: row.quality.clone(),
                    custom_format_score: row.custom_format_score,
                    size_bytes: row.size_bytes,
                    state: "queued".to_string(),
                    status_message: None,
                    retry_count: 0,
                    fallback_triggered: false,
                    files_checked: false,
                    stalled_since: None,
                    grabbed_at: Utc::now().fixed_offset(),
                    imported_at: None,
                    updated_at: Utc::now().fixed_offset(),
                };
                let mut active: pending_delayed_grabs::ActiveModel = row.into();
                active.state = Set("grabbed".to_string());
                active_count += 1;
                recent_grabs += 1;
                active.updated_at = Set(Utc::now().fixed_offset());
                let _ = active.update(&deps.db).await;
                if row_eps.is_empty() {
                    active_by_slot
                        .entry((vt_id, String::new()))
                        .or_default()
                        .push(tracked_stub);
                } else {
                    for ep in row_eps {
                        active_by_slot
                            .entry((vt_id.clone(), ep))
                            .or_default()
                            .push(tracked_stub.clone());
                    }
                }
                grabbed_count += 1;
            }
            Err(err) => {
                tracing::warn!(
                    delayed_id = %row.id,
                    error = %err,
                    "failed to grab due delayed release; marking failed to avoid infinite retry loop"
                );
                let mut active: pending_delayed_grabs::ActiveModel = row.into();
                active.state = Set("failed".to_string());
                active.updated_at = Set(Utc::now().fixed_offset());
                let _ = active.update(&deps.db).await;
            }
        }
    }

    if grabbed_count > 0 {
        deps.events.publish(AppEvent::QueueUpdated);
    }

    Ok(grabbed_count)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_profile() -> delay_profiles::Model {
        let now = Utc::now().fixed_offset();
        delay_profiles::Model {
            id: "dp-1".to_string(),
            name: "Default".to_string(),
            priority: 10,
            enabled: true,
            is_default: true,
            preferred_protocol: "usenet".to_string(),
            usenet_delay_mins: 360,
            torrent_delay_mins: 360,
            fallback_protocol_delay_mins: 60,
            min_usenet_age_mins: 15,
            bypass_if_highest_quality: true,
            bypass_if_above_cf_score: None,
            tags_json: "[]".to_string(),
            created_at: now,
            updated_at: now,
        }
    }

    #[test]
    fn broadcast_pre_air_guard_rejects_before_airstamp_but_allows_streaming() {
        let now = Utc::now();
        let future_air = now + Duration::hours(2);
        let cfg = AutomationConfig::default();
        let profile = sample_profile();

        let cand = DelayCandidate {
            protocol: "usenet",
            quality: "WEBDL-1080p",
            meets_cutoff: true,
            custom_format_score: 0,
            published_at: now - Duration::minutes(30),
        };

        // Broadcast before airstamp -> rejected
        let decision = evaluate_delay(
            &cand,
            &DelayTargetContext {
                broadcast_type: Some("broadcast"),
                episode_air_timestamp: Some(future_air),
                cutoff_quality_name: Some("WEBDL-1080p"),
            },
            &profile,
            &cfg,
            now,
        );
        assert!(matches!(decision, DelayDecision::RejectPreAir { .. }));

        // Streaming (e.g. Netflix) -> skips pre-air guard and grabs immediately
        let decision_stream = evaluate_delay(
            &cand,
            &DelayTargetContext {
                broadcast_type: Some("streaming"),
                episode_air_timestamp: Some(future_air),
                cutoff_quality_name: Some("WEBDL-1080p"),
            },
            &profile,
            &cfg,
            now,
        );
        assert_eq!(decision_stream, DelayDecision::GrabNow);
    }

    #[test]
    fn usenet_propagation_and_cutoff_bypass_and_torrent_fallback_work() {
        let now = Utc::now();
        let cfg = AutomationConfig::default();
        let profile = sample_profile();

        // 1. Fresh Usenet release meeting cutoff -> held only for 15m propagation buffer
        let fresh_nzb = DelayCandidate {
            protocol: "usenet",
            quality: "WEBDL-1080p",
            meets_cutoff: true,
            custom_format_score: 0,
            published_at: now - Duration::minutes(5),
        };
        let d1 = evaluate_delay(&fresh_nzb, &DelayTargetContext::default(), &profile, &cfg, now);
        assert!(matches!(d1, DelayDecision::Hold { ref reason, .. } if reason.contains("propagation")));

        // 2. Aged Usenet release below cutoff -> held 360m for quality patience
        let hdtv_nzb = DelayCandidate {
            protocol: "usenet",
            quality: "HDTV-1080p",
            meets_cutoff: false,
            custom_format_score: 0,
            published_at: now - Duration::minutes(20),
        };
        let d2 = evaluate_delay(
            &hdtv_nzb,
            &DelayTargetContext {
                cutoff_quality_name: Some("WEBDL-1080p"),
                ..Default::default()
            },
            &profile,
            &cfg,
            now,
        );
        assert!(matches!(d2, DelayDecision::Hold { ref reason, .. } if reason == "Waiting for WEBDL-1080p"));

        // 3. Torrent meeting cutoff when Usenet preferred -> held 60m for Paid NZB
        let good_tor = DelayCandidate {
            protocol: "torrent",
            quality: "WEBDL-1080p",
            meets_cutoff: true,
            custom_format_score: 0,
            published_at: now - Duration::minutes(10),
        };
        let d3 = evaluate_delay(&good_tor, &DelayTargetContext::default(), &profile, &cfg, now);
        assert!(matches!(d3, DelayDecision::Hold { ref reason, .. } if reason == "Waiting for Paid NZB"));
    }
}

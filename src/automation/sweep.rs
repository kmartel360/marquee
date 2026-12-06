use std::collections::{HashMap, HashSet};

use anyhow::Result;
use chrono::{Duration, Utc};
use sea_orm::{ActiveModelTrait, ColumnTrait, EntityTrait, QueryFilter, QueryOrder, Set};

use crate::{
    automation::config::load_automation_config,
    db::entities::{
        custom_formats, media_files, media_items, quality_profiles, tracked_downloads,
        version_targets,
    },
    indexers::search::{InteractiveSearchRequest, run_automatic_search},
    quality::{
        CustomFormat, QualityProfile, load_global_size_limits, preset_size_limits,
        scorer::score_release,
    },
    tasks::TaskDeps,
};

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

    if !cfg.sweep_enabled {
        return Ok(SweepSummary {
            disabled: true,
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

    let active_target_ids: HashSet<String> = active_tracked
        .into_iter()
        .filter_map(|t| t.version_target_id)
        .collect();

    // Load monitored version targets ordered fairly by least-recently-updated
    let targets = version_targets::Entity::find()
        .filter(version_targets::Column::Monitored.eq(true))
        .order_by_asc(version_targets::Column::UpdatedAt)
        .all(&deps.db)
        .await?;

    if targets.is_empty() {
        return Ok(SweepSummary::default());
    }

    let items: HashMap<String, media_items::Model> = media_items::Entity::find()
        .all(&deps.db)
        .await?
        .into_iter()
        .map(|m| (m.id.clone(), m))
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
    let profiles: HashMap<String, QualityProfile> = quality_profiles::Entity::find()
        .all(&deps.db)
        .await?
        .into_iter()
        .map(|m| {
            let id = m.id.clone();
            (
                id,
                QualityProfile::from_model(m).with_global_size_limits(&global_limits),
            )
        })
        .collect();
    let formats: Vec<CustomFormat> = custom_formats::Entity::find()
        .all(&deps.db)
        .await?
        .into_iter()
        .map(CustomFormat::from_model)
        .collect();

    // Select missing or cutoff-unmet targets
    let mut eligible = Vec::new();
    for target in targets {
        if active_target_ids.contains(&target.id) {
            continue;
        }
        let Some(item) = items.get(&target.media_item_id) else {
            continue;
        };

        let existing = files_by_target
            .get(&target.id)
            .map(Vec::as_slice)
            .unwrap_or(&[]);

        let needs_search = if existing.is_empty() {
            true
        } else if let Some(prof) = target
            .quality_profile_id
            .as_deref()
            .and_then(|pid| profiles.get(pid))
        {
            if !prof.upgrade_allowed {
                false
            } else {
                let cutoff_rank = prof
                    .qualities
                    .iter()
                    .position(|q| q.name.eq_ignore_ascii_case(&prof.cutoff_quality));
                existing.iter().any(|f| {
                    let fname = f.original_filename.as_deref().unwrap_or(&f.relative_path);
                    let eval = score_release(
                        fname,
                        Some(f.size_bytes.max(0) as u64),
                        item.runtime_mins,
                        prof,
                        &formats,
                    );
                    let cur_rank = eval.quality_rank.unwrap_or(usize::MAX);
                    let below_quality_cutoff = cutoff_rank.is_some_and(|c| cur_rank > c);
                    let below_cf_cutoff = eval.custom_format_score < prof.cutoff_format_score;
                    below_quality_cutoff || below_cf_cutoff
                })
            }
        } else {
            false
        };

        if needs_search {
            eligible.push((target, item));
        }
    }

    let mut summary = SweepSummary {
        candidates_evaluated: eligible.len(),
        ..Default::default()
    };

    let batch_limit = cfg.sweep_batch_size.max(1);
    for (idx, (target, _item)) in eligible.into_iter().take(batch_limit).enumerate() {
        if active_count >= cfg.max_active_downloads || recent_grabs >= cfg.max_auto_grabs_per_hour {
            break;
        }

        // Touch updated_at so fair rotation moves this target to the back of the queue
        let mut active_vt: version_targets::ActiveModel = target.clone().into();
        active_vt.updated_at = Set(Utc::now().fixed_offset());
        let _ = active_vt.update(&deps.db).await;

        let req = InteractiveSearchRequest {
            query: None,
            media_item_id: Some(target.media_item_id.clone()),
            version_target_id: Some(target.id.clone()),
            episode_ids: Vec::new(),
            search_type: None,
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
            Ok(resp) => {
                if resp.grabbed.is_some() {
                    summary.grabbed += 1;
                    active_count += 1;
                    recent_grabs += 1;
                }
            }
            Err(err) => {
                tracing::warn!(
                    version_target_id = %target.id,
                    error = %err,
                    "missing/upgrade sweep search failed"
                );
            }
        }

        // Polite delay between indexer queries within a sweep batch
        if idx + 1 < batch_limit {
            tokio::time::sleep(std::time::Duration::from_millis(200)).await;
        }
    }

    Ok(summary)
}

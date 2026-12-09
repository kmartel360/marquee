use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, anyhow};
use chrono::Utc;
use sea_orm::{ActiveModelTrait, ColumnTrait, DatabaseConnection, EntityTrait, QueryFilter, Set};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::db::entities::{
    custom_formats, episodes, libraries, media_files, media_items, root_folders, version_targets,
};
use crate::library::{
    MediaType,
    media_management::MediaManagementConfig,
    mediainfo::{self, ProbedMediaInfo},
    naming::{
        EpisodeFormatKind, NamingContext, render_episode_filename, render_movie_filename,
        render_movie_folder, render_season_folder, render_series_folder,
    },
    parser::{ParsedRelease, is_video_file, parse_release_name},
};
use crate::quality::CustomFormat;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum ImportMode {
    /// Hardlink when possible (same filesystem), falling back to atomic copy. Ideal for torrents.
    #[default]
    HardlinkOrCopy,
    /// Atomic rename when possible, falling back to copy + delete. Ideal for Usenet.
    Move,
    /// Always atomic copy, leaving source untouched.
    Copy,
}

#[derive(Debug, Clone, Deserialize)]
pub struct ImportFileRequest {
    pub source_path: String,
    pub version_target_id: String,
    #[serde(default)]
    pub episode_id: Option<String>,
    #[serde(default)]
    pub mode: Option<ImportMode>,
    /// Optional grabbed release/scene title (from download client / tracked download).
    /// Used to preserve edition, release group, and custom formats when the inner video
    /// filename is obfuscated or stripped of release tags.
    #[serde(default)]
    pub release_title: Option<String>,
}

const MULTI_VERSION_DISAMBIGUATION_WARNING: &str = "Auto-disambiguated filename to avoid colliding with another version in the same folder. Add {Quality Full} or {edition-{Edition}} to your naming template, or use separate root folders, to customize.";

#[derive(Debug, Clone, Serialize)]
pub struct ImportFileResult {
    pub media_file_id: String,
    pub source_path: String,
    pub destination_path: String,
    pub relative_path: String,
    pub transfer_method: String,
    pub sidecars_imported: Vec<String>,
    pub probed: bool,
    pub disambiguated: bool,
    pub warning: Option<String>,
}

#[derive(Debug, Clone, Default, Deserialize)]
pub struct OrganizeScope {
    pub library_id: Option<String>,
    pub media_item_id: Option<String>,
    pub version_target_id: Option<String>,
    #[serde(default)]
    pub file_ids: Vec<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct OrganizeSidecarPlan {
    pub current_path: String,
    pub target_path: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct OrganizeFilePlan {
    pub media_file_id: String,
    pub media_item_id: String,
    pub media_title: String,
    pub version_target_id: String,
    pub version_label: String,
    pub root_folder_path: String,
    pub current_relative_path: String,
    pub target_relative_path: String,
    pub current_full_path: String,
    pub target_full_path: String,
    pub target_folder_path: String,
    /// `"ready"` | `"unchanged"` | `"missing_source"` | `"conflict"`
    pub status: String,
    pub reason: Option<String>,
    pub disambiguated: bool,
    pub sidecars: Vec<OrganizeSidecarPlan>,
}

#[derive(Debug, Clone, Serialize)]
pub struct OrganizePreviewResponse {
    pub total_files: usize,
    pub changes_count: usize,
    pub conflicts_count: usize,
    pub missing_count: usize,
    pub warnings: Vec<String>,
    pub items: Vec<OrganizeFilePlan>,
}

#[derive(Debug, Clone, Serialize)]
pub struct OrganizeApplyResult {
    pub renamed: usize,
    pub sidecars_moved: usize,
    pub skipped: usize,
    pub failed: usize,
    pub errors: Vec<String>,
}

/// Post-download import: hardlink/move/copy a downloaded media file into the library using
/// configured naming templates, optional ffprobe inspection, sidecar import, and recycling bin.
pub async fn import_downloaded_file(
    db: &DatabaseConnection,
    config: &MediaManagementConfig,
    req: &ImportFileRequest,
) -> Result<ImportFileResult> {
    let source = PathBuf::from(req.source_path.trim());
    if !source.is_file() {
        return Err(anyhow!("Source file does not exist: {}", source.display()));
    }
    if !is_video_file(&source) {
        return Err(anyhow!(
            "Source file is not a supported video file or is a sample/trailer: {}",
            source.display()
        ));
    }

    let target = version_targets::Entity::find_by_id(&req.version_target_id)
        .one(db)
        .await?
        .ok_or_else(|| anyhow!("Version target not found"))?;
    let item = media_items::Entity::find_by_id(&target.media_item_id)
        .one(db)
        .await?
        .ok_or_else(|| anyhow!("Media item not found"))?;
    let root = root_folders::Entity::find_by_id(&target.root_folder_id)
        .one(db)
        .await?
        .ok_or_else(|| anyhow!("Root folder not found"))?;
    let ep = match req.episode_id.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        Some(ep_id) => {
            let found = episodes::Entity::find_by_id(ep_id)
                .filter(episodes::Column::MediaItemId.eq(&target.media_item_id))
                .one(db)
                .await?
                .ok_or_else(|| anyhow!("Episode '{ep_id}' does not belong to this media item"))?;
            Some(found)
        }
        None => None,
    };

    let filename = source
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("video.mkv");
    let ext = source
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("mkv");

    let parsed_file = parse_release_name(filename);
    let parent_dir_name = source
        .parent()
        .and_then(|p| p.file_name())
        .and_then(|n| n.to_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string);
    let explicit_release = req
        .release_title
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string);

    // 3-source import aggregation (filename -> parent folder -> tracked release_title)
    // so obfuscated Usenet filenames like `8a9f2c1b0e.mkv` inherit full release metadata.
    let mut parsed = parsed_file.clone();
    let mut best_orig_name = filename.to_string();
    let mut best_richness = parsed_metadata_richness(&parsed_file);

    for fb_opt in [&parent_dir_name, &explicit_release] {
        if let Some(fb) = fb_opt.as_deref() {
            let parsed_fb = parse_release_name(fb);
            let fb_richness = parsed_metadata_richness(&parsed_fb);
            if fb_richness > best_richness
                && (req.episode_id.is_none()
                    || parsed_file.episode.is_none()
                    || parsed_fb.episode.is_some())
            {
                best_richness = fb_richness;
                best_orig_name = ensure_filename_extension(fb, ext);
            }
            parsed = merge_parsed_release(parsed, parsed_fb);
        }
    }
    let fallback_release_name = explicit_release.or(parent_dir_name);
    let effective_original_filename = best_orig_name;

    let probed = if config.use_ffprobe {
        mediainfo::probe_file(&source).await
    } else {
        None
    };

    if let Some(ref p) = probed {
        let expected_runtime_mins = ep.as_ref().and_then(|e| e.runtime_mins).or(item.runtime_mins);
        if let Err(reason) = validate_probed_media(p, &item.media_type, expected_runtime_mins) {
            anyhow::bail!("{reason}");
        }
    }

    let resolution = probed
        .as_ref()
        .and_then(|p| p.resolution.clone())
        .or(parsed.resolution.clone());
    let video_codec = probed
        .as_ref()
        .and_then(|p| p.video_codec.clone())
        .or(parsed.video_codec.clone());
    let hdr_format = probed
        .as_ref()
        .and_then(|p| p.hdr_format.clone())
        .or(parsed.hdr_format.clone());
    let audio_codec = probed
        .as_ref()
        .and_then(|p| p.audio_codec.clone())
        .or(parsed.audio_codec.clone());
    let audio_channels = probed
        .as_ref()
        .and_then(|p| p.audio_channels.clone())
        .or(parsed.audio_channels.clone());

    let mut cf_candidates: Vec<&str> = vec![effective_original_filename.as_str(), filename];
    if let Some(fb) = fallback_release_name.as_deref() {
        cf_candidates.push(fb);
    }
    let rename_cfs = load_renaming_custom_formats(db, &cf_candidates).await;
    let resolved_edition = target
        .edition
        .clone()
        .filter(|s| !s.trim().is_empty())
        .or_else(|| parsed.edition.clone());

    let ctx = NamingContext {
        title: item.title.clone(),
        year: item.year,
        tmdb_id: item.tmdb_id,
        tvdb_id: item.tvdb_id,
        imdb_id: item.imdb_id.clone(),
        edition: resolved_edition.clone(),
        season: ep.as_ref().map(|e| e.season_number).or(parsed.season),
        episode: ep.as_ref().map(|e| e.episode_number).or(parsed.episode),
        episodes: if parsed.episodes.len() > 1
            && ep
                .as_ref()
                .is_none_or(|e| parsed.episodes.contains(&e.episode_number))
        {
            parsed.episodes.clone()
        } else {
            ep.as_ref()
                .map(|e| vec![e.episode_number])
                .or_else(|| {
                    if !parsed.episodes.is_empty() {
                        Some(parsed.episodes.clone())
                    } else {
                        parsed.episode.map(|e| vec![e])
                    }
                })
                .unwrap_or_default()
        },
        absolute_episode: ep
            .as_ref()
            .and_then(|e| e.absolute_number)
            .or(parsed.absolute_episode),
        episode_title: ep.as_ref().and_then(|e| e.title.clone()),
        air_date: ep.as_ref().and_then(|e| e.air_date.clone()),
        quality_source: parsed.quality_source.clone(),
        resolution: resolution.clone(),
        video_codec: video_codec.clone(),
        video_bit_depth: probed.as_ref().and_then(|p| p.video_bit_depth),
        hdr_format: hdr_format.clone(),
        audio_codec: audio_codec.clone(),
        audio_channels: audio_channels.clone(),
        audio_languages: probed
            .as_ref()
            .map(|p| p.audio_languages.clone())
            .unwrap_or_default(),
        release_group: parsed.release_group.clone(),
        custom_formats: rename_cfs,
        original_filename: Some(effective_original_filename.clone()),
    };

    let root_path = PathBuf::from(&root.path);
    let media_type = MediaType::parse(&item.media_type).unwrap_or(MediaType::Movies);
    let (target_folder_path, base_dest_path) = compute_destination_paths(
        &root_path,
        media_type,
        item.use_season_folders,
        &item.series_type,
        config,
        &ctx,
        ext,
    );

    // Hybrid multi-version safety: never overwrite a file owned by a different version_target
    // in the same root folder. If a collision would occur, auto-disambiguate the filename.
    let sibling_occupied =
        load_sibling_occupied_paths(db, &target.media_item_id, &target.root_folder_id, &target.id, &root_path).await?;
    let (dest_path, disambiguated) = resolve_non_colliding_path(
        &base_dest_path,
        &target,
        &ctx,
        &sibling_occupied,
        Some(&source),
    );
    let warning = if disambiguated {
        tracing::warn!(
            media_item_id = %item.id,
            version_target_id = %target.id,
            base_dest = %base_dest_path.display(),
            resolved_dest = %dest_path.display(),
            "auto-disambiguated imported filename to prevent multi-version collision"
        );
        Some(MULTI_VERSION_DISAMBIGUATION_WARNING.to_string())
    } else {
        None
    };

    let mode = req.mode.unwrap_or(if config.use_hardlinks {
        ImportMode::HardlinkOrCopy
    } else {
        ImportMode::Copy
    });

    // Perform potentially multi-GB filesystem transfers off Tokio worker threads.
    let fs_source = source.clone();
    let fs_dest = dest_path.clone();
    let fs_root = root_path.clone();
    let fs_config = config.clone();
    let (transfer_method, sidecars_imported, size_bytes) =
        tokio::task::spawn_blocking(move || -> Result<(String, Vec<String>, i64)> {
            // Reject symlinked source files to prevent exfiltrating files outside download dirs.
            let src_lmeta = std::fs::symlink_metadata(&fs_source)
                .with_context(|| format!("failed to inspect source file {}", fs_source.display()))?;
            if src_lmeta.file_type().is_symlink() {
                anyhow::bail!(
                    "Refusing to import symlinked source file: {}",
                    fs_source.display()
                );
            }

            // Ensure destination stays strictly inside the library root folder.
            let canon_root = crate::routes::media_management::canonicalize_or_normalize(&fs_root);
            let canon_dest = crate::routes::media_management::canonicalize_or_normalize(&fs_dest);
            if !canon_dest.starts_with(&canon_root) || canon_dest == canon_root {
                anyhow::bail!(
                    "Refusing import destination outside library root folder: {}",
                    fs_dest.display()
                );
            }

            if fs_config.minimum_free_space_mb > 0 {
                let min_bytes = fs_config.minimum_free_space_mb.saturating_mul(1024 * 1024);
                let health = crate::library::fs::inspect_path(&fs_root.to_string_lossy());
                if let Some(free) = health.free_bytes
                    && free < min_bytes
                {
                    anyhow::bail!(
                        "Insufficient free disk space on {} ({} MB free, minimum {} MB required)",
                        fs_root.display(),
                        free / (1024 * 1024),
                        fs_config.minimum_free_space_mb
                    );
                }
            }

            if let Some(parent) = fs_dest.parent() {
                std::fs::create_dir_all(parent)
                    .with_context(|| format!("failed to create directory {}", parent.display()))?;
                apply_permissions(parent, &fs_config, true);
            }

            if fs_dest.exists() && !same_path(&fs_source, &fs_dest) {
                recycle_or_remove(&fs_dest, &fs_config)?;
            }

            let method = transfer_file(&fs_source, &fs_dest, mode)?;
            apply_permissions(&fs_dest, &fs_config, false);

            let mut sidecars = Vec::new();
            if fs_config.import_extra_files {
                for (src_sidecar, suffix) in
                    find_matching_sidecars(&fs_source, &fs_config.extra_file_extensions)
                {
                    let dest_stem = fs_dest
                        .file_stem()
                        .and_then(|s| s.to_str())
                        .unwrap_or("video");
                    let dest_sidecar = fs_dest
                        .parent()
                        .unwrap_or(&fs_root)
                        .join(format!("{dest_stem}{suffix}"));
                    if dest_sidecar.exists() && !same_path(&src_sidecar, &dest_sidecar) {
                        let _ = recycle_or_remove(&dest_sidecar, &fs_config);
                    }
                    if transfer_file(&src_sidecar, &dest_sidecar, mode).is_ok() {
                        apply_permissions(&dest_sidecar, &fs_config, false);
                        sidecars.push(dest_sidecar.to_string_lossy().to_string());
                    }
                }
            }

            let size = std::fs::metadata(&fs_dest)
                .map(|m| m.len() as i64)
                .unwrap_or(0);
            Ok((method.to_string(), sidecars, size))
        })
        .await
        .map_err(|e| anyhow!("Import filesystem task panicked: {e}"))??;
    let rel = dest_path
        .strip_prefix(&root_path)
        .unwrap_or(&dest_path)
        .to_string_lossy()
        .replace('\\', "/");

    // Update target folder path if it changed
    let target_folder_str = target_folder_path.to_string_lossy().to_string();
    if target.folder_path != target_folder_str {
        let mut active_target: version_targets::ActiveModel = target.into();
        active_target.folder_path = Set(target_folder_str);
        active_target.updated_at = Set(Utc::now().fixed_offset());
        active_target.update(db).await?;
    }

    // Upsert media_files row
    let existing = media_files::Entity::find()
        .filter(media_files::Column::VersionTargetId.eq(&req.version_target_id))
        .filter(media_files::Column::RelativePath.eq(&rel))
        .one(db)
        .await?;

    let cf_score = crate::library::lifecycle::compute_file_cf_score_for_target(
        db,
        &req.version_target_id,
        &effective_original_filename,
        Some(size_bytes.max(0) as u64),
    )
    .await;

    let resolved_episode_id = ep.as_ref().map(|e| e.id.clone());

    let media_file_id = if let Some(row) = existing {
        let id = row.id.clone();
        let tier = crate::library::lifecycle::derive_quality_tier(
            resolution.as_deref(),
            parsed.quality_source.as_deref(),
        );
        let media_info_json = probed
            .as_ref()
            .and_then(|p| serde_json::to_string(p).ok());
        let mut active: media_files::ActiveModel = row.into();
        active.episode_id = Set(resolved_episode_id.clone());
        active.size_bytes = Set(size_bytes);
        active.resolution = Set(resolution);
        active.video_codec = Set(video_codec);
        active.hdr_format = Set(hdr_format);
        active.audio_codec = Set(audio_codec);
        active.audio_channels = Set(audio_channels);
        active.release_group = Set(parsed.release_group);
        active.quality_source = Set(parsed.quality_source);
        active.quality_tier = Set(tier);
        active.custom_format_score = Set(cf_score);
        active.edition = Set(resolved_edition);
        active.original_filename = Set(Some(effective_original_filename));
        active.media_info_json = Set(media_info_json);
        active.update(db).await?;
        id
    } else {
        let id = Uuid::new_v4().to_string();
        let tier = crate::library::lifecycle::derive_quality_tier(
            resolution.as_deref(),
            parsed.quality_source.as_deref(),
        );
        let media_info_json = probed
            .as_ref()
            .and_then(|p| serde_json::to_string(p).ok());
        media_files::ActiveModel {
            id: Set(id.clone()),
            version_target_id: Set(req.version_target_id.clone()),
            episode_id: Set(resolved_episode_id.clone()),
            relative_path: Set(rel.clone()),
            size_bytes: Set(size_bytes),
            resolution: Set(resolution),
            video_codec: Set(video_codec),
            hdr_format: Set(hdr_format),
            audio_codec: Set(audio_codec),
            audio_channels: Set(audio_channels),
            release_group: Set(parsed.release_group),
            quality_source: Set(parsed.quality_source),
            quality_tier: Set(tier),
            custom_format_score: Set(cf_score),
            edition: Set(resolved_edition),
            original_filename: Set(Some(effective_original_filename)),
            media_info_json: Set(media_info_json),
            discovered_at: Set(Utc::now().fixed_offset()),
        }
        .insert(db)
        .await?;
        id
    };

    // Quality upgrade cleanup: remove any superseded media_files rows for the same
    // (version_target_id, episode_id) slot whose relative_path differs from the newly imported file,
    // and recycle/remove those old files + matching sidecars on disk.
    let mut superseded_query = media_files::Entity::find()
        .filter(media_files::Column::VersionTargetId.eq(&req.version_target_id))
        .filter(media_files::Column::Id.ne(&media_file_id));
    superseded_query = match resolved_episode_id.as_deref() {
        Some(ep_id) => superseded_query.filter(media_files::Column::EpisodeId.eq(ep_id)),
        None => superseded_query.filter(media_files::Column::EpisodeId.is_null()),
    };
    if let Ok(superseded_rows) = superseded_query.all(db).await
        && !superseded_rows.is_empty()
    {
        let mut old_paths: Vec<PathBuf> = Vec::new();
        for old_row in superseded_rows {
            if old_row.relative_path != rel {
                old_paths.push(root_path.join(&old_row.relative_path));
                let _ = media_files::Entity::delete_by_id(&old_row.id)
                    .exec(db)
                    .await;
            }
        }
        if !old_paths.is_empty() {
            let cleanup_root = root_path.clone();
            let cleanup_dest = dest_path.clone();
            let cleanup_cfg = config.clone();
            let _ = tokio::task::spawn_blocking(move || {
                let canon_root =
                    crate::routes::media_management::canonicalize_or_normalize(&cleanup_root);
                for old_path in old_paths {
                    if same_path(&old_path, &cleanup_dest) {
                        continue;
                    }
                    let canon_old =
                        crate::routes::media_management::canonicalize_or_normalize(&old_path);
                    if !canon_old.starts_with(&canon_root) || canon_old == canon_root {
                        continue;
                    }
                    for (sc_path, _) in
                        find_matching_sidecars(&old_path, &cleanup_cfg.extra_file_extensions)
                    {
                        let _ = recycle_or_remove(&sc_path, &cleanup_cfg);
                    }
                    let _ = recycle_or_remove(&old_path, &cleanup_cfg);
                    if cleanup_cfg.delete_empty_folders
                        && let Some(parent) = old_path.parent()
                    {
                        cleanup_empty_parents(parent, &cleanup_root);
                    }
                }
            })
            .await;
        }
    }

    crate::library::lifecycle::invalidate_cutoff_met_for_targets(
        db,
        std::slice::from_ref(&req.version_target_id),
    )
    .await;

    Ok(ImportFileResult {
        media_file_id,
        source_path: source.to_string_lossy().to_string(),
        destination_path: dest_path.to_string_lossy().to_string(),
        relative_path: rel,
        transfer_method: transfer_method.to_string(),
        sidecars_imported,
        probed: probed.is_some(),
        disambiguated,
        warning,
    })
}

/// Dry-run preview of renaming/organizing existing files in a library, media item, or version target.
pub async fn preview_organize(
    db: &DatabaseConnection,
    config: &MediaManagementConfig,
    scope: &OrganizeScope,
) -> Result<OrganizePreviewResponse> {
    let targets = load_scoped_targets(db, scope).await?;
    if targets.is_empty() {
        return Ok(OrganizePreviewResponse {
            total_files: 0,
            changes_count: 0,
            conflicts_count: 0,
            missing_count: 0,
            warnings: Vec::new(),
            items: Vec::new(),
        });
    }

    let item_ids: Vec<String> = targets.iter().map(|t| t.media_item_id.clone()).collect();
    let root_ids: Vec<String> = targets.iter().map(|t| t.root_folder_id.clone()).collect();
    let target_ids: Vec<String> = targets.iter().map(|t| t.id.clone()).collect();

    let items_map: HashMap<String, media_items::Model> = media_items::Entity::find()
        .filter(media_items::Column::Id.is_in(item_ids))
        .all(db)
        .await?
        .into_iter()
        .map(|m| (m.id.clone(), m))
        .collect();

    let roots_map: HashMap<String, root_folders::Model> = root_folders::Entity::find()
        .filter(root_folders::Column::Id.is_in(root_ids))
        .all(db)
        .await?
        .into_iter()
        .map(|r| (r.id.clone(), r))
        .collect();

    let mut files = media_files::Entity::find()
        .filter(media_files::Column::VersionTargetId.is_in(target_ids.clone()))
        .all(db)
        .await?;

    let ep_ids: Vec<String> = files.iter().filter_map(|f| f.episode_id.clone()).collect();
    let eps_map: HashMap<String, episodes::Model> = if ep_ids.is_empty() {
        HashMap::new()
    } else {
        episodes::Entity::find()
            .filter(episodes::Column::Id.is_in(ep_ids))
            .all(db)
            .await?
            .into_iter()
            .map(|e| (e.id.clone(), e))
            .collect()
    };

    let targets_map: HashMap<String, &version_targets::Model> =
        targets.iter().map(|t| (t.id.clone(), t)).collect();

    // Seed occupied paths from out-of-scope sibling version_targets so organizing a single
    // version never collides with another version living in the same root folder.
    let in_scope_target_ids: HashSet<&str> = target_ids.iter().map(String::as_str).collect();
    let all_item_ids: Vec<String> = targets.iter().map(|t| t.media_item_id.clone()).collect();
    let mut occupied_by_target: HashMap<String, String> = HashMap::new();
    if !all_item_ids.is_empty() {
        let sibling_targets = version_targets::Entity::find()
            .filter(version_targets::Column::MediaItemId.is_in(all_item_ids))
            .all(db)
            .await?;
        let out_of_scope_targets: Vec<&version_targets::Model> = sibling_targets
            .iter()
            .filter(|t| !in_scope_target_ids.contains(t.id.as_str()))
            .collect();
        if !out_of_scope_targets.is_empty() {
            let oos_target_ids: Vec<String> =
                out_of_scope_targets.iter().map(|t| t.id.clone()).collect();
            let oos_roots: HashMap<&str, &str> = out_of_scope_targets
                .iter()
                .map(|t| (t.id.as_str(), t.root_folder_id.as_str()))
                .collect();
            let oos_files = media_files::Entity::find()
                .filter(media_files::Column::VersionTargetId.is_in(oos_target_ids))
                .all(db)
                .await?;
            for f in oos_files {
                if let Some(root_id) = oos_roots.get(f.version_target_id.as_str())
                    && let Some(root) = roots_map.get(*root_id)
                {
                    let key = PathBuf::from(&root.path)
                        .join(&f.relative_path)
                        .to_string_lossy()
                        .to_ascii_lowercase();
                    occupied_by_target.insert(key, f.version_target_id);
                }
            }
        }
    }

    // Sort deterministically so standard (non-edition) targets claim the unsuffixed base filename
    // first, making repeated Organize previews idempotent.
    files.sort_by(|a, b| {
        let ta = targets_map.get(&a.version_target_id);
        let tb = targets_map.get(&b.version_target_id);
        let a_has_ed = ta
            .and_then(|t| t.edition.as_deref())
            .map(str::trim)
            .is_some_and(|s| !s.is_empty());
        let b_has_ed = tb
            .and_then(|t| t.edition.as_deref())
            .map(str::trim)
            .is_some_and(|s| !s.is_empty());
        let a_label = ta.map(|t| t.label.as_str()).unwrap_or("");
        let b_label = tb.map(|t| t.label.as_str()).unwrap_or("");
        a_has_ed
            .cmp(&b_has_ed)
            .then_with(|| a_label.cmp(b_label))
            .then_with(|| a.relative_path.cmp(&b.relative_path))
    });

    let file_filter: HashSet<&str> = scope.file_ids.iter().map(String::as_str).collect();
    let mut planned_targets: HashSet<String> = HashSet::new();
    let mut plans = Vec::new();
    let mut any_disambiguated = false;

    for file in files {
        if !file_filter.is_empty() && !file_filter.contains(file.id.as_str()) {
            continue;
        }
        let Some(target) = targets_map.get(&file.version_target_id) else {
            continue;
        };
        let Some(item) = items_map.get(&target.media_item_id) else {
            continue;
        };
        let Some(root) = roots_map.get(&target.root_folder_id) else {
            continue;
        };

        let root_path = PathBuf::from(&root.path);
        let current_full = root_path.join(&file.relative_path);
        let current_filename = current_full
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or(&file.relative_path);
        let effective_orig_filename = file
            .original_filename
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or(current_filename);
        let ext = current_full
            .extension()
            .and_then(|e| e.to_str())
            .unwrap_or("mkv");

        let ep = file.episode_id.as_deref().and_then(|id| eps_map.get(id));
        let parsed = merge_parsed_release(
            parse_release_name(effective_orig_filename),
            parse_release_name(current_filename),
        );
        let rename_cfs =
            load_renaming_custom_formats(db, &[effective_orig_filename, current_filename]).await;

        let ctx = NamingContext {
            title: item.title.clone(),
            year: item.year,
            tmdb_id: item.tmdb_id,
            tvdb_id: item.tvdb_id,
            imdb_id: item.imdb_id.clone(),
            edition: target
                .edition
                .clone()
                .filter(|s| !s.trim().is_empty())
                .or_else(|| file.edition.clone().filter(|s| !s.trim().is_empty()))
                .or(parsed.edition),
            season: ep.map(|e| e.season_number).or(parsed.season),
            episode: ep.map(|e| e.episode_number).or(parsed.episode),
            episodes: if parsed.episodes.len() > 1
                && ep.is_none_or(|e| parsed.episodes.contains(&e.episode_number))
            {
                parsed.episodes.clone()
            } else {
                ep.map(|e| vec![e.episode_number])
                    .or_else(|| {
                        if !parsed.episodes.is_empty() {
                            Some(parsed.episodes.clone())
                        } else {
                            parsed.episode.map(|e| vec![e])
                        }
                    })
                    .unwrap_or_default()
            },
            absolute_episode: ep
                .and_then(|e| e.absolute_number)
                .or(parsed.absolute_episode),
            episode_title: ep.and_then(|e| e.title.clone()),
            air_date: ep.and_then(|e| e.air_date.clone()),
            quality_source: file.quality_source.clone().or(parsed.quality_source),
            resolution: file.resolution.clone().or(parsed.resolution),
            video_codec: file.video_codec.clone().or(parsed.video_codec),
            video_bit_depth: file
                .media_info_json
                .as_deref()
                .and_then(|raw| serde_json::from_str::<mediainfo::ProbedMediaInfo>(raw).ok())
                .and_then(|m| m.video_bit_depth),
            hdr_format: file.hdr_format.clone().or(parsed.hdr_format),
            audio_codec: file.audio_codec.clone().or(parsed.audio_codec),
            audio_channels: file.audio_channels.clone().or(parsed.audio_channels),
            audio_languages: file
                .media_info_json
                .as_deref()
                .and_then(|raw| serde_json::from_str::<mediainfo::ProbedMediaInfo>(raw).ok())
                .map(|m| m.audio_languages)
                .unwrap_or_default(),
            release_group: file.release_group.clone().or(parsed.release_group),
            custom_formats: rename_cfs,
            original_filename: Some(effective_orig_filename.to_string()),
        };

        let media_type = MediaType::parse(&item.media_type).unwrap_or(MediaType::Movies);
        let (target_folder, base_target_full) = compute_destination_paths(
            &root_path,
            media_type,
            item.use_season_folders,
            &item.series_type,
            config,
            &ctx,
            ext,
        );

        let other_target_occupied: HashSet<String> = occupied_by_target
            .iter()
            .filter(|(_, owner_id)| owner_id.as_str() != target.id.as_str())
            .map(|(path_key, _)| path_key.clone())
            .collect();
        let (target_full, disambiguated) = resolve_non_colliding_path(
            &base_target_full,
            target,
            &ctx,
            &other_target_occupied,
            Some(&current_full),
        );
        if disambiguated {
            any_disambiguated = true;
        }

        let target_rel = target_full
            .strip_prefix(&root_path)
            .unwrap_or(&target_full)
            .to_string_lossy()
            .replace('\\', "/");
        let current_rel = file.relative_path.replace('\\', "/");

        let mut sidecars = Vec::new();
        if config.import_extra_files && current_full.is_file() {
            let dest_stem = target_full
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or("video");
            let dest_parent = target_full.parent().unwrap_or(&root_path);
            for (src_sidecar, suffix) in
                find_matching_sidecars(&current_full, &config.extra_file_extensions)
            {
                let dst_sidecar = dest_parent.join(format!("{dest_stem}{suffix}"));
                if src_sidecar != dst_sidecar
                    && (!dst_sidecar.exists() || is_case_only_rename(&src_sidecar, &dst_sidecar))
                {
                    sidecars.push(OrganizeSidecarPlan {
                        current_path: src_sidecar.to_string_lossy().to_string(),
                        target_path: dst_sidecar.to_string_lossy().to_string(),
                    });
                }
            }
        }

        let target_key = target_full.to_string_lossy().to_ascii_lowercase();
        occupied_by_target
            .entry(target_key.clone())
            .or_insert_with(|| target.id.clone());

        let (status, reason) = if !current_full.exists() {
            (
                "missing_source".to_string(),
                Some("Source file not found on disk".to_string()),
            )
        } else if current_rel == target_rel && sidecars.is_empty() {
            ("unchanged".to_string(), None)
        } else if !planned_targets.insert(target_key) {
            (
                "conflict".to_string(),
                Some("Multiple files map to the same destination path".to_string()),
            )
        } else if current_rel != target_rel
            && target_full.exists()
            && !is_case_only_rename(&current_full, &target_full)
        {
            (
                "conflict".to_string(),
                Some("Destination file already exists on disk".to_string()),
            )
        } else {
            (
                "ready".to_string(),
                disambiguated.then(|| MULTI_VERSION_DISAMBIGUATION_WARNING.to_string()),
            )
        };

        plans.push(OrganizeFilePlan {
            media_file_id: file.id,
            media_item_id: item.id.clone(),
            media_title: item.title.clone(),
            version_target_id: target.id.clone(),
            version_label: target.label.clone(),
            root_folder_path: root.path.clone(),
            current_relative_path: current_rel,
            target_relative_path: target_rel,
            current_full_path: current_full.to_string_lossy().to_string(),
            target_full_path: target_full.to_string_lossy().to_string(),
            target_folder_path: target_folder.to_string_lossy().to_string(),
            status,
            reason,
            disambiguated,
            sidecars,
        });
    }

    plans.sort_by(|a, b| {
        a.version_label
            .cmp(&b.version_label)
            .then_with(|| a.current_relative_path.cmp(&b.current_relative_path))
    });

    let total_files = plans.len();
    let changes_count = plans.iter().filter(|p| p.status == "ready").count();
    let conflicts_count = plans.iter().filter(|p| p.status == "conflict").count();
    let missing_count = plans.iter().filter(|p| p.status == "missing_source").count();
    let warnings = if any_disambiguated {
        vec![MULTI_VERSION_DISAMBIGUATION_WARNING.to_string()]
    } else {
        Vec::new()
    };

    Ok(OrganizePreviewResponse {
        total_files,
        changes_count,
        conflicts_count,
        missing_count,
        warnings,
        items: plans,
    })
}

/// Apply an organize/rename plan on disk and update DB paths.
pub async fn execute_organize(
    db: &DatabaseConnection,
    config: &MediaManagementConfig,
    scope: &OrganizeScope,
) -> Result<OrganizeApplyResult> {
    let preview = preview_organize(db, config, scope).await?;
    let mut result = OrganizeApplyResult {
        renamed: 0,
        sidecars_moved: 0,
        skipped: 0,
        failed: 0,
        errors: Vec::new(),
    };

    // Track root folder paths so empty folder cleanup never deletes a root folder itself.
    let roots: HashMap<String, PathBuf> = root_folders::Entity::find()
        .all(db)
        .await?
        .into_iter()
        .map(|r| (r.id, PathBuf::from(r.path)))
        .collect();
    let targets: HashMap<String, version_targets::Model> = version_targets::Entity::find()
        .all(db)
        .await?
        .into_iter()
        .map(|t| (t.id.clone(), t))
        .collect();

    for plan in preview.items {
        if plan.status != "ready" {
            result.skipped += 1;
            continue;
        }

        let src = PathBuf::from(&plan.current_full_path);
        let dst = PathBuf::from(&plan.target_full_path);
        let needs_video_move = plan.current_relative_path != plan.target_relative_path;
        let sidecar_pairs: Vec<(PathBuf, PathBuf)> = plan
            .sidecars
            .iter()
            .map(|sc| (PathBuf::from(&sc.current_path), PathBuf::from(&sc.target_path)))
            .collect();
        let fs_config = config.clone();
        let fs_root = PathBuf::from(&plan.root_folder_path);
        let fs_src = src.clone();
        let fs_dst = dst.clone();
        let media_title = plan.media_title.clone();
        let cur_rel = plan.current_relative_path.clone();
        let tgt_rel = plan.target_relative_path.clone();

        let move_outcome =
            tokio::task::spawn_blocking(move || -> Result<Vec<(PathBuf, PathBuf)>, String> {
                // Verify both source and destination stay strictly inside the library root folder.
                let canon_root =
                    crate::routes::media_management::canonicalize_or_normalize(&fs_root);
                let canon_src =
                    crate::routes::media_management::canonicalize_or_normalize(&fs_src);
                let canon_dst =
                    crate::routes::media_management::canonicalize_or_normalize(&fs_dst);
                if !canon_src.starts_with(&canon_root) || !canon_dst.starts_with(&canon_root) {
                    return Err(format!(
                        "Refusing organize move outside root folder for {media_title}"
                    ));
                }

                if let Some(parent) = fs_dst.parent() {
                    if let Err(err) = std::fs::create_dir_all(parent) {
                        return Err(format!(
                            "Failed creating directory for {media_title}: {err}"
                        ));
                    }
                    apply_permissions(parent, &fs_config, true);
                }

                if needs_video_move {
                    // Re-check destination right before move to prevent TOCTOU overwrites.
                    if fs_dst.exists() && !is_case_only_rename(&fs_src, &fs_dst) {
                        return Err(format!(
                            "Destination already exists for {media_title}: {tgt_rel}"
                        ));
                    }
                    if let Err(err) = safe_move_file(&fs_src, &fs_dst) {
                        return Err(format!("Failed moving {cur_rel} -> {tgt_rel}: {err}"));
                    }
                    apply_permissions(&fs_dst, &fs_config, false);
                }

                let mut moved_sidecars: Vec<(PathBuf, PathBuf)> = Vec::new();
                for (sc_src, sc_dst) in sidecar_pairs {
                    let canon_sc_src =
                        crate::routes::media_management::canonicalize_or_normalize(&sc_src);
                    let canon_sc_dst =
                        crate::routes::media_management::canonicalize_or_normalize(&sc_dst);
                    if !canon_sc_src.starts_with(&canon_root)
                        || !canon_sc_dst.starts_with(&canon_root)
                    {
                        continue;
                    }
                    if sc_src.exists()
                        && (!sc_dst.exists() || is_case_only_rename(&sc_src, &sc_dst))
                        && safe_move_file(&sc_src, &sc_dst).is_ok()
                    {
                        apply_permissions(&sc_dst, &fs_config, false);
                        moved_sidecars.push((sc_src, sc_dst));
                    }
                }
                Ok(moved_sidecars)
            })
            .await;

        let moved_sidecars = match move_outcome {
            Ok(Ok(pairs)) => {
                result.sidecars_moved += pairs.len();
                pairs
            }
            Ok(Err(msg)) => {
                result.failed += 1;
                result.errors.push(msg);
                continue;
            }
            Err(join_err) => {
                result.failed += 1;
                result
                    .errors
                    .push(format!("Organize filesystem task panicked: {join_err}"));
                continue;
            }
        };

        // Update DB `media_files.relative_path`; attempt disk rollback (including sidecars) on DB failure.
        if needs_video_move {
            let db_update_err: Option<String> = match media_files::Entity::find_by_id(&plan.media_file_id)
                .one(db)
                .await
            {
                Ok(Some(row)) => {
                    let mut active: media_files::ActiveModel = row.into();
                    active.relative_path = Set(plan.target_relative_path.clone());
                    active.update(db).await.err().map(|e| e.to_string())
                }
                Ok(None) => Some("media_file record disappeared during organize".to_string()),
                Err(err) => Some(err.to_string()),
            };
            if let Some(err) = db_update_err {
                let rb_dst = dst.clone();
                let rb_src = src.clone();
                let rb_sidecars = moved_sidecars;
                let _ = tokio::task::spawn_blocking(move || {
                    let _ = safe_move_file(&rb_dst, &rb_src);
                    for (sc_src, sc_dst) in rb_sidecars {
                        let _ = safe_move_file(&sc_dst, &sc_src);
                    }
                })
                .await;
                result.failed += 1;
                result.errors.push(format!(
                    "DB update failed for file {} (rolled back move): {err}",
                    plan.media_file_id
                ));
                continue;
            }
        }

        // Update `version_targets.folder_path`
        if let Some(target) = targets.get(&plan.version_target_id) {
            if let Ok(Some(fresh)) =
                version_targets::Entity::find_by_id(&plan.version_target_id)
                    .one(db)
                    .await
                && fresh.folder_path != plan.target_folder_path
            {
                let mut active: version_targets::ActiveModel = fresh.into();
                active.folder_path = Set(plan.target_folder_path.clone());
                active.updated_at = Set(Utc::now().fixed_offset());
                if let Err(err) = active.update(db).await {
                    tracing::warn!(
                        version_target_id = %plan.version_target_id,
                        error = %err,
                        "failed to update version_targets.folder_path after organize"
                    );
                }
            }

            // Clean up empty old parent directories up to root folder
            if config.delete_empty_folders
                && let Some(root_path) = roots.get(&target.root_folder_id)
                && let Some(old_parent) = src.parent()
            {
                let op = old_parent.to_path_buf();
                let rp = root_path.clone();
                let _ = tokio::task::spawn_blocking(move || cleanup_empty_parents(&op, &rp)).await;
            }
        }

        result.renamed += 1;
    }

    Ok(result)
}

/// Probe an existing `media_file` with `ffprobe` and update its technical columns in DB.
pub async fn probe_media_file_record(
    db: &DatabaseConnection,
    media_file_id: &str,
) -> Result<Option<ProbedMediaInfo>> {
    let file = media_files::Entity::find_by_id(media_file_id)
        .one(db)
        .await?
        .ok_or_else(|| anyhow!("Media file not found"))?;
    let target = version_targets::Entity::find_by_id(&file.version_target_id)
        .one(db)
        .await?
        .ok_or_else(|| anyhow!("Version target not found"))?;
    let root = root_folders::Entity::find_by_id(&target.root_folder_id)
        .one(db)
        .await?
        .ok_or_else(|| anyhow!("Root folder not found"))?;

    let full_path = PathBuf::from(&root.path).join(&file.relative_path);
    let Some(probed) = mediainfo::probe_file(&full_path).await else {
        return Ok(None);
    };

    let quality_source = file.quality_source.clone();
    let new_res = probed.resolution.clone().or(file.resolution.clone());
    let new_tier = crate::library::lifecycle::derive_quality_tier(
        new_res.as_deref(),
        quality_source.as_deref(),
    );
    let media_info_json = serde_json::to_string(&probed).ok();

    let mut active: media_files::ActiveModel = file.into();
    if probed.resolution.is_some() {
        active.resolution = Set(probed.resolution.clone());
    }
    if probed.video_codec.is_some() {
        active.video_codec = Set(probed.video_codec.clone());
    }
    if probed.hdr_format.is_some() {
        active.hdr_format = Set(probed.hdr_format.clone());
    }
    if probed.audio_codec.is_some() {
        active.audio_codec = Set(probed.audio_codec.clone());
    }
    if probed.audio_channels.is_some() {
        active.audio_channels = Set(probed.audio_channels.clone());
    }
    if new_tier.is_some() {
        active.quality_tier = Set(new_tier);
    }
    if media_info_json.is_some() {
        active.media_info_json = Set(media_info_json);
    }
    active.update(db).await?;

    Ok(Some(probed))
}

async fn load_scoped_targets(
    db: &DatabaseConnection,
    scope: &OrganizeScope,
) -> Result<Vec<version_targets::Model>> {
    let mut query = version_targets::Entity::find();
    if let Some(vt_id) = scope.version_target_id.as_deref() {
        query = query.filter(version_targets::Column::Id.eq(vt_id));
    }
    if let Some(lib_id) = scope.library_id.as_deref() {
        query = query.filter(version_targets::Column::LibraryId.eq(lib_id));
    }
    if let Some(item_id) = scope.media_item_id.as_deref() {
        query = query.filter(version_targets::Column::MediaItemId.eq(item_id));
    }

    // Ensure library exists if library_id specified
    if let Some(lib_id) = scope.library_id.as_deref()
        && libraries::Entity::find_by_id(lib_id).one(db).await?.is_none()
    {
        return Err(anyhow!("Library not found"));
    }

    Ok(query.all(db).await?)
}

fn compute_destination_paths(
    root_path: &Path,
    media_type: MediaType,
    use_season_folders: bool,
    series_type: &str,
    config: &MediaManagementConfig,
    ctx: &NamingContext,
    ext: &str,
) -> (PathBuf, PathBuf) {
    match media_type {
        MediaType::Tv | MediaType::Anime => {
            let series_folder = render_series_folder(config, ctx);
            let target_folder = root_path.join(&series_folder);
            let kind = if media_type == MediaType::Anime || series_type.eq_ignore_ascii_case("anime")
            {
                EpisodeFormatKind::Anime
            } else if series_type.eq_ignore_ascii_case("daily") {
                EpisodeFormatKind::Daily
            } else {
                EpisodeFormatKind::Standard
            };
            let filename = render_episode_filename(config, ctx, kind, ext);
            let full = if use_season_folders {
                let season_num = ctx.season.unwrap_or(1);
                let season_folder = render_season_folder(config, season_num);
                target_folder.join(season_folder).join(filename)
            } else {
                target_folder.join(filename)
            };
            (target_folder, full)
        }
        _ => {
            let movie_folder = render_movie_folder(config, ctx);
            let target_folder = root_path.join(&movie_folder);
            let filename = render_movie_filename(config, ctx, ext);
            let full = target_folder.join(filename);
            (target_folder, full)
        }
    }
}

fn parsed_metadata_richness(p: &ParsedRelease) -> usize {
    usize::from(p.resolution.is_some())
        + usize::from(p.quality_source.is_some())
        + usize::from(p.video_codec.is_some())
        + usize::from(p.hdr_format.is_some())
        + usize::from(p.audio_codec.is_some())
        + usize::from(p.edition.is_some())
        + usize::from(p.release_group.is_some())
}

fn merge_parsed_release(primary: ParsedRelease, fallback: ParsedRelease) -> ParsedRelease {
    ParsedRelease {
        title: if !primary.title.is_empty() {
            primary.title
        } else {
            fallback.title
        },
        year: primary.year.or(fallback.year),
        season: primary.season.or(fallback.season),
        episode: primary.episode.or(fallback.episode),
        episodes: if !primary.episodes.is_empty() {
            primary.episodes
        } else {
            fallback.episodes
        },
        absolute_episode: primary.absolute_episode.or(fallback.absolute_episode),
        absolute_episode_end: primary
            .absolute_episode_end
            .or(fallback.absolute_episode_end),
        air_date: primary.air_date.or(fallback.air_date),
        resolution: primary.resolution.or(fallback.resolution),
        quality_source: primary.quality_source.or(fallback.quality_source),
        video_codec: primary.video_codec.or(fallback.video_codec),
        hdr_format: primary.hdr_format.or(fallback.hdr_format),
        audio_codec: primary.audio_codec.or(fallback.audio_codec),
        audio_channels: primary.audio_channels.or(fallback.audio_channels),
        edition: primary.edition.or(fallback.edition),
        release_group: primary.release_group.or(fallback.release_group),
        languages: if !primary.languages.is_empty() {
            primary.languages
        } else {
            fallback.languages
        },
        revision: primary.revision.max(fallback.revision),
        is_batch: primary.is_batch || fallback.is_batch,
        dual_audio: primary.dual_audio || fallback.dual_audio,
        bit_depth: primary.bit_depth.or(fallback.bit_depth),
        uncensored: primary.uncensored || fallback.uncensored,
        crc32: primary.crc32.or(fallback.crc32),
        is_extra: primary.is_extra || fallback.is_extra,
    }
}

fn ensure_filename_extension(name: &str, ext: &str) -> String {
    let trimmed = name.trim();
    if ext.is_empty() {
        return trimmed.to_string();
    }
    let suffix = format!(".{ext}");
    if trimmed.to_ascii_lowercase().ends_with(&suffix.to_ascii_lowercase()) {
        trimmed.to_string()
    } else {
        format!("{trimmed}{suffix}")
    }
}

async fn load_renaming_custom_formats(
    db: &DatabaseConnection,
    candidates: &[&str],
) -> Vec<String> {
    let Ok(rows) = custom_formats::Entity::find()
        .filter(custom_formats::Column::IncludeWhenRenaming.eq(true))
        .all(db)
        .await
    else {
        return Vec::new();
    };

    let parsed_candidates: Vec<(&str, ParsedRelease)> = candidates
        .iter()
        .copied()
        .filter(|s| !s.trim().is_empty())
        .map(|s| (s, parse_release_name(s)))
        .collect();
    if parsed_candidates.is_empty() {
        return Vec::new();
    }

    let mut matched = Vec::new();
    for row in rows {
        let cf = CustomFormat::from_model(row);
        if cf.conditions.is_empty() {
            continue;
        }
        if parsed_candidates
            .iter()
            .any(|(name, parsed)| crate::quality::scorer::matches_custom_format(name, parsed, &cf))
        {
            matched.push(cf.name);
        }
    }
    matched
}

/// Transfer a file via hardlink, move, or atomic copy.
fn transfer_file(src: &Path, dst: &Path, mode: ImportMode) -> Result<&'static str> {
    if same_path(src, dst) {
        return Ok("noop");
    }

    match mode {
        ImportMode::HardlinkOrCopy => {
            if std::fs::hard_link(src, dst).is_ok() {
                return Ok("hardlink");
            }
            atomic_copy(src, dst)?;
            Ok("copy")
        }
        ImportMode::Move => {
            if std::fs::rename(src, dst).is_ok() {
                return Ok("move");
            }
            atomic_copy(src, dst)?;
            std::fs::remove_file(src)
                .with_context(|| format!("failed to remove source after cross-device copy {}", src.display()))?;
            Ok("move")
        }
        ImportMode::Copy => {
            atomic_copy(src, dst)?;
            Ok("copy")
        }
    }
}

/// Safe move supporting case-only renames on case-insensitive filesystems and cross-device moves.
fn safe_move_file(src: &Path, dst: &Path) -> Result<()> {
    if src == dst {
        return Ok(());
    }
    if is_case_only_rename(src, dst) {
        let tmp = dst.with_file_name(format!(".marquee-rename-{}", Uuid::new_v4()));
        std::fs::rename(src, &tmp)?;
        if let Err(err) = std::fs::rename(&tmp, dst) {
            let _ = std::fs::rename(&tmp, src);
            return Err(err.into());
        }
        return Ok(());
    }
    if std::fs::rename(src, dst).is_ok() {
        return Ok(());
    }
    atomic_copy(src, dst)?;
    std::fs::remove_file(src)?;
    Ok(())
}

fn atomic_copy(src: &Path, dst: &Path) -> Result<()> {
    let tmp = dst.with_file_name(format!(".marquee-tmp-{}", Uuid::new_v4()));
    if let Err(err) = std::fs::copy(src, &tmp) {
        let _ = std::fs::remove_file(&tmp);
        return Err(err).with_context(|| {
            format!("failed to copy {} to {}", src.display(), tmp.display())
        });
    }
    if let Err(err) = std::fs::rename(&tmp, dst) {
        let _ = std::fs::remove_file(&tmp);
        return Err(err).with_context(|| {
            format!("failed to rename temp file to {}", dst.display())
        });
    }
    Ok(())
}

pub fn recycle_or_remove(path: &Path, config: &MediaManagementConfig) -> Result<()> {
    let meta = match std::fs::symlink_metadata(path) {
        Ok(m) => m,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(e) => return Err(e.into()),
    };
    if meta.file_type().is_dir() {
        anyhow::bail!(
            "Refusing to recycle or remove directory: {}",
            path.display()
        );
    }
    if meta.file_type().is_symlink() {
        // Unlink the symlink itself rather than following or moving its target.
        std::fs::remove_file(path)?;
        return Ok(());
    }
    if let Some(bin) = config.recycle_bin_path.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        let bin_dir = PathBuf::from(bin);
        std::fs::create_dir_all(&bin_dir)?;
        let fname = path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("file");
        let stamp = Utc::now().format("%Y%m%d%H%M%S");
        let uniq = &Uuid::new_v4().simple().to_string()[..8];
        let target = bin_dir.join(format!("{stamp}_{uniq}_{fname}"));
        safe_move_file(path, &target)?;
        return Ok(());
    }
    std::fs::remove_file(path)?;
    Ok(())
}

/// Parse the UTC timestamp from a filename created by `recycle_or_remove`:
/// `YYYYMMDDHHMMSS_<8-hex-chars>_<original_filename>`.
///
/// Returns `None` for any file that does not strictly match Marquee's recycled naming convention,
/// ensuring `cleanup_recycle_bin` can never delete pre-existing non-Marquee files even if the
/// recycle bin path is misconfigured to a shared directory.
fn parse_marquee_recycled_timestamp(name: &str) -> Option<std::time::SystemTime> {
    // Minimum length: 14 (timestamp) + 1 ('_') + 8 (hex uuid prefix) + 1 ('_') + 1 (filename char) = 25
    if name.len() < 25 {
        return None;
    }
    let bytes = name.as_bytes();
    if bytes.get(14) != Some(&b'_') || bytes.get(23) != Some(&b'_') {
        return None;
    }
    let prefix = name.get(..14)?;
    let uniq = name.get(15..23)?;
    if !uniq.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let naive = chrono::NaiveDateTime::parse_from_str(prefix, "%Y%m%d%H%M%S").ok()?;
    let ts = naive.and_utc().timestamp();
    if ts >= 0 {
        Some(std::time::UNIX_EPOCH + std::time::Duration::from_secs(ts as u64))
    } else {
        None
    }
}

/// Purge Marquee-recycled files older than `config.recycle_bin_cleanup_days` from
/// `config.recycle_bin_path`. Non-Marquee files (those without the `YYYYMMDDHHMMSS_<8hex>_`
/// prefix) are never touched.
pub fn cleanup_recycle_bin(config: &MediaManagementConfig) -> Result<usize> {
    if config.recycle_bin_cleanup_days == 0 {
        return Ok(0);
    }
    let Some(bin) = config.recycle_bin_path.as_deref().map(str::trim).filter(|s| !s.is_empty()) else {
        return Ok(0);
    };
    let bin_dir = PathBuf::from(bin);
    if !bin_dir.is_dir() {
        return Ok(0);
    }

    let max_age = std::time::Duration::from_secs(u64::from(config.recycle_bin_cleanup_days) * 86_400);
    let now = std::time::SystemTime::now();
    let mut removed = 0usize;

    fn sweep_dir(
        dir: &Path,
        root: &Path,
        now: std::time::SystemTime,
        max_age: std::time::Duration,
        removed: &mut usize,
    ) -> usize {
        let Ok(entries) = std::fs::read_dir(dir) else {
            return 0;
        };
        let mut removed_here = 0usize;
        for entry in entries.flatten() {
            let Ok(ft) = entry.file_type() else {
                continue;
            };
            // Never traverse symlinks during recycle bin cleanup.
            if ft.is_symlink() {
                continue;
            }
            let p = entry.path();
            if ft.is_dir() {
                let child_removed = sweep_dir(&p, root, now, max_age, removed);
                removed_here += child_removed;
                // Only remove an empty subdirectory if we actually purged Marquee-recycled files from it.
                if child_removed > 0
                    && p != root
                    && std::fs::read_dir(&p)
                        .map(|mut it| it.next().is_none())
                        .unwrap_or(false)
                {
                    let _ = std::fs::remove_dir(&p);
                }
            } else if ft.is_file() {
                // Strictly require Marquee's `YYYYMMDDHHMMSS_<8hex>_` recycled prefix — never
                // fall back to file mtime so pre-existing unrelated files can never be wiped.
                let recycled_at = p
                    .file_name()
                    .and_then(|n| n.to_str())
                    .and_then(parse_marquee_recycled_timestamp);
                if let Some(ts) = recycled_at
                    && let Ok(age) = now.duration_since(ts)
                    && age >= max_age
                    && std::fs::remove_file(&p).is_ok()
                {
                    *removed += 1;
                    removed_here += 1;
                }
            }
        }
        removed_here
    }

    sweep_dir(&bin_dir, &bin_dir, now, max_age, &mut removed);
    Ok(removed)
}

/// Sonarr/Radarr-style `NotSampleSpecification` + `HasVideoTrackSpecification`:
/// rejects corrupt files without a valid video stream and short sample clips.
pub fn validate_probed_media(
    probed: &mediainfo::ProbedMediaInfo,
    media_type: &str,
    expected_runtime_mins: Option<i32>,
) -> std::result::Result<(), String> {
    if probed.video_codec.is_none() && probed.resolution.is_none() {
        return Err("Refusing to import file with no valid video stream".to_string());
    }
    if let Some(secs) = probed.runtime_secs {
        let is_movie = media_type.eq_ignore_ascii_case("movies");
        let min_secs = if is_movie { 120u64 } else { 45u64 };
        let expected_long_enough = match expected_runtime_mins {
            Some(m) if is_movie => m >= 30,
            Some(m) => m >= 10,
            None => true,
        };
        if expected_long_enough && secs > 0 && secs < min_secs {
            return Err(format!(
                "Refusing to import likely sample clip ({secs}s < {min_secs}s minimum)"
            ));
        }
    }
    Ok(())
}

/// Find sidecar files in the same directory matching the video stem (e.g. `Movie.eng.srt`, `Movie.nfo`)
/// AND subtitles inside standard `Subs/` or `Subtitles/` subdirectories (including `Subs/<video_stem>/`).
/// Returns pairs of `(sidecar_path, suffix_after_stem)` such as `".en.srt"` or `".en.forced.srt"`.
pub fn find_matching_sidecars(video_path: &Path, allowed_exts: &[String]) -> Vec<(PathBuf, String)> {
    let Some(parent) = video_path.parent() else {
        return Vec::new();
    };
    let Some(stem) = video_path.file_stem().and_then(|s| s.to_str()) else {
        return Vec::new();
    };
    let Ok(entries) = std::fs::read_dir(parent) else {
        return Vec::new();
    };

    let stem_lower = stem.to_ascii_lowercase();
    let mut found = Vec::new();
    let mut used_suffixes: HashSet<String> = HashSet::new();
    let mut sibling_video_count = 0usize;
    let mut sub_dirs: Vec<PathBuf> = Vec::new();

    for entry in entries.flatten() {
        let Ok(ft) = entry.file_type() else {
            continue;
        };
        if ft.is_symlink() {
            continue;
        }
        let p = entry.path();
        if ft.is_dir() {
            if let Some(dname) = p.file_name().and_then(|n| n.to_str())
                && matches!(dname.to_ascii_lowercase().as_str(), "subs" | "subtitles")
            {
                sub_dirs.push(p);
            }
            continue;
        }
        if !ft.is_file() {
            continue;
        }
        if crate::library::parser::is_video_file(&p) {
            sibling_video_count += 1;
        }
        if p == video_path {
            continue;
        }
        let Some(ext) = p.extension().and_then(|e| e.to_str()) else {
            continue;
        };
        if !allowed_exts.iter().any(|a| a.eq_ignore_ascii_case(ext)) {
            continue;
        }
        let Some(name) = p.file_name().and_then(|n| n.to_str()) else {
            continue;
        };
        let name_lower = name.to_ascii_lowercase();
        if let Some(rest) = name_lower.strip_prefix(&stem_lower)
            && rest.starts_with('.')
        {
            // Preserve original casing of suffix (e.g. `.en.forced.srt`)
            let suffix = name[stem.len()..].to_string();
            used_suffixes.insert(suffix.to_ascii_lowercase());
            found.push((p, suffix));
        }
    }

    // Scan `Subs/` and `Subtitles/` subdirectories (standard in modern torrent releases)
    const SUB_EXTS: &[&str] = &["srt", "ass", "ssa", "sub", "idx", "vtt"];
    for sub_dir in sub_dirs {
        let mut scan_targets: Vec<(PathBuf, bool)> = Vec::new();
        // Per-episode subfolder `Subs/<video_stem>/`
        let per_video_dir = sub_dir.join(stem);
        if per_video_dir.is_dir() {
            scan_targets.push((per_video_dir, true));
        }
        // Direct `Subs/` folder (all subs apply if this is the only video in parent, else stem-matched)
        scan_targets.push((sub_dir, sibling_video_count <= 1));

        for (dir, accept_all_in_dir) in scan_targets {
            let Ok(sub_entries) = std::fs::read_dir(&dir) else {
                continue;
            };
            let mut sub_files: Vec<PathBuf> = sub_entries
                .flatten()
                .filter(|e| e.file_type().is_ok_and(|ft| ft.is_file() && !ft.is_symlink()))
                .map(|e| e.path())
                .collect();
            sub_files.sort();

            for sp in sub_files {
                let Some(ext) = sp.extension().and_then(|e| e.to_str()) else {
                    continue;
                };
                if !SUB_EXTS.iter().any(|s| s.eq_ignore_ascii_case(ext))
                    || !allowed_exts.iter().any(|a| a.eq_ignore_ascii_case(ext))
                {
                    continue;
                }
                let Some(sname) = sp.file_name().and_then(|n| n.to_str()) else {
                    continue;
                };
                let sname_lower = sname.to_ascii_lowercase();
                let raw_suffix = if let Some(rest) = sname_lower.strip_prefix(&stem_lower)
                    && rest.starts_with('.')
                {
                    sname[stem.len()..].to_string()
                } else if accept_all_in_dir {
                    build_subdir_subtitle_suffix(sname, ext)
                } else {
                    continue;
                };

                // Deduplicate colliding suffixes (e.g. two English subs -> `.en.srt`, `.2.en.srt`)
                let mut final_suffix = raw_suffix.clone();
                let mut counter = 2u32;
                while !used_suffixes.insert(final_suffix.to_ascii_lowercase()) {
                    let ext_dot = format!(".{ext}");
                    let base = raw_suffix
                        .strip_suffix(&ext_dot)
                        .unwrap_or(&raw_suffix);
                    final_suffix = format!("{base}.{counter}.{ext}");
                    counter += 1;
                }
                found.push((sp, final_suffix));
            }
        }
    }

    found.sort_by(|a, b| a.0.cmp(&b.0));
    found
}

/// Convert a torrent `Subs/` filename such as `2_English.srt`, `3_English_Forced.srt`,
/// or `4_Spanish_SDH.srt` into a clean Plex/Jellyfin sidecar suffix (`.en.srt`, `.en.forced.srt`, `.es.sdh.srt`).
fn build_subdir_subtitle_suffix(filename: &str, ext: &str) -> String {
    let sub_stem = Path::new(filename)
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    let tokens: Vec<&str> = sub_stem
        .split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|t| !t.is_empty())
        .collect();

    let mut lang_code: Option<&'static str> = None;
    let mut is_forced = false;
    let mut is_sdh = false;

    for tok in &tokens {
        match *tok {
            "forced" => is_forced = true,
            "sdh" | "hi" | "cc" => is_sdh = true,
            "en" | "eng" | "english" => lang_code = Some("en"),
            "es" | "spa" | "spanish" => lang_code = Some("es"),
            "fr" | "fre" | "fra" | "french" => lang_code = Some("fr"),
            "de" | "ger" | "deu" | "german" => lang_code = Some("de"),
            "it" | "ita" | "italian" => lang_code = Some("it"),
            "pt" | "por" | "portuguese" => lang_code = Some("pt"),
            "ja" | "jpn" | "japanese" => lang_code = Some("ja"),
            "ko" | "kor" | "korean" => lang_code = Some("ko"),
            "zh" | "chi" | "zho" | "chinese" => lang_code = Some("zh"),
            "ru" | "rus" | "russian" => lang_code = Some("ru"),
            "nl" | "nld" | "dut" | "dutch" => lang_code = Some("nl"),
            "sv" | "swe" | "swedish" => lang_code = Some("sv"),
            "pl" | "pol" | "polish" => lang_code = Some("pl"),
            "ar" | "ara" | "arabic" => lang_code = Some("ar"),
            _ => {}
        }
    }

    let mut parts: Vec<String> = Vec::new();
    if let Some(code) = lang_code {
        parts.push(code.to_string());
    } else if !sub_stem.is_empty() {
        let safe: String = sub_stem
            .chars()
            .filter(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_')
            .take(24)
            .collect();
        if !safe.is_empty() {
            parts.push(safe);
        }
    }
    if is_sdh {
        parts.push("sdh".to_string());
    }
    if is_forced {
        parts.push("forced".to_string());
    }

    if parts.is_empty() {
        format!(".{ext}")
    } else {
        format!(".{}.{ext}", parts.join("."))
    }
}

pub fn cleanup_empty_parents(start: &Path, stop_at: &Path) {
    let mut current = start.to_path_buf();
    while current != stop_at && current.starts_with(stop_at) {
        let is_empty = std::fs::read_dir(&current)
            .map(|mut d| d.next().is_none())
            .unwrap_or(false);
        if !is_empty {
            break;
        }
        if std::fs::remove_dir(&current).is_err() {
            break;
        }
        let Some(parent) = current.parent() else {
            break;
        };
        current = parent.to_path_buf();
    }
}

fn same_path(a: &Path, b: &Path) -> bool {
    if a == b {
        return true;
    }
    match (std::fs::canonicalize(a), std::fs::canonicalize(b)) {
        (Ok(ca), Ok(cb)) => ca == cb,
        _ => false,
    }
}

fn is_case_only_rename(src: &Path, dst: &Path) -> bool {
    src != dst
        && src
            .to_string_lossy()
            .eq_ignore_ascii_case(&dst.to_string_lossy())
}

async fn load_sibling_occupied_paths(
    db: &DatabaseConnection,
    media_item_id: &str,
    root_folder_id: &str,
    current_target_id: &str,
    root_path: &Path,
) -> Result<HashSet<String>> {
    let sibling_ids: Vec<String> = version_targets::Entity::find()
        .filter(version_targets::Column::MediaItemId.eq(media_item_id))
        .filter(version_targets::Column::RootFolderId.eq(root_folder_id))
        .filter(version_targets::Column::Id.ne(current_target_id))
        .all(db)
        .await?
        .into_iter()
        .map(|t| t.id)
        .collect();

    if sibling_ids.is_empty() {
        return Ok(HashSet::new());
    }

    let files = media_files::Entity::find()
        .filter(media_files::Column::VersionTargetId.is_in(sibling_ids))
        .all(db)
        .await?;

    Ok(files
        .into_iter()
        .map(|f| {
            root_path
                .join(&f.relative_path)
                .to_string_lossy()
                .to_ascii_lowercase()
        })
        .collect())
}

fn sanitize_disambiguation_tag(raw: &str) -> String {
    let cleaned: String = raw
        .trim()
        .chars()
        .map(|c| match c {
            '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*' => ' ',
            _ => c,
        })
        .collect();
    cleaned.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn append_filename_suffix(path: &Path, suffix: &str) -> PathBuf {
    let stem = path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("video");
    let ext = path.extension().and_then(|e| e.to_str());
    let new_name = match ext {
        Some(e) if !e.is_empty() => format!("{stem}{suffix}.{e}"),
        _ => format!("{stem}{suffix}"),
    };
    path.parent()
        .map(|p| p.join(&new_name))
        .unwrap_or_else(|| PathBuf::from(new_name))
}

fn disambiguation_candidates(
    target: &version_targets::Model,
    ctx: &NamingContext,
) -> Vec<String> {
    let mut out = Vec::new();
    let mut seen = HashSet::new();

    if let Some(ed) = target
        .edition
        .as_deref()
        .map(sanitize_disambiguation_tag)
        .filter(|s| !s.is_empty())
    {
        let suffix = format!(" {{edition-{ed}}}");
        if seen.insert(suffix.to_ascii_lowercase()) {
            out.push(suffix);
        }
    }

    if let Some(res) = ctx
        .resolution
        .as_deref()
        .map(sanitize_disambiguation_tag)
        .filter(|s| !s.is_empty())
    {
        let suffix = format!(" - {res}");
        if seen.insert(suffix.to_ascii_lowercase()) {
            out.push(suffix);
        }
    }

    let label = sanitize_disambiguation_tag(&target.label);
    if !label.is_empty() {
        let suffix = format!(" - {label}");
        if seen.insert(suffix.to_ascii_lowercase()) {
            out.push(suffix);
        }
    }

    out
}

fn resolve_non_colliding_path(
    base_path: &Path,
    target: &version_targets::Model,
    ctx: &NamingContext,
    occupied_by_other_targets: &HashSet<String>,
    current_full: Option<&Path>,
) -> (PathBuf, bool) {
    let base_key = base_path.to_string_lossy().to_ascii_lowercase();
    if !occupied_by_other_targets.contains(&base_key) {
        return (base_path.to_path_buf(), false);
    }

    for suffix in disambiguation_candidates(target, ctx) {
        let candidate = append_filename_suffix(base_path, &suffix);
        let cand_key = candidate.to_string_lossy().to_ascii_lowercase();
        if occupied_by_other_targets.contains(&cand_key) {
            continue;
        }
        let matches_self = current_full
            .is_some_and(|cur| same_path(cur, &candidate) || is_case_only_rename(cur, &candidate));
        if matches_self || !candidate.exists() {
            return (candidate, true);
        }
    }

    for n in 2..=99 {
        let candidate = append_filename_suffix(base_path, &format!(" - v{n}"));
        let cand_key = candidate.to_string_lossy().to_ascii_lowercase();
        if occupied_by_other_targets.contains(&cand_key) {
            continue;
        }
        let matches_self = current_full
            .is_some_and(|cur| same_path(cur, &candidate) || is_case_only_rename(cur, &candidate));
        if matches_self || !candidate.exists() {
            return (candidate, true);
        }
    }

    (base_path.to_path_buf(), false)
}

#[cfg(unix)]
pub fn apply_permissions(path: &Path, config: &MediaManagementConfig, is_dir: bool) {
    use std::os::unix::fs::PermissionsExt;
    if !config.set_permissions {
        return;
    }
    let octal = if is_dir {
        &config.chmod_folder
    } else {
        &config.chmod_file
    };
    if let Ok(mode) = u32::from_str_radix(octal, 8) {
        let _ = std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode));
    }
}

#[cfg(not(unix))]
fn apply_permissions(_path: &Path, _config: &MediaManagementConfig, _is_dir: bool) {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validate_probed_media_rejects_samples_and_corrupt_streams() {
        let corrupt = mediainfo::ProbedMediaInfo {
            runtime_secs: Some(3600),
            ..Default::default()
        };
        assert!(validate_probed_media(&corrupt, "movies", Some(120)).is_err());

        let movie_sample = mediainfo::ProbedMediaInfo {
            resolution: Some("1080p".to_string()),
            video_codec: Some("HEVC".to_string()),
            runtime_secs: Some(55),
            ..Default::default()
        };
        assert!(validate_probed_media(&movie_sample, "movies", Some(120)).is_err());
        assert!(validate_probed_media(&movie_sample, "tv", Some(45)).is_ok());

        let tv_sample = mediainfo::ProbedMediaInfo {
            resolution: Some("1080p".to_string()),
            video_codec: Some("H.264".to_string()),
            runtime_secs: Some(25),
            ..Default::default()
        };
        assert!(validate_probed_media(&tv_sample, "tv", Some(45)).is_err());
        // Short episodes (e.g. 5 min shorts) should not be flagged as samples
        assert!(validate_probed_media(&tv_sample, "tv", Some(5)).is_ok());
    }

    #[test]
    fn find_matching_sidecars_scans_subs_subdirectory_and_normalizes_languages() {
        let tmp = std::env::temp_dir().join(format!("marquee_subs_test_{}", Uuid::new_v4()));
        let subs = tmp.join("Subs");
        std::fs::create_dir_all(&subs).unwrap();

        let video = tmp.join("Movie.2024.1080p.BluRay.mkv");
        std::fs::write(&video, b"video").unwrap();
        std::fs::write(subs.join("2_English.srt"), b"en").unwrap();
        std::fs::write(subs.join("3_English_Forced.srt"), b"en-forced").unwrap();
        std::fs::write(subs.join("4_Spanish_SDH.srt"), b"es-sdh").unwrap();

        let allowed = vec!["srt".to_string(), "nfo".to_string()];
        let found = find_matching_sidecars(&video, &allowed);
        let suffixes: Vec<String> = found.into_iter().map(|(_, s)| s).collect();

        assert!(suffixes.contains(&".en.srt".to_string()), "got {suffixes:?}");
        assert!(
            suffixes.contains(&".en.forced.srt".to_string()),
            "got {suffixes:?}"
        );
        assert!(
            suffixes.contains(&".es.sdh.srt".to_string()),
            "got {suffixes:?}"
        );

        let _ = std::fs::remove_dir_all(&tmp);
    }
}

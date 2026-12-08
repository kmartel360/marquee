use std::sync::Arc;

use axum::{
    Json, Router,
    extract::{Path, State},
    http::StatusCode,
    routing::{delete, get, post},
};
use chrono::Utc;
use sea_orm::{ActiveModelTrait, ColumnTrait, EntityTrait, QueryFilter, QueryOrder, Set};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::{
    auth::extractor::AuthUser,
    db::entities::import_exclusions,
    error::AppError,
    library::{
        MediaType,
        importer::{
            ImportFileRequest, ImportFileResult, OrganizeApplyResult, OrganizePreviewResponse,
            OrganizeScope, execute_organize, import_downloaded_file, preview_organize,
            probe_media_file_record,
        },
        media_management::{MediaManagementConfig, load_config, save_config},
        mediainfo::{ProbedMediaInfo, ffprobe_available},
        naming::{NamingPreviewSet, TokenDoc, generate_previews, token_reference},
    },
    routes::AppState,
};

#[derive(Serialize)]
struct MediaManagementSettingsResponse {
    config: MediaManagementConfig,
    previews: NamingPreviewSet,
    ffprobe_available: bool,
    read_only_env_locked: bool,
    tokens: Vec<TokenDoc>,
    presets: NamingPresets,
}

#[derive(Serialize)]
struct NamingPresets {
    trash: MediaManagementConfig,
    plex: MediaManagementConfig,
    jellyfin: MediaManagementConfig,
}

#[derive(Deserialize)]
struct ProbeFileRequest {
    media_file_id: String,
}

#[derive(Serialize)]
struct ProbeFileResponse {
    probed: bool,
    info: Option<ProbedMediaInfo>,
}

pub fn router() -> Router<Arc<AppState>> {
    Router::new()
        .route("/settings", get(get_settings).put(update_settings))
        .route("/preview", post(preview_naming))
        .route("/organize/preview", post(organize_preview))
        .route("/organize/apply", post(organize_apply))
        .route("/import", post(import_file))
        .route("/probe", post(probe_file))
        .route(
            "/exclusions",
            get(list_import_exclusions).post(create_import_exclusion),
        )
        .route("/exclusions/{id}", delete(delete_import_exclusion))
}

async fn get_settings(
    State(state): State<Arc<AppState>>,
    auth: AuthUser,
) -> Result<Json<MediaManagementSettingsResponse>, AppError> {
    auth.require_permission("library.view")?;
    let config = load_config(&state.db, &state.secret_key)
        .await
        .map_err(AppError::Internal)?;
    let previews = generate_previews(&config);
    let ffprobe = ffprobe_available().await;

    Ok(Json(MediaManagementSettingsResponse {
        config,
        previews,
        ffprobe_available: ffprobe,
        read_only_env_locked: state.config.read_only_mode,
        tokens: token_reference(),
        presets: NamingPresets {
            trash: MediaManagementConfig::preset_trash(),
            plex: MediaManagementConfig::preset_plex(),
            jellyfin: MediaManagementConfig::preset_jellyfin(),
        },
    }))
}

async fn update_settings(
    State(state): State<Arc<AppState>>,
    auth: AuthUser,
    Json(mut req): Json<MediaManagementConfig>,
) -> Result<Json<MediaManagementSettingsResponse>, AppError> {
    auth.require_permission("system.settings")?;

    let is_valid_octal = |raw: &str| {
        let t = raw.trim();
        (3..=4).contains(&t.len()) && t.chars().all(|c| matches!(c, '0'..='7'))
    };
    if !req.chmod_folder.trim().is_empty() && !is_valid_octal(&req.chmod_folder) {
        return Err(AppError::BadRequest(
            "Folder permissions (chmod) must be a 3- or 4-digit octal mode (e.g. 755 or 0755)"
                .to_string(),
        ));
    }
    if !req.chmod_file.trim().is_empty() && !is_valid_octal(&req.chmod_file) {
        return Err(AppError::BadRequest(
            "File permissions (chmod) must be a 3- or 4-digit octal mode (e.g. 644 or 0644)"
                .to_string(),
        ));
    }

    req.normalize();
    if req.movie_folder_format.is_empty() || req.movie_file_format.is_empty() {
        return Err(AppError::BadRequest(
            "Movie folder and file naming formats cannot be empty".to_string(),
        ));
    }
    if req.series_folder_format.is_empty()
        || req.season_folder_format.is_empty()
        || req.specials_folder_format.is_empty()
        || req.standard_episode_format.is_empty()
        || req.daily_episode_format.is_empty()
        || req.anime_episode_format.is_empty()
    {
        return Err(AppError::BadRequest(
            "Series, season, specials, and episode naming formats cannot be empty".to_string(),
        ));
    }
    if let Some(ref recycle_path) = req.recycle_bin_path {
        validate_recycle_bin_path(&state.db, recycle_path, &state.config.config_dir).await?;
    }

    save_config(&state.db, &state.secret_key, &req)
        .await
        .map_err(AppError::Internal)?;

    let previews = generate_previews(&req);
    let ffprobe = ffprobe_available().await;

    Ok(Json(MediaManagementSettingsResponse {
        config: req,
        previews,
        ffprobe_available: ffprobe,
        read_only_env_locked: state.config.read_only_mode,
        tokens: token_reference(),
        presets: NamingPresets {
            trash: MediaManagementConfig::preset_trash(),
            plex: MediaManagementConfig::preset_plex(),
            jellyfin: MediaManagementConfig::preset_jellyfin(),
        },
    }))
}

async fn preview_naming(
    auth: AuthUser,
    Json(mut draft): Json<MediaManagementConfig>,
) -> Result<Json<NamingPreviewSet>, AppError> {
    auth.require_permission("library.view")?;
    draft.normalize();
    Ok(Json(generate_previews(&draft)))
}

async fn organize_preview(
    State(state): State<Arc<AppState>>,
    auth: AuthUser,
    Json(scope): Json<OrganizeScope>,
) -> Result<Json<OrganizePreviewResponse>, AppError> {
    auth.require_permission("library.manage")?;
    let config = load_config(&state.db, &state.secret_key)
        .await
        .map_err(AppError::Internal)?;

    let preview = preview_organize(&state.db, &config, &scope)
        .await
        .map_err(|e| AppError::BadRequest(e.to_string()))?;

    Ok(Json(preview))
}

async fn organize_apply(
    State(state): State<Arc<AppState>>,
    auth: AuthUser,
    Json(scope): Json<OrganizeScope>,
) -> Result<Json<OrganizeApplyResult>, AppError> {
    auth.require_permission("library.manage")?;
    let config = load_config(&state.db, &state.secret_key)
        .await
        .map_err(AppError::Internal)?;
    if state.config.read_only_mode || config.read_only_mode {
        return Err(AppError::Forbidden(
            "Read-Only Safe Mode is enabled: renaming and moving files on disk is blocked."
                .to_string(),
        ));
    }

    let result = execute_organize(&state.db, &config, &scope)
        .await
        .map_err(|e| AppError::BadRequest(e.to_string()))?;

    if result.renamed > 0 {
        let db = state.db.clone();
        let secret_key = state.secret_key.clone();
        let http = state.http_client.clone();
        let renamed_count = result.renamed;
        tokio::spawn(async move {
            crate::media_servers::notify_media_servers_on_event(
                &db,
                &secret_key,
                &http,
                None,
                crate::media_servers::MediaServerEvent::Rename,
            )
            .await;
            let payload = crate::notifications::NotificationPayload::new(
                crate::notifications::NotificationEvent::Rename,
                "Library Organized",
                format!("Renamed {renamed_count} media file(s) using configured naming templates."),
                Some(serde_json::json!({ "renamed": renamed_count })),
            );
            crate::notifications::dispatch_notification(&db, &secret_key, &http, payload).await;
        });
    }

    Ok(Json(result))
}

async fn import_file(
    State(state): State<Arc<AppState>>,
    auth: AuthUser,
    Json(req): Json<ImportFileRequest>,
) -> Result<Json<ImportFileResult>, AppError> {
    auth.require_permission("library.manage")?;
    validate_import_source_path(&req.source_path, &state.config.config_dir)?;
    let config = load_config(&state.db, &state.secret_key)
        .await
        .map_err(AppError::Internal)?;
    if state.config.read_only_mode || config.read_only_mode {
        return Err(AppError::Forbidden(
            "Read-Only Safe Mode is enabled: importing files onto disk is blocked.".to_string(),
        ));
    }

    use sea_orm::{ColumnTrait, EntityTrait, QueryFilter};
    let mut existing_query = crate::db::entities::media_files::Entity::find()
        .filter(crate::db::entities::media_files::Column::VersionTargetId.eq(&req.version_target_id));
    existing_query = match req.episode_id.as_deref() {
        Some(ep_id) => {
            existing_query.filter(crate::db::entities::media_files::Column::EpisodeId.eq(ep_id))
        }
        None => existing_query.filter(crate::db::entities::media_files::Column::EpisodeId.is_null()),
    };
    let is_upgrade = existing_query
        .one(&state.db)
        .await
        .map_err(|e| AppError::Internal(e.into()))?
        .is_some();

    let result = import_downloaded_file(&state.db, &config, &req)
        .await
        .map_err(|e| AppError::BadRequest(e.to_string()))?;

    // Notify connected Plex/Jellyfin/Emby servers and notification channels asynchronously.
    let db = state.db.clone();
    let secret_key = state.secret_key.clone();
    let http = state.http_client.clone();
    let dest = result.destination_path.clone();
    let rel_path = result.relative_path.clone();
    tokio::spawn(async move {
        crate::media_servers::notify_media_servers_on_import(
            &db,
            &secret_key,
            &http,
            Some(&dest),
            is_upgrade,
        )
        .await;
        let payload = crate::notifications::NotificationPayload::new(
            if is_upgrade {
                crate::notifications::NotificationEvent::Upgrade
            } else {
                crate::notifications::NotificationEvent::Import
            },
            if is_upgrade {
                "Media Upgraded"
            } else {
                "Media Imported"
            },
            format!(
                "{} {rel_path}",
                if is_upgrade { "Upgraded" } else { "Imported" }
            ),
            Some(serde_json::json!({ "relative_path": rel_path, "is_upgrade": is_upgrade })),
        );
        crate::notifications::dispatch_notification(&db, &secret_key, &http, payload).await;
    });

    Ok(Json(result))
}

/// Canonicalize `path` when it exists; otherwise canonicalize the deepest existing ancestor
/// and lexically normalize remaining `.` / `..` components so nonexistent paths with `..`
/// or symlinked parents cannot bypass boundary checks.
pub(crate) fn canonicalize_or_normalize(path: &std::path::Path) -> std::path::PathBuf {
    use std::path::Component;

    if let Ok(c) = std::fs::canonicalize(path) {
        return c;
    }

    // First lexically resolve `.` and `..` so we don't accidentally walk through an
    // unexisting directory before resolving `..`.
    let mut lexical = std::path::PathBuf::new();
    for comp in path.components() {
        match comp {
            Component::CurDir => {}
            Component::ParentDir => {
                lexical.pop();
            }
            other => lexical.push(other.as_os_str()),
        }
    }

    if let Ok(c) = std::fs::canonicalize(&lexical) {
        return c;
    }

    // Walk up to the deepest existing ancestor, canonicalize it, and re-join tail components.
    let mut tail: Vec<std::ffi::OsString> = Vec::new();
    let mut cur = lexical.as_path();
    while !cur.exists() {
        let Some(name) = cur.file_name() else {
            break;
        };
        tail.push(name.to_os_string());
        let Some(parent) = cur.parent() else {
            break;
        };
        cur = parent;
    }
    let mut base = std::fs::canonicalize(cur).unwrap_or_else(|_| cur.to_path_buf());
    for part in tail.into_iter().rev() {
        base.push(part);
    }
    base
}

pub(crate) fn validate_import_source_path(
    raw_source: &str,
    config_dir: &std::path::Path,
) -> Result<(), AppError> {
    let trimmed = raw_source.trim();
    if trimmed.is_empty() {
        return Err(AppError::BadRequest("Source path is required".to_string()));
    }
    let src = std::path::Path::new(trimmed);
    let canonical_src = canonicalize_or_normalize(src);

    if canonical_src.parent().is_none() {
        return Err(AppError::Forbidden(
            "Importing from the filesystem root is not allowed".to_string(),
        ));
    }

    let canonical_cfg = canonicalize_or_normalize(config_dir);
    if canonical_src.starts_with(&canonical_cfg) {
        return Err(AppError::Forbidden(
            "Importing files from the Marquee config directory is not allowed".to_string(),
        ));
    }

    const BLOCKED_PREFIXES: &[&str] = &[
        "/etc", "/proc", "/sys", "/dev", "/root", "/run", "/var/run",
    ];
    for prefix in BLOCKED_PREFIXES {
        if canonical_src.starts_with(std::path::Path::new(prefix)) {
            return Err(AppError::Forbidden(
                "Importing files from system directories is not allowed".to_string(),
            ));
        }
    }

    Ok(())
}

pub(crate) async fn ensure_root_not_overlapping_recycle_bin(
    db: &sea_orm::DatabaseConnection,
    secret_key: &crate::crypto::SecretKey,
    root_path: &str,
) -> Result<(), AppError> {
    let mm_cfg = load_config(db, secret_key).await.unwrap_or_default();
    let Some(bin) = mm_cfg
        .recycle_bin_path
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    else {
        return Ok(());
    };
    let bin_owned = bin.to_string();
    let root_owned = root_path.to_string();
    let overlaps = tokio::task::spawn_blocking(move || {
        let canon_bin = canonicalize_or_normalize(std::path::Path::new(&bin_owned));
        let canon_root = canonicalize_or_normalize(std::path::Path::new(&root_owned));
        canon_bin.starts_with(&canon_root) || canon_root.starts_with(&canon_bin)
    })
    .await
    .unwrap_or(false);
    if overlaps {
        return Err(AppError::BadRequest(
            "Root folder path cannot overlap with the configured Recycle Bin path".to_string(),
        ));
    }
    Ok(())
}

pub(crate) async fn ensure_path_not_overlapping_root_folders(
    db: &sea_orm::DatabaseConnection,
    raw_path: &str,
    label: &str,
) -> Result<(), AppError> {
    use sea_orm::EntityTrait;

    let trimmed = raw_path.trim();
    if trimmed.is_empty() {
        return Ok(());
    }
    let roots = crate::db::entities::root_folders::Entity::find()
        .all(db)
        .await
        .map_err(|e| AppError::Internal(e.into()))?;
    if roots.is_empty() {
        return Ok(());
    }
    let root_paths: Vec<String> = roots.into_iter().map(|r| r.path).collect();
    let cand_owned = trimmed.to_string();
    let label_owned = label.to_string();

    tokio::task::spawn_blocking(move || -> Result<(), AppError> {
        let canonical = canonicalize_or_normalize(std::path::Path::new(&cand_owned));
        for root_str in root_paths {
            let canonical_root = canonicalize_or_normalize(std::path::Path::new(&root_str));
            if canonical.starts_with(&canonical_root) || canonical_root.starts_with(&canonical) {
                return Err(AppError::BadRequest(format!(
                    "{label_owned} cannot overlap with a configured library root folder"
                )));
            }
        }
        Ok(())
    })
    .await
    .map_err(|e| AppError::Internal(e.into()))??;

    Ok(())
}

pub(crate) async fn ensure_root_not_overlapping_blackhole(
    db: &sea_orm::DatabaseConnection,
    root_path: &str,
) -> Result<(), AppError> {
    use sea_orm::EntityTrait;

    let clients = crate::db::entities::download_clients::Entity::find()
        .all(db)
        .await
        .map_err(|e| AppError::Internal(e.into()))?;
    let mut bh_paths: Vec<String> = Vec::new();
    for c in clients {
        if crate::downloads::ClientType::parse(&c.client_type)
            .is_some_and(crate::downloads::ClientType::is_blackhole)
        {
            if !c.base_url.trim().is_empty() {
                bh_paths.push(c.base_url);
            }
            if let Some(cp) = c.seed_relocate_path
                && !cp.trim().is_empty()
            {
                bh_paths.push(cp);
            }
        }
    }
    if bh_paths.is_empty() {
        return Ok(());
    }
    let root_owned = root_path.to_string();
    let overlaps = tokio::task::spawn_blocking(move || {
        let canon_root = canonicalize_or_normalize(std::path::Path::new(&root_owned));
        bh_paths.into_iter().any(|p| {
            let canon_bh = canonicalize_or_normalize(std::path::Path::new(&p));
            canon_bh.starts_with(&canon_root) || canon_root.starts_with(&canon_bh)
        })
    })
    .await
    .unwrap_or(false);
    if overlaps {
        return Err(AppError::BadRequest(
            "Root folder path cannot overlap with a configured Blackhole watch or completed folder"
                .to_string(),
        ));
    }
    Ok(())
}

pub(crate) async fn validate_recycle_bin_path(
    db: &sea_orm::DatabaseConnection,
    raw_path: &str,
    config_dir: &std::path::Path,
) -> Result<(), AppError> {
    use sea_orm::EntityTrait;

    let trimmed = raw_path.trim();
    if trimmed.is_empty() {
        return Ok(());
    }
    let candidate = std::path::Path::new(trimmed);
    if !candidate.is_absolute() {
        return Err(AppError::BadRequest(
            "Recycle bin path must be an absolute path".to_string(),
        ));
    }

    let roots = crate::db::entities::root_folders::Entity::find()
        .all(db)
        .await
        .map_err(|e| AppError::Internal(e.into()))?;
    let root_paths: Vec<String> = roots.into_iter().map(|r| r.path).collect();
    let cand_owned = candidate.to_path_buf();
    let cfg_owned = config_dir.to_path_buf();

    tokio::task::spawn_blocking(move || -> Result<(), AppError> {
        let canonical = canonicalize_or_normalize(&cand_owned);

        // Reject filesystem root (e.g. "/" or "C:\")
        if canonical.parent().is_none() {
            return Err(AppError::BadRequest(
                "Recycle bin path cannot be the filesystem root".to_string(),
            ));
        }

        let canonical_cfg = canonicalize_or_normalize(&cfg_owned);
        if canonical.starts_with(&canonical_cfg) || canonical_cfg.starts_with(&canonical) {
            return Err(AppError::BadRequest(
                "Recycle bin path cannot overlap with the Marquee config directory".to_string(),
            ));
        }

        const BLOCKED_PREFIXES: &[&str] = &["/etc", "/proc", "/sys", "/dev", "/root", "/var/run"];
        for prefix in BLOCKED_PREFIXES {
            if canonical.starts_with(std::path::Path::new(prefix)) {
                return Err(AppError::BadRequest(
                    "Recycle bin path cannot point to a system directory".to_string(),
                ));
            }
        }

        for root_str in root_paths {
            let canonical_root = canonicalize_or_normalize(std::path::Path::new(&root_str));
            if canonical.starts_with(&canonical_root) || canonical_root.starts_with(&canonical) {
                return Err(AppError::BadRequest(
                    "Recycle bin path cannot overlap with a configured library root folder"
                        .to_string(),
                ));
            }
        }

        Ok(())
    })
    .await
    .map_err(|e| AppError::Internal(e.into()))??;

    Ok(())
}

async fn probe_file(
    State(state): State<Arc<AppState>>,
    auth: AuthUser,
    Json(req): Json<ProbeFileRequest>,
) -> Result<Json<ProbeFileResponse>, AppError> {
    auth.require_permission("library.manage")?;
    let info = probe_media_file_record(&state.db, &req.media_file_id)
        .await
        .map_err(|e| AppError::BadRequest(e.to_string()))?;

    Ok(Json(ProbeFileResponse {
        probed: info.is_some(),
        info,
    }))
}

#[derive(Serialize)]
struct ImportExclusionView {
    id: String,
    media_type: String,
    tmdb_id: i32,
    title: String,
    year: Option<i32>,
    created_at: String,
}

impl From<import_exclusions::Model> for ImportExclusionView {
    fn from(m: import_exclusions::Model) -> Self {
        Self {
            id: m.id,
            media_type: m.media_type,
            tmdb_id: m.tmdb_id,
            title: m.title,
            year: m.year,
            created_at: m.created_at.to_rfc3339(),
        }
    }
}

#[derive(Deserialize)]
struct CreateImportExclusionRequest {
    media_type: String,
    tmdb_id: i32,
    title: String,
    #[serde(default)]
    year: Option<i32>,
}

async fn list_import_exclusions(
    State(state): State<Arc<AppState>>,
    auth: AuthUser,
) -> Result<Json<Vec<ImportExclusionView>>, AppError> {
    auth.require_permission("library.view")?;
    let rows = import_exclusions::Entity::find()
        .order_by_desc(import_exclusions::Column::CreatedAt)
        .all(&state.db)
        .await
        .map_err(|e| AppError::Internal(e.into()))?;

    Ok(Json(rows.into_iter().map(ImportExclusionView::from).collect()))
}

async fn create_import_exclusion(
    State(state): State<Arc<AppState>>,
    auth: AuthUser,
    Json(body): Json<CreateImportExclusionRequest>,
) -> Result<(StatusCode, Json<ImportExclusionView>), AppError> {
    auth.require_permission("library.manage")?;
    let media_type = MediaType::parse(&body.media_type)
        .filter(|m| m.is_video())
        .ok_or_else(|| AppError::BadRequest("media_type must be movies, tv, or anime".to_string()))?;
    if body.tmdb_id <= 0 {
        return Err(AppError::BadRequest(
            "tmdb_id must be a positive integer".to_string(),
        ));
    }
    let title = body.title.trim().to_string();
    if title.is_empty() || title.len() > 256 {
        return Err(AppError::BadRequest(
            "title must be between 1 and 256 characters".to_string(),
        ));
    }

    let type_str = media_type.as_str();
    if let Some(existing) = import_exclusions::Entity::find()
        .filter(import_exclusions::Column::MediaType.eq(type_str))
        .filter(import_exclusions::Column::TmdbId.eq(body.tmdb_id))
        .one(&state.db)
        .await
        .map_err(|e| AppError::Internal(e.into()))?
    {
        return Ok((StatusCode::OK, Json(ImportExclusionView::from(existing))));
    }

    let created = import_exclusions::ActiveModel {
        id: Set(Uuid::new_v4().to_string()),
        media_type: Set(type_str.to_string()),
        tmdb_id: Set(body.tmdb_id),
        title: Set(title),
        year: Set(body.year),
        created_at: Set(Utc::now().fixed_offset()),
    }
    .insert(&state.db)
    .await
    .map_err(|e| AppError::Internal(e.into()))?;

    Ok((
        StatusCode::CREATED,
        Json(ImportExclusionView::from(created)),
    ))
}

async fn delete_import_exclusion(
    State(state): State<Arc<AppState>>,
    auth: AuthUser,
    Path(id): Path<String>,
) -> Result<StatusCode, AppError> {
    auth.require_permission("library.manage")?;
    let res = import_exclusions::Entity::delete_by_id(&id)
        .exec(&state.db)
        .await
        .map_err(|e| AppError::Internal(e.into()))?;
    if res.rows_affected == 0 {
        return Err(AppError::NotFound);
    }
    Ok(StatusCode::NO_CONTENT)
}

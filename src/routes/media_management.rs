use std::sync::Arc;

use axum::{
    Json, Router,
    extract::State,
    routing::{get, post},
};
use serde::{Deserialize, Serialize};

use crate::{
    auth::extractor::AuthUser,
    error::AppError,
    library::{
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

    let result = execute_organize(&state.db, &config, &scope)
        .await
        .map_err(|e| AppError::BadRequest(e.to_string()))?;

    if result.renamed > 0 {
        let db = state.db.clone();
        let secret_key = state.secret_key.clone();
        let http = state.http_client.clone();
        let renamed_count = result.renamed;
        tokio::spawn(async move {
            crate::media_servers::notify_media_servers_on_import(
                &db,
                &secret_key,
                &http,
                None,
                true,
            )
            .await;
            let payload = crate::notifications::NotificationPayload::new(
                crate::notifications::NotificationEvent::Upgrade,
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

pub(crate) fn validate_import_source_path(
    raw_source: &str,
    config_dir: &std::path::Path,
) -> Result<(), AppError> {
    let trimmed = raw_source.trim();
    if trimmed.is_empty() {
        return Err(AppError::BadRequest("Source path is required".to_string()));
    }
    let src = std::path::Path::new(trimmed);
    let canonical_src = std::fs::canonicalize(src).unwrap_or_else(|_| src.to_path_buf());

    if let Ok(canonical_cfg) = std::fs::canonicalize(config_dir)
        && canonical_src.starts_with(&canonical_cfg)
    {
        return Err(AppError::Forbidden(
            "Importing files from the Marquee config directory is not allowed".to_string(),
        ));
    }

    const BLOCKED_PREFIXES: &[&str] = &["/etc", "/proc", "/sys", "/dev", "/root", "/var/run"];
    for prefix in BLOCKED_PREFIXES {
        if canonical_src.starts_with(std::path::Path::new(prefix)) {
            return Err(AppError::Forbidden(
                "Importing files from system directories is not allowed".to_string(),
            ));
        }
    }

    Ok(())
}

async fn validate_recycle_bin_path(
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
    let canonical = std::fs::canonicalize(candidate).unwrap_or_else(|_| candidate.to_path_buf());

    // Reject filesystem root (e.g. "/" or "C:\")
    if canonical.parent().is_none() {
        return Err(AppError::BadRequest(
            "Recycle bin path cannot be the filesystem root".to_string(),
        ));
    }

    if let Ok(canonical_cfg) = std::fs::canonicalize(config_dir)
        && (canonical.starts_with(&canonical_cfg) || canonical_cfg.starts_with(&canonical))
    {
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

    let roots = crate::db::entities::root_folders::Entity::find()
        .all(db)
        .await
        .map_err(|e| AppError::Internal(e.into()))?;
    for root in roots {
        let root_p = std::path::Path::new(&root.path);
        let canonical_root = std::fs::canonicalize(root_p).unwrap_or_else(|_| root_p.to_path_buf());
        if canonical.starts_with(&canonical_root) {
            return Err(AppError::BadRequest(
                "Recycle bin path cannot be inside a configured library root folder (scanner would re-index deleted files)".to_string(),
            ));
        }
    }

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

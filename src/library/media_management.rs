use anyhow::Result;
use sea_orm::DatabaseConnection;
use serde::{Deserialize, Serialize};

use crate::{crypto::SecretKey, db::settings_store};

pub const SETTING_MEDIA_MANAGEMENT_CONFIG: &str = "media_management.config";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum ColonReplacement {
    Delete,
    Dash,
    SpaceDash,
    SpaceDashSpace,
    #[default]
    Smart,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum MultiEpisodeStyle {
    /// S01E01-02-03
    Extend,
    /// S01E01.S01E02
    Duplicate,
    /// S01E01E02E03
    Repeat,
    /// S01E01-E02-E03
    Scene,
    /// S01E01-03
    Range,
    /// S01E01-E03 (TRaSH / Plex / Jellyfin recommended)
    #[default]
    PrefixedRange,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct MediaManagementConfig {
    // Naming toggles & sanitization
    pub rename_movies: bool,
    pub rename_episodes: bool,
    pub replace_illegal_characters: bool,
    pub colon_replacement: ColonReplacement,
    pub multi_episode_style: MultiEpisodeStyle,

    // Movie templates
    pub movie_folder_format: String,
    pub movie_file_format: String,

    // TV / Anime templates
    pub series_folder_format: String,
    pub season_folder_format: String,
    pub specials_folder_format: String,
    pub standard_episode_format: String,
    pub daily_episode_format: String,
    pub anime_episode_format: String,

    // File handling & import hygiene
    pub use_hardlinks: bool,
    pub import_extra_files: bool,
    pub extra_file_extensions: Vec<String>,
    pub recycle_bin_path: Option<String>,
    pub recycle_bin_cleanup_days: u32,
    pub use_ffprobe: bool,
    pub set_permissions: bool,
    pub chmod_folder: String,
    pub chmod_file: String,
    pub create_empty_folders: bool,
    pub delete_empty_folders: bool,
    pub minimum_free_space_mb: u64,
    pub unmonitor_deleted_media: bool,
    /// App-level Read-Only Safe Mode: blocks all disk writes, moves, renames, imports, and deletions.
    pub read_only_mode: bool,
}

impl Default for MediaManagementConfig {
    fn default() -> Self {
        Self::preset_trash()
    }
}

impl MediaManagementConfig {
    /// TRaSH Guides recommended Plex/Jellyfin-friendly defaults.
    pub fn preset_trash() -> Self {
        Self {
            rename_movies: true,
            rename_episodes: true,
            replace_illegal_characters: true,
            colon_replacement: ColonReplacement::Smart,
            multi_episode_style: MultiEpisodeStyle::PrefixedRange,
            movie_folder_format: "{Movie Title} ({Release Year}) {tmdb-{TmdbId}}".to_string(),
            movie_file_format: "{Movie Title} ({Release Year}) {edition-{Edition}} [{Quality Full}][{MediaInfo VideoDynamicRangeType}][{MediaInfo AudioCodec} {MediaInfo AudioChannels}][{MediaInfo VideoCodec}]-{Release Group}".to_string(),
            series_folder_format: "{Series Title} ({Series Year}) {tmdb-{TmdbId}}".to_string(),
            season_folder_format: "Season {Season:00}".to_string(),
            specials_folder_format: "Specials".to_string(),
            standard_episode_format: "{Series Title} - S{Season:00}E{Episode:00} - {Episode Title} [{Quality Full}][{MediaInfo VideoDynamicRangeType}][{MediaInfo AudioCodec} {MediaInfo AudioChannels}][{MediaInfo VideoCodec}]-{Release Group}".to_string(),
            daily_episode_format: "{Series Title} - {Air-Date} - {Episode Title} [{Quality Full}]-{Release Group}".to_string(),
            anime_episode_format: "{Series Title} - S{Season:00}E{Episode:00} - {Absolute:000} - {Episode Title} [{Quality Full}][{MediaInfo VideoCodec}]-{Release Group}".to_string(),
            use_hardlinks: true,
            import_extra_files: true,
            extra_file_extensions: vec![
                "srt".into(),
                "ass".into(),
                "ssa".into(),
                "sub".into(),
                "idx".into(),
                "vtt".into(),
                "nfo".into(),
            ],
            recycle_bin_path: None,
            recycle_bin_cleanup_days: 7,
            use_ffprobe: true,
            set_permissions: false,
            chmod_folder: "755".to_string(),
            chmod_file: "644".to_string(),
            create_empty_folders: false,
            delete_empty_folders: true,
            minimum_free_space_mb: 100,
            unmonitor_deleted_media: false,
            read_only_mode: false,
        }
    }

    /// Clean Plex standard naming.
    pub fn preset_plex() -> Self {
        Self {
            movie_folder_format: "{Movie Title} ({Release Year}) {tmdb-{TmdbId}}".to_string(),
            movie_file_format: "{Movie Title} ({Release Year}) {edition-{Edition}}".to_string(),
            series_folder_format: "{Series Title} ({Series Year}) {tmdb-{TmdbId}}".to_string(),
            season_folder_format: "Season {Season:00}".to_string(),
            specials_folder_format: "Specials".to_string(),
            standard_episode_format: "{Series Title} - S{Season:00}E{Episode:00} - {Episode Title}"
                .to_string(),
            daily_episode_format: "{Series Title} - {Air-Date} - {Episode Title}".to_string(),
            anime_episode_format:
                "{Series Title} - S{Season:00}E{Episode:00} - {Absolute:000} - {Episode Title}"
                    .to_string(),
            ..Self::preset_trash()
        }
    }

    /// Clean Jellyfin / Emby standard naming (uses `[tmdbid-...]` folder tags).
    pub fn preset_jellyfin() -> Self {
        Self {
            movie_folder_format: "{Movie Title} ({Release Year}) [tmdbid-{TmdbId}]".to_string(),
            movie_file_format:
                "{Movie Title} ({Release Year}) [{Quality Full}][{MediaInfo VideoCodec}]"
                    .to_string(),
            series_folder_format: "{Series Title} ({Series Year}) [tmdbid-{TmdbId}]".to_string(),
            season_folder_format: "Season {Season:00}".to_string(),
            specials_folder_format: "Season 00".to_string(),
            standard_episode_format:
                "{Series Title} S{Season:00}E{Episode:00} {Episode Title} [{Quality Full}]"
                    .to_string(),
            daily_episode_format: "{Series Title} {Air-Date} {Episode Title}".to_string(),
            anime_episode_format:
                "{Series Title} S{Season:00}E{Episode:00} - {Absolute:000} {Episode Title}"
                    .to_string(),
            ..Self::preset_trash()
        }
    }

    /// Normalize user-submitted config values before saving.
    pub fn normalize(&mut self) {
        self.movie_folder_format = self.movie_folder_format.trim().to_string();
        self.movie_file_format = self.movie_file_format.trim().to_string();
        self.series_folder_format = self.series_folder_format.trim().to_string();
        self.season_folder_format = self.season_folder_format.trim().to_string();
        self.specials_folder_format = self.specials_folder_format.trim().to_string();
        self.standard_episode_format = self.standard_episode_format.trim().to_string();
        self.daily_episode_format = self.daily_episode_format.trim().to_string();
        self.anime_episode_format = self.anime_episode_format.trim().to_string();

        self.extra_file_extensions = self
            .extra_file_extensions
            .iter()
            .map(|e| e.trim().trim_start_matches('.').to_ascii_lowercase())
            .filter(|e| !e.is_empty())
            .collect();
        self.extra_file_extensions.sort();
        self.extra_file_extensions.dedup();

        self.recycle_bin_path = self
            .recycle_bin_path
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(ToString::to_string);

        self.chmod_folder = normalize_octal(&self.chmod_folder, "755");
        self.chmod_file = normalize_octal(&self.chmod_file, "644");
    }
}

fn normalize_octal(raw: &str, fallback: &str) -> String {
    let trimmed = raw.trim();
    if (3..=4).contains(&trimmed.len()) && trimmed.chars().all(|c| matches!(c, '0'..='7')) {
        trimmed.to_string()
    } else {
        fallback.to_string()
    }
}

pub async fn load_config(
    db: &DatabaseConnection,
    secret_key: &SecretKey,
) -> Result<MediaManagementConfig> {
    match settings_store::get_setting(db, secret_key, SETTING_MEDIA_MANAGEMENT_CONFIG).await? {
        Some(raw) => Ok(serde_json::from_str(&raw).unwrap_or_default()),
        None => Ok(MediaManagementConfig::default()),
    }
}

pub async fn save_config(
    db: &DatabaseConnection,
    secret_key: &SecretKey,
    config: &MediaManagementConfig,
) -> Result<()> {
    let mut normalized = config.clone();
    normalized.normalize();
    let json = serde_json::to_string(&normalized)?;
    settings_store::set_setting(db, secret_key, SETTING_MEDIA_MANAGEMENT_CONFIG, &json, false).await
}

/// Returns `true` when Read-Only Safe Mode is active via either the `MARQUEE_READ_ONLY`
/// environment variable or the persisted Media Management setting.
pub async fn is_read_only_effective(
    db: &DatabaseConnection,
    secret_key: &SecretKey,
    env_locked: bool,
) -> bool {
    if env_locked {
        return true;
    }
    load_config(db, secret_key)
        .await
        .map(|c| c.read_only_mode)
        .unwrap_or(false)
}

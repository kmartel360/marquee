use std::collections::BTreeMap;

use anyhow::{Context, Result, bail};
use chrono::Utc;
use sea_orm::{ActiveModelTrait, ColumnTrait, DatabaseConnection, EntityTrait, QueryFilter, Set};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::{
    db::entities::{custom_formats, profile_sync_sources, quality_profiles},
    http_client::HttpClientFactory,
};

use super::{
    CANONICAL_QUALITIES, FormatCondition, QualityTierConfig, normalize_external_quality,
};

#[derive(Debug, Clone, Default, Serialize)]
pub struct SyncSummary {
    pub kind: String,
    pub formats_synced: usize,
    pub profiles_synced: usize,
    pub warnings: Vec<String>,
}

#[derive(Deserialize)]
struct ManifestIndex {
    #[serde(default)]
    custom_formats: Vec<String>,
    #[serde(default)]
    profiles: Vec<String>,
}

#[derive(Deserialize)]
struct GitHubContentEntry {
    name: String,
    download_url: Option<String>,
    #[serde(rename = "type")]
    entry_type: String,
}

// ============================================================================
// Profilarr / Dictionarry YAML Models
// ============================================================================

#[derive(Debug, Deserialize)]
struct ProfilarrCustomFormat {
    name: String,
    #[serde(default)]
    description: Option<String>,
    #[serde(default)]
    include_when_renaming: bool,
    #[serde(default)]
    conditions: Vec<ProfilarrCondition>,
}

#[derive(Debug, Deserialize)]
struct ProfilarrCondition {
    #[serde(default)]
    name: String,
    #[serde(rename = "type", default = "default_release_title")]
    cond_type: String,
    #[serde(default)]
    pattern: Option<String>,
    #[serde(default)]
    regex: Option<String>,
    #[serde(default)]
    negate: bool,
    #[serde(default = "default_true")]
    required: bool,
}

fn default_release_title() -> String {
    "release_title".to_string()
}

fn default_true() -> bool {
    true
}

#[derive(Debug, Deserialize)]
struct ProfilarrQualityProfile {
    name: String,
    #[serde(alias = "upgradesAllowed", default = "default_true")]
    upgrade_allowed: bool,
    #[serde(alias = "cutoff", default)]
    cutoff_quality: Option<String>,
    #[serde(alias = "minCustomFormatScore", default)]
    min_format_score: i32,
    #[serde(alias = "upgradeUntilScore", default)]
    cutoff_format_score: i32,
    #[serde(alias = "minScoreIncrement", default = "default_one")]
    min_upgrade_increment: i32,
    #[serde(default)]
    qualities: Vec<ProfilarrQualityEntry>,
    #[serde(alias = "customFormats", default)]
    custom_formats: Vec<ProfilarrFormatScoreEntry>,
}

fn default_one() -> i32 {
    1
}

#[derive(Debug, Clone, Serialize)]
pub struct CatalogProfileEntry {
    pub name: String,
    pub slug: String,
    pub download_url: String,
    pub kind: String,
    pub media_type: String,
    pub already_imported: bool,
}

#[derive(Debug, Deserialize)]
struct ProfilarrQualityEntry {
    name: String,
    #[serde(default = "default_true")]
    allowed: bool,
    #[serde(default)]
    min_mb_per_min: Option<f64>,
    #[serde(default)]
    max_mb_per_min: Option<f64>,
    #[serde(default)]
    qualities: Vec<ProfilarrQualityEntry>,
}

#[derive(Debug, Deserialize)]
struct ProfilarrFormatScoreEntry {
    name: String,
    score: i32,
}

// ============================================================================
// TRaSH Guides JSON Models
// ============================================================================

#[derive(Debug, Deserialize)]
struct TrashCustomFormat {
    trash_id: String,
    name: String,
    #[serde(rename = "includeCustomFormatWhenRenaming", default)]
    include_when_renaming: bool,
    #[serde(default)]
    specifications: Vec<TrashSpecification>,
}

#[derive(Debug, Deserialize)]
struct TrashSpecification {
    name: String,
    implementation: String,
    #[serde(default)]
    negate: bool,
    #[serde(default)]
    required: bool,
    #[serde(default)]
    fields: serde_json::Value,
}

#[derive(Debug, Deserialize)]
struct TrashQualityProfile {
    trash_id: String,
    name: String,
    #[serde(rename = "upgradeAllowed", default = "default_true")]
    upgrade_allowed: bool,
    #[serde(default)]
    cutoff: Option<String>,
    #[serde(rename = "minFormatScore", default)]
    min_format_score: i32,
    #[serde(rename = "cutoffFormatScore", default)]
    cutoff_format_score: i32,
    #[serde(rename = "minUpgradeFormatScore", default = "default_one")]
    min_upgrade_increment: i32,
    #[serde(default)]
    items: Vec<TrashQualityItem>,
    #[serde(rename = "formatItems", default)]
    format_items: BTreeMap<String, String>,
    #[serde(rename = "formatScores", default)]
    format_scores: BTreeMap<String, i32>,
}

#[derive(Debug, Deserialize)]
struct TrashQualityItem {
    name: String,
    #[serde(default)]
    allowed: bool,
    #[serde(default)]
    items: Vec<String>,
}

// ============================================================================
// Remote Repository Sync
// ============================================================================

pub async fn list_catalog_profiles(
    db: &DatabaseConnection,
    http: &HttpClientFactory,
    kind: &str,
    repo_url: &str,
    branch: &str,
    media_type: &str,
) -> Result<Vec<CatalogProfileEntry>> {
    let client = http.default_client()?;
    let (_, profile_urls) = match kind {
        "profilarr" => {
            resolve_source_files(
                &client,
                repo_url,
                branch,
                "custom_formats",
                "profiles",
                &[".yml", ".yaml"],
            )
            .await?
        }
        "trash" => {
            let section = match media_type {
                "tv" | "anime" => "sonarr",
                _ => "radarr",
            };
            resolve_source_files(
                &client,
                repo_url,
                branch,
                &format!("docs/json/{section}/cf"),
                &format!("docs/json/{section}/quality-profiles"),
                &[".json"],
            )
            .await?
        }
        other => bail!("Unsupported catalog kind '{other}'"),
    };

    let existing_profiles = quality_profiles::Entity::find().all(db).await?;
    let existing_ext_ids: std::collections::BTreeSet<String> = existing_profiles
        .iter()
        .filter_map(|p| p.external_id.clone())
        .collect();
    let existing_names: std::collections::BTreeSet<String> = existing_profiles
        .iter()
        .map(|p| p.name.to_ascii_lowercase())
        .collect();

    let mut entries = Vec::with_capacity(profile_urls.len());
    for url in profile_urls {
        let raw_file = url
            .rsplit('/')
            .next()
            .unwrap_or("profile")
            .split('?')
            .next()
            .unwrap_or("profile");
        let stem = raw_file
            .rsplit_once('.')
            .map(|(s, _)| s)
            .unwrap_or(raw_file);
        let decoded = stem.replace("%20", " ");
        let display_name = decoded
            .replace(['-', '_'], " ")
            .split_whitespace()
            .map(|w| {
                let mut chars = w.chars();
                match chars.next() {
                    Some(c) => format!("{}{}", c.to_ascii_uppercase(), chars.as_str()),
                    None => String::new(),
                }
            })
            .collect::<Vec<_>>()
            .join(" ");
        let slug = slugify(&decoded);
        let already_imported = existing_ext_ids.contains(&format!("{kind}:{slug}"))
            || existing_names.contains(&display_name.to_ascii_lowercase());

        entries.push(CatalogProfileEntry {
            name: display_name,
            slug,
            download_url: url,
            kind: kind.to_string(),
            media_type: media_type.to_string(),
            already_imported,
        });
    }

    entries.sort_by_key(|a| a.name.to_ascii_lowercase());
    Ok(entries)
}

pub async fn import_catalog_profiles(
    db: &DatabaseConnection,
    http: &HttpClientFactory,
    kind: &str,
    repo_url: &str,
    branch: &str,
    media_type: &str,
    selected_urls: &[String],
) -> Result<SyncSummary> {
    let client = http.default_client()?;
    let selected_set: std::collections::BTreeSet<&str> =
        selected_urls.iter().map(String::as_str).collect();

    match kind {
        "profilarr" => {
            let mut summary = SyncSummary {
                kind: "profilarr".to_string(),
                ..Default::default()
            };
            let (cf_urls, all_profile_urls) = resolve_source_files(
                &client,
                repo_url,
                branch,
                "custom_formats",
                "profiles",
                &[".yml", ".yaml"],
            )
            .await?;

            let target_profile_urls: Vec<String> = if selected_set.is_empty() {
                all_profile_urls
            } else {
                all_profile_urls
                    .into_iter()
                    .filter(|u| selected_set.contains(u.as_str()))
                    .collect()
            };

            let mut parsed_profiles: Vec<(String, ProfilarrQualityProfile)> = Vec::new();
            let mut needed_cf_names: std::collections::BTreeSet<String> =
                std::collections::BTreeSet::new();
            for url in target_profile_urls {
                let text = fetch_text(&client, &url).await?;
                match serde_yaml::from_str::<ProfilarrQualityProfile>(&text) {
                    Ok(prof) => {
                        for cf in &prof.custom_formats {
                            needed_cf_names.insert(cf.name.to_ascii_lowercase());
                        }
                        parsed_profiles.push((url, prof));
                    }
                    Err(err) => summary
                        .warnings
                        .push(format!("Skipped invalid Profilarr profile {url}: {err}")),
                }
            }

            let mut name_to_cf_id: BTreeMap<String, String> = BTreeMap::new();
            for url in cf_urls {
                let text = fetch_text(&client, &url).await?;
                match serde_yaml::from_str::<ProfilarrCustomFormat>(&text) {
                    Ok(cf) => {
                        let lower = cf.name.to_ascii_lowercase();
                        if !selected_set.is_empty() && !needed_cf_names.contains(&lower) {
                            continue;
                        }
                        let slug = slug_from_url(&url, &cf.name);
                        let id = upsert_profilarr_cf(db, &cf, &format!("profilarr:{slug}")).await?;
                        name_to_cf_id.insert(lower, id);
                        summary.formats_synced += 1;
                    }
                    Err(err) => summary
                        .warnings
                        .push(format!("Skipped invalid Profilarr CF {url}: {err}")),
                }
            }

            for (url, prof) in parsed_profiles {
                let slug = slug_from_url(&url, &prof.name);
                upsert_profilarr_profile(
                    db,
                    &prof,
                    media_type,
                    &format!("profilarr:{slug}"),
                    &name_to_cf_id,
                )
                .await?;
                summary.profiles_synced += 1;
            }
            Ok(summary)
        }
        "trash" => {
            let mut summary = SyncSummary {
                kind: "trash".to_string(),
                ..Default::default()
            };
            let section = match media_type {
                "tv" | "anime" => "sonarr",
                _ => "radarr",
            };
            let (cf_urls, all_profile_urls) = resolve_source_files(
                &client,
                repo_url,
                branch,
                &format!("docs/json/{section}/cf"),
                &format!("docs/json/{section}/quality-profiles"),
                &[".json"],
            )
            .await?;

            let target_profile_urls: Vec<String> = if selected_set.is_empty() {
                all_profile_urls
            } else {
                all_profile_urls
                    .into_iter()
                    .filter(|u| selected_set.contains(u.as_str()))
                    .collect()
            };

            let mut parsed_profiles: Vec<TrashQualityProfile> = Vec::new();
            let mut needed_trash_ids: std::collections::BTreeSet<String> =
                std::collections::BTreeSet::new();
            let mut needed_cf_names: std::collections::BTreeSet<String> =
                std::collections::BTreeSet::new();

            for url in target_profile_urls {
                let text = fetch_text(&client, &url).await?;
                match serde_json::from_str::<TrashQualityProfile>(&text) {
                    Ok(prof) => {
                        for (cf_name, tid) in &prof.format_items {
                            needed_trash_ids.insert(tid.clone());
                            needed_cf_names.insert(cf_name.to_ascii_lowercase());
                        }
                        for cf_name in prof.format_scores.keys() {
                            needed_cf_names.insert(cf_name.to_ascii_lowercase());
                        }
                        parsed_profiles.push(prof);
                    }
                    Err(err) => summary
                        .warnings
                        .push(format!("Skipped invalid TRaSH profile {url}: {err}")),
                }
            }

            let mut trash_id_to_cf_id: BTreeMap<String, String> = BTreeMap::new();
            let mut name_to_cf_id: BTreeMap<String, String> = BTreeMap::new();
            for url in cf_urls {
                let text = fetch_text(&client, &url).await?;
                match serde_json::from_str::<TrashCustomFormat>(&text) {
                    Ok(cf) => {
                        let lower = cf.name.to_ascii_lowercase();
                        if !selected_set.is_empty()
                            && !needed_trash_ids.contains(&cf.trash_id)
                            && !needed_cf_names.contains(&lower)
                        {
                            continue;
                        }
                        let is_sonarr = section.eq_ignore_ascii_case("sonarr");
                        let id = upsert_trash_cf(db, &cf, is_sonarr).await?;
                        trash_id_to_cf_id.insert(cf.trash_id.clone(), id.clone());
                        name_to_cf_id.insert(lower, id);
                        summary.formats_synced += 1;
                    }
                    Err(err) => summary
                        .warnings
                        .push(format!("Skipped invalid TRaSH CF {url}: {err}")),
                }
            }

            for prof in parsed_profiles {
                upsert_trash_profile(db, &prof, media_type, &trash_id_to_cf_id, &name_to_cf_id)
                    .await?;
                summary.profiles_synced += 1;
            }
            Ok(summary)
        }
        other => bail!("Unsupported catalog kind '{other}'"),
    }
}

pub async fn run_sync_source(
    db: &DatabaseConnection,
    http: &HttpClientFactory,
    source: &profile_sync_sources::Model,
) -> Result<SyncSummary> {
    let client = http.default_client()?;
    let result = match source.kind.as_str() {
        "profilarr" => sync_profilarr_source(db, &client, source).await,
        "trash" => sync_trash_source(db, &client, source).await,
        other => bail!("Unsupported sync source kind '{other}'"),
    };

    let now = Utc::now().fixed_offset();
    let mut active: profile_sync_sources::ActiveModel = source.clone().into();
    active.last_synced_at = Set(Some(now));
    active.updated_at = Set(now);

    match &result {
        Ok(summary) => {
            active.last_status = Set(Some(format!(
                "Synced {} formats, {} profiles",
                summary.formats_synced, summary.profiles_synced
            )));
            active.last_error = Set(None);
        }
        Err(err) => {
            active.last_status = Set(Some("failed".to_string()));
            active.last_error = Set(Some(err.to_string()));
        }
    }
    let _ = active.update(db).await;

    result
}

/// Run all enabled `profile_sync_sources` (used by the scheduled `profile_sync` task).
pub async fn run_all_enabled_sync_sources(
    db: &DatabaseConnection,
    http: &HttpClientFactory,
) -> Result<String> {
    let sources = profile_sync_sources::Entity::find()
        .filter(profile_sync_sources::Column::Enabled.eq(true))
        .all(db)
        .await?;

    if sources.is_empty() {
        return Ok("No enabled profile sync sources configured".to_string());
    }

    let total = sources.len();
    let mut succeeded = 0usize;
    let mut failed = 0usize;
    let mut profiles_synced = 0usize;
    let mut formats_synced = 0usize;

    for source in &sources {
        match run_sync_source(db, http, source).await {
            Ok(summary) => {
                succeeded += 1;
                profiles_synced += summary.profiles_synced;
                formats_synced += summary.formats_synced;
            }
            Err(err) => {
                failed += 1;
                tracing::warn!(
                    source_id = %source.id,
                    source_name = %source.name,
                    error = %err,
                    "scheduled profile sync failed for source"
                );
            }
        }
    }

    if failed > 0 && succeeded == 0 {
        bail!("All {total} enabled profile sync source(s) failed");
    }

    Ok(format!(
        "Synced {succeeded}/{total} source(s): {profiles_synced} profile(s), {formats_synced} format(s){}",
        if failed > 0 {
            format!(" ({failed} failed)")
        } else {
            String::new()
        }
    ))
}

async fn sync_profilarr_source(
    db: &DatabaseConnection,
    client: &reqwest::Client,
    source: &profile_sync_sources::Model,
) -> Result<SyncSummary> {
    let mut summary = SyncSummary {
        kind: "profilarr".to_string(),
        ..Default::default()
    };

    let (cf_urls, profile_urls) = resolve_source_files(
        client,
        &source.repo_url,
        &source.branch,
        "custom_formats",
        "profiles",
        &[".yml", ".yaml"],
    )
    .await?;

    let mut name_to_cf_id: BTreeMap<String, String> = BTreeMap::new();

    for url in cf_urls {
        let text = fetch_text(client, &url).await?;
        match serde_yaml::from_str::<ProfilarrCustomFormat>(&text) {
            Ok(cf) => {
                let slug = slug_from_url(&url, &cf.name);
                let id = upsert_profilarr_cf(db, &cf, &format!("profilarr:{slug}")).await?;
                name_to_cf_id.insert(cf.name.to_ascii_lowercase(), id);
                summary.formats_synced += 1;
            }
            Err(err) => summary
                .warnings
                .push(format!("Skipped invalid Profilarr CF {url}: {err}")),
        }
    }

    for url in profile_urls {
        let text = fetch_text(client, &url).await?;
        match serde_yaml::from_str::<ProfilarrQualityProfile>(&text) {
            Ok(prof) => {
                let slug = slug_from_url(&url, &prof.name);
                upsert_profilarr_profile(
                    db,
                    &prof,
                    &source.media_type,
                    &format!("profilarr:{slug}"),
                    &name_to_cf_id,
                )
                .await?;
                summary.profiles_synced += 1;
            }
            Err(err) => summary
                .warnings
                .push(format!("Skipped invalid Profilarr profile {url}: {err}")),
        }
    }

    Ok(summary)
}

async fn sync_trash_source(
    db: &DatabaseConnection,
    client: &reqwest::Client,
    source: &profile_sync_sources::Model,
) -> Result<SyncSummary> {
    let mut summary = SyncSummary {
        kind: "trash".to_string(),
        ..Default::default()
    };

    let section = match source.media_type.as_str() {
        "tv" | "anime" => "sonarr",
        _ => "radarr",
    };

    let (cf_urls, profile_urls) = resolve_source_files(
        client,
        &source.repo_url,
        &source.branch,
        &format!("docs/json/{section}/cf"),
        &format!("docs/json/{section}/quality-profiles"),
        &[".json"],
    )
    .await?;

    let mut trash_id_to_cf_id: BTreeMap<String, String> = BTreeMap::new();
    let mut name_to_cf_id: BTreeMap<String, String> = BTreeMap::new();

    for url in cf_urls {
        let text = fetch_text(client, &url).await?;
        match serde_json::from_str::<TrashCustomFormat>(&text) {
            Ok(cf) => {
                let is_sonarr = section.eq_ignore_ascii_case("sonarr")
                    || source.media_type.eq_ignore_ascii_case("tv");
                let id = upsert_trash_cf(db, &cf, is_sonarr).await?;
                trash_id_to_cf_id.insert(cf.trash_id.clone(), id.clone());
                name_to_cf_id.insert(cf.name.to_ascii_lowercase(), id);
                summary.formats_synced += 1;
            }
            Err(err) => summary
                .warnings
                .push(format!("Skipped invalid TRaSH CF {url}: {err}")),
        }
    }

    for url in profile_urls {
        let text = fetch_text(client, &url).await?;
        match serde_json::from_str::<TrashQualityProfile>(&text) {
            Ok(prof) => {
                upsert_trash_profile(
                    db,
                    &prof,
                    &source.media_type,
                    &trash_id_to_cf_id,
                    &name_to_cf_id,
                )
                .await?;
                summary.profiles_synced += 1;
            }
            Err(err) => summary
                .warnings
                .push(format!("Skipped invalid TRaSH profile {url}: {err}")),
        }
    }

    Ok(summary)
}

/// Supports both GitHub repository URLs (via GitHub Contents API) and custom HTTP mirrors with `manifest.json`.
async fn resolve_source_files(
    client: &reqwest::Client,
    repo_url: &str,
    branch: &str,
    cf_dir: &str,
    profiles_dir: &str,
    extensions: &[&str],
) -> Result<(Vec<String>, Vec<String>)> {
    let base = repo_url.trim_end_matches('/');

    // GitHub repo URL -> use GitHub Contents API
    if let Some(gh_path) = base
        .strip_prefix("https://github.com/")
        .or_else(|| base.strip_prefix("http://github.com/"))
    {
        let parts: Vec<&str> = gh_path.trim_end_matches(".git").split('/').collect();
        if parts.len() >= 2 {
            let owner = parts[0];
            let repo = parts[1];
            let cf_urls = list_github_dir(client, owner, repo, cf_dir, branch, extensions).await?;
            let prof_urls =
                list_github_dir(client, owner, repo, profiles_dir, branch, extensions).await?;
            return Ok((cf_urls, prof_urls));
        }
    }

    // Custom mirror / test server: fetch `{base}/manifest.json`
    let manifest_url = format!("{base}/manifest.json");
    crate::http_client::reject_cloud_metadata_url(&manifest_url)?;
    let res = client
        .get(&manifest_url)
        .header("User-Agent", "Marquee/0.1")
        .send()
        .await
        .with_context(|| format!("Failed to fetch manifest from {manifest_url}"))?;

    if !res.status().is_success() {
        bail!("Manifest endpoint {manifest_url} returned HTTP {}", res.status());
    }

    let manifest: ManifestIndex = res.json().await.context("Invalid manifest.json payload")?;
    let resolve = |entries: Vec<String>| -> Vec<String> {
        entries
            .into_iter()
            .map(|p| {
                if p.starts_with("http://") || p.starts_with("https://") {
                    p
                } else {
                    format!("{base}/{}", p.trim_start_matches('/'))
                }
            })
            .collect()
    };

    Ok((resolve(manifest.custom_formats), resolve(manifest.profiles)))
}

async fn list_github_dir(
    client: &reqwest::Client,
    owner: &str,
    repo: &str,
    dir: &str,
    branch: &str,
    extensions: &[&str],
) -> Result<Vec<String>> {
    let valid_seg = |s: &str| {
        !s.is_empty()
            && s.chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'))
    };
    if !valid_seg(owner) || !valid_seg(repo) {
        bail!("Invalid GitHub owner or repository name");
    }
    let url = format!("https://api.github.com/repos/{owner}/{repo}/contents/{dir}");
    let res = client
        .get(&url)
        .query(&[("ref", branch)])
        .header("User-Agent", "Marquee/0.1")
        .header("Accept", "application/vnd.github+json")
        .send()
        .await
        .map_err(|e| e.without_url())
        .with_context(|| format!("GitHub API request failed for {owner}/{repo}/{dir}"))?;

    if res.status() == reqwest::StatusCode::NOT_FOUND {
        return Ok(Vec::new());
    }
    if !res.status().is_success() {
        bail!("GitHub API {url} returned HTTP {}", res.status());
    }

    let entries: Vec<GitHubContentEntry> = res.json().await.context("Invalid GitHub listing JSON")?;
    Ok(entries
        .into_iter()
        .filter(|e| {
            e.entry_type == "file"
                && extensions
                    .iter()
                    .any(|ext| e.name.to_ascii_lowercase().ends_with(ext))
        })
        .filter_map(|e| e.download_url)
        .collect())
}

async fn fetch_text(client: &reqwest::Client, url: &str) -> Result<String> {
    crate::http_client::reject_cloud_metadata_url(url)?;
    let res = client
        .get(url)
        .header("User-Agent", "Marquee/0.1")
        .send()
        .await
        .with_context(|| format!("Failed to fetch {url}"))?;
    if !res.status().is_success() {
        bail!("HTTP {} fetching {url}", res.status());
    }
    Ok(res.text().await?)
}

// ============================================================================
// Direct Paste / Import (Profilarr YAML or TRaSH JSON)
// ============================================================================

pub async fn import_raw_payload(
    db: &DatabaseConnection,
    kind: &str,
    media_type: &str,
    payload: &str,
) -> Result<SyncSummary> {
    let mut summary = SyncSummary {
        kind: kind.to_string(),
        ..Default::default()
    };

    let existing_cfs = custom_formats::Entity::find().all(db).await?;
    let mut name_to_cf_id: BTreeMap<String, String> = existing_cfs
        .iter()
        .map(|c| (c.name.to_ascii_lowercase(), c.id.clone()))
        .collect();
    let mut trash_to_cf_id: BTreeMap<String, String> = existing_cfs
        .iter()
        .filter_map(|c| {
            c.external_id
                .as_deref()
                .and_then(|e| e.strip_prefix("trash:"))
                .map(|tid| (tid.to_string(), c.id.clone()))
        })
        .collect();

    match kind {
        "profilarr" => {
            if let Ok(cf) = serde_yaml::from_str::<ProfilarrCustomFormat>(payload)
                && !cf.conditions.is_empty()
            {
                let slug = slugify(&cf.name);
                let id = upsert_profilarr_cf(db, &cf, &format!("profilarr:{slug}")).await?;
                name_to_cf_id.insert(cf.name.to_ascii_lowercase(), id);
                summary.formats_synced += 1;
                return Ok(summary);
            }
            if let Ok(prof) = serde_yaml::from_str::<ProfilarrQualityProfile>(payload) {
                let slug = slugify(&prof.name);
                upsert_profilarr_profile(
                    db,
                    &prof,
                    media_type,
                    &format!("profilarr:{slug}"),
                    &name_to_cf_id,
                )
                .await?;
                summary.profiles_synced += 1;
                return Ok(summary);
            }
            bail!("Could not parse payload as a Profilarr Custom Format or Quality Profile YAML");
        }
        "trash" => {
            if let Ok(cf) = serde_json::from_str::<TrashCustomFormat>(payload)
                && !cf.specifications.is_empty()
            {
                let is_sonarr = media_type.eq_ignore_ascii_case("tv");
                let id = upsert_trash_cf(db, &cf, is_sonarr).await?;
                trash_to_cf_id.insert(cf.trash_id.clone(), id.clone());
                name_to_cf_id.insert(cf.name.to_ascii_lowercase(), id);
                summary.formats_synced += 1;
                return Ok(summary);
            }
            if let Ok(prof) = serde_json::from_str::<TrashQualityProfile>(payload) {
                upsert_trash_profile(db, &prof, media_type, &trash_to_cf_id, &name_to_cf_id)
                    .await?;
                summary.profiles_synced += 1;
                return Ok(summary);
            }
            bail!("Could not parse payload as a TRaSH Guides Custom Format or Quality Profile JSON");
        }
        other => bail!("Unsupported import kind '{other}' (expected 'profilarr' or 'trash')"),
    }
}

// ============================================================================
// Upsert Helpers (Idempotent by external_id or name)
// ============================================================================

async fn upsert_profilarr_cf(
    db: &DatabaseConnection,
    cf: &ProfilarrCustomFormat,
    external_id: &str,
) -> Result<String> {
    let conditions: Vec<FormatCondition> = cf
        .conditions
        .iter()
        .filter_map(|c| {
            let pat = c.pattern.as_deref().or(c.regex.as_deref())?.trim();
            if pat.is_empty() {
                return None;
            }
            Some(FormatCondition {
                name: if c.name.trim().is_empty() {
                    c.cond_type.clone()
                } else {
                    c.name.clone()
                },
                condition_type: c.cond_type.clone(),
                pattern: pat.to_string(),
                negate: c.negate,
                required: c.required,
            })
        })
        .collect();

    upsert_custom_format_row(
        db,
        &cf.name,
        cf.description.clone(),
        cf.include_when_renaming,
        &conditions,
        "profilarr",
        external_id,
    )
    .await
}

async fn upsert_trash_cf(
    db: &DatabaseConnection,
    cf: &TrashCustomFormat,
    is_sonarr: bool,
) -> Result<String> {
    let conditions: Vec<FormatCondition> = cf
        .specifications
        .iter()
        .filter_map(|spec| {
            if spec.implementation.eq_ignore_ascii_case("SizeSpecification") {
                let min = spec.fields.get("min").and_then(|v| v.as_f64());
                let max = spec.fields.get("max").and_then(|v| v.as_f64());
                if min.is_some() || max.is_some() {
                    let min_v = min.unwrap_or(0.0);
                    let max_v = max.unwrap_or(0.0);
                    return Some(FormatCondition {
                        name: spec.name.clone(),
                        condition_type: "size".to_string(),
                        pattern: format!("{min_v}..{max_v}"),
                        negate: spec.negate,
                        required: spec.required,
                    });
                }
            }
            let val = spec.fields.get("value")?;
            let pattern = match val {
                serde_json::Value::String(s) => s.clone(),
                serde_json::Value::Number(n) => {
                    map_arr_numeric_field(&spec.implementation, n, is_sonarr)?
                }
                _ => return None,
            };
            Some(FormatCondition {
                name: spec.name.clone(),
                condition_type: map_trash_implementation(&spec.implementation).to_string(),
                pattern,
                negate: spec.negate,
                required: spec.required,
            })
        })
        .collect();

    upsert_custom_format_row(
        db,
        &cf.name,
        Some(format!("Synced from TRaSH Guides ({})", cf.trash_id)),
        cf.include_when_renaming,
        &conditions,
        "trash",
        &format!("trash:{}", cf.trash_id),
    )
    .await
}

pub(crate) async fn upsert_custom_format_row(
    db: &DatabaseConnection,
    name: &str,
    description: Option<String>,
    include_when_renaming: bool,
    conditions: &[FormatCondition],
    source: &str,
    external_id: &str,
) -> Result<String> {
    let now = Utc::now().fixed_offset();
    let cond_json = serde_json::to_string(conditions)?;

    let existing = custom_formats::Entity::find()
        .filter(custom_formats::Column::ExternalId.eq(external_id))
        .one(db)
        .await?;

    let existing = match existing {
        Some(m) => Some(m),
        None => {
            custom_formats::Entity::find()
                .filter(custom_formats::Column::Name.eq(name))
                .one(db)
                .await?
        }
    };

    if let Some(m) = existing {
        let id = m.id.clone();
        let mut active: custom_formats::ActiveModel = m.into();
        active.name = Set(name.to_string());
        active.description = Set(description);
        active.include_when_renaming = Set(include_when_renaming);
        active.conditions_json = Set(cond_json);
        active.source = Set(source.to_string());
        active.external_id = Set(Some(external_id.to_string()));
        active.updated_at = Set(now);
        active.update(db).await?;
        crate::library::lifecycle::invalidate_all_cutoff_met(db).await;
        return Ok(id);
    }

    let id = Uuid::new_v4().to_string();
    custom_formats::ActiveModel {
        id: Set(id.clone()),
        name: Set(name.to_string()),
        description: Set(description),
        include_when_renaming: Set(include_when_renaming),
        conditions_json: Set(cond_json),
        source: Set(source.to_string()),
        external_id: Set(Some(external_id.to_string())),
        created_at: Set(now),
        updated_at: Set(now),
    }
    .insert(db)
    .await?;
    crate::library::lifecycle::invalidate_all_cutoff_met(db).await;

    Ok(id)
}

async fn upsert_profilarr_profile(
    db: &DatabaseConnection,
    prof: &ProfilarrQualityProfile,
    media_type: &str,
    external_id: &str,
    name_to_cf_id: &BTreeMap<String, String>,
) -> Result<String> {
    let mut allowed_map: BTreeMap<String, QualityTierConfig> = BTreeMap::new();
    let mut group_to_best: BTreeMap<String, String> = BTreeMap::new();
    fn collect_profilarr_qualities(
        entries: &[ProfilarrQualityEntry],
        parent_allowed: bool,
        parent_group: Option<&str>,
        out: &mut BTreeMap<String, QualityTierConfig>,
        group_to_best: &mut BTreeMap<String, String>,
    ) {
        for q in entries {
            let effective_allowed = parent_allowed && q.allowed;
            if q.qualities.is_empty() {
                if let Some(canon) = normalize_external_quality(&q.name) {
                    if let Some(grp) = parent_group {
                        let key = grp.to_ascii_lowercase();
                        let new_rank = CANONICAL_QUALITIES
                            .iter()
                            .position(|c| c.eq_ignore_ascii_case(&canon))
                            .unwrap_or(usize::MAX);
                        let replace = group_to_best.get(&key).is_none_or(|prev| {
                            let prev_rank = CANONICAL_QUALITIES
                                .iter()
                                .position(|c| c.eq_ignore_ascii_case(prev))
                                .unwrap_or(usize::MAX);
                            new_rank < prev_rank
                        });
                        if replace {
                            group_to_best.insert(key, canon.clone());
                        }
                    }
                    out.insert(
                        canon.clone(),
                        QualityTierConfig {
                            name: canon,
                            allowed: effective_allowed,
                            min_mb_per_min: q.min_mb_per_min,
                            max_mb_per_min: q.max_mb_per_min,
                            group: parent_group.map(str::to_string),
                        },
                    );
                }
            } else {
                let grp_name = q.name.trim();
                let next_group = if grp_name.is_empty() {
                    parent_group
                } else {
                    Some(grp_name)
                };
                collect_profilarr_qualities(
                    &q.qualities,
                    effective_allowed,
                    next_group,
                    out,
                    group_to_best,
                );
            }
        }
    }
    collect_profilarr_qualities(
        &prof.qualities,
        true,
        None,
        &mut allowed_map,
        &mut group_to_best,
    );

    let tiers = build_canonical_tiers(&allowed_map);
    let cutoff = prof
        .cutoff_quality
        .as_deref()
        .and_then(|c| {
            normalize_external_quality(c)
                .or_else(|| group_to_best.get(&c.trim().to_ascii_lowercase()).cloned())
        })
        .or_else(|| tiers.iter().find(|t| t.allowed).map(|t| t.name.clone()))
        .unwrap_or_else(|| "Bluray-1080p".to_string());

    let mut scores = BTreeMap::new();
    for entry in &prof.custom_formats {
        if let Some(cf_id) = name_to_cf_id.get(&entry.name.to_ascii_lowercase()) {
            scores.insert(cf_id.clone(), entry.score);
        }
    }

    upsert_quality_profile_row(
        db,
        &prof.name,
        media_type,
        prof.upgrade_allowed,
        &cutoff,
        prof.min_format_score,
        prof.cutoff_format_score,
        prof.min_upgrade_increment,
        &tiers,
        &scores,
        "profilarr",
        external_id,
    )
    .await
}

async fn upsert_trash_profile(
    db: &DatabaseConnection,
    prof: &TrashQualityProfile,
    media_type: &str,
    trash_id_to_cf_id: &BTreeMap<String, String>,
    name_to_cf_id: &BTreeMap<String, String>,
) -> Result<String> {
    let mut allowed_map: BTreeMap<String, QualityTierConfig> = BTreeMap::new();
    let mut group_to_best: BTreeMap<String, String> = BTreeMap::new();
    for item in &prof.items {
        if item.items.is_empty() {
            if let Some(canon) = normalize_external_quality(&item.name) {
                allowed_map.insert(
                    canon.clone(),
                    QualityTierConfig {
                        name: canon,
                        allowed: item.allowed,
                        min_mb_per_min: None,
                        max_mb_per_min: None,
                        group: None,
                    },
                );
            }
        } else {
            let group_name = item.name.trim();
            let group_opt = (!group_name.is_empty()).then(|| group_name.to_string());
            let mut best_in_group: Option<(usize, String)> = None;
            for sub in &item.items {
                if let Some(canon) = normalize_external_quality(sub) {
                    let rank = CANONICAL_QUALITIES
                        .iter()
                        .position(|c| c.eq_ignore_ascii_case(&canon))
                        .unwrap_or(usize::MAX);
                    if best_in_group.as_ref().is_none_or(|(r, _)| rank < *r) {
                        best_in_group = Some((rank, canon.clone()));
                    }
                    allowed_map.insert(
                        canon.clone(),
                        QualityTierConfig {
                            name: canon,
                            allowed: item.allowed,
                            min_mb_per_min: None,
                            max_mb_per_min: None,
                            group: group_opt.clone(),
                        },
                    );
                }
            }
            if let (Some(g), Some((_, best))) = (group_opt, best_in_group) {
                group_to_best.insert(g.to_ascii_lowercase(), best);
            }
        }
    }

    let tiers = build_canonical_tiers(&allowed_map);
    let cutoff = prof
        .cutoff
        .as_deref()
        .and_then(|c| {
            normalize_external_quality(c)
                .or_else(|| group_to_best.get(&c.trim().to_ascii_lowercase()).cloned())
        })
        .or_else(|| tiers.iter().find(|t| t.allowed).map(|t| t.name.clone()))
        .unwrap_or_else(|| "Bluray-1080p".to_string());

    let mut scores = BTreeMap::new();
    for (cf_name, score) in &prof.format_scores {
        if let Some(tid) = prof.format_items.get(cf_name)
            && let Some(cf_id) = trash_id_to_cf_id.get(tid)
        {
            scores.insert(cf_id.clone(), *score);
            continue;
        }
        if let Some(cf_id) = name_to_cf_id.get(&cf_name.to_ascii_lowercase()) {
            scores.insert(cf_id.clone(), *score);
        }
    }

    upsert_quality_profile_row(
        db,
        &prof.name,
        media_type,
        prof.upgrade_allowed,
        &cutoff,
        prof.min_format_score,
        prof.cutoff_format_score,
        prof.min_upgrade_increment,
        &tiers,
        &scores,
        "trash",
        &format!("trash:{}", prof.trash_id),
    )
    .await
}

#[allow(clippy::too_many_arguments)]
pub(crate) async fn upsert_quality_profile_row(
    db: &DatabaseConnection,
    name: &str,
    media_type: &str,
    upgrade_allowed: bool,
    cutoff_quality: &str,
    min_format_score: i32,
    cutoff_format_score: i32,
    min_upgrade_increment: i32,
    tiers: &[QualityTierConfig],
    scores: &BTreeMap<String, i32>,
    source: &str,
    external_id: &str,
) -> Result<String> {
    let now = Utc::now().fixed_offset();
    let qualities_json = serde_json::to_string(tiers)?;
    let scores_json = serde_json::to_string(scores)?;

    let existing = quality_profiles::Entity::find()
        .filter(quality_profiles::Column::ExternalId.eq(external_id))
        .one(db)
        .await?;

    let existing = match existing {
        Some(m) => Some(m),
        None => {
            quality_profiles::Entity::find()
                .filter(quality_profiles::Column::Name.eq(name))
                .one(db)
                .await?
        }
    };

    if let Some(m) = existing {
        let id = m.id.clone();
        let mut active: quality_profiles::ActiveModel = m.into();
        active.name = Set(name.to_string());
        active.media_type = Set(media_type.to_string());
        active.upgrade_allowed = Set(upgrade_allowed);
        active.cutoff_quality = Set(cutoff_quality.to_string());
        active.min_format_score = Set(min_format_score);
        active.cutoff_format_score = Set(cutoff_format_score);
        active.min_upgrade_increment = Set(min_upgrade_increment.max(1));
        active.qualities_json = Set(qualities_json);
        active.format_scores_json = Set(scores_json);
        active.source = Set(source.to_string());
        active.external_id = Set(Some(external_id.to_string()));
        active.updated_at = Set(now);
        active.update(db).await?;
        crate::library::lifecycle::invalidate_cutoff_met_for_profile(db, &id).await;
        return Ok(id);
    }

    let id = Uuid::new_v4().to_string();
    quality_profiles::ActiveModel {
        id: Set(id.clone()),
        name: Set(name.to_string()),
        media_type: Set(media_type.to_string()),
        upgrade_allowed: Set(upgrade_allowed),
        cutoff_quality: Set(cutoff_quality.to_string()),
        min_format_score: Set(min_format_score),
        cutoff_format_score: Set(cutoff_format_score),
        min_upgrade_increment: Set(min_upgrade_increment.max(1)),
        qualities_json: Set(qualities_json),
        format_scores_json: Set(scores_json),
        source: Set(source.to_string()),
        external_id: Set(Some(external_id.to_string())),
        created_at: Set(now),
        updated_at: Set(now),
    }
    .insert(db)
    .await?;

    Ok(id)
}

pub(crate) fn build_canonical_tiers(map: &BTreeMap<String, QualityTierConfig>) -> Vec<QualityTierConfig> {
    CANONICAL_QUALITIES
        .iter()
        .map(|q| {
            map.get(*q).cloned().unwrap_or_else(|| QualityTierConfig {
                name: (*q).to_string(),
                allowed: false,
                min_mb_per_min: None,
                max_mb_per_min: None,
                group: None,
            })
        })
        .collect()
}

pub(crate) fn map_trash_implementation(impl_name: &str) -> &'static str {
    match impl_name {
        "ReleaseGroupSpecification" => "release_group",
        "ResolutionSpecification" => "resolution",
        "SourceSpecification" | "QualityModifierSpecification" => "source",
        "EditionSpecification" => "edition",
        "LanguageSpecification" => "language",
        "IndexerFlagSpecification" => "indexer_flag",
        "SizeSpecification" => "size",
        _ => "release_title",
    }
}

/// Maps Radarr or Sonarr v3 numeric specification field values to canonical regex patterns.
///
/// Radarr and Sonarr use **different** integer enums for `SourceSpecification`:
/// - Radarr: `1=CAM, 2=TELESYNC, 3=TELECINE, 4=WORKPRINT, 5=DVD, 6=TV/HDTV, 7=WEBDL, 8=WEBRIP, 9=BLURAY`
/// - Sonarr: `1=Television(HDTV), 2=TelevisionRaw, 3=Web(WEBDL), 4=WebRip, 5=DVD, 6=Bluray, 7=BlurayRaw(REMUX)`
pub(crate) fn map_arr_numeric_field(
    impl_name: &str,
    n: &serde_json::Number,
    is_sonarr: bool,
) -> Option<String> {
    let v = n.as_i64()?;
    match impl_name {
        "ResolutionSpecification" => Some(format!("{v}p")),
        "SourceSpecification" => {
            if is_sonarr {
                match v {
                    1 => Some("HDTV".to_string()),
                    2 => Some("Raw-?HD".to_string()),
                    3 => Some("WEB-?DL".to_string()),
                    4 => Some("WEBRip".to_string()),
                    5 => Some("DVD".to_string()),
                    6 => Some("BluRay".to_string()),
                    7 => Some("REMUX".to_string()),
                    _ => None,
                }
            } else {
                match v {
                    1 => Some("CAM".to_string()),
                    2 => Some("TELESYNC".to_string()),
                    3 => Some("TELECINE".to_string()),
                    4 => Some("WORKPRINT".to_string()),
                    5 => Some("DVD".to_string()),
                    6 => Some("HDTV".to_string()),
                    7 => Some("WEB-?DL".to_string()),
                    8 => Some("WEBRip".to_string()),
                    9 => Some("BluRay".to_string()),
                    _ => None,
                }
            }
        }
        "QualityModifierSpecification" => match v {
            1 => Some("REGIONAL".to_string()),
            2 => Some("SCREENER".to_string()),
            3 => Some("RAW-?HD".to_string()),
            4 => Some("BR-?DISK".to_string()),
            5 => Some("REMUX".to_string()),
            _ => None,
        },
        "LanguageSpecification" => match v {
            -2 => Some("Original".to_string()),
            -1 => Some("Any".to_string()),
            1 => Some("English".to_string()),
            2 => Some("French".to_string()),
            3 => Some("Spanish".to_string()),
            4 => Some("German".to_string()),
            5 => Some("Italian".to_string()),
            8 => Some("Japanese".to_string()),
            10 => Some("Chinese".to_string()),
            21 => Some("Korean".to_string()),
            _ => None,
        },
        "IndexerFlagSpecification" => match v {
            1 => Some("G_Freeleech".to_string()),
            2 => Some("G_Halfleech".to_string()),
            4 => Some("G_DoubleUpload".to_string()),
            8 => Some("PTP_Golden".to_string()),
            16 => Some("PTP_Approved".to_string()),
            32 => Some("G_Internal".to_string()),
            64 => Some("G_Scene".to_string()),
            128 => Some("G_Freeleech75".to_string()),
            256 => Some("G_Freeleech25".to_string()),
            512 => Some("G_Nuked".to_string()),
            _ => Some(v.to_string()),
        },
        _ => Some(v.to_string()),
    }
}

fn slug_from_url(url: &str, fallback_name: &str) -> String {
    url.rsplit('/')
        .next()
        .and_then(|f| f.split('.').next())
        .filter(|s| !s.is_empty())
        .map(slugify)
        .unwrap_or_else(|| slugify(fallback_name))
}

fn slugify(input: &str) -> String {
    input
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() {
                c.to_ascii_lowercase()
            } else {
                '-'
            }
        })
        .collect::<String>()
        .trim_matches('-')
        .to_string()
}

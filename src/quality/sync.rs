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

#[derive(Debug, Deserialize)]
struct ProfilarrQualityEntry {
    name: String,
    #[serde(default = "default_true")]
    allowed: bool,
    #[serde(default)]
    min_mb_per_min: Option<f64>,
    #[serde(default)]
    max_mb_per_min: Option<f64>,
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
                let id = upsert_trash_cf(db, &cf).await?;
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
    let url = format!("https://api.github.com/repos/{owner}/{repo}/contents/{dir}?ref={branch}");
    let res = client
        .get(&url)
        .header("User-Agent", "Marquee/0.1")
        .header("Accept", "application/vnd.github+json")
        .send()
        .await
        .with_context(|| format!("GitHub API request failed for {url}"))?;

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
                let id = upsert_trash_cf(db, &cf).await?;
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

async fn upsert_trash_cf(db: &DatabaseConnection, cf: &TrashCustomFormat) -> Result<String> {
    let conditions: Vec<FormatCondition> = cf
        .specifications
        .iter()
        .filter_map(|spec| {
            let val = spec.fields.get("value")?;
            let pattern = match val {
                serde_json::Value::String(s) => s.clone(),
                serde_json::Value::Number(n) => map_trash_numeric_field(&spec.implementation, n)?,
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

async fn upsert_custom_format_row(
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
    for q in &prof.qualities {
        if let Some(canon) = normalize_external_quality(&q.name) {
            allowed_map.insert(
                canon.clone(),
                QualityTierConfig {
                    name: canon,
                    allowed: q.allowed,
                    min_mb_per_min: q.min_mb_per_min,
                    max_mb_per_min: q.max_mb_per_min,
                },
            );
        }
    }

    let tiers = build_canonical_tiers(&allowed_map);
    let cutoff = prof
        .cutoff_quality
        .as_deref()
        .and_then(normalize_external_quality)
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
                    },
                );
            }
        } else {
            for sub in &item.items {
                if let Some(canon) = normalize_external_quality(sub) {
                    allowed_map.insert(
                        canon.clone(),
                        QualityTierConfig {
                            name: canon,
                            allowed: item.allowed,
                            min_mb_per_min: None,
                            max_mb_per_min: None,
                        },
                    );
                }
            }
        }
    }

    let tiers = build_canonical_tiers(&allowed_map);
    let cutoff = prof
        .cutoff
        .as_deref()
        .and_then(normalize_external_quality)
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
async fn upsert_quality_profile_row(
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
        active.min_upgrade_increment = Set(min_upgrade_increment);
        active.qualities_json = Set(qualities_json);
        active.format_scores_json = Set(scores_json);
        active.source = Set(source.to_string());
        active.external_id = Set(Some(external_id.to_string()));
        active.updated_at = Set(now);
        active.update(db).await?;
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
        min_upgrade_increment: Set(min_upgrade_increment),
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

fn build_canonical_tiers(map: &BTreeMap<String, QualityTierConfig>) -> Vec<QualityTierConfig> {
    CANONICAL_QUALITIES
        .iter()
        .map(|q| {
            map.get(*q).cloned().unwrap_or_else(|| QualityTierConfig {
                name: (*q).to_string(),
                allowed: false,
                min_mb_per_min: None,
                max_mb_per_min: None,
            })
        })
        .collect()
}

fn map_trash_implementation(impl_name: &str) -> &'static str {
    match impl_name {
        "ReleaseGroupSpecification" => "release_group",
        "ResolutionSpecification" => "resolution",
        "SourceSpecification" | "QualityModifierSpecification" => "source",
        "EditionSpecification" => "edition",
        _ => "release_title",
    }
}

fn map_trash_numeric_field(impl_name: &str, n: &serde_json::Number) -> Option<String> {
    let v = n.as_i64()?;
    match impl_name {
        "ResolutionSpecification" => Some(format!("{v}p")),
        "SourceSpecification" => match v {
            1 => Some("CAM".to_string()),
            2 => Some("TELESYNC".to_string()),
            5 => Some("HDTV".to_string()),
            6 => Some("WEBDL".to_string()),
            7 => Some("WEBRip".to_string()),
            8 | 9 => Some("BluRay".to_string()),
            _ => None,
        },
        "QualityModifierSpecification" => match v {
            5 => Some("REMUX".to_string()),
            _ => None,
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

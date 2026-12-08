use std::collections::{HashMap, HashSet};
use std::time::Duration;

use anyhow::{Context, Result, bail};
use chrono::{DateTime, TimeZone, Utc};
use sea_orm::{
    ActiveModelTrait, ColumnTrait, DatabaseConnection, EntityTrait, QueryFilter, QueryOrder, Set,
    sea_query::OnConflict,
};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::{
    crypto::SecretKey,
    db::{
        entities::{anime_id_mappings, episodes, media_items, seasons},
        settings_store::{get_setting, set_setting},
    },
    http_client::HttpClientFactory,
    library::tmdb::{self, load_api_key, load_base_url, load_preferences},
};

pub const SETTING_ANILIST_URL: &str = "metadata.anime.anilist_url";
pub const SETTING_FRIBB_URL: &str = "metadata.anime.fribb_url";
pub const SETTING_FRIBB_ETAG: &str = "metadata.anime.fribb_etag";
pub const SETTING_XEM_BASE_URL: &str = "metadata.anime.xem_base_url";

pub const DEFAULT_ANILIST_URL: &str = "https://graphql.anilist.co";
pub const DEFAULT_FRIBB_URL: &str =
    "https://raw.githubusercontent.com/Fribb/anime-lists/master/anime-list-full.json";
pub const DEFAULT_XEM_BASE_URL: &str = "https://thexem.info";

pub const ORDERING_TMDB_AIRED: &str = "tmdb_aired";
pub const ORDERING_TMDB_EPISODE_GROUP: &str = "tmdb_episode_group";
pub const ORDERING_ABSOLUTE: &str = "absolute";
pub const ORDERING_TVDB_AIRED: &str = "tvdb_aired";

pub fn normalize_episode_ordering(raw: &str) -> &'static str {
    match raw.trim().to_ascii_lowercase().as_str() {
        "tmdb_episode_group" | "episode_group" => ORDERING_TMDB_EPISODE_GROUP,
        "absolute" => ORDERING_ABSOLUTE,
        "tvdb_aired" | "tvdb" => ORDERING_TVDB_AIRED,
        _ => ORDERING_TMDB_AIRED,
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AniListRelation {
    pub relation_type: String,
    pub anilist_id: i32,
    pub title: String,
    pub format: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AniListNextAiring {
    pub episode: i32,
    pub airing_at: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AniListMediaInfo {
    pub anilist_id: i32,
    pub mal_id: Option<i32>,
    pub title_romaji: Option<String>,
    pub title_english: Option<String>,
    pub title_native: Option<String>,
    pub synonyms: Vec<String>,
    pub episodes: Option<i32>,
    pub format: Option<String>,
    pub status: Option<String>,
    pub next_airing: Option<AniListNextAiring>,
    pub relations: Vec<AniListRelation>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct XemEpisodeMapping {
    pub tvdb_season: i32,
    pub tvdb_episode: i32,
    pub tvdb_absolute: Option<i32>,
    pub scene_season: Option<i32>,
    pub scene_episode: Option<i32>,
    pub scene_absolute: Option<i32>,
}

#[derive(Debug, Clone, Serialize)]
pub struct AnimeMappingSyncSummary {
    pub source: String,
    pub skipped_not_modified: bool,
    pub total_parsed: usize,
    pub upserted: usize,
}

#[derive(Debug, Clone, Serialize)]
pub struct AnimeEnrichSummary {
    pub media_item_id: String,
    pub anilist_id: Option<i32>,
    pub anidb_id: Option<i32>,
    pub mal_id: Option<i32>,
    pub tvdb_id: Option<i32>,
    pub aliases_count: usize,
    pub xem_episodes_mapped: usize,
}

pub fn parse_aliases_json(raw: &str) -> Vec<String> {
    serde_json::from_str::<Vec<String>>(raw).unwrap_or_default()
}

pub fn collect_unique_aliases(info: &AniListMediaInfo, extra: &[String]) -> Vec<String> {
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    let mut push = |val: &str| {
        let trimmed = val.trim();
        if trimmed.is_empty() || trimmed.len() > 200 {
            return;
        }
        let key = trimmed.to_ascii_lowercase();
        if seen.insert(key) {
            out.push(trimmed.to_string());
        }
    };

    if let Some(t) = info.title_english.as_deref() {
        push(t);
    }
    if let Some(t) = info.title_romaji.as_deref() {
        push(t);
    }
    if let Some(t) = info.title_native.as_deref() {
        push(t);
    }
    for s in &info.synonyms {
        push(s);
    }
    for e in extra {
        push(e);
    }
    out
}

pub async fn load_anilist_url(db: &DatabaseConnection, secret_key: &SecretKey) -> Result<String> {
    Ok(get_setting(db, secret_key, SETTING_ANILIST_URL)
        .await?
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| DEFAULT_ANILIST_URL.to_string()))
}

pub async fn load_fribb_url(db: &DatabaseConnection, secret_key: &SecretKey) -> Result<String> {
    Ok(get_setting(db, secret_key, SETTING_FRIBB_URL)
        .await?
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| DEFAULT_FRIBB_URL.to_string()))
}

pub async fn load_xem_base_url(db: &DatabaseConnection, secret_key: &SecretKey) -> Result<String> {
    Ok(get_setting(db, secret_key, SETTING_XEM_BASE_URL)
        .await?
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| DEFAULT_XEM_BASE_URL.to_string()))
}

// ---------------------------------------------------------------------------
// AniList GraphQL Client (free, no API key required for read queries)
// ---------------------------------------------------------------------------

const ANILIST_BY_ID_QUERY: &str = r#"
query ($id: Int) {
  Media(id: $id, type: ANIME) {
    id
    idMal
    format
    status
    episodes
    title {
      romaji
      english
      native
    }
    synonyms
    nextAiringEpisode {
      episode
      airingAt
    }
    relations {
      edges {
        relationType
        node {
          id
          format
          title {
            romaji
            english
          }
        }
      }
    }
  }
}
"#;

const ANILIST_SEARCH_QUERY: &str = r#"
query ($search: String) {
  Page(page: 1, perPage: 5) {
    media(search: $search, type: ANIME, sort: POPULARITY_DESC) {
      id
      idMal
      format
      status
      episodes
      title {
        romaji
        english
        native
      }
      synonyms
      nextAiringEpisode {
        episode
        airingAt
      }
      relations {
        edges {
          relationType
          node {
            id
            format
            title {
              romaji
              english
            }
          }
        }
      }
    }
  }
}
"#;

#[derive(Deserialize)]
struct AniListSingleResponse {
    data: Option<AniListSingleData>,
}

#[derive(Deserialize)]
struct AniListSingleData {
    #[serde(rename = "Media")]
    media: Option<AniListMediaRaw>,
}

#[derive(Deserialize)]
struct AniListPageResponse {
    data: Option<AniListPageData>,
}

#[derive(Deserialize)]
struct AniListPageData {
    #[serde(rename = "Page")]
    page: Option<AniListPageInner>,
}

#[derive(Deserialize)]
struct AniListPageInner {
    #[serde(default)]
    media: Vec<AniListMediaRaw>,
}

#[derive(Deserialize)]
struct AniListMediaRaw {
    id: i32,
    #[serde(rename = "idMal")]
    id_mal: Option<i32>,
    format: Option<String>,
    status: Option<String>,
    episodes: Option<i32>,
    title: Option<AniListTitleRaw>,
    #[serde(default)]
    synonyms: Vec<String>,
    #[serde(rename = "nextAiringEpisode")]
    next_airing_episode: Option<AniListNextAiringRaw>,
    relations: Option<AniListRelationsRaw>,
}

#[derive(Deserialize)]
struct AniListTitleRaw {
    romaji: Option<String>,
    english: Option<String>,
    native: Option<String>,
}

#[derive(Deserialize)]
struct AniListNextAiringRaw {
    episode: i32,
    #[serde(rename = "airingAt")]
    airing_at: i64,
}

#[derive(Deserialize)]
struct AniListRelationsRaw {
    #[serde(default)]
    edges: Vec<AniListRelationEdgeRaw>,
}

#[derive(Deserialize)]
struct AniListRelationEdgeRaw {
    #[serde(rename = "relationType")]
    relation_type: Option<String>,
    node: Option<AniListRelationNodeRaw>,
}

#[derive(Deserialize)]
struct AniListRelationNodeRaw {
    id: i32,
    format: Option<String>,
    title: Option<AniListTitleRaw>,
}

impl From<AniListMediaRaw> for AniListMediaInfo {
    fn from(raw: AniListMediaRaw) -> Self {
        let (title_romaji, title_english, title_native) = match raw.title {
            Some(t) => (
                t.romaji.filter(|s| !s.trim().is_empty()),
                t.english.filter(|s| !s.trim().is_empty()),
                t.native.filter(|s| !s.trim().is_empty()),
            ),
            None => (None, None, None),
        };
        let relations = raw
            .relations
            .map(|r| {
                r.edges
                    .into_iter()
                    .filter_map(|e| {
                        let node = e.node?;
                        let title = node
                            .title
                            .and_then(|t| t.english.or(t.romaji))
                            .unwrap_or_default();
                        if title.is_empty() {
                            return None;
                        }
                        Some(AniListRelation {
                            relation_type: e.relation_type.unwrap_or_else(|| "OTHER".to_string()),
                            anilist_id: node.id,
                            title,
                            format: node.format,
                        })
                    })
                    .collect()
            })
            .unwrap_or_default();

        Self {
            anilist_id: raw.id,
            mal_id: raw.id_mal,
            title_romaji,
            title_english,
            title_native,
            synonyms: raw
                .synonyms
                .into_iter()
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
                .collect(),
            episodes: raw.episodes,
            format: raw.format,
            status: raw.status,
            next_airing: raw.next_airing_episode.map(|n| AniListNextAiring {
                episode: n.episode,
                airing_at: n.airing_at,
            }),
            relations,
        }
    }
}

pub async fn fetch_anilist_by_id(
    http: &HttpClientFactory,
    endpoint: &str,
    anilist_id: i32,
) -> Result<Option<AniListMediaInfo>> {
    crate::http_client::reject_cloud_metadata_url(endpoint)?;
    let client = http.default_client()?;
    let body = serde_json::json!({
        "query": ANILIST_BY_ID_QUERY,
        "variables": { "id": anilist_id },
    });
    let res = client
        .post(endpoint)
        .timeout(Duration::from_secs(10))
        .json(&body)
        .send()
        .await
        .map_err(|e| e.without_url())
        .context("AniList GraphQL request failed")?;
    if !res.status().is_success() {
        bail!("AniList returned HTTP {}", res.status());
    }
    let parsed: AniListSingleResponse = res
        .json()
        .await
        .map_err(|e| e.without_url())
        .context("Invalid AniList JSON")?;
    Ok(parsed
        .data
        .and_then(|d| d.media)
        .map(AniListMediaInfo::from))
}

pub async fn search_anilist_by_title(
    http: &HttpClientFactory,
    endpoint: &str,
    title: &str,
) -> Result<Vec<AniListMediaInfo>> {
    let trimmed = title.trim();
    if trimmed.is_empty() {
        return Ok(Vec::new());
    }
    crate::http_client::reject_cloud_metadata_url(endpoint)?;
    let client = http.default_client()?;
    let body = serde_json::json!({
        "query": ANILIST_SEARCH_QUERY,
        "variables": { "search": trimmed },
    });
    let res = client
        .post(endpoint)
        .timeout(Duration::from_secs(10))
        .json(&body)
        .send()
        .await
        .map_err(|e| e.without_url())
        .context("AniList GraphQL search failed")?;
    if !res.status().is_success() {
        bail!("AniList search returned HTTP {}", res.status());
    }
    let parsed: AniListPageResponse = res
        .json()
        .await
        .map_err(|e| e.without_url())
        .context("Invalid AniList search JSON")?;
    Ok(parsed
        .data
        .and_then(|d| d.page)
        .map(|p| p.media.into_iter().map(AniListMediaInfo::from).collect())
        .unwrap_or_default())
}

// ---------------------------------------------------------------------------
// Fribb anime-lists Static JSON Sync & Lookup
// ---------------------------------------------------------------------------

#[derive(Deserialize)]
#[serde(untagged)]
enum FribbTmdbId {
    Int(i32),
    Str(String),
    Obj {
        tv: Option<i32>,
        movie: Option<i32>,
    },
}

impl FribbTmdbId {
    fn as_id(&self) -> Option<i32> {
        match self {
            Self::Int(v) if *v > 0 => Some(*v),
            Self::Str(s) => s.trim().parse::<i32>().ok().filter(|&v| v > 0),
            Self::Obj { tv, movie } => tv.or(*movie).filter(|&v| v > 0),
            _ => None,
        }
    }
}

#[derive(Deserialize)]
struct FribbSeasonMap {
    tmdb: Option<i32>,
    tvdb: Option<i32>,
}

#[derive(Deserialize)]
struct FribbEntryRaw {
    #[serde(default)]
    anilist_id: Option<i32>,
    #[serde(default)]
    anidb_id: Option<i32>,
    #[serde(default)]
    mal_id: Option<i32>,
    #[serde(default)]
    themoviedb_id: Option<FribbTmdbId>,
    #[serde(default)]
    thetvdb_id: Option<i32>,
    #[serde(default)]
    imdb_id: Option<String>,
    #[serde(rename = "type", default)]
    entry_type: Option<String>,
    #[serde(default)]
    season: Option<FribbSeasonMap>,
}

fn normalize_fribb_type(raw: Option<&str>) -> String {
    match raw.unwrap_or("").trim().to_ascii_uppercase().as_str() {
        "MOVIE" => "movie".to_string(),
        "OVA" => "ova".to_string(),
        "ONA" => "ona".to_string(),
        "SPECIAL" => "special".to_string(),
        _ => "tv".to_string(),
    }
}

fn deterministic_mapping_id(e: &FribbEntryRaw, idx: usize) -> String {
    if let Some(al) = e.anilist_id {
        format!("fribb:al:{al}")
    } else if let Some(adb) = e.anidb_id {
        format!("fribb:adb:{adb}")
    } else if let Some(mal) = e.mal_id {
        format!("fribb:mal:{mal}")
    } else {
        format!("fribb:row:{idx}")
    }
}

/// Download and cache Fribb's `anime-list-full.json` mapping table into `anime_id_mappings`.
/// Uses HTTP `If-None-Match` ETag caching so unchanged daily syncs are essentially free.
pub async fn sync_fribb_mappings(
    db: &DatabaseConnection,
    secret_key: &SecretKey,
    http: &HttpClientFactory,
    force: bool,
) -> Result<AnimeMappingSyncSummary> {
    let url = load_fribb_url(db, secret_key).await?;
    crate::http_client::reject_cloud_metadata_url(&url)?;
    let prev_etag = if force {
        None
    } else {
        get_setting(db, secret_key, SETTING_FRIBB_ETAG).await?
    };

    let client = http.default_client()?;
    let mut req = client.get(&url).timeout(Duration::from_secs(20));
    if let Some(etag) = prev_etag.as_deref().filter(|s| !s.is_empty()) {
        req = req.header(reqwest::header::IF_NONE_MATCH, etag);
    }

    let res = req
        .send()
        .await
        .map_err(|e| e.without_url())
        .context("Failed to fetch Fribb anime-lists")?;
    if res.status() == reqwest::StatusCode::NOT_MODIFIED {
        return Ok(AnimeMappingSyncSummary {
            source: url,
            skipped_not_modified: true,
            total_parsed: 0,
            upserted: 0,
        });
    }
    if !res.status().is_success() {
        bail!("Fribb anime-lists returned HTTP {}", res.status());
    }

    let new_etag = res
        .headers()
        .get(reqwest::header::ETAG)
        .and_then(|v| v.to_str().ok())
        .map(str::to_string);

    let entries: Vec<FribbEntryRaw> = res
        .json()
        .await
        .context("Invalid Fribb anime-lists JSON")?;
    let total_parsed = entries.len();
    let now = Utc::now().fixed_offset();

    let mut seen_ids = HashSet::with_capacity(entries.len());
    let mut models: Vec<anime_id_mappings::ActiveModel> = Vec::with_capacity(entries.len());

    for (idx, e) in entries.into_iter().enumerate() {
        let tmdb_id = e.themoviedb_id.as_ref().and_then(FribbTmdbId::as_id);
        // Only store rows that have at least two identifiers so they can actually bridge IDs
        let id_count = [
            e.anilist_id.is_some(),
            e.anidb_id.is_some(),
            e.mal_id.is_some(),
            tmdb_id.is_some(),
            e.thetvdb_id.is_some(),
        ]
        .into_iter()
        .filter(|&b| b)
        .count();
        if id_count < 2 {
            continue;
        }

        let id = deterministic_mapping_id(&e, idx);
        if !seen_ids.insert(id.clone()) {
            continue;
        }

        let (season_tmdb, season_tvdb) = match e.season {
            Some(s) => (s.tmdb, s.tvdb),
            None => (None, None),
        };

        models.push(anime_id_mappings::ActiveModel {
            id: Set(id),
            anilist_id: Set(e.anilist_id),
            anidb_id: Set(e.anidb_id),
            mal_id: Set(e.mal_id),
            tmdb_id: Set(tmdb_id),
            tvdb_id: Set(e.thetvdb_id),
            imdb_id: Set(e.imdb_id.filter(|s| !s.trim().is_empty())),
            media_type: Set(normalize_fribb_type(e.entry_type.as_deref())),
            season_tmdb: Set(season_tmdb),
            season_tvdb: Set(season_tvdb),
            source: Set("fribb".to_string()),
            updated_at: Set(now),
        });
    }

    let upserted = models.len();
    // Chunked multi-row upsert (compatible with both SQLite and PostgreSQL)
    const CHUNK_SIZE: usize = 200;
    for chunk in models.chunks(CHUNK_SIZE) {
        anime_id_mappings::Entity::insert_many(chunk.to_vec())
            .on_conflict(
                OnConflict::column(anime_id_mappings::Column::Id)
                    .update_columns([
                        anime_id_mappings::Column::AnilistId,
                        anime_id_mappings::Column::AnidbId,
                        anime_id_mappings::Column::MalId,
                        anime_id_mappings::Column::TmdbId,
                        anime_id_mappings::Column::TvdbId,
                        anime_id_mappings::Column::ImdbId,
                        anime_id_mappings::Column::MediaType,
                        anime_id_mappings::Column::SeasonTmdb,
                        anime_id_mappings::Column::SeasonTvdb,
                        anime_id_mappings::Column::Source,
                        anime_id_mappings::Column::UpdatedAt,
                    ])
                    .to_owned(),
            )
            .exec(db)
            .await?;
    }

    if let Some(etag) = new_etag {
        let _ = set_setting(db, secret_key, SETTING_FRIBB_ETAG, &etag, false).await;
    }

    Ok(AnimeMappingSyncSummary {
        source: url,
        skipped_not_modified: false,
        total_parsed,
        upserted,
    })
}

pub async fn lookup_mappings_by_tmdb(
    db: &DatabaseConnection,
    tmdb_id: i32,
) -> Result<Vec<anime_id_mappings::Model>> {
    Ok(anime_id_mappings::Entity::find()
        .filter(anime_id_mappings::Column::TmdbId.eq(tmdb_id))
        .all(db)
        .await?)
}

pub async fn lookup_mappings_by_tvdb(
    db: &DatabaseConnection,
    tvdb_id: i32,
) -> Result<Vec<anime_id_mappings::Model>> {
    Ok(anime_id_mappings::Entity::find()
        .filter(anime_id_mappings::Column::TvdbId.eq(tvdb_id))
        .all(db)
        .await?)
}

pub async fn lookup_mapping_by_anilist(
    db: &DatabaseConnection,
    anilist_id: i32,
) -> Result<Option<anime_id_mappings::Model>> {
    Ok(anime_id_mappings::Entity::find()
        .filter(anime_id_mappings::Column::AnilistId.eq(anilist_id))
        .one(db)
        .await?)
}

// ---------------------------------------------------------------------------
// TheXEM Scene ↔ TVDB/Absolute Mapper
// ---------------------------------------------------------------------------

#[derive(Deserialize)]
struct XemResponse {
    result: Option<String>,
    #[serde(default)]
    data: Vec<XemDataRow>,
}

#[derive(Deserialize)]
struct XemDataRow {
    tvdb: Option<XemNumSet>,
    scene: Option<XemNumSet>,
}

#[derive(Deserialize)]
struct XemNumSet {
    season: Option<i32>,
    episode: Option<i32>,
    absolute: Option<i32>,
}

/// Fetch scene-to-TVDB episode mappings from TheXEM for a given TVDB series ID.
pub async fn fetch_xem_scene_mappings(
    http: &HttpClientFactory,
    base_url: &str,
    tvdb_id: i32,
) -> Result<Vec<XemEpisodeMapping>> {
    crate::http_client::reject_cloud_metadata_url(base_url)?;
    let client = http.default_client()?;
    let url = format!("{}/map/all", base_url.trim_end_matches('/'));
    let res = client
        .get(&url)
        .timeout(Duration::from_secs(10))
        .query(&[("id", tvdb_id.to_string()), ("origin", "tvdb".to_string())])
        .send()
        .await
        .map_err(|e| e.without_url())
        .context("TheXEM request failed")?;
    if !res.status().is_success() {
        return Ok(Vec::new());
    }
    let parsed: XemResponse = res
        .json()
        .await
        .map_err(|e| e.without_url())
        .context("Invalid TheXEM JSON")?;
    if parsed.result.as_deref() != Some("success") {
        return Ok(Vec::new());
    }

    let mut out = Vec::new();
    for row in parsed.data {
        let Some(tvdb) = row.tvdb else { continue };
        let (Some(s), Some(e)) = (tvdb.season, tvdb.episode) else {
            continue;
        };
        let scene = row.scene;
        out.push(XemEpisodeMapping {
            tvdb_season: s,
            tvdb_episode: e,
            tvdb_absolute: tvdb.absolute,
            scene_season: scene.as_ref().and_then(|x| x.season),
            scene_episode: scene.as_ref().and_then(|x| x.episode),
            scene_absolute: scene.as_ref().and_then(|x| x.absolute),
        });
    }
    Ok(out)
}

// ---------------------------------------------------------------------------
// High-Level Enrichment & Episode Group Application
// ---------------------------------------------------------------------------

/// Enrich a `media_items` record with AniList IDs/aliases, Fribb cross-IDs, and TheXEM
/// scene episode numbers. Safe to call repeatedly (idempotent).
pub async fn enrich_anime_media_item(
    db: &DatabaseConnection,
    secret_key: &SecretKey,
    http: &HttpClientFactory,
    media_item_id: &str,
) -> Result<AnimeEnrichSummary> {
    let Some(item) = media_items::Entity::find_by_id(media_item_id).one(db).await? else {
        bail!("Media item not found: {media_item_id}");
    };

    let mut anilist_id = item.anilist_id;
    let mut anidb_id = item.anidb_id;
    let mut mal_id = item.mal_id;
    let mut tvdb_id = item.tvdb_id;
    let mut existing_aliases = parse_aliases_json(&item.aliases_json);

    // 1. Resolve cross-database IDs from local Fribb mapping table
    let mut mappings = Vec::new();
    if let Some(tid) = item.tmdb_id {
        mappings.extend(lookup_mappings_by_tmdb(db, tid).await?);
    }
    if mappings.is_empty()
        && let Some(tvid) = tvdb_id
    {
        mappings.extend(lookup_mappings_by_tvdb(db, tvid).await?);
    }
    if let Some(first) = mappings.first() {
        anilist_id = anilist_id.or(first.anilist_id);
        anidb_id = anidb_id.or(first.anidb_id);
        mal_id = mal_id.or(first.mal_id);
        tvdb_id = tvdb_id.or(first.tvdb_id);
    }

    // 2. Fetch AniList metadata & aliases (for primary + any multi-cour AniList IDs mapped to this TMDB show)
    let anilist_url = load_anilist_url(db, secret_key).await?;
    let mut anilist_ids_to_fetch: Vec<i32> = mappings
        .iter()
        .filter_map(|m| m.anilist_id)
        .collect();
    if let Some(al) = anilist_id
        && !anilist_ids_to_fetch.contains(&al)
    {
        anilist_ids_to_fetch.insert(0, al);
    }

    let mut next_airing_ep: Option<(i32, DateTime<Utc>)> = None;

    if anilist_ids_to_fetch.is_empty() {
        // Fallback: search AniList by title
        if let Ok(results) = search_anilist_by_title(http, &anilist_url, &item.title).await
            && let Some(best) = results.into_iter().next()
        {
            anilist_id = Some(best.anilist_id);
            mal_id = mal_id.or(best.mal_id);
            if let Some(na) = &best.next_airing
                && let Some(dt) = Utc.timestamp_opt(na.airing_at, 0).single()
            {
                next_airing_ep = Some((na.episode, dt));
            }
            existing_aliases = collect_unique_aliases(&best, &existing_aliases);
        }
    } else {
        // Limit to at most 4 cour entries to keep API calls polite
        for al_id in anilist_ids_to_fetch.into_iter().take(4) {
            if let Ok(Some(info)) = fetch_anilist_by_id(http, &anilist_url, al_id).await {
                if anilist_id.is_none() {
                    anilist_id = Some(info.anilist_id);
                }
                if mal_id.is_none() {
                    mal_id = info.mal_id;
                }
                if next_airing_ep.is_none()
                    && let Some(na) = &info.next_airing
                    && let Some(dt) = Utc.timestamp_opt(na.airing_at, 0).single()
                {
                    next_airing_ep = Some((na.episode, dt));
                }
                existing_aliases = collect_unique_aliases(&info, &existing_aliases);
            }
        }
    }

    // Persist enriched fields on media_items
    let aliases_json = serde_json::to_string(&existing_aliases).unwrap_or_else(|_| "[]".to_string());
    let mut am: media_items::ActiveModel = item.into();
    am.anilist_id = Set(anilist_id);
    am.anidb_id = Set(anidb_id);
    am.mal_id = Set(mal_id);
    am.tvdb_id = Set(tvdb_id);
    am.aliases_json = Set(aliases_json);
    am.updated_at = Set(Utc::now().fixed_offset());
    am.update(db).await?;

    // 3. Apply TheXEM scene episode mappings (when TVDB ID is known) + AniList next airing timestamp
    let mut xem_episodes_mapped = 0usize;
    let xem_map: HashMap<(i32, i32), XemEpisodeMapping> = if let Some(tvid) = tvdb_id {
        let xem_url = load_xem_base_url(db, secret_key).await?;
        fetch_xem_scene_mappings(http, &xem_url, tvid)
            .await
            .unwrap_or_default()
            .into_iter()
            .map(|m| ((m.tvdb_season, m.tvdb_episode), m))
            .collect()
    } else {
        HashMap::new()
    };

    let eps = episodes::Entity::find()
        .filter(episodes::Column::MediaItemId.eq(media_item_id))
        .order_by_asc(episodes::Column::SeasonNumber)
        .order_by_asc(episodes::Column::EpisodeNumber)
        .all(db)
        .await?;

    let mut running_abs = 0i32;
    for ep in eps {
        if ep.season_number > 0 {
            running_abs += 1;
        }
        let target_abs = ep
            .absolute_number
            .or((ep.season_number > 0).then_some(running_abs));
        let xem = xem_map.get(&(ep.season_number, ep.episode_number));
        let mut changed = false;

        let new_abs = xem.and_then(|x| x.tvdb_absolute).or(target_abs);
        let new_scene_s = xem.and_then(|x| x.scene_season);
        let new_scene_e = xem.and_then(|x| x.scene_episode);
        let new_scene_abs = xem.and_then(|x| x.scene_absolute);

        let mut ep_am: episodes::ActiveModel = ep.clone().into();
        if new_abs != ep.absolute_number {
            ep_am.absolute_number = Set(new_abs);
            changed = true;
        }
        if let Some(x) = xem {
            if new_scene_s != ep.scene_season_number
                || new_scene_e != ep.scene_episode_number
                || new_scene_abs != ep.scene_absolute_number
            {
                ep_am.scene_season_number = Set(x.scene_season);
                ep_am.scene_episode_number = Set(x.scene_episode);
                ep_am.scene_absolute_number = Set(x.scene_absolute);
                changed = true;
                xem_episodes_mapped += 1;
            }
        }
        if ep.air_timestamp.is_none()
            && let Some((na_ep, na_dt)) = next_airing_ep
            && (new_abs == Some(na_ep) || (ep.season_number == 1 && ep.episode_number == na_ep))
        {
            ep_am.air_timestamp = Set(Some(na_dt.fixed_offset()));
            changed = true;
        }

        if changed {
            ep_am.update(db).await?;
        }
    }

    Ok(AnimeEnrichSummary {
        media_item_id: media_item_id.to_string(),
        anilist_id,
        anidb_id,
        mal_id,
        tvdb_id,
        aliases_count: existing_aliases.len(),
        xem_episodes_mapped,
    })
}

/// Apply a TMDB Episode Group (e.g., Absolute, DVD, Story Arc) to a series, updating
/// `media_items.episode_ordering` and upserting seasons & episodes in that group's layout.
pub async fn apply_tmdb_episode_group(
    db: &DatabaseConnection,
    secret_key: &SecretKey,
    http: &HttpClientFactory,
    media_item_id: &str,
    group_id: &str,
) -> Result<tmdb::TmdbEpisodeGroupDetails> {
    let Some(item) = media_items::Entity::find_by_id(media_item_id).one(db).await? else {
        bail!("Media item not found: {media_item_id}");
    };
    let base_url = load_base_url(db, secret_key).await;
    let Some(api_key) = load_api_key(db, secret_key).await? else {
        bail!("TMDB API key is not configured");
    };
    let prefs = load_preferences(db, secret_key).await?;
    let details =
        tmdb::tv_episode_group_details(http, &base_url, &api_key, group_id, &prefs).await?;

    let mut am: media_items::ActiveModel = item.into();
    am.episode_ordering = Set(ORDERING_TMDB_EPISODE_GROUP.to_string());
    am.tmdb_episode_group_id = Set(Some(details.id.clone()));
    am.updated_at = Set(Utc::now().fixed_offset());
    am.update(db).await?;

    let mut running_abs = 0i32;
    for group in &details.groups {
        let season_num = group.order;
        let existing_season = seasons::Entity::find()
            .filter(seasons::Column::MediaItemId.eq(media_item_id))
            .filter(seasons::Column::SeasonNumber.eq(season_num))
            .one(db)
            .await?;

        let season_id = if let Some(s) = existing_season {
            let sid = s.id.clone();
            let mut sam: seasons::ActiveModel = s.into();
            sam.name = Set(Some(group.name.clone()));
            sam.update(db).await?;
            sid
        } else {
            let sid = Uuid::new_v4().to_string();
            seasons::ActiveModel {
                id: Set(sid.clone()),
                media_item_id: Set(media_item_id.to_string()),
                season_number: Set(season_num),
                name: Set(Some(group.name.clone())),
                overview: Set(None),
                poster_url: Set(None),
                air_date: Set(group.episodes.first().and_then(|e| e.air_date.clone())),
            }
            .insert(db)
            .await?;
            sid
        };

        for ep in &group.episodes {
            if season_num > 0 {
                running_abs += 1;
            }
            let abs_num = if season_num > 0 {
                Some(running_abs)
            } else {
                None
            };
            let existing_ep = episodes::Entity::find()
                .filter(episodes::Column::MediaItemId.eq(media_item_id))
                .filter(episodes::Column::SeasonNumber.eq(season_num))
                .filter(episodes::Column::EpisodeNumber.eq(ep.episode_number))
                .one(db)
                .await?;

            if let Some(e) = existing_ep {
                let mut eam: episodes::ActiveModel = e.into();
                eam.season_id = Set(season_id.clone());
                eam.absolute_number = Set(abs_num);
                eam.title = Set(ep.title.clone());
                eam.overview = Set(ep.overview.clone());
                eam.air_date = Set(ep.air_date.clone());
                eam.runtime_mins = Set(ep.runtime_mins);
                eam.update(db).await?;
            } else {
                episodes::ActiveModel {
                    id: Set(Uuid::new_v4().to_string()),
                    media_item_id: Set(media_item_id.to_string()),
                    season_id: Set(season_id.clone()),
                    season_number: Set(season_num),
                    episode_number: Set(ep.episode_number),
                    absolute_number: Set(abs_num),
                    scene_season_number: Set(None),
                    scene_episode_number: Set(None),
                    scene_absolute_number: Set(None),
                    title: Set(ep.title.clone()),
                    overview: Set(ep.overview.clone()),
                    air_date: Set(ep.air_date.clone()),
                    air_timestamp: Set(None),
                    runtime_mins: Set(ep.runtime_mins),
                }
                .insert(db)
                .await?;
            }
        }
    }

    Ok(details)
}

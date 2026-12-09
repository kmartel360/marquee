use std::collections::{HashMap, HashSet};
use std::sync::{Arc, OnceLock};
use std::time::Duration;

use axum::{
    Json, Router,
    extract::{Query, State},
    routing::get,
};
use sea_orm::{ColumnTrait, EntityTrait, QueryFilter, QueryOrder, QuerySelect};
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

use crate::{
    auth::extractor::AuthUser,
    db::entities::{media_files, media_items, media_servers, version_targets},
    error::{AppError, ErrorEnvelope},
    library::tmdb::{self, TmdbDiscoverEntry, TmdbPreferences},
    routes::AppState,
};

static DISCOVER_CACHE: OnceLock<moka::future::Cache<String, Vec<TmdbDiscoverEntry>>> =
    OnceLock::new();

static DISCOVER_RESPONSE_CACHE: OnceLock<
    moka::future::Cache<String, Arc<DiscoverShelvesResponse>>,
> = OnceLock::new();

fn discover_response_cache() -> &'static moka::future::Cache<String, Arc<DiscoverShelvesResponse>> {
    DISCOVER_RESPONSE_CACHE.get_or_init(|| {
        moka::future::Cache::builder()
            .max_capacity(32)
            .time_to_live(Duration::from_secs(60))
            .build()
    })
}

pub fn invalidate_discover_cache() {
    if let Some(cache) = DISCOVER_RESPONSE_CACHE.get() {
        cache.invalidate_all();
    }
}

fn discover_cache() -> &'static moka::future::Cache<String, Vec<TmdbDiscoverEntry>> {
    DISCOVER_CACHE.get_or_init(|| {
        moka::future::Cache::builder()
            .max_capacity(256)
            .time_to_live(Duration::from_secs(1800))
            .build()
    })
}

pub fn router() -> Router<Arc<AppState>> {
    Router::new().route("/shelves", get(get_discover_shelves))
}

#[derive(Debug, Deserialize)]
pub struct DiscoverShelvesQuery {
    /// Comma-separated shelf keys: `foryou,digital,theaters,physical,upcoming,tv,trending`
    pub shelves: Option<String>,
    pub limit: Option<usize>,
}

#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct DiscoverItemView {
    pub tmdb_id: i32,
    pub media_type: String,
    pub title: String,
    pub year: Option<i32>,
    pub release_date: Option<String>,
    pub overview: Option<String>,
    pub poster_url: Option<String>,
    pub backdrop_url: Option<String>,
    pub vote_average: Option<f64>,
    pub in_library: bool,
    pub media_item_id: Option<String>,
    pub has_file: bool,
    pub reason: Option<String>,
}

#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct DiscoverShelfView {
    pub key: String,
    pub items: Vec<DiscoverItemView>,
}

#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct DiscoverShelvesResponse {
    pub tmdb_configured: bool,
    pub plex_synced: bool,
    pub shelves: Vec<DiscoverShelfView>,
}

#[derive(Debug, Clone)]
struct LibraryLookupEntry {
    media_item_id: String,
    has_file: bool,
}

#[derive(Debug, Clone)]
struct SeedItem {
    tmdb_id: i32,
    media_type: String,
    title: String,
    from_plex: bool,
}

#[utoipa::path(
    get,
    path = "/api/v1/discover/shelves",
    tag = "Library",
    params(
        ("shelves" = Option<String>, Query, description = "Comma-separated shelf keys (foryou,digital,theaters,physical,upcoming,tv,trending)"),
        ("limit" = Option<usize>, Query, description = "Max items per shelf (default 14, max 20)")
    ),
    security(("BearerAuth" = []), ("ApiKeyAuth" = [])),
    responses(
        (status = 200, description = "Curated and personalized discovery shelves", body = DiscoverShelvesResponse),
        (status = 403, description = "Forbidden", body = ErrorEnvelope)
    )
)]
pub async fn get_discover_shelves(
    State(state): State<Arc<AppState>>,
    auth: AuthUser,
    Query(query): Query<DiscoverShelvesQuery>,
) -> Result<Json<Arc<DiscoverShelvesResponse>>, AppError> {
    auth.require_permission("library.view")?;

    let limit = query.limit.unwrap_or(14).clamp(1, 20);
    let db_scope = state
        .config
        .database_url
        .as_deref()
        .map(str::to_string)
        .unwrap_or_else(|| state.config.config_dir.display().to_string());
    let response_cache_key = format!(
        "{}|{}|{}",
        db_scope,
        query.shelves.as_deref().unwrap_or(""),
        limit
    );
    if let Some(cached) = discover_response_cache().get(&response_cache_key).await {
        return Ok(Json(cached));
    }

    let Some(api_key) = tmdb::load_api_key(&state.db, &state.secret_key)
        .await
        .map_err(AppError::Internal)?
    else {
        return Ok(Json(Arc::new(DiscoverShelvesResponse {
            tmdb_configured: false,
            plex_synced: false,
            shelves: Vec::new(),
        })));
    };

    let tmdb_base = tmdb::load_base_url(&state.db, &state.secret_key).await;
    let prefs = tmdb::load_preferences(&state.db, &state.secret_key)
        .await
        .unwrap_or_default();

    let requested: Vec<String> = query
        .shelves
        .as_deref()
        .map(|s| {
            s.split(',')
                .map(|k| k.trim().to_ascii_lowercase())
                .filter(|k| !k.is_empty())
                .collect()
        })
        .filter(|v: &Vec<String>| !v.is_empty())
        .unwrap_or_else(|| {
            vec![
                "foryou".to_string(),
                "digital".to_string(),
                "theaters".to_string(),
                "physical".to_string(),
                "upcoming".to_string(),
                "tv".to_string(),
            ]
        });

    // Build local library lookup keyed by (media_type_bucket, tmdb_id)
    let all_items = media_items::Entity::find()
        .order_by_desc(media_items::Column::CreatedAt)
        .all(&state.db)
        .await
        .map_err(|e| AppError::Internal(e.into()))?;
    let all_vts: Vec<(String, String)> = version_targets::Entity::find()
        .select_only()
        .column(version_targets::Column::Id)
        .column(version_targets::Column::MediaItemId)
        .into_tuple()
        .all(&state.db)
        .await
        .map_err(|e| AppError::Internal(e.into()))?;
    let all_file_vt_ids: Vec<String> = media_files::Entity::find()
        .select_only()
        .column(media_files::Column::VersionTargetId)
        .into_tuple()
        .all(&state.db)
        .await
        .map_err(|e| AppError::Internal(e.into()))?;

    let vt_to_item: HashMap<&str, &str> = all_vts
        .iter()
        .map(|(id, item_id)| (id.as_str(), item_id.as_str()))
        .collect();
    let mut items_with_files: HashSet<&str> = HashSet::new();
    for vt_id in &all_file_vt_ids {
        if let Some(&item_id) = vt_to_item.get(vt_id.as_str()) {
            items_with_files.insert(item_id);
        }
    }

    let mut lib_lookup: HashMap<(&'static str, i32), LibraryLookupEntry> = HashMap::new();
    for item in &all_items {
        if let Some(tid) = item.tmdb_id {
            let bucket = if item.media_type.eq_ignore_ascii_case("movies") {
                "movies"
            } else {
                "tv"
            };
            lib_lookup.insert(
                (bucket, tid),
                LibraryLookupEntry {
                    media_item_id: item.id.clone(),
                    has_file: items_with_files.contains(item.id.as_str()),
                },
            );
        }
    }

    let mut plex_synced = false;
    let mut shelves = Vec::with_capacity(requested.len());

    for key in requested {
        if key == "foryou" {
            let (rec_items, used_plex) = build_for_you_shelf(
                &state,
                &tmdb_base,
                &api_key,
                &prefs,
                &all_items,
                &lib_lookup,
                limit,
            )
            .await;
            if used_plex {
                plex_synced = true;
            }
            shelves.push(DiscoverShelfView {
                key,
                items: rec_items,
            });
            continue;
        }

        let entries = get_cached_shelf(&state, &tmdb_base, &api_key, &key, &prefs).await;
        let items: Vec<DiscoverItemView> = entries
            .into_iter()
            .take(limit)
            .map(|e| annotate_discover_entry(e, &lib_lookup, None))
            .collect();
        shelves.push(DiscoverShelfView { key, items });
    }

    let shared = Arc::new(DiscoverShelvesResponse {
        tmdb_configured: true,
        plex_synced,
        shelves,
    });
    discover_response_cache()
        .insert(response_cache_key, Arc::clone(&shared))
        .await;
    Ok(Json(shared))
}

fn annotate_discover_entry(
    e: TmdbDiscoverEntry,
    lib_lookup: &HashMap<(&'static str, i32), LibraryLookupEntry>,
    reason: Option<String>,
) -> DiscoverItemView {
    let bucket = if e.media_type.eq_ignore_ascii_case("movies") {
        "movies"
    } else {
        "tv"
    };
    let existing = lib_lookup.get(&(bucket, e.tmdb_id));
    DiscoverItemView {
        tmdb_id: e.tmdb_id,
        media_type: e.media_type,
        title: e.title,
        year: e.year,
        release_date: e.release_date,
        overview: e.overview,
        poster_url: e.poster_url,
        backdrop_url: e.backdrop_url,
        vote_average: e.vote_average,
        in_library: existing.is_some(),
        media_item_id: existing.map(|x| x.media_item_id.clone()),
        has_file: existing.is_some_and(|x| x.has_file),
        reason,
    }
}

async fn get_cached_shelf(
    state: &AppState,
    base_url: &str,
    api_key: &str,
    shelf: &str,
    prefs: &TmdbPreferences,
) -> Vec<TmdbDiscoverEntry> {
    let cache_key = format!("shelf:{shelf}:{}:{}", prefs.language, prefs.region);
    if let Some(hit) = discover_cache().get(&cache_key).await {
        return hit;
    }
    match tmdb::fetch_discover_shelf(&state.http_client, base_url, api_key, shelf, 1, prefs).await {
        Ok(entries) => {
            discover_cache().insert(cache_key, entries.clone()).await;
            entries
        }
        Err(err) => {
            tracing::warn!(shelf = %shelf, error = %err, "failed to fetch TMDB discover shelf");
            Vec::new()
        }
    }
}

async fn get_cached_recommendations(
    state: &AppState,
    base_url: &str,
    api_key: &str,
    media_type: &str,
    tmdb_id: i32,
    prefs: &TmdbPreferences,
) -> Vec<TmdbDiscoverEntry> {
    let cache_key = format!("rec:{media_type}:{tmdb_id}:{}", prefs.language);
    if let Some(hit) = discover_cache().get(&cache_key).await {
        return hit;
    }
    match tmdb::fetch_recommendations(
        &state.http_client,
        base_url,
        api_key,
        media_type,
        tmdb_id,
        prefs,
    )
    .await
    {
        Ok(entries) => {
            discover_cache().insert(cache_key, entries.clone()).await;
            entries
        }
        Err(err) => {
            tracing::debug!(tmdb_id, error = %err, "failed to fetch TMDB recommendations");
            Vec::new()
        }
    }
}

async fn build_for_you_shelf(
    state: &AppState,
    tmdb_base: &str,
    api_key: &str,
    prefs: &TmdbPreferences,
    all_items: &[media_items::Model],
    lib_lookup: &HashMap<(&'static str, i32), LibraryLookupEntry>,
    limit: usize,
) -> (Vec<DiscoverItemView>, bool) {
    let mut seeds = load_plex_watched_seeds(state, all_items).await;
    let used_plex = !seeds.is_empty();

    // Supplement or fall back to recently added matched items in Marquee
    let mut seen_seeds: HashSet<(String, i32)> = seeds
        .iter()
        .map(|s| (s.media_type.clone(), s.tmdb_id))
        .collect();
    for item in all_items {
        if seeds.len() >= 5 {
            break;
        }
        if let Some(tid) = item.tmdb_id {
            let mt = if item.media_type.eq_ignore_ascii_case("movies") {
                "movies".to_string()
            } else {
                "tv".to_string()
            };
            if seen_seeds.insert((mt.clone(), tid)) {
                seeds.push(SeedItem {
                    tmdb_id: tid,
                    media_type: mt,
                    title: item.title.clone(),
                    from_plex: false,
                });
            }
        }
    }

    if seeds.is_empty() {
        // Fresh library with nothing indexed yet: fall back to trending
        let trending = get_cached_shelf(state, tmdb_base, api_key, "trending", prefs).await;
        let out = trending
            .into_iter()
            .take(limit)
            .map(|e| annotate_discover_entry(e, lib_lookup, Some("Trending this week".to_string())))
            .collect();
        return (out, false);
    }

    // Score candidates across seeds by overlap + TMDB rating
    struct CandidateScore {
        entry: TmdbDiscoverEntry,
        score: f64,
        reason: String,
    }
    let mut scored: HashMap<(String, i32), CandidateScore> = HashMap::new();

    for seed in seeds.into_iter().take(5) {
        let recs = get_cached_recommendations(
            state,
            tmdb_base,
            api_key,
            &seed.media_type,
            seed.tmdb_id,
            prefs,
        )
        .await;
        let reason_prefix = if seed.from_plex {
            format!("Watched {}", seed.title)
        } else {
            format!("Similar to {}", seed.title)
        };
        let seed_weight = if seed.from_plex { 3.0 } else { 1.5 };

        for entry in recs.into_iter().take(12) {
            let bucket = if entry.media_type.eq_ignore_ascii_case("movies") {
                "movies"
            } else {
                "tv"
            };
            // Skip titles already on disk so recommendations feel fresh
            if lib_lookup.get(&(bucket, entry.tmdb_id)).is_some_and(|x| x.has_file) {
                continue;
            }
            let rating_bonus = entry.vote_average.unwrap_or(6.0) * 0.4;
            let key = (bucket.to_string(), entry.tmdb_id);
            scored
                .entry(key)
                .and_modify(|c| {
                    c.score += seed_weight + 2.5;
                })
                .or_insert_with(|| CandidateScore {
                    entry,
                    score: seed_weight + rating_bonus,
                    reason: reason_prefix.clone(),
                });
        }
    }

    let mut ranked: Vec<CandidateScore> = scored.into_values().collect();
    ranked.sort_by(|a, b| {
        b.score
            .partial_cmp(&a.score)
            .unwrap_or(std::cmp::Ordering::Equal)
    });

    let items: Vec<DiscoverItemView> = ranked
        .into_iter()
        .take(limit)
        .map(|c| annotate_discover_entry(c.entry, lib_lookup, Some(c.reason)))
        .collect();

    (items, used_plex)
}

#[derive(Debug, Deserialize)]
struct PlexHistoryEnvelope {
    #[serde(rename = "MediaContainer")]
    media_container: Option<PlexHistoryContainer>,
}

#[derive(Debug, Deserialize)]
struct PlexHistoryContainer {
    #[serde(rename = "Metadata", default)]
    metadata: Vec<PlexHistoryEntry>,
}

#[derive(Debug, Deserialize)]
struct PlexHistoryEntry {
    title: Option<String>,
    #[serde(rename = "grandparentTitle")]
    grandparent_title: Option<String>,
    #[serde(rename = "type")]
    item_type: Option<String>,
}

async fn load_plex_watched_seeds(
    state: &AppState,
    all_items: &[media_items::Model],
) -> Vec<SeedItem> {
    let plex_servers = media_servers::Entity::find()
        .filter(media_servers::Column::Enabled.eq(true))
        .filter(media_servers::Column::ServerType.eq("plex"))
        .limit(1)
        .all(&state.db)
        .await
        .unwrap_or_default();

    let Some(server) = plex_servers.into_iter().next() else {
        return Vec::new();
    };
    let Some(token_enc) = server.api_token_enc.as_deref() else {
        return Vec::new();
    };
    let Ok(token) = state.secret_key.decrypt(token_enc) else {
        return Vec::new();
    };
    let Ok(client) = state.http_client.build(server.allow_insecure_tls, None) else {
        return Vec::new();
    };

    let url = format!(
        "{}/status/sessions/history/all?sort=viewedAt:desc&X-Plex-Container-Start=0&X-Plex-Container-Size=25",
        server.base_url.trim_end_matches('/')
    );
    let Ok(res) = client
        .get(&url)
        .header("X-Plex-Token", token)
        .header("Accept", "application/json")
        .timeout(Duration::from_secs(4))
        .send()
        .await
    else {
        return Vec::new();
    };
    if !res.status().is_success() {
        return Vec::new();
    }
    let Ok(env) = res.json::<PlexHistoryEnvelope>().await else {
        return Vec::new();
    };
    let entries = env
        .media_container
        .map(|c| c.metadata)
        .unwrap_or_default();
    if entries.is_empty() {
        return Vec::new();
    }

    // Index local matched items by normalized title
    let mut by_norm: HashMap<(String, String), &media_items::Model> = HashMap::new();
    for item in all_items {
        if item.tmdb_id.is_some() {
            let bucket = if item.media_type.eq_ignore_ascii_case("movies") {
                "movies".to_string()
            } else {
                "tv".to_string()
            };
            by_norm.insert((bucket, item.title.to_ascii_lowercase()), item);
        }
    }

    let mut out = Vec::new();
    let mut seen: HashSet<(String, i32)> = HashSet::new();
    for entry in entries {
        if out.len() >= 5 {
            break;
        }
        let kind = entry.item_type.as_deref().unwrap_or("");
        let (bucket, raw_title) = if kind == "movie" {
            ("movies", entry.title.as_deref())
        } else if kind == "episode" {
            ("tv", entry.grandparent_title.as_deref())
        } else {
            continue;
        };
        let Some(title) = raw_title.map(str::trim).filter(|s| !s.is_empty()) else {
            continue;
        };
        if let Some(matched) = by_norm.get(&(bucket.to_string(), title.to_ascii_lowercase()))
            && let Some(tid) = matched.tmdb_id
            && seen.insert((bucket.to_string(), tid))
        {
            out.push(SeedItem {
                tmdb_id: tid,
                media_type: bucket.to_string(),
                title: matched.title.clone(),
                from_plex: true,
            });
        }
    }

    out
}

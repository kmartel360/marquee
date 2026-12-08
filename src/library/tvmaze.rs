use anyhow::{Context, Result};
use chrono::{DateTime, Utc};
use sea_orm::{ActiveModelTrait, ColumnTrait, DatabaseConnection, EntityTrait, QueryFilter, Set};
use serde::Deserialize;

use crate::{
    crypto::SecretKey,
    db::{
        entities::{episodes, media_items, settings},
        settings_store::{get_bool_setting, set_setting},
    },
    http_client::HttpClientFactory,
};

pub const DEFAULT_TVMAZE_BASE_URL: &str = "https://api.tvmaze.com";
pub const SETTING_TVMAZE_ENABLED: &str = "metadata.tvmaze.enabled";

pub async fn load_enabled(db: &DatabaseConnection, secret_key: &SecretKey) -> bool {
    get_bool_setting(db, secret_key, SETTING_TVMAZE_ENABLED, true)
        .await
        .unwrap_or(true)
}

pub async fn save_enabled(
    db: &DatabaseConnection,
    secret_key: &SecretKey,
    enabled: bool,
) -> Result<()> {
    set_setting(
        db,
        secret_key,
        SETTING_TVMAZE_ENABLED,
        if enabled { "true" } else { "false" },
        false,
    )
    .await
}

/// Connectivity test against TVMaze API (`/shows/1`), returning round-trip latency in ms.
pub async fn test_connection(
    http: &HttpClientFactory,
    base_url_override: Option<&str>,
) -> Result<u64> {
    let client = http.default_client()?;
    let base = base_url_override
        .unwrap_or(DEFAULT_TVMAZE_BASE_URL)
        .trim_end_matches('/');
    let start = std::time::Instant::now();
    let res = client
        .get(format!("{base}/shows/1"))
        .send()
        .await
        .map_err(|e| e.without_url())
        .context("Failed to connect to TVMaze")?;
    if !res.status().is_success() {
        anyhow::bail!("TVMaze returned HTTP {}", res.status());
    }
    Ok(start.elapsed().as_millis() as u64)
}

#[derive(Debug, Clone)]
pub struct TvMazeShowMeta {
    pub tvmaze_id: i64,
    pub broadcast_type: Option<String>,
    pub network_name: Option<String>,
}

#[derive(Debug, Clone)]
pub struct TvMazeEpisodeAir {
    pub season: i32,
    pub episode: i32,
    pub air_timestamp: Option<DateTime<Utc>>,
    pub runtime_mins: Option<i32>,
}

#[derive(Debug, Deserialize)]
struct TvMazeChannel {
    name: Option<String>,
}

#[derive(Debug, Deserialize)]
struct TvMazeShowResponse {
    id: i64,
    #[serde(default)]
    name: Option<String>,
    network: Option<TvMazeChannel>,
    #[serde(rename = "webChannel")]
    web_channel: Option<TvMazeChannel>,
}

#[derive(Debug, Deserialize)]
struct TvMazeEpisodeResponse {
    season: Option<i32>,
    number: Option<i32>,
    airstamp: Option<String>,
    runtime: Option<i32>,
}

async fn send_tvmaze_with_retry<F>(make_req: F) -> Result<reqwest::Response>
where
    F: Fn() -> reqwest::RequestBuilder,
{
    for attempt in 0..3 {
        let res = make_req().send().await.map_err(|e| e.without_url())?;
        if res.status() == reqwest::StatusCode::TOO_MANY_REQUESTS && attempt < 2 {
            let wait_secs = res
                .headers()
                .get(reqwest::header::RETRY_AFTER)
                .and_then(|h| h.to_str().ok())
                .and_then(|s| s.trim().parse::<u64>().ok())
                .unwrap_or(1)
                .clamp(1, 5);
            tracing::warn!(
                attempt = attempt + 1,
                wait_secs,
                "TVMaze rate-limited (HTTP 429); backing off"
            );
            tokio::time::sleep(std::time::Duration::from_secs(wait_secs)).await;
            continue;
        }
        return Ok(res);
    }
    unreachable!()
}

/// Fetch TVMaze show classification (`broadcast` vs `streaming`) and per-episode exact `airstamp`.
pub async fn fetch_show_and_episodes(
    http: &HttpClientFactory,
    base_url: &str,
    imdb_id: Option<&str>,
    tvdb_id: Option<i32>,
    title: &str,
) -> Result<Option<(TvMazeShowMeta, Vec<TvMazeEpisodeAir>)>> {
    let client = http.default_client()?;
    let base = base_url.trim().trim_end_matches('/');

    let mut show: Option<TvMazeShowResponse> = None;

    // 1. Lookup by IMDb ID
    if let Some(imdb) = imdb_id.map(str::trim).filter(|s| !s.is_empty()) {
        let url = format!("{base}/lookup/shows");
        if let Ok(res) = send_tvmaze_with_retry(|| client.get(&url).query(&[("imdb", imdb)])).await
            && res.status().is_success()
            && let Ok(parsed) = res.json::<TvMazeShowResponse>().await
        {
            show = Some(parsed);
        }
    }

    // 2. Lookup by TVDB ID
    if show.is_none()
        && let Some(tvdb) = tvdb_id
    {
        let url = format!("{base}/lookup/shows");
        let tvdb_str = tvdb.to_string();
        if let Ok(res) =
            send_tvmaze_with_retry(|| client.get(&url).query(&[("thetvdb", tvdb_str.as_str())]))
                .await
            && res.status().is_success()
            && let Ok(parsed) = res.json::<TvMazeShowResponse>().await
        {
            show = Some(parsed);
        }
    }

    // 3. Fallback: singlesearch by title (verify title similarity to avoid fuzzy mismatches)
    if show.is_none() && !title.trim().is_empty() {
        let url = format!("{base}/singlesearch/shows");
        let q = title.trim();
        if let Ok(res) = send_tvmaze_with_retry(|| client.get(&url).query(&[("q", q)])).await
            && res.status().is_success()
            && let Ok(parsed) = res.json::<TvMazeShowResponse>().await
        {
            let expected = crate::library::parser::make_sort_title(q);
            let actual = parsed
                .name
                .as_deref()
                .map(crate::library::parser::make_sort_title)
                .unwrap_or_default();
            if actual.is_empty()
                || actual == expected
                || actual.starts_with(&expected)
                || expected.starts_with(&actual)
            {
                show = Some(parsed);
            } else {
                tracing::debug!(
                    expected_title = %q,
                    returned_title = ?parsed.name,
                    "ignoring dissimilar TVMaze singlesearch fallback"
                );
            }
        }
    }

    let Some(show) = show else {
        return Ok(None);
    };

    let (broadcast_type, network_name) = if let Some(net) = show.network {
        (Some("broadcast".to_string()), net.name)
    } else if let Some(web) = show.web_channel {
        (Some("streaming".to_string()), web.name)
    } else {
        (None, None)
    };

    let meta = TvMazeShowMeta {
        tvmaze_id: show.id,
        broadcast_type,
        network_name,
    };

    let ep_url = format!("{base}/shows/{}/episodes", show.id);
    let mut eps_out = Vec::new();
    if let Ok(res) = send_tvmaze_with_retry(|| client.get(&ep_url)).await
        && res.status().is_success()
        && let Ok(raw_eps) = res.json::<Vec<TvMazeEpisodeResponse>>().await
    {
        for ep in raw_eps {
            let (Some(season), Some(episode)) = (ep.season, ep.number) else {
                continue;
            };
            let air_timestamp = ep
                .airstamp
                .as_deref()
                .and_then(|s| DateTime::parse_from_rfc3339(s).ok())
                .map(|dt| dt.with_timezone(&Utc));
            eps_out.push(TvMazeEpisodeAir {
                season,
                episode,
                air_timestamp,
                runtime_mins: ep.runtime,
            });
        }
    }

    Ok(Some((meta, eps_out)))
}

/// Best-effort enrichment of a TV/Anime `media_items` row and its `episodes` with TVMaze
/// broadcast/streaming classification and exact `air_timestamp`.
pub async fn enrich_tv_item(
    db: &DatabaseConnection,
    http: &HttpClientFactory,
    media_item_id: &str,
    base_url_override: Option<&str>,
) -> Result<bool> {
    let Some(item) = media_items::Entity::find_by_id(media_item_id)
        .one(db)
        .await?
    else {
        return Ok(false);
    };

    if !matches!(item.media_type.as_str(), "tv" | "anime") {
        return Ok(false);
    }

    let base_url = base_url_override.unwrap_or(DEFAULT_TVMAZE_BASE_URL);
    let Some((meta, tvmaze_eps)) = fetch_show_and_episodes(
        http,
        base_url,
        item.imdb_id.as_deref(),
        item.tvdb_id,
        &item.title,
    )
    .await?
    else {
        return Ok(false);
    };

    let mut active_item: media_items::ActiveModel = item.into();
    active_item.tvmaze_id = Set(Some(meta.tvmaze_id));
    active_item.broadcast_type = Set(meta.broadcast_type.clone());
    active_item.network_name = Set(meta.network_name.clone());
    active_item.updated_at = Set(Utc::now().fixed_offset());
    active_item.update(db).await?;

    let mut episodes_updated = 0usize;
    if !tvmaze_eps.is_empty() {
        let existing_eps = episodes::Entity::find()
            .filter(episodes::Column::MediaItemId.eq(media_item_id))
            .all(db)
            .await?;

        for ep_row in existing_eps {
            if let Some(tm) = tvmaze_eps
                .iter()
                .find(|e| e.season == ep_row.season_number && e.episode == ep_row.episode_number)
            {
                let mut active_ep: episodes::ActiveModel = ep_row.into();
                if let Some(ts) = tm.air_timestamp {
                    active_ep.air_timestamp = Set(Some(ts.fixed_offset()));
                }
                if let Some(rt) = tm.runtime_mins {
                    active_ep.runtime_mins = Set(Some(rt));
                }
                if active_ep.update(db).await.is_ok() {
                    episodes_updated += 1;
                }
            }
        }
    }

    tracing::debug!(
        media_item_id,
        tvmaze_id = meta.tvmaze_id,
        broadcast_type = ?meta.broadcast_type,
        network = ?meta.network_name,
        episodes_updated,
        "enriched TV item from TVMaze"
    );

    Ok(true)
}

/// Returns `true` when TMDB is pointed at a loopback mock server and no explicit TVMaze
/// base URL override was provided, preventing offline/integration tests from calling live TVMaze.
fn should_skip_live_tvmaze(tmdb_base: &str, base_url_override: Option<&str>) -> bool {
    if base_url_override.is_some() {
        return false;
    }
    url::Url::parse(tmdb_base.trim())
        .ok()
        .and_then(|u| u.host_str().map(str::to_ascii_lowercase))
        .is_some_and(|host| matches!(host.as_str(), "127.0.0.1" | "localhost" | "::1" | "[::1]"))
}

/// Best-effort wrapper around [`enrich_tv_item`] used by TV metadata sync flows.
/// Logs any errors at `warn` level without failing the caller's TMDB enrichment.
pub async fn enrich_tv_item_best_effort(
    db: &DatabaseConnection,
    http: &HttpClientFactory,
    media_item_id: &str,
    tmdb_base: &str,
    base_url_override: Option<&str>,
) {
    if should_skip_live_tvmaze(tmdb_base, base_url_override) {
        return;
    }
    // Honor `metadata.tvmaze.enabled` (default true).
    if let Ok(Some(row)) = settings::Entity::find_by_id(SETTING_TVMAZE_ENABLED)
        .one(db)
        .await
        && matches!(
            row.value.trim().to_ascii_lowercase().as_str(),
            "0" | "false" | "no" | "off"
        )
    {
        return;
    }
    match enrich_tv_item(db, http, media_item_id, base_url_override).await {
        Ok(true) => {}
        Ok(false) => {
            tracing::debug!(media_item_id, "TVMaze lookup returned no match");
        }
        Err(err) => {
            tracing::warn!(error = %err, media_item_id, "TVMaze enrichment failed (best-effort)");
        }
    }
}

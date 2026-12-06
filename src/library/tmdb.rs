use anyhow::{Context, Result, bail};
use sea_orm::DatabaseConnection;
use serde::{Deserialize, Serialize};

use crate::{
    crypto::SecretKey,
    db::settings_store::{get_setting, set_setting},
    http_client::HttpClientFactory,
};

pub const SETTING_TMDB_API_KEY: &str = "metadata.tmdb.api_key";
pub const SETTING_TMDB_BASE_URL: &str = "metadata.tmdb.base_url";
const DEFAULT_TMDB_BASE: &str = "https://api.themoviedb.org/3";
const TMDB_IMAGE_BASE: &str = "https://image.tmdb.org/t/p/w500";
const TMDB_BACKDROP_BASE: &str = "https://image.tmdb.org/t/p/w1280";

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TmdbSearchResult {
    pub tmdb_id: i32,
    pub title: String,
    pub year: Option<i32>,
    pub overview: Option<String>,
    pub poster_url: Option<String>,
    pub backdrop_url: Option<String>,
    #[serde(default)]
    pub vote_average: Option<f64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TmdbMultiSearchResult {
    pub tmdb_id: i32,
    pub media_type: String,
    pub title: String,
    pub year: Option<i32>,
    pub overview: Option<String>,
    pub poster_url: Option<String>,
    pub backdrop_url: Option<String>,
    #[serde(default)]
    pub vote_average: Option<f64>,
}

#[derive(Debug, Clone)]
pub struct TmdbMovieDetails {
    pub tmdb_id: i32,
    pub imdb_id: Option<String>,
    pub title: String,
    pub year: Option<i32>,
    pub overview: Option<String>,
    pub status: String,
    pub poster_url: Option<String>,
    pub backdrop_url: Option<String>,
    pub runtime_mins: Option<i32>,
    pub genres: Vec<String>,
    pub content_rating: Option<String>,
    pub original_language: Option<String>,
    pub in_cinemas_date: Option<String>,
    pub digital_release_date: Option<String>,
    pub physical_release_date: Option<String>,
    pub collection_tmdb_id: Option<i32>,
    pub collection_name: Option<String>,
}

#[derive(Debug, Clone)]
pub struct TmdbSeasonSummary {
    pub season_number: i32,
    pub name: Option<String>,
    pub overview: Option<String>,
    pub poster_url: Option<String>,
    pub air_date: Option<String>,
}

#[derive(Debug, Clone)]
pub struct TmdbEpisodeSummary {
    pub season_number: i32,
    pub episode_number: i32,
    pub title: Option<String>,
    pub overview: Option<String>,
    pub air_date: Option<String>,
    pub runtime_mins: Option<i32>,
}

#[derive(Debug, Clone)]
pub struct TmdbTvDetails {
    pub tmdb_id: i32,
    pub tvdb_id: Option<i32>,
    pub imdb_id: Option<String>,
    pub title: String,
    pub year: Option<i32>,
    pub overview: Option<String>,
    pub status: String,
    pub poster_url: Option<String>,
    pub backdrop_url: Option<String>,
    pub runtime_mins: Option<i32>,
    pub genres: Vec<String>,
    pub content_rating: Option<String>,
    pub original_language: Option<String>,
    pub seasons: Vec<TmdbSeasonSummary>,
}

#[derive(Deserialize)]
struct TmdbPagedMovies {
    results: Vec<TmdbMovieRaw>,
}

#[derive(Deserialize)]
struct TmdbMovieRaw {
    id: i32,
    title: String,
    release_date: Option<String>,
    overview: Option<String>,
    poster_path: Option<String>,
    backdrop_path: Option<String>,
    vote_average: Option<f64>,
}

#[derive(Deserialize)]
struct TmdbPagedTv {
    results: Vec<TmdbTvRaw>,
}

#[derive(Deserialize)]
struct TmdbTvRaw {
    id: i32,
    name: String,
    first_air_date: Option<String>,
    overview: Option<String>,
    poster_path: Option<String>,
    backdrop_path: Option<String>,
    vote_average: Option<f64>,
}

#[derive(Deserialize)]
struct TmdbPagedMulti {
    results: Vec<TmdbMultiRaw>,
}

#[derive(Deserialize)]
struct TmdbMultiRaw {
    id: i32,
    media_type: Option<String>,
    title: Option<String>,
    name: Option<String>,
    release_date: Option<String>,
    first_air_date: Option<String>,
    overview: Option<String>,
    poster_path: Option<String>,
    backdrop_path: Option<String>,
    vote_average: Option<f64>,
}

#[derive(Deserialize)]
struct TmdbGenre {
    name: String,
}

#[derive(Default, Deserialize)]
struct TmdbExternalIds {
    imdb_id: Option<String>,
    tvdb_id: Option<i32>,
}

#[derive(Default, Deserialize)]
struct TmdbReleaseDatesWrapper {
    #[serde(default)]
    results: Vec<TmdbReleaseCountry>,
}

#[derive(Deserialize)]
struct TmdbReleaseCountry {
    iso_3166_1: String,
    #[serde(default)]
    release_dates: Vec<TmdbReleaseEntry>,
}

#[derive(Deserialize)]
struct TmdbReleaseEntry {
    certification: Option<String>,
    release_date: Option<String>,
    #[serde(rename = "type")]
    release_type: Option<i32>,
}

#[derive(Deserialize)]
struct TmdbCollectionRaw {
    id: i32,
    name: String,
}

#[derive(Deserialize)]
struct TmdbMovieDetailRaw {
    id: i32,
    title: String,
    release_date: Option<String>,
    overview: Option<String>,
    status: Option<String>,
    original_language: Option<String>,
    poster_path: Option<String>,
    backdrop_path: Option<String>,
    runtime: Option<i32>,
    imdb_id: Option<String>,
    #[serde(default)]
    genres: Vec<TmdbGenre>,
    #[serde(default)]
    external_ids: TmdbExternalIds,
    #[serde(default)]
    release_dates: TmdbReleaseDatesWrapper,
    belongs_to_collection: Option<TmdbCollectionRaw>,
}

#[derive(Default, Deserialize)]
struct TmdbContentRatingsWrapper {
    #[serde(default)]
    results: Vec<TmdbContentRatingEntry>,
}

#[derive(Deserialize)]
struct TmdbContentRatingEntry {
    iso_3166_1: String,
    rating: Option<String>,
}

#[derive(Deserialize)]
struct TmdbSeasonRaw {
    season_number: i32,
    name: Option<String>,
    overview: Option<String>,
    poster_path: Option<String>,
    air_date: Option<String>,
}

#[derive(Deserialize)]
struct TmdbTvDetailRaw {
    id: i32,
    name: String,
    first_air_date: Option<String>,
    overview: Option<String>,
    status: Option<String>,
    original_language: Option<String>,
    poster_path: Option<String>,
    backdrop_path: Option<String>,
    #[serde(default)]
    episode_run_time: Vec<i32>,
    #[serde(default)]
    genres: Vec<TmdbGenre>,
    #[serde(default)]
    external_ids: TmdbExternalIds,
    #[serde(default)]
    content_ratings: TmdbContentRatingsWrapper,
    #[serde(default)]
    seasons: Vec<TmdbSeasonRaw>,
}

#[derive(Deserialize)]
struct TmdbSeasonDetailRaw {
    #[serde(default)]
    episodes: Vec<TmdbEpisodeRaw>,
}

#[derive(Deserialize)]
struct TmdbEpisodeRaw {
    season_number: Option<i32>,
    episode_number: i32,
    name: Option<String>,
    overview: Option<String>,
    air_date: Option<String>,
    runtime: Option<i32>,
}

pub async fn load_api_key(
    db: &DatabaseConnection,
    secret_key: &SecretKey,
) -> Result<Option<String>> {
    Ok(get_setting(db, secret_key, SETTING_TMDB_API_KEY)
        .await?
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty()))
}

pub async fn save_api_key(
    db: &DatabaseConnection,
    secret_key: &SecretKey,
    api_key: &str,
) -> Result<()> {
    set_setting(db, secret_key, SETTING_TMDB_API_KEY, api_key.trim(), true).await
}

pub async fn load_base_url(db: &DatabaseConnection, secret_key: &SecretKey) -> String {
    get_setting(db, secret_key, SETTING_TMDB_BASE_URL)
        .await
        .ok()
        .flatten()
        .map(|s| s.trim().trim_end_matches('/').to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| DEFAULT_TMDB_BASE.to_string())
}

pub async fn test_api_key(
    http: &HttpClientFactory,
    base_url: &str,
    api_key: &str,
) -> Result<()> {
    let client = http.default_client()?;
    let url = format!("{}/configuration", base_url.trim_end_matches('/'));
    let res = build_tmdb_get(&client, &url, api_key)
        .send()
        .await
        .map_err(|e| e.without_url())
        .context("Failed to connect to TMDB")?;

    if !res.status().is_success() {
        bail!("TMDB rejected the API key (HTTP {})", res.status());
    }
    Ok(())
}

pub async fn search_movie(
    http: &HttpClientFactory,
    base_url: &str,
    api_key: &str,
    query: &str,
    year: Option<i32>,
) -> Result<Vec<TmdbSearchResult>> {
    let client = http.default_client()?;
    let url = format!("{}/search/movie", base_url.trim_end_matches('/'));
    let mut req = build_tmdb_get(&client, &url, api_key).query(&[("query", query)]);
    if let Some(y) = year {
        req = req.query(&[("year", y.to_string())]);
    }
    let res = req
        .send()
        .await
        .map_err(|e| e.without_url())
        .context("TMDB movie search failed")?;
    if !res.status().is_success() {
        bail!("TMDB search/movie returned HTTP {}", res.status());
    }
    let data: TmdbPagedMovies = res
        .json()
        .await
        .map_err(|e| e.without_url())
        .context("Invalid TMDB movie JSON")?;
    Ok(data
        .results
        .into_iter()
        .map(|m| TmdbSearchResult {
            tmdb_id: m.id,
            title: m.title,
            year: parse_year(m.release_date.as_deref()),
            overview: m.overview.filter(|s| !s.is_empty()),
            poster_url: m.poster_path.map(|p| format!("{TMDB_IMAGE_BASE}{p}")),
            backdrop_url: m.backdrop_path.map(|p| format!("{TMDB_BACKDROP_BASE}{p}")),
            vote_average: m.vote_average.filter(|&v| v > 0.0),
        })
        .collect())
}

pub async fn search_tv(
    http: &HttpClientFactory,
    base_url: &str,
    api_key: &str,
    query: &str,
    year: Option<i32>,
) -> Result<Vec<TmdbSearchResult>> {
    let client = http.default_client()?;
    let url = format!("{}/search/tv", base_url.trim_end_matches('/'));
    let mut req = build_tmdb_get(&client, &url, api_key).query(&[("query", query)]);
    if let Some(y) = year {
        req = req.query(&[("first_air_date_year", y.to_string())]);
    }
    let res = req
        .send()
        .await
        .map_err(|e| e.without_url())
        .context("TMDB TV search failed")?;
    if !res.status().is_success() {
        bail!("TMDB search/tv returned HTTP {}", res.status());
    }
    let data: TmdbPagedTv = res
        .json()
        .await
        .map_err(|e| e.without_url())
        .context("Invalid TMDB TV JSON")?;
    Ok(data
        .results
        .into_iter()
        .map(|t| TmdbSearchResult {
            tmdb_id: t.id,
            title: t.name,
            year: parse_year(t.first_air_date.as_deref()),
            overview: t.overview.filter(|s| !s.is_empty()),
            poster_url: t.poster_path.map(|p| format!("{TMDB_IMAGE_BASE}{p}")),
            backdrop_url: t.backdrop_path.map(|p| format!("{TMDB_BACKDROP_BASE}{p}")),
            vote_average: t.vote_average.filter(|&v| v > 0.0),
        })
        .collect())
}

pub async fn search_multi(
    http: &HttpClientFactory,
    base_url: &str,
    api_key: &str,
    query: &str,
) -> Result<Vec<TmdbMultiSearchResult>> {
    let client = http.default_client()?;
    let url = format!("{}/search/multi", base_url.trim_end_matches('/'));
    let res = build_tmdb_get(&client, &url, api_key)
        .query(&[("query", query), ("include_adult", "false")])
        .send()
        .await
        .map_err(|e| e.without_url())
        .context("TMDB multi search failed")?;
    if !res.status().is_success() {
        bail!("TMDB search/multi returned HTTP {}", res.status());
    }
    let data: TmdbPagedMulti = res
        .json()
        .await
        .map_err(|e| e.without_url())
        .context("Invalid TMDB multi JSON")?;
    Ok(data
        .results
        .into_iter()
        .filter_map(|item| {
            let media_type = match item.media_type.as_deref() {
                Some("movie") => "movies",
                Some("tv") => "tv",
                _ => return None,
            };
            let title = match media_type {
                "movies" => item.title.or(item.name)?,
                _ => item.name.or(item.title)?,
            };
            let date = match media_type {
                "movies" => item.release_date.as_deref(),
                _ => item.first_air_date.as_deref(),
            };
            Some(TmdbMultiSearchResult {
                tmdb_id: item.id,
                media_type: media_type.to_string(),
                title,
                year: parse_year(date),
                overview: item.overview.filter(|s| !s.is_empty()),
                poster_url: item.poster_path.map(|p| format!("{TMDB_IMAGE_BASE}{p}")),
                backdrop_url: item.backdrop_path.map(|p| format!("{TMDB_BACKDROP_BASE}{p}")),
                vote_average: item.vote_average.filter(|&v| v > 0.0),
            })
        })
        .collect())
}

pub async fn movie_details(
    http: &HttpClientFactory,
    base_url: &str,
    api_key: &str,
    tmdb_id: i32,
) -> Result<TmdbMovieDetails> {
    let client = http.default_client()?;
    let url = format!("{}/movie/{tmdb_id}", base_url.trim_end_matches('/'));
    let res = build_tmdb_get(&client, &url, api_key)
        .query(&[("append_to_response", "external_ids,release_dates")])
        .send()
        .await
        .map_err(|e| e.without_url())
        .context("TMDB movie details failed")?;

    if !res.status().is_success() {
        bail!("TMDB movie/{tmdb_id} returned HTTP {}", res.status());
    }

    let raw: TmdbMovieDetailRaw = res
        .json()
        .await
        .map_err(|e| e.without_url())
        .context("Invalid TMDB movie detail JSON")?;
    let extract_movie_cert = |c: &TmdbReleaseCountry| {
        c.release_dates
            .iter()
            .filter_map(|r| r.certification.as_deref())
            .map(str::trim)
            .find(|s| !s.is_empty())
            .map(str::to_string)
    };
    let content_rating = raw
        .release_dates
        .results
        .iter()
        .find(|c| c.iso_3166_1 == "US")
        .and_then(extract_movie_cert)
        .or_else(|| raw.release_dates.results.iter().find_map(extract_movie_cert));

    let imdb_id = raw
        .external_ids
        .imdb_id
        .or(raw.imdb_id)
        .filter(|s| !s.trim().is_empty());

    let mut in_cinemas_date: Option<String> = None;
    let mut digital_release_date: Option<String> = None;
    let mut physical_release_date: Option<String> = None;

    for country in &raw.release_dates.results {
        for entry in &country.release_dates {
            let Some(date_str) = entry
                .release_date
                .as_deref()
                .and_then(|d| d.get(0..10))
                .filter(|d| d.len() == 10)
            else {
                continue;
            };
            match entry.release_type {
                Some(2 | 3) if in_cinemas_date.as_deref().is_none_or(|cur| date_str < cur) => {
                    in_cinemas_date = Some(date_str.to_string());
                }
                Some(4)
                    if digital_release_date
                        .as_deref()
                        .is_none_or(|cur| date_str < cur) =>
                {
                    digital_release_date = Some(date_str.to_string());
                }
                Some(5)
                    if physical_release_date
                        .as_deref()
                        .is_none_or(|cur| date_str < cur) =>
                {
                    physical_release_date = Some(date_str.to_string());
                }
                _ => {}
            }
        }
    }
    if in_cinemas_date.is_none() {
        in_cinemas_date = raw
            .release_date
            .as_deref()
            .and_then(|d| d.get(0..10))
            .map(str::to_string);
    }

    Ok(TmdbMovieDetails {
        tmdb_id: raw.id,
        imdb_id,
        title: raw.title,
        year: parse_year(raw.release_date.as_deref()),
        overview: raw.overview.filter(|s| !s.is_empty()),
        status: normalize_status(raw.status.as_deref()),
        poster_url: raw.poster_path.map(|p| format!("{TMDB_IMAGE_BASE}{p}")),
        backdrop_url: raw.backdrop_path.map(|p| format!("{TMDB_BACKDROP_BASE}{p}")),
        runtime_mins: raw.runtime.filter(|&r| r > 0),
        genres: raw.genres.into_iter().map(|g| g.name).collect(),
        content_rating,
        original_language: raw
            .original_language
            .map(|s| s.trim().to_ascii_lowercase())
            .filter(|s| !s.is_empty()),
        in_cinemas_date,
        digital_release_date,
        physical_release_date,
        collection_tmdb_id: raw.belongs_to_collection.as_ref().map(|c| c.id),
        collection_name: raw.belongs_to_collection.map(|c| c.name),
    })
}

pub async fn tv_details(
    http: &HttpClientFactory,
    base_url: &str,
    api_key: &str,
    tmdb_id: i32,
) -> Result<TmdbTvDetails> {
    let client = http.default_client()?;
    let url = format!("{}/tv/{tmdb_id}", base_url.trim_end_matches('/'));
    let res = build_tmdb_get(&client, &url, api_key)
        .query(&[("append_to_response", "external_ids,content_ratings")])
        .send()
        .await
        .map_err(|e| e.without_url())
        .context("TMDB TV details failed")?;

    if !res.status().is_success() {
        bail!("TMDB tv/{tmdb_id} returned HTTP {}", res.status());
    }

    let raw: TmdbTvDetailRaw = res
        .json()
        .await
        .map_err(|e| e.without_url())
        .context("Invalid TMDB TV detail JSON")?;
    let content_rating = raw
        .content_ratings
        .results
        .iter()
        .find(|c| c.iso_3166_1 == "US")
        .and_then(|c| c.rating.as_deref())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .or_else(|| {
            raw.content_ratings
                .results
                .iter()
                .filter_map(|c| c.rating.as_deref())
                .map(str::trim)
                .find(|s| !s.is_empty())
                .map(str::to_string)
        });

    Ok(TmdbTvDetails {
        tmdb_id: raw.id,
        tvdb_id: raw.external_ids.tvdb_id,
        imdb_id: raw.external_ids.imdb_id.filter(|s| !s.trim().is_empty()),
        title: raw.name,
        year: parse_year(raw.first_air_date.as_deref()),
        overview: raw.overview.filter(|s| !s.is_empty()),
        status: normalize_status(raw.status.as_deref()),
        poster_url: raw.poster_path.map(|p| format!("{TMDB_IMAGE_BASE}{p}")),
        backdrop_url: raw.backdrop_path.map(|p| format!("{TMDB_BACKDROP_BASE}{p}")),
        runtime_mins: raw.episode_run_time.into_iter().find(|&r| r > 0),
        genres: raw.genres.into_iter().map(|g| g.name).collect(),
        content_rating,
        original_language: raw
            .original_language
            .map(|s| s.trim().to_ascii_lowercase())
            .filter(|s| !s.is_empty()),
        seasons: raw
            .seasons
            .into_iter()
            .map(|s| TmdbSeasonSummary {
                season_number: s.season_number,
                name: s.name,
                overview: s.overview.filter(|o| !o.is_empty()),
                poster_url: s.poster_path.map(|p| format!("{TMDB_IMAGE_BASE}{p}")),
                air_date: s.air_date.filter(|d| !d.is_empty()),
            })
            .collect(),
    })
}

pub async fn tv_season_episodes(
    http: &HttpClientFactory,
    base_url: &str,
    api_key: &str,
    tmdb_id: i32,
    season_number: i32,
) -> Result<Vec<TmdbEpisodeSummary>> {
    let client = http.default_client()?;
    let url = format!(
        "{}/tv/{tmdb_id}/season/{season_number}",
        base_url.trim_end_matches('/')
    );
    let res = build_tmdb_get(&client, &url, api_key)
        .send()
        .await
        .map_err(|e| e.without_url())
        .context("TMDB season episodes failed")?;

    if !res.status().is_success() {
        bail!(
            "TMDB tv/{tmdb_id}/season/{season_number} returned HTTP {}",
            res.status()
        );
    }

    let raw: TmdbSeasonDetailRaw = res
        .json()
        .await
        .map_err(|e| e.without_url())
        .context("Invalid TMDB season JSON")?;
    Ok(raw
        .episodes
        .into_iter()
        .map(|e| TmdbEpisodeSummary {
            season_number: e.season_number.unwrap_or(season_number),
            episode_number: e.episode_number,
            title: e.name.filter(|s| !s.is_empty()),
            overview: e.overview.filter(|s| !s.is_empty()),
            air_date: e.air_date.filter(|s| !s.is_empty()),
            runtime_mins: e.runtime.filter(|&r| r > 0),
        })
        .collect())
}

/// Supports both TMDB v3 API keys (query param) and v4 Read Access Tokens (Bearer JWT).
fn build_tmdb_get(client: &reqwest::Client, url: &str, key: &str) -> reqwest::RequestBuilder {
    let trimmed = key.trim();
    if trimmed.len() > 60 && trimmed.contains('.') {
        client.get(url).bearer_auth(trimmed)
    } else {
        client.get(url).query(&[("api_key", trimmed)])
    }
}

fn parse_year(date: Option<&str>) -> Option<i32> {
    date.and_then(|d| d.get(0..4)).and_then(|y| y.parse().ok())
}

fn normalize_status(raw: Option<&str>) -> String {
    match raw.unwrap_or("").to_ascii_lowercase().as_str() {
        "released" => "released".to_string(),
        "in production" | "post production" | "planned" | "rumored" => "announced".to_string(),
        "returning series" => "continuing".to_string(),
        "ended" | "canceled" => "ended".to_string(),
        _ => "released".to_string(),
    }
}

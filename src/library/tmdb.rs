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
    let res = req.send().await.context("TMDB movie search failed")?;
    if !res.status().is_success() {
        bail!("TMDB search/movie returned HTTP {}", res.status());
    }
    let data: TmdbPagedMovies = res.json().await.context("Invalid TMDB movie JSON")?;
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
    let res = req.send().await.context("TMDB TV search failed")?;
    if !res.status().is_success() {
        bail!("TMDB search/tv returned HTTP {}", res.status());
    }
    let data: TmdbPagedTv = res.json().await.context("Invalid TMDB TV JSON")?;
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

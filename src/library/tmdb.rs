use anyhow::{Context, Result, bail};
use sea_orm::DatabaseConnection;
use serde::{Deserialize, Serialize};

use crate::{
    crypto::SecretKey,
    db::settings_store::{delete_setting, get_bool_setting, get_setting, set_setting},
    http_client::{HttpClientFactory, reject_cloud_metadata_url},
};

pub const SETTING_TMDB_API_KEY: &str = "metadata.tmdb.api_key";
pub const SETTING_TMDB_BASE_URL: &str = "metadata.tmdb.base_url";
pub const SETTING_TMDB_LANGUAGE: &str = "metadata.tmdb.language";
pub const SETTING_TMDB_REGION: &str = "metadata.tmdb.region";
pub const SETTING_TMDB_INCLUDE_ADULT: &str = "metadata.tmdb.include_adult";
pub const DEFAULT_TMDB_BASE: &str = "https://api.themoviedb.org/3";
pub const DEFAULT_TMDB_LANGUAGE: &str = "en-US";
pub const DEFAULT_TMDB_REGION: &str = "US";
const TMDB_IMAGE_BASE: &str = "https://image.tmdb.org/t/p/w500";
const TMDB_BACKDROP_BASE: &str = "https://image.tmdb.org/t/p/w1280";

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TmdbPreferences {
    pub language: String,
    pub region: String,
    pub include_adult: bool,
}

impl Default for TmdbPreferences {
    fn default() -> Self {
        Self {
            language: DEFAULT_TMDB_LANGUAGE.to_string(),
            region: DEFAULT_TMDB_REGION.to_string(),
            include_adult: false,
        }
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct TmdbTestOutcome {
    pub ok: bool,
    pub token_type: &'static str,
    pub latency_ms: u64,
}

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

#[derive(Debug, Clone, Serialize, Deserialize)]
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

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TmdbCollectionPart {
    pub tmdb_id: i32,
    pub title: String,
    pub year: Option<i32>,
    pub overview: Option<String>,
    pub poster_url: Option<String>,
    pub release_date: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TmdbCollectionDetails {
    pub tmdb_id: i32,
    pub title: String,
    pub overview: Option<String>,
    pub poster_url: Option<String>,
    pub backdrop_url: Option<String>,
    pub parts: Vec<TmdbCollectionPart>,
}

#[derive(Deserialize)]
struct TmdbCollectionDetailRaw {
    id: i32,
    name: String,
    overview: Option<String>,
    poster_path: Option<String>,
    backdrop_path: Option<String>,
    #[serde(default)]
    parts: Vec<TmdbMovieRaw>,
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

pub async fn load_api_key_with_source(
    db: &DatabaseConnection,
    secret_key: &SecretKey,
) -> Result<(Option<String>, Option<&'static str>)> {
    if let Some(db_key) = get_setting(db, secret_key, SETTING_TMDB_API_KEY)
        .await?
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
    {
        return Ok((Some(db_key), Some("database")));
    }
    if let Ok(env_key) = std::env::var("TMDB_API_KEY") {
        let trimmed = env_key.trim().to_string();
        if !trimmed.is_empty() {
            return Ok((Some(trimmed), Some("env")));
        }
    }
    Ok((None, None))
}

pub async fn load_api_key(
    db: &DatabaseConnection,
    secret_key: &SecretKey,
) -> Result<Option<String>> {
    Ok(load_api_key_with_source(db, secret_key).await?.0)
}

pub async fn save_api_key(
    db: &DatabaseConnection,
    secret_key: &SecretKey,
    api_key: &str,
) -> Result<()> {
    let trimmed = api_key.trim();
    if trimmed.is_empty() {
        delete_setting(db, SETTING_TMDB_API_KEY).await
    } else {
        set_setting(db, secret_key, SETTING_TMDB_API_KEY, trimmed, true).await
    }
}

pub async fn load_custom_base_url(
    db: &DatabaseConnection,
    secret_key: &SecretKey,
) -> Option<String> {
    get_setting(db, secret_key, SETTING_TMDB_BASE_URL)
        .await
        .ok()
        .flatten()
        .map(|s| s.trim().trim_end_matches('/').to_string())
        .filter(|s| !s.is_empty() && !s.eq_ignore_ascii_case(DEFAULT_TMDB_BASE))
}

pub async fn load_base_url(db: &DatabaseConnection, secret_key: &SecretKey) -> String {
    load_custom_base_url(db, secret_key)
        .await
        .unwrap_or_else(|| DEFAULT_TMDB_BASE.to_string())
}

pub async fn save_base_url(
    db: &DatabaseConnection,
    secret_key: &SecretKey,
    raw_url: &str,
) -> Result<()> {
    let trimmed = raw_url.trim().trim_end_matches('/');
    if trimmed.is_empty() || trimmed.eq_ignore_ascii_case(DEFAULT_TMDB_BASE) {
        delete_setting(db, SETTING_TMDB_BASE_URL).await
    } else {
        reject_cloud_metadata_url(trimmed)?;
        set_setting(db, secret_key, SETTING_TMDB_BASE_URL, trimmed, false).await
    }
}

pub async fn load_preferences(
    db: &DatabaseConnection,
    secret_key: &SecretKey,
) -> Result<TmdbPreferences> {
    let language = get_setting(db, secret_key, SETTING_TMDB_LANGUAGE)
        .await?
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| DEFAULT_TMDB_LANGUAGE.to_string());
    let region = get_setting(db, secret_key, SETTING_TMDB_REGION)
        .await?
        .map(|s| s.trim().to_ascii_uppercase())
        .filter(|s| s.len() == 2 && s.chars().all(|c| c.is_ascii_alphabetic()))
        .unwrap_or_else(|| DEFAULT_TMDB_REGION.to_string());
    let include_adult =
        get_bool_setting(db, secret_key, SETTING_TMDB_INCLUDE_ADULT, false).await?;
    Ok(TmdbPreferences {
        language,
        region,
        include_adult,
    })
}

pub async fn save_preferences(
    db: &DatabaseConnection,
    secret_key: &SecretKey,
    language: Option<&str>,
    region: Option<&str>,
    include_adult: Option<bool>,
) -> Result<()> {
    if let Some(lang) = language {
        let trimmed = lang.trim();
        let value = if trimmed.is_empty() {
            DEFAULT_TMDB_LANGUAGE
        } else {
            trimmed
        };
        set_setting(db, secret_key, SETTING_TMDB_LANGUAGE, value, false).await?;
    }
    if let Some(reg) = region {
        let upper = reg.trim().to_ascii_uppercase();
        let value = if upper.len() == 2 && upper.chars().all(|c| c.is_ascii_alphabetic()) {
            upper
        } else {
            DEFAULT_TMDB_REGION.to_string()
        };
        set_setting(db, secret_key, SETTING_TMDB_REGION, &value, false).await?;
    }
    if let Some(adult) = include_adult {
        set_setting(
            db,
            secret_key,
            SETTING_TMDB_INCLUDE_ADULT,
            if adult { "true" } else { "false" },
            false,
        )
        .await?;
    }
    Ok(())
}

pub async fn test_api_key(
    http: &HttpClientFactory,
    base_url: &str,
    api_key: &str,
) -> Result<TmdbTestOutcome> {
    reject_cloud_metadata_url(base_url.trim())?;
    let client = http.default_client()?;
    let url = format!("{}/configuration", base_url.trim().trim_end_matches('/'));
    let token_type = if is_v4_bearer_token(api_key) {
        "v4_bearer"
    } else {
        "v3_api_key"
    };
    let start = std::time::Instant::now();
    let res = send_tmdb_with_retry(|| build_tmdb_get(&client, &url, api_key))
        .await
        .context("Failed to connect to TMDB")?;

    if !res.status().is_success() {
        bail!("TMDB rejected the API key (HTTP {})", res.status());
    }
    Ok(TmdbTestOutcome {
        ok: true,
        token_type,
        latency_ms: start.elapsed().as_millis() as u64,
    })
}

pub async fn search_movie(
    http: &HttpClientFactory,
    base_url: &str,
    api_key: &str,
    query: &str,
    year: Option<i32>,
) -> Result<Vec<TmdbSearchResult>> {
    search_movie_with_prefs(
        http,
        base_url,
        api_key,
        query,
        year,
        &TmdbPreferences::default(),
    )
    .await
}

pub async fn search_movie_with_prefs(
    http: &HttpClientFactory,
    base_url: &str,
    api_key: &str,
    query: &str,
    year: Option<i32>,
    prefs: &TmdbPreferences,
) -> Result<Vec<TmdbSearchResult>> {
    let client = http.default_client()?;
    let url = format!("{}/search/movie", base_url.trim_end_matches('/'));
    let res = send_tmdb_with_retry(|| {
        let mut req = build_tmdb_get(&client, &url, api_key).query(&[
            ("query", query),
            ("language", prefs.language.as_str()),
            ("region", prefs.region.as_str()),
            (
                "include_adult",
                if prefs.include_adult { "true" } else { "false" },
            ),
        ]);
        if let Some(y) = year {
            req = req.query(&[("year", y.to_string())]);
        }
        req
    })
    .await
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
    search_tv_with_prefs(
        http,
        base_url,
        api_key,
        query,
        year,
        &TmdbPreferences::default(),
    )
    .await
}

pub async fn search_tv_with_prefs(
    http: &HttpClientFactory,
    base_url: &str,
    api_key: &str,
    query: &str,
    year: Option<i32>,
    prefs: &TmdbPreferences,
) -> Result<Vec<TmdbSearchResult>> {
    let client = http.default_client()?;
    let url = format!("{}/search/tv", base_url.trim_end_matches('/'));
    let res = send_tmdb_with_retry(|| {
        let mut req = build_tmdb_get(&client, &url, api_key).query(&[
            ("query", query),
            ("language", prefs.language.as_str()),
            (
                "include_adult",
                if prefs.include_adult { "true" } else { "false" },
            ),
        ]);
        if let Some(y) = year {
            req = req.query(&[("first_air_date_year", y.to_string())]);
        }
        req
    })
    .await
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
    search_multi_with_prefs(http, base_url, api_key, query, &TmdbPreferences::default()).await
}

pub async fn search_multi_with_prefs(
    http: &HttpClientFactory,
    base_url: &str,
    api_key: &str,
    query: &str,
    prefs: &TmdbPreferences,
) -> Result<Vec<TmdbMultiSearchResult>> {
    let client = http.default_client()?;
    let url = format!("{}/search/multi", base_url.trim_end_matches('/'));
    let res = send_tmdb_with_retry(|| {
        build_tmdb_get(&client, &url, api_key).query(&[
            ("query", query),
            ("language", prefs.language.as_str()),
            (
                "include_adult",
                if prefs.include_adult { "true" } else { "false" },
            ),
        ])
    })
    .await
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
    movie_details_with_prefs(http, base_url, api_key, tmdb_id, &TmdbPreferences::default()).await
}

pub async fn movie_details_with_prefs(
    http: &HttpClientFactory,
    base_url: &str,
    api_key: &str,
    tmdb_id: i32,
    prefs: &TmdbPreferences,
) -> Result<TmdbMovieDetails> {
    let client = http.default_client()?;
    let url = format!("{}/movie/{tmdb_id}", base_url.trim_end_matches('/'));
    let res = send_tmdb_with_retry(|| {
        build_tmdb_get(&client, &url, api_key).query(&[
            ("append_to_response", "external_ids,release_dates"),
            ("language", prefs.language.as_str()),
        ])
    })
    .await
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
        .find(|c| c.iso_3166_1.eq_ignore_ascii_case(&prefs.region))
        .and_then(extract_movie_cert)
        .or_else(|| {
            raw.release_dates
                .results
                .iter()
                .find(|c| c.iso_3166_1 == "US")
                .and_then(extract_movie_cert)
        })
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
    tv_details_with_prefs(http, base_url, api_key, tmdb_id, &TmdbPreferences::default()).await
}

pub async fn tv_details_with_prefs(
    http: &HttpClientFactory,
    base_url: &str,
    api_key: &str,
    tmdb_id: i32,
    prefs: &TmdbPreferences,
) -> Result<TmdbTvDetails> {
    let client = http.default_client()?;
    let url = format!("{}/tv/{tmdb_id}", base_url.trim_end_matches('/'));
    let res = send_tmdb_with_retry(|| {
        build_tmdb_get(&client, &url, api_key).query(&[
            ("append_to_response", "external_ids,content_ratings"),
            ("language", prefs.language.as_str()),
        ])
    })
    .await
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
        .find(|c| c.iso_3166_1.eq_ignore_ascii_case(&prefs.region))
        .and_then(|c| c.rating.as_deref())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .or_else(|| {
            raw.content_ratings
                .results
                .iter()
                .find(|c| c.iso_3166_1 == "US")
                .and_then(|c| c.rating.as_deref())
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_string)
        })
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
    tv_season_episodes_with_prefs(
        http,
        base_url,
        api_key,
        tmdb_id,
        season_number,
        &TmdbPreferences::default(),
    )
    .await
}

pub async fn tv_season_episodes_with_prefs(
    http: &HttpClientFactory,
    base_url: &str,
    api_key: &str,
    tmdb_id: i32,
    season_number: i32,
    prefs: &TmdbPreferences,
) -> Result<Vec<TmdbEpisodeSummary>> {
    let client = http.default_client()?;
    let url = format!(
        "{}/tv/{tmdb_id}/season/{season_number}",
        base_url.trim_end_matches('/')
    );
    let res = send_tmdb_with_retry(|| {
        build_tmdb_get(&client, &url, api_key).query(&[("language", prefs.language.as_str())])
    })
    .await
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

/// Fetch a TMDB movie collection (`/collection/{id}`) with all franchise parts.
pub async fn get_collection_details(
    http: &HttpClientFactory,
    base_url: &str,
    api_key: &str,
    collection_tmdb_id: i32,
    prefs: &TmdbPreferences,
) -> Result<TmdbCollectionDetails> {
    let client = http.default_client()?;
    let url = format!(
        "{}/collection/{collection_tmdb_id}",
        base_url.trim_end_matches('/')
    );
    let res = send_tmdb_with_retry(|| {
        build_tmdb_get(&client, &url, api_key).query(&[("language", prefs.language.as_str())])
    })
    .await
    .context("TMDB collection details failed")?;

    if !res.status().is_success() {
        bail!(
            "TMDB collection/{collection_tmdb_id} returned HTTP {}",
            res.status()
        );
    }

    let raw: TmdbCollectionDetailRaw = res
        .json()
        .await
        .map_err(|e| e.without_url())
        .context("Invalid TMDB collection JSON")?;

    let mut parts: Vec<TmdbCollectionPart> = raw
        .parts
        .into_iter()
        .map(|p| TmdbCollectionPart {
            tmdb_id: p.id,
            title: p.title,
            year: parse_year(p.release_date.as_deref()),
            overview: p.overview.filter(|s| !s.is_empty()),
            poster_url: p.poster_path.map(|path| format!("{TMDB_IMAGE_BASE}{path}")),
            release_date: p.release_date.filter(|s| !s.is_empty()),
        })
        .collect();
    parts.sort_by(|a, b| {
        a.year
            .unwrap_or(9999)
            .cmp(&b.year.unwrap_or(9999))
            .then_with(|| a.title.cmp(&b.title))
    });

    Ok(TmdbCollectionDetails {
        tmdb_id: raw.id,
        title: raw.name,
        overview: raw.overview.filter(|s| !s.is_empty()),
        poster_url: raw
            .poster_path
            .map(|path| format!("{TMDB_IMAGE_BASE}{path}")),
        backdrop_url: raw
            .backdrop_path
            .map(|path| format!("{TMDB_BACKDROP_BASE}{path}")),
        parts,
    })
}

#[derive(Deserialize)]
struct TmdbFindResponse {
    #[serde(default)]
    tv_results: Vec<TmdbMultiRaw>,
}

/// Look up a TV series on TMDB by its TVDB ID via `/find/{tvdb_id}?external_source=tvdb_id`.
pub async fn find_tv_by_tvdb_id(
    http: &HttpClientFactory,
    base_url: &str,
    api_key: &str,
    tvdb_id: i32,
    prefs: &TmdbPreferences,
) -> Result<Option<TmdbSearchResult>> {
    let client = http.default_client()?;
    let url = format!("{}/find/{tvdb_id}", base_url.trim_end_matches('/'));
    let res = send_tmdb_with_retry(|| {
        build_tmdb_get(&client, &url, api_key).query(&[
            ("external_source", "tvdb_id"),
            ("language", prefs.language.as_str()),
        ])
    })
    .await
    .context("TMDB find by TVDB ID failed")?;

    if !res.status().is_success() {
        return Ok(None);
    }

    let raw: TmdbFindResponse = res
        .json()
        .await
        .map_err(|e| e.without_url())
        .context("Invalid TMDB find JSON")?;

    Ok(raw.tv_results.into_iter().next().map(|r| {
        let title = r.name.or(r.title).unwrap_or_default();
        let year = parse_year(r.first_air_date.as_deref().or(r.release_date.as_deref()));
        TmdbSearchResult {
            tmdb_id: r.id,
            title,
            year,
            overview: r.overview.filter(|s| !s.is_empty()),
            poster_url: r
                .poster_path
                .map(|p| format!("https://image.tmdb.org/t/p/w500{p}")),
            backdrop_url: r
                .backdrop_path
                .map(|p| format!("https://image.tmdb.org/t/p/w1280{p}")),
            vote_average: r.vote_average,
        }
    }))
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TmdbEpisodeGroupSummary {
    pub id: String,
    pub name: String,
    pub description: Option<String>,
    pub group_type: i32,
    pub group_type_label: String,
    pub episode_count: i32,
    pub group_count: i32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TmdbEpisodeGroupSeason {
    pub order: i32,
    pub name: String,
    pub episodes: Vec<TmdbEpisodeSummary>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TmdbEpisodeGroupDetails {
    pub id: String,
    pub name: String,
    pub description: Option<String>,
    pub group_type: i32,
    pub group_type_label: String,
    pub groups: Vec<TmdbEpisodeGroupSeason>,
}

pub fn episode_group_type_label(group_type: i32) -> &'static str {
    match group_type {
        1 => "Original Air Date",
        2 => "Absolute",
        3 => "DVD",
        4 => "Digital",
        5 => "Story Arc",
        6 => "Production",
        7 => "TV",
        _ => "Custom",
    }
}

#[derive(Deserialize)]
struct TmdbEpisodeGroupsResponse {
    #[serde(default)]
    results: Vec<TmdbEpisodeGroupRaw>,
}

#[derive(Deserialize)]
struct TmdbEpisodeGroupRaw {
    id: String,
    name: String,
    #[serde(default)]
    description: Option<String>,
    #[serde(rename = "type", default)]
    group_type: i32,
    #[serde(default)]
    episode_count: i32,
    #[serde(default)]
    group_count: i32,
}

#[derive(Deserialize)]
struct TmdbEpisodeGroupDetailRaw {
    id: String,
    name: String,
    #[serde(default)]
    description: Option<String>,
    #[serde(rename = "type", default)]
    group_type: i32,
    #[serde(default)]
    groups: Vec<TmdbEpisodeGroupBucketRaw>,
}

#[derive(Deserialize)]
struct TmdbEpisodeGroupBucketRaw {
    #[serde(default)]
    order: i32,
    name: String,
    #[serde(default)]
    episodes: Vec<TmdbEpisodeGroupItemRaw>,
}

#[derive(Deserialize)]
struct TmdbEpisodeGroupItemRaw {
    #[serde(default)]
    order: i32,
    #[serde(default)]
    episode_number: i32,
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    overview: Option<String>,
    #[serde(default)]
    air_date: Option<String>,
    #[serde(default)]
    runtime: Option<i32>,
}

/// List community-curated TMDB Episode Groups for a TV series (Absolute, DVD, Story Arc, etc.).
pub async fn tv_episode_groups(
    http: &HttpClientFactory,
    base_url: &str,
    api_key: &str,
    tmdb_id: i32,
) -> Result<Vec<TmdbEpisodeGroupSummary>> {
    let client = http.default_client()?;
    let url = format!("{}/tv/{tmdb_id}/episode_groups", base_url.trim_end_matches('/'));
    let res = send_tmdb_with_retry(|| build_tmdb_get(&client, &url, api_key))
        .await
        .context("TMDB episode groups request failed")?;

    if !res.status().is_success() {
        bail!(
            "TMDB tv/{tmdb_id}/episode_groups returned HTTP {}",
            res.status()
        );
    }

    let raw: TmdbEpisodeGroupsResponse = res
        .json()
        .await
        .map_err(|e| e.without_url())
        .context("Invalid TMDB episode groups JSON")?;

    Ok(raw
        .results
        .into_iter()
        .map(|g| TmdbEpisodeGroupSummary {
            id: g.id,
            name: g.name,
            description: g.description.filter(|s| !s.trim().is_empty()),
            group_type: g.group_type,
            group_type_label: episode_group_type_label(g.group_type).to_string(),
            episode_count: g.episode_count,
            group_count: g.group_count,
        })
        .collect())
}

/// Fetch full season/episode layout for a specific TMDB Episode Group ID.
pub async fn tv_episode_group_details(
    http: &HttpClientFactory,
    base_url: &str,
    api_key: &str,
    group_id: &str,
    prefs: &TmdbPreferences,
) -> Result<TmdbEpisodeGroupDetails> {
    let trimmed = group_id.trim();
    if trimmed.is_empty()
        || !trimmed
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
    {
        bail!("Invalid episode group ID");
    }
    let client = http.default_client()?;
    let url = format!("{}/tv/episode_group/{trimmed}", base_url.trim_end_matches('/'));
    let res = send_tmdb_with_retry(|| {
        build_tmdb_get(&client, &url, api_key).query(&[("language", prefs.language.as_str())])
    })
    .await
    .context("TMDB episode group detail request failed")?;

    if !res.status().is_success() {
        bail!("TMDB tv/episode_group/{trimmed} returned HTTP {}", res.status());
    }

    let raw: TmdbEpisodeGroupDetailRaw = res
        .json()
        .await
        .map_err(|e| e.without_url())
        .context("Invalid TMDB episode group detail JSON")?;

    let mut groups: Vec<TmdbEpisodeGroupSeason> = raw
        .groups
        .into_iter()
        .map(|mut bucket| {
            bucket.episodes.sort_by_key(|e| (e.order, e.episode_number));
            let season_num = bucket.order.max(0);
            let episodes = bucket
                .episodes
                .into_iter()
                .enumerate()
                .map(|(idx, e)| TmdbEpisodeSummary {
                    season_number: season_num,
                    episode_number: (idx as i32) + 1,
                    title: e.name.filter(|s| !s.is_empty()),
                    overview: e.overview.filter(|s| !s.is_empty()),
                    air_date: e.air_date.filter(|s| !s.is_empty()),
                    runtime_mins: e.runtime.filter(|&r| r > 0),
                })
                .collect();
            TmdbEpisodeGroupSeason {
                order: season_num,
                name: bucket.name,
                episodes,
            }
        })
        .collect();
    groups.sort_by_key(|g| g.order);

    Ok(TmdbEpisodeGroupDetails {
        id: raw.id,
        name: raw.name,
        description: raw.description.filter(|s| !s.trim().is_empty()),
        group_type: raw.group_type,
        group_type_label: episode_group_type_label(raw.group_type).to_string(),
        groups,
    })
}

fn is_v4_bearer_token(key: &str) -> bool {
    let trimmed = key.trim();
    trimmed.len() > 60 && trimmed.contains('.')
}

/// Supports both TMDB v3 API keys (query param) and v4 Read Access Tokens (Bearer JWT).
fn build_tmdb_get(client: &reqwest::Client, url: &str, key: &str) -> reqwest::RequestBuilder {
    let trimmed = key.trim();
    if is_v4_bearer_token(trimmed) {
        client.get(url).bearer_auth(trimmed)
    } else {
        client.get(url).query(&[("api_key", trimmed)])
    }
}

/// Sends a TMDB GET request with automatic HTTP 429 (`Retry-After`) backoff (up to 2 retries).
async fn send_tmdb_with_retry<F>(make_req: F) -> Result<reqwest::Response>
where
    F: Fn() -> reqwest::RequestBuilder,
{
    for attempt in 0..3 {
        let res = make_req()
            .send()
            .await
            .map_err(|e| e.without_url())?;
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
                "TMDB rate-limited (HTTP 429); backing off"
            );
            tokio::time::sleep(std::time::Duration::from_secs(wait_secs)).await;
            continue;
        }
        return Ok(res);
    }
    unreachable!()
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

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TmdbDiscoverEntry {
    pub tmdb_id: i32,
    /// `"movies"` | `"tv"`
    pub media_type: String,
    pub title: String,
    pub year: Option<i32>,
    pub release_date: Option<String>,
    pub overview: Option<String>,
    pub poster_url: Option<String>,
    pub backdrop_url: Option<String>,
    pub vote_average: Option<f64>,
    pub popularity: f64,
}

#[derive(Debug, Deserialize)]
struct TmdbDiscoverPaged {
    #[serde(default)]
    results: Vec<TmdbDiscoverRaw>,
}

#[derive(Debug, Deserialize)]
struct TmdbDiscoverRaw {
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
    #[serde(default)]
    popularity: f64,
}

fn map_discover_raw(raw: TmdbDiscoverRaw, default_media_type: &str) -> Option<TmdbDiscoverEntry> {
    let mt = match raw.media_type.as_deref() {
        Some("movie") => "movies",
        Some("tv") => "tv",
        Some("person") => return None,
        _ => default_media_type,
    };
    let title = raw
        .title
        .or(raw.name)
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())?;
    let release_date = raw
        .release_date
        .or(raw.first_air_date)
        .filter(|s| !s.trim().is_empty());
    let year = parse_year(release_date.as_deref());
    Some(TmdbDiscoverEntry {
        tmdb_id: raw.id,
        media_type: mt.to_string(),
        title,
        year,
        release_date,
        overview: raw.overview.filter(|s| !s.trim().is_empty()),
        poster_url: raw.poster_path.map(|p| format!("{TMDB_IMAGE_BASE}{p}")),
        backdrop_url: raw.backdrop_path.map(|p| format!("{TMDB_BACKDROP_BASE}{p}")),
        vote_average: raw.vote_average.filter(|&v| v > 0.0),
        popularity: raw.popularity,
    })
}

/// Fetch a curated TMDB discovery shelf (`trending`, `digital`, `theaters`, `physical`, `upcoming`, `tv`).
pub async fn fetch_discover_shelf(
    http: &HttpClientFactory,
    base_url: &str,
    api_key: &str,
    shelf: &str,
    page: u32,
    prefs: &TmdbPreferences,
) -> Result<Vec<TmdbDiscoverEntry>> {
    let client = http.default_client()?;
    let base = base_url.trim_end_matches('/');
    let today = chrono::Utc::now().date_naive();
    let page_str = page.max(1).to_string();
    let adult_str = if prefs.include_adult { "true" } else { "false" };

    let (path, default_mt, extra_params): (&str, &str, Vec<(&str, String)>) = match shelf {
        "trending" => ("/trending/all/week", "movies", vec![]),
        "digital" => (
            "/discover/movie",
            "movies",
            vec![
                ("with_release_type", "4".to_string()),
                ("release_date.lte", today.format("%Y-%m-%d").to_string()),
                (
                    "release_date.gte",
                    (today - chrono::Duration::days(90))
                        .format("%Y-%m-%d")
                        .to_string(),
                ),
                ("sort_by", "popularity.desc".to_string()),
                ("vote_count.gte", "20".to_string()),
            ],
        ),
        "theaters" => (
            "/discover/movie",
            "movies",
            vec![
                ("with_release_type", "3".to_string()),
                ("release_date.lte", today.format("%Y-%m-%d").to_string()),
                (
                    "release_date.gte",
                    (today - chrono::Duration::days(60))
                        .format("%Y-%m-%d")
                        .to_string(),
                ),
                ("sort_by", "popularity.desc".to_string()),
                ("vote_count.gte", "15".to_string()),
            ],
        ),
        "physical" => (
            "/discover/movie",
            "movies",
            vec![
                ("with_release_type", "5".to_string()),
                ("release_date.lte", today.format("%Y-%m-%d").to_string()),
                (
                    "release_date.gte",
                    (today - chrono::Duration::days(120))
                        .format("%Y-%m-%d")
                        .to_string(),
                ),
                ("sort_by", "popularity.desc".to_string()),
                ("vote_count.gte", "20".to_string()),
            ],
        ),
        "upcoming" => ("/movie/upcoming", "movies", vec![]),
        "tv" => ("/trending/tv/week", "tv", vec![]),
        _ => ("/trending/all/week", "movies", vec![]),
    };

    let url = format!("{base}{path}");
    let res = send_tmdb_with_retry(|| {
        let mut req = build_tmdb_get(&client, &url, api_key).query(&[
            ("language", prefs.language.as_str()),
            ("region", prefs.region.as_str()),
            ("include_adult", adult_str),
            ("page", page_str.as_str()),
        ]);
        for (k, v) in &extra_params {
            req = req.query(&[(*k, v.as_str())]);
        }
        req
    })
    .await
    .with_context(|| format!("TMDB discover shelf '{shelf}' failed"))?;

    if !res.status().is_success() {
        bail!("TMDB discover shelf '{shelf}' returned HTTP {}", res.status());
    }
    let data: TmdbDiscoverPaged = res
        .json()
        .await
        .map_err(|e| e.without_url())
        .context("Invalid TMDB discover JSON")?;

    Ok(data
        .results
        .into_iter()
        .filter_map(|r| map_discover_raw(r, default_mt))
        .collect())
}

/// Fetch TMDB recommendations for a single movie or TV show seed.
pub async fn fetch_recommendations(
    http: &HttpClientFactory,
    base_url: &str,
    api_key: &str,
    media_type: &str,
    tmdb_id: i32,
    prefs: &TmdbPreferences,
) -> Result<Vec<TmdbDiscoverEntry>> {
    let client = http.default_client()?;
    let base = base_url.trim_end_matches('/');
    let kind = if media_type.eq_ignore_ascii_case("movies") {
        "movie"
    } else {
        "tv"
    };
    let default_mt = if kind == "movie" { "movies" } else { "tv" };
    let url = format!("{base}/{kind}/{tmdb_id}/recommendations");
    let res = send_tmdb_with_retry(|| {
        build_tmdb_get(&client, &url, api_key).query(&[
            ("language", prefs.language.as_str()),
            ("page", "1"),
        ])
    })
    .await
    .with_context(|| format!("TMDB recommendations for {kind}/{tmdb_id} failed"))?;

    if !res.status().is_success() {
        return Ok(Vec::new());
    }
    let data: TmdbDiscoverPaged = res
        .json()
        .await
        .map_err(|e| e.without_url())
        .context("Invalid TMDB recommendations JSON")?;

    Ok(data
        .results
        .into_iter()
        .filter_map(|r| map_discover_raw(r, default_mt))
        .collect())
}

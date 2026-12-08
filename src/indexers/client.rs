use std::collections::{HashMap, VecDeque};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail};
use chrono::{DateTime, Utc};
use quick_xml::{Reader, events::Event};
use url::Url;

use crate::{db::entities::indexers, http_client::HttpClientFactory};

use super::{IndexerCapabilities, IndexerCategory, RawRelease, SearchQueryParams};

static INDEXER_RATE_LIMITER: OnceLock<Mutex<HashMap<String, VecDeque<Instant>>>> = OnceLock::new();

fn check_indexer_rate_limit(indexer_id: &str, max_per_min: i32) -> Result<()> {
    if max_per_min <= 0 {
        return Ok(());
    }
    let map = INDEXER_RATE_LIMITER.get_or_init(|| Mutex::new(HashMap::new()));
    let mut guard = map.lock().unwrap_or_else(|e| e.into_inner());
    let now = Instant::now();
    let window = Duration::from_secs(60);
    let q = guard.entry(indexer_id.to_string()).or_default();
    while q.front().is_some_and(|t| now.duration_since(*t) >= window) {
        q.pop_front();
    }
    if q.len() >= max_per_min as usize {
        bail!("Indexer rate limit reached ({max_per_min} queries/min)");
    }
    q.push_back(now);
    Ok(())
}

const SENSITIVE_QUERY_KEYS: &[&str] = &[
    "apikey",
    "api_key",
    "passkey",
    "torrent_pass",
    "authkey",
    "rsskey",
    "token",
    "access_token",
    "key",
    "secret",
    "password",
    "pwd",
    "auth",
];

/// Redact sensitive key=value pairs in an `additional_params` string (e.g. `&passkey=secret&freeleech=1`).
pub fn redact_additional_params(raw: &str) -> String {
    raw.split('&')
        .filter(|part| !part.trim().is_empty())
        .map(|part| {
            if let Some((k, _)) = part.split_once('=') {
                let kl = k.trim().to_ascii_lowercase();
                if SENSITIVE_QUERY_KEYS.contains(&kl.as_str()) {
                    format!("{}=REDACTED", k.trim())
                } else {
                    part.to_string()
                }
            } else {
                part.to_string()
            }
        })
        .collect::<Vec<_>>()
        .join("&")
}

/// Redact credentials and sensitive query parameters (e.g. `apikey`, `passkey`) from a URL
/// before returning it to clients or logging it.
pub fn redact_url_secrets(raw: &str) -> String {
    let Ok(mut parsed) = Url::parse(raw) else {
        return raw.to_string();
    };
    let _ = parsed.set_username("");
    let _ = parsed.set_password(None);

    let pairs: Vec<(String, String)> = parsed
        .query_pairs()
        .map(|(k, v)| {
            let lower = k.to_ascii_lowercase();
            if SENSITIVE_QUERY_KEYS.contains(&lower.as_str()) {
                (k.into_owned(), "REDACTED".to_string())
            } else {
                (k.into_owned(), v.into_owned())
            }
        })
        .collect();

    if pairs.is_empty() {
        parsed.set_query(None);
    } else {
        let mut ser = parsed.query_pairs_mut();
        ser.clear();
        for (k, v) in pairs {
            ser.append_pair(&k, &v);
        }
    }

    parsed.to_string()
}

/// Build the canonical Newznab/Torznab API URL from a configured base URL and custom API path.
pub fn build_api_url(base_url: &str) -> String {
    build_api_url_with_path(base_url, "/api")
}

pub fn build_api_url_with_path(base_url: &str, api_path: &str) -> String {
    let trimmed = base_url.trim().trim_end_matches('/');
    let raw_path = api_path.trim();
    let clean_path = if raw_path.is_empty() {
        "/api".to_string()
    } else if raw_path.starts_with('/') {
        raw_path.trim_end_matches('/').to_string()
    } else {
        format!("/{}", raw_path.trim_end_matches('/'))
    };
    if clean_path.is_empty() || trimmed.ends_with(&clean_path) {
        trimmed.to_string()
    } else {
        format!("{trimmed}{clean_path}")
    }
}

fn parse_additional_params(raw: Option<&str>) -> Vec<(String, String)> {
    let Some(s) = raw.map(str::trim).filter(|s| !s.is_empty()) else {
        return Vec::new();
    };
    let s = s.trim_start_matches('?').trim_start_matches('&');
    url::form_urlencoded::parse(s.as_bytes())
        .filter(|(k, _)| {
            let lower = k.to_ascii_lowercase();
            !lower.is_empty() && lower != "t" && lower != "apikey"
        })
        .map(|(k, v)| (k.into_owned(), v.into_owned()))
        .collect()
}

/// Probe an indexer via `?t=caps` (or direct RSS feed for `torrent_rss`) and parse capabilities.
pub async fn test_indexer(
    http: &HttpClientFactory,
    base_url: &str,
    api_key: Option<&str>,
) -> Result<IndexerCapabilities> {
    test_indexer_with_options(http, "newznab", base_url, "/api", api_key, false).await
}

pub async fn test_indexer_with_options(
    http: &HttpClientFactory,
    protocol: &str,
    base_url: &str,
    api_path: &str,
    api_key: Option<&str>,
    allow_insecure_tls: bool,
) -> Result<IndexerCapabilities> {
    let client = http.build(allow_insecure_tls, None)?;

    if protocol.eq_ignore_ascii_case("torrent_rss") {
        let url = base_url.trim();
        let res = client
            .get(url)
            .header("User-Agent", "Marquee/0.1")
            .send()
            .await
            .map_err(|e| e.without_url())
            .with_context(|| format!("Failed to reach RSS feed at {}", redact_url_secrets(url)))?;
        if !res.status().is_success() {
            bail!("RSS feed returned HTTP {}", res.status());
        }
        let xml = res
            .text()
            .await
            .map_err(|e| e.without_url())
            .context("Failed to read RSS feed XML")?;
        let items = parse_rss_xml(&xml, "test", "Torrent RSS", "torrent_rss")?;
        return Ok(IndexerCapabilities {
            server_title: Some(format!("Torrent RSS Feed ({} items)", items.len())),
            search_available: false,
            movie_search_available: false,
            tv_search_available: false,
            categories: Vec::new(),
        });
    }

    let url = build_api_url_with_path(base_url, api_path);
    let mut params: Vec<(&str, String)> = vec![("t", "caps".to_string())];
    if let Some(key) = api_key.map(str::trim).filter(|k| !k.is_empty()) {
        params.push(("apikey", key.to_string()));
    }

    let res = client
        .get(&url)
        .query(&params)
        .header("User-Agent", "Marquee/0.1")
        .send()
        .await
        .map_err(|e| e.without_url())
        .with_context(|| format!("Failed to connect to indexer at {}", redact_url_secrets(&url)))?;

    if !res.status().is_success() {
        bail!("Indexer returned HTTP {}", res.status());
    }

    let xml = res
        .text()
        .await
        .map_err(|e| e.without_url())
        .context("Failed to read indexer caps XML")?;
    check_newznab_error(&xml)?;
    parse_caps_xml(&xml)
}

/// Execute a Newznab/Torznab search query (or direct Torrent RSS fetch) and parse the returned RSS XML items.
///
/// When a structured external-ID search (`tvdbid`/`imdbid`/`tmdbid`) returns 0 releases and a
/// title `query` is available, automatically falls back to a title-based search (and for TV
/// season/episode searches, a `t=search` `"Title S01E01"` / `"Title S01"` fallback) so indexers
/// or Prowlarr proxies that don't index a show under those IDs still return results.
/// Maximum wall-clock duration allowed for a single indexer search across primary + fallback queries
/// so one slow/stalled tracker cannot push the HTTP request past the 30s timeout or proxy read timeout.
const INDEXER_SEARCH_TIMEOUT: Duration = Duration::from_secs(20);

pub async fn search_indexer(
    http: &HttpClientFactory,
    indexer: &indexers::Model,
    api_key: Option<&str>,
    query: &SearchQueryParams,
) -> Result<Vec<RawRelease>> {
    match tokio::time::timeout(
        INDEXER_SEARCH_TIMEOUT,
        search_indexer_inner(http, indexer, api_key, query),
    )
    .await
    {
        Ok(res) => res,
        Err(_) => bail!(
            "Indexer '{}' search timed out after {}s",
            indexer.name,
            INDEXER_SEARCH_TIMEOUT.as_secs()
        ),
    }
}

async fn search_indexer_inner(
    http: &HttpClientFactory,
    indexer: &indexers::Model,
    api_key: Option<&str>,
    query: &SearchQueryParams,
) -> Result<Vec<RawRelease>> {
    let client = http.build(indexer.allow_insecure_tls, None)?;

    if indexer.protocol.eq_ignore_ascii_case("torrent_rss") {
        check_indexer_rate_limit(&indexer.id, indexer.rate_limit_per_min)?;
        let url = indexer.base_url.trim();
        let res = client
            .get(url)
            .header("User-Agent", "Marquee/0.1")
            .send()
            .await
            .map_err(|e| e.without_url())
            .with_context(|| format!("Indexer '{}' RSS fetch failed", indexer.name))?;
        if !res.status().is_success() {
            bail!("Indexer '{}' returned HTTP {}", indexer.name, res.status());
        }
        let xml = res
            .text()
            .await
            .map_err(|e| e.without_url())
            .with_context(|| format!("Failed to read RSS XML from '{}'", indexer.name))?;
        let mut releases = parse_rss_xml(&xml, &indexer.id, &indexer.name, "torznab")?;
        if let Some(q) = query.query.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
            let needle = q.to_ascii_lowercase();
            releases.retain(|r| r.title.to_ascii_lowercase().contains(&needle));
        }
        return Ok(releases);
    }

    let url = build_api_url_with_path(&indexer.base_url, &indexer.api_path);

    let search_type = if query.search_type.is_empty() {
        "search"
    } else {
        query.search_type.as_str()
    };

    let has_imdb = query.imdb_id.as_deref().map(str::trim).is_some_and(|s| !s.is_empty());
    let has_tmdb = query.tmdb_id.is_some();
    let has_tvdb = query.tvdb_id.is_some();
    let has_media_id = match search_type {
        "movie" => has_imdb || has_tmdb,
        "tvsearch" => has_tvdb || has_imdb || has_tmdb,
        _ => false,
    };

    let cats = resolve_search_categories(indexer, query, search_type);
    let trimmed_title = query.query.as_deref().map(str::trim).filter(|s| !s.is_empty());

    let mut params: Vec<(&str, String)> = vec![("t", search_type.to_string())];
    if let Some(key) = api_key.map(str::trim).filter(|k| !k.is_empty()) {
        params.push(("apikey", key.to_string()));
    }

    // Only send free-text `q` when no structured external ID is available for the search type,
    // because many Newznab/Torznab indexers treat `q` as an extra strict filter alongside IDs.
    if !has_media_id && let Some(q) = trimmed_title {
        params.push(("q", q.to_string()));
    }
    if let Some(imdb) = query.imdb_id.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        let stripped = imdb
            .strip_prefix("tt")
            .or_else(|| imdb.strip_prefix("TT"))
            .or_else(|| imdb.strip_prefix("Tt"))
            .or_else(|| imdb.strip_prefix("tT"))
            .unwrap_or(imdb);
        if !stripped.is_empty() {
            params.push(("imdbid", stripped.to_string()));
        }
    }
    if let Some(tmdb) = query.tmdb_id {
        params.push(("tmdbid", tmdb.to_string()));
    }
    if search_type != "movie"
        && let Some(tvdb) = query.tvdb_id
    {
        params.push(("tvdbid", tvdb.to_string()));
    }
    if let Some(season) = query.season {
        params.push(("season", season.to_string()));
    }
    if let Some(ep) = query.episode {
        params.push(("ep", ep.to_string()));
    }
    append_common_query_params(&mut params, &cats, query.limit);

    // If the primary structured query fails with Newznab 201/202 (unsupported param/function),
    // fall through to text fallbacks rather than aborting immediately.
    let primary_res = execute_indexer_query(&client, &url, indexer, &params, "primary").await;
    let releases = match primary_res {
        Ok(list) if !list.is_empty() => return Ok(list),
        Ok(list) => list,
        Err(err) => {
            let msg = err.to_string();
            let is_unsupported_param = msg.contains("(code 201)")
                || msg.contains("(code 202)")
                || msg.contains("error 201")
                || msg.contains("error 202")
                || msg.contains("code=\"201\"")
                || msg.contains("code=\"202\"");
            if is_unsupported_param && trimmed_title.is_some() {
                tracing::debug!(
                    indexer = %indexer.name,
                    error = %msg,
                    "primary structured query unsupported; falling back to title search"
                );
                Vec::new()
            } else {
                return Err(err);
            }
        }
    };

    // Fallback #1: If an ID-only search returned 0 results and we have a title, retry with `q`.
    // Include movie year when available to prevent matching unrelated remakes/sequels.
    if has_media_id && let Some(title) = trimmed_title {
        let mut fallback_params: Vec<(&str, String)> = vec![("t", search_type.to_string())];
        if let Some(key) = api_key.map(str::trim).filter(|k| !k.is_empty()) {
            fallback_params.push(("apikey", key.to_string()));
        }
        let fallback_q = if search_type == "movie"
            && let Some(yr) = query.year
            && !title.contains(&yr.to_string())
        {
            format!("{title} {yr}")
        } else {
            title.to_string()
        };
        fallback_params.push(("q", fallback_q));
        if let Some(season) = query.season {
            fallback_params.push(("season", season.to_string()));
        }
        if let Some(ep) = query.episode {
            fallback_params.push(("ep", ep.to_string()));
        }
        append_common_query_params(&mut fallback_params, &cats, query.limit);

        let fallback_releases =
            execute_indexer_query(&client, &url, indexer, &fallback_params, "title_fallback")
                .await?;
        if !fallback_releases.is_empty() {
            return Ok(fallback_releases);
        }
    }

    // Fallback #2: For TV season/episode searches that still returned 0, try generic `t=search`
    // with `q="<title> S01E01"` or `"<title> S01"` (some Newznab/Torznab indexers only match text).
    if search_type == "tvsearch"
        && let (Some(title), Some(season)) = (trimmed_title, query.season)
    {
        let text_q = match query.episode {
            Some(ep) => format!("{title} S{season:02}E{ep:02}"),
            None => format!("{title} S{season:02}"),
        };
        let mut text_params: Vec<(&str, String)> = vec![("t", "search".to_string())];
        if let Some(key) = api_key.map(str::trim).filter(|k| !k.is_empty()) {
            text_params.push(("apikey", key.to_string()));
        }
        text_params.push(("q", text_q));
        append_common_query_params(&mut text_params, &cats, query.limit);

        let text_releases =
            execute_indexer_query(&client, &url, indexer, &text_params, "tv_text_fallback").await?;
        if !text_releases.is_empty() {
            return Ok(text_releases);
        }
    }

    Ok(releases)
}

fn resolve_search_categories(
    indexer: &indexers::Model,
    query: &SearchQueryParams,
    search_type: &str,
) -> Vec<i32> {
    if !query.categories.is_empty() {
        return query.categories.clone();
    }
    let configured = serde_json::from_str::<Vec<i32>>(&indexer.categories_json).unwrap_or_default();
    let filtered: Vec<i32> = match search_type {
        "movie" => configured
            .iter()
            .copied()
            .filter(|c| (2000..3000).contains(c))
            .collect(),
        "tvsearch" => configured
            .iter()
            .copied()
            .filter(|c| (5000..6000).contains(c))
            .collect(),
        _ => configured
            .iter()
            .copied()
            .filter(|c| (2000..3000).contains(c) || (5000..6000).contains(c))
            .collect(),
    };
    if filtered.is_empty() {
        configured
    } else {
        filtered
    }
}

fn append_common_query_params(
    params: &mut Vec<(&str, String)>,
    cats: &[i32],
    limit: Option<usize>,
) {
    if !cats.is_empty() {
        let joined = cats
            .iter()
            .map(i32::to_string)
            .collect::<Vec<_>>()
            .join(",");
        params.push(("cat", joined));
    }
    if let Some(limit) = limit {
        params.push(("limit", limit.to_string()));
    }
}

async fn execute_indexer_query(
    client: &reqwest::Client,
    url: &str,
    indexer: &indexers::Model,
    params: &[(&str, String)],
    stage: &'static str,
) -> Result<Vec<RawRelease>> {
    check_indexer_rate_limit(&indexer.id, indexer.rate_limit_per_min)?;

    let extra = parse_additional_params(indexer.additional_params.as_deref());
    let mut all_params: Vec<(String, String)> = params
        .iter()
        .map(|(k, v)| ((*k).to_string(), v.clone()))
        .collect();
    all_params.extend(extra);

    let debug_params: String = all_params
        .iter()
        .filter(|(k, _)| !SENSITIVE_QUERY_KEYS.contains(&k.to_ascii_lowercase().as_str()))
        .map(|(k, v)| format!("{k}={v}"))
        .collect::<Vec<_>>()
        .join("&");

    let res = client
        .get(url)
        .query(&all_params)
        .header("User-Agent", "Marquee/0.1")
        .send()
        .await
        .map_err(|e| e.without_url())
        .with_context(|| format!("Indexer '{}' request failed", indexer.name))?;

    if !res.status().is_success() {
        bail!("Indexer '{}' returned HTTP {}", indexer.name, res.status());
    }

    let xml = res
        .text()
        .await
        .map_err(|e| e.without_url())
        .with_context(|| format!("Failed to read XML from '{}'", indexer.name))?;
    check_newznab_error(&xml)?;
    let mut releases = parse_rss_xml(&xml, &indexer.id, &indexer.name, &indexer.protocol)?;

    // Enforce Usenet maximum retention (days) when configured.
    if indexer.protocol.eq_ignore_ascii_case("newznab")
        && let Some(max_days) = indexer.retention_days.filter(|&d| d > 0)
    {
        let max_hours = f64::from(max_days) * 24.0;
        releases.retain(|r| r.age_hours.is_none_or(|h| h <= max_hours));
    }

    tracing::debug!(
        indexer = %indexer.name,
        stage,
        params = %debug_params,
        results = releases.len(),
        "indexer search query completed"
    );
    Ok(releases)
}

/// Detect standard Newznab/Torznab `<error code="..." description="..."/>` responses.
fn check_newznab_error(xml: &str) -> Result<()> {
    let mut reader = Reader::from_str(xml);
    reader.config_mut().trim_text(true);
    let mut buf = Vec::new();
    loop {
        match reader.read_event_into(&mut buf) {
            Ok(Event::Start(e)) | Ok(Event::Empty(e)) => {
                if local_name(e.name().as_ref()).eq_ignore_ascii_case("error") {
                    let mut code = String::new();
                    let mut desc = String::new();
                    for attr in e.attributes().flatten() {
                        let key = local_name(attr.key.as_ref());
                        let val = attr
                            .normalized_value(quick_xml::XmlVersion::Implicit1_0)
                            .unwrap_or_default()
                            .to_string();
                        if key.eq_ignore_ascii_case("code") {
                            code = val;
                        } else if key.eq_ignore_ascii_case("description") {
                            desc = val;
                        }
                    }
                    bail!("Indexer error (code {code}): {desc}");
                }
            }
            Ok(Event::Eof) => break,
            Err(err) => bail!("Malformed XML from indexer: {err}"),
            _ => {}
        }
        buf.clear();
    }
    Ok(())
}

pub fn parse_caps_xml(xml: &str) -> Result<IndexerCapabilities> {
    let mut reader = Reader::from_str(xml);
    reader.config_mut().trim_text(true);
    let mut buf = Vec::new();
    let mut caps = IndexerCapabilities::default();

    loop {
        match reader.read_event_into(&mut buf) {
            Ok(Event::Start(e)) | Ok(Event::Empty(e)) => {
                let tag = local_name(e.name().as_ref()).to_ascii_lowercase();
                match tag.as_str() {
                    "server" => {
                        caps.server_title =
                            attr_str(&e, "title").filter(|s| !s.trim().is_empty());
                    }
                    "search" => {
                        caps.search_available = attr_str(&e, "available")
                            .is_some_and(|v| v.eq_ignore_ascii_case("yes"));
                    }
                    "movie-search" => {
                        caps.movie_search_available = attr_str(&e, "available")
                            .is_some_and(|v| v.eq_ignore_ascii_case("yes"));
                    }
                    "tv-search" => {
                        caps.tv_search_available = attr_str(&e, "available")
                            .is_some_and(|v| v.eq_ignore_ascii_case("yes"));
                    }
                    "category" | "subcat" => {
                        if let (Some(id_s), Some(name)) = (attr_str(&e, "id"), attr_str(&e, "name"))
                            && let Ok(id) = id_s.parse::<i32>()
                        {
                            caps.categories.push(IndexerCategory { id, name });
                        }
                    }
                    _ => {}
                }
            }
            Ok(Event::Eof) => break,
            Err(err) => bail!("Failed to parse caps XML: {err}"),
            _ => {}
        }
        buf.clear();
    }

    Ok(caps)
}

pub fn parse_rss_xml(
    xml: &str,
    indexer_id: &str,
    indexer_name: &str,
    protocol: &str,
) -> Result<Vec<RawRelease>> {
    let mut reader = Reader::from_str(xml);
    reader.config_mut().trim_text(true);
    let mut buf = Vec::new();
    let mut releases = Vec::new();

    let mut in_item = false;
    let mut current_tag = String::new();
    let mut current_text = String::new();

    let mut title = String::new();
    let mut guid = String::new();
    let mut link = String::new();
    let mut enclosure_url = String::new();
    let mut info_url: Option<String> = None;
    let mut size_bytes: Option<u64> = None;
    let mut publish_date: Option<String> = None;
    let mut categories: Vec<i32> = Vec::new();
    let mut seeders: Option<i32> = None;
    let mut peers: Option<i32> = None;
    let mut download_volume_factor: Option<f64> = None;
    let mut indexer_flags: Vec<String> = Vec::new();
    let mut language: Option<String> = None;
    let mut imdb_id: Option<String> = None;
    let mut tmdb_id: Option<i32> = None;
    let mut tvdb_id: Option<i32> = None;

    loop {
        match reader.read_event_into(&mut buf) {
            Ok(Event::Start(e)) => {
                let tag = local_name(e.name().as_ref()).to_ascii_lowercase();
                if tag == "item" {
                    in_item = true;
                    title.clear();
                    guid.clear();
                    link.clear();
                    enclosure_url.clear();
                    info_url = None;
                    size_bytes = None;
                    publish_date = None;
                    categories.clear();
                    seeders = None;
                    peers = None;
                    download_volume_factor = None;
                    indexer_flags.clear();
                    language = None;
                    imdb_id = None;
                    tmdb_id = None;
                    tvdb_id = None;
                } else if in_item {
                    handle_item_attrs(
                        &tag,
                        &e,
                        &mut enclosure_url,
                        &mut size_bytes,
                        &mut categories,
                        &mut seeders,
                        &mut peers,
                        &mut download_volume_factor,
                        &mut indexer_flags,
                        &mut language,
                        &mut imdb_id,
                        &mut tmdb_id,
                        &mut tvdb_id,
                    );
                    current_tag = tag;
                    current_text.clear();
                }
            }
            Ok(Event::Empty(e)) => {
                if in_item {
                    let tag = local_name(e.name().as_ref()).to_ascii_lowercase();
                    handle_item_attrs(
                        &tag,
                        &e,
                        &mut enclosure_url,
                        &mut size_bytes,
                        &mut categories,
                        &mut seeders,
                        &mut peers,
                        &mut download_volume_factor,
                        &mut indexer_flags,
                        &mut language,
                        &mut imdb_id,
                        &mut tmdb_id,
                        &mut tvdb_id,
                    );
                }
            }
            Ok(Event::Text(e)) => {
                if in_item && !current_tag.is_empty() {
                    current_text.push_str(e.as_ref());
                }
            }
            Ok(Event::GeneralRef(e)) => {
                if in_item && !current_tag.is_empty() {
                    if let Ok(Some(ch)) = e.resolve_char_ref() {
                        current_text.push(ch);
                    } else if let Some(s) = quick_xml::escape::resolve_xml_entity(e.as_ref()) {
                        current_text.push_str(s);
                    }
                }
            }
            Ok(Event::CData(e)) => {
                if in_item && !current_tag.is_empty() {
                    current_text.push_str(e.as_ref());
                }
            }
            Ok(Event::End(e)) => {
                let tag = local_name(e.name().as_ref()).to_ascii_lowercase();
                if in_item && !current_tag.is_empty() && tag == current_tag {
                    let trimmed = current_text.trim();
                    if !trimmed.is_empty() {
                        match current_tag.as_str() {
                            "title" => title = trimmed.to_string(),
                            "guid" => guid = trimmed.to_string(),
                            "link" => link = trimmed.to_string(),
                            "comments" => info_url = Some(trimmed.to_string()),
                            "pubdate" => publish_date = Some(trimmed.to_string()),
                            "size" => {
                                if let Ok(s) = trimmed.parse::<u64>()
                                    && s > 0
                                {
                                    size_bytes = Some(s);
                                }
                            }
                            _ => {}
                        }
                    }
                    current_text.clear();
                }
                if tag == "item" && in_item {
                    in_item = false;
                    if !title.is_empty() {
                        let dl_url = if !enclosure_url.is_empty() {
                            enclosure_url.clone()
                        } else {
                            link.clone()
                        };
                        if dl_url.trim().is_empty() {
                            current_tag.clear();
                            buf.clear();
                            continue;
                        }
                        let final_guid = if !guid.is_empty() {
                            guid.clone()
                        } else {
                            dl_url.clone()
                        };
                        let age_hours = publish_date.as_deref().and_then(compute_age_hours);
                        releases.push(RawRelease {
                            indexer_id: indexer_id.to_string(),
                            indexer_name: indexer_name.to_string(),
                            protocol: protocol.to_string(),
                            title: title.clone(),
                            guid: final_guid,
                            download_url: dl_url,
                            info_url: info_url.clone(),
                            size_bytes,
                            publish_date: publish_date.clone(),
                            age_hours,
                            categories: categories.clone(),
                            seeders,
                            peers,
                            download_volume_factor,
                            is_freeleech: download_volume_factor.is_some_and(|f| f <= 0.0)
                                || indexer_flags
                                    .iter()
                                    .any(|f| f.eq_ignore_ascii_case("G_Freeleech")),
                            indexer_flags: indexer_flags.clone(),
                            language: language.clone(),
                            imdb_id: imdb_id.clone(),
                            tmdb_id,
                            tvdb_id,
                        });
                    }
                }
                current_tag.clear();
            }
            Ok(Event::Eof) => break,
            Err(err) => bail!("Failed to parse RSS XML: {err}"),
            _ => {}
        }
        buf.clear();
    }

    Ok(releases)
}

#[allow(clippy::too_many_arguments)]
fn handle_item_attrs(
    tag: &str,
    e: &quick_xml::events::BytesStart<'_>,
    enclosure_url: &mut String,
    size_bytes: &mut Option<u64>,
    categories: &mut Vec<i32>,
    seeders: &mut Option<i32>,
    peers: &mut Option<i32>,
    download_volume_factor: &mut Option<f64>,
    indexer_flags: &mut Vec<String>,
    language: &mut Option<String>,
    imdb_id: &mut Option<String>,
    tmdb_id: &mut Option<i32>,
    tvdb_id: &mut Option<i32>,
) {
    if tag == "enclosure" {
        if let Some(u) = attr_str(e, "url") {
            *enclosure_url = u;
        }
        if size_bytes.is_none()
            && let Some(len) = attr_str(e, "length")
                .and_then(|v| v.parse::<u64>().ok())
                .filter(|&n| n > 0)
        {
            *size_bytes = Some(len);
        }
    } else if tag == "attr"
        && let (Some(name), Some(val)) = (attr_str(e, "name"), attr_str(e, "value"))
    {
        match name.to_ascii_lowercase().as_str() {
            "category" => {
                if let Ok(c) = val.parse::<i32>()
                    && !categories.contains(&c)
                {
                    categories.push(c);
                }
            }
            "size" => {
                if let Ok(s) = val.parse::<u64>()
                    && s > 0
                {
                    *size_bytes = Some(s);
                }
            }
            "seeders" => {
                if let Ok(s) = val.parse::<i32>() {
                    *seeders = Some(s);
                }
            }
            "peers" => {
                if let Ok(p) = val.parse::<i32>() {
                    *peers = Some(p);
                }
            }
            "downloadvolumefactor" => {
                if let Ok(f) = val.parse::<f64>() {
                    *download_volume_factor = Some(f);
                    if f <= 0.0 {
                        push_indexer_flag(indexer_flags, "G_Freeleech");
                    } else if (f - 0.25).abs() < 0.01 {
                        push_indexer_flag(indexer_flags, "G_Freeleech75");
                    } else if (f - 0.5).abs() < 0.01 {
                        push_indexer_flag(indexer_flags, "G_Halfleech");
                    } else if (f - 0.75).abs() < 0.01 {
                        push_indexer_flag(indexer_flags, "G_Freeleech25");
                    }
                }
            }
            "uploadvolumefactor" => {
                if let Ok(f) = val.parse::<f64>()
                    && f >= 2.0
                {
                    push_indexer_flag(indexer_flags, "G_DoubleUpload");
                }
            }
            "tag" | "tags" | "flag" | "flags" | "indexerflag" | "indexerflags" => {
                for raw_flag in val.split([',', ';']) {
                    if let Some(norm) = normalize_torznab_flag(raw_flag) {
                        push_indexer_flag(indexer_flags, &norm);
                    }
                }
            }
            "language" | "subs" => {
                if name.eq_ignore_ascii_case("language") && !val.trim().is_empty() {
                    *language = Some(val.trim().to_string());
                }
            }
            "imdb" | "imdbid" => {
                let clean = val.trim();
                let digits = clean
                    .strip_prefix("tt")
                    .or_else(|| clean.strip_prefix("TT"))
                    .unwrap_or(clean);
                if !digits.is_empty() && digits.chars().any(|c| c != '0') {
                    *imdb_id = Some(format!("tt{digits}"));
                }
            }
            "tmdbid" => {
                if let Ok(id) = val.trim().parse::<i32>()
                    && id > 0
                {
                    *tmdb_id = Some(id);
                }
            }
            "tvdbid" => {
                if let Ok(id) = val.trim().parse::<i32>()
                    && id > 0
                {
                    *tvdb_id = Some(id);
                }
            }
            _ => {}
        }
    }
}

fn push_indexer_flag(flags: &mut Vec<String>, flag: &str) {
    if !flags.iter().any(|existing| existing.eq_ignore_ascii_case(flag)) {
        flags.push(flag.to_string());
    }
}

fn normalize_torznab_flag(raw: &str) -> Option<String> {
    let clean = raw.trim();
    if clean.is_empty() {
        return None;
    }
    let mapped = match clean.to_ascii_lowercase().replace(['-', ' '], "_").as_str() {
        "freeleech" | "g_freeleech" | "fl" => "G_Freeleech",
        "halfleech" | "g_halfleech" | "freeleech50" => "G_Halfleech",
        "freeleech75" | "g_freeleech75" => "G_Freeleech75",
        "freeleech25" | "g_freeleech25" => "G_Freeleech25",
        "doubleupload" | "double_upload" | "g_doubleupload" | "2x" => "G_DoubleUpload",
        "internal" | "g_internal" | "hdb_internal" | "ahd_internal" => "G_Internal",
        "scene" | "g_scene" => "G_Scene",
        "nuked" | "g_nuked" => "G_Nuked",
        "ptp_golden" | "golden" | "golden_popcorn" => "PTP_Golden",
        "ptp_approved" | "approved" => "PTP_Approved",
        _ => return Some(clean.to_string()),
    };
    Some(mapped.to_string())
}

fn compute_age_hours(pub_date: &str) -> Option<f64> {
    let trimmed = pub_date.trim();
    let parsed = DateTime::parse_from_rfc2822(trimmed)
        .or_else(|_| DateTime::parse_from_rfc3339(trimmed))
        .ok()?;
    let secs = (Utc::now() - parsed.with_timezone(&Utc)).num_seconds().max(0);
    Some(secs as f64 / 3600.0)
}

fn local_name(name: &str) -> &str {
    name.rsplit(':').next().unwrap_or(name)
}

fn attr_str(e: &quick_xml::events::BytesStart<'_>, target: &str) -> Option<String> {
    for attr in e.attributes().flatten() {
        if local_name(attr.key.as_ref()).eq_ignore_ascii_case(target) {
            return attr
                .normalized_value(quick_xml::XmlVersion::Implicit1_0)
                .ok()
                .map(|v| v.to_string());
        }
    }
    None
}

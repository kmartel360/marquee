use std::collections::{HashMap, HashSet};
use std::sync::{Arc, OnceLock};
use std::time::Duration as StdDuration;

use axum::{
    Json, Router,
    extract::{FromRequestParts, Query, State},
    http::{HeaderValue, StatusCode, header, request::Parts},
    response::{IntoResponse, Response},
    routing::get,
};
use chrono::{Duration, NaiveDate, Utc};
use sea_orm::{ColumnTrait, EntityTrait, QueryFilter, QueryOrder, QuerySelect};
use serde::{Deserialize, Serialize};
use utoipa::{IntoParams, ToSchema};

use crate::{
    auth::extractor::{AuthUser, authenticate_api_key},
    db::entities::{
        episodes, media_files, media_items, tracked_downloads, version_target_episodes,
        version_targets,
    },
    error::{AppError, ErrorEnvelope},
};

use super::AppState;

pub fn router() -> Router<Arc<AppState>> {
    Router::new()
        .route("/", get(list_calendar_events))
        .route("/feed.ics", get(calendar_ical_feed))
}

#[derive(Debug, Deserialize, Default, IntoParams)]
pub struct CalendarQuery {
    #[serde(default)]
    pub start: Option<String>,
    #[serde(default)]
    pub end: Option<String>,
    #[serde(default)]
    pub media_type: Option<String>,
    #[serde(default)]
    pub library_id: Option<String>,
    #[serde(default)]
    pub include_unmonitored: Option<bool>,
}

#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct CalendarEvent {
    pub id: String,
    /// `episode` | `movie`
    pub kind: String,
    /// `movies` | `tv` | `anime`
    pub media_type: String,
    /// `air_date` | `in_cinemas` | `digital` | `physical`
    pub release_kind: String,
    /// `YYYY-MM-DD`
    pub date: String,
    /// Exact UTC timestamp when available (e.g. TVMaze `air_timestamp`).
    pub air_timestamp: Option<String>,
    pub media_item_id: String,
    pub media_title: String,
    pub year: Option<i32>,
    pub poster_url: Option<String>,
    pub network_name: Option<String>,
    pub episode_id: Option<String>,
    pub season_number: Option<i32>,
    pub episode_number: Option<i32>,
    pub episode_title: Option<String>,
    pub overview: Option<String>,
    pub library_ids: Vec<String>,
    pub monitored: bool,
    pub has_file: bool,
    pub downloading: bool,
    /// `downloaded` | `downloading` | `missing` | `upcoming` | `unmonitored`
    pub status: String,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct CalendarResponse {
    pub start: String,
    pub end: String,
    pub events: Vec<CalendarEvent>,
}

fn parse_naive_date(raw: Option<&str>, fallback: NaiveDate) -> NaiveDate {
    raw.and_then(|s| s.trim().get(0..10))
        .and_then(|s| NaiveDate::parse_from_str(s, "%Y-%m-%d").ok())
        .unwrap_or(fallback)
}

async fn query_calendar_events(
    state: &AppState,
    query: &CalendarQuery,
    default_past_days: i64,
    default_future_days: i64,
) -> Result<(String, String, Vec<CalendarEvent>), AppError> {
    let today = Utc::now().date_naive();
    let now_utc = Utc::now();
    let start_date = parse_naive_date(query.start.as_deref(), today - Duration::days(default_past_days));
    let raw_end = parse_naive_date(query.end.as_deref(), today + Duration::days(default_future_days));
    let end_date = if raw_end < start_date {
        start_date
    } else if (raw_end - start_date).num_days() > 366 {
        start_date + Duration::days(366)
    } else {
        raw_end
    };

    let start_str = start_date.format("%Y-%m-%d").to_string();
    let end_str = end_date.format("%Y-%m-%d").to_string();
    let today_str = today.format("%Y-%m-%d").to_string();
    let include_unmonitored = query.include_unmonitored.unwrap_or(false);
    let media_type_filter = query
        .media_type
        .as_deref()
        .map(str::trim)
        .map(str::to_ascii_lowercase)
        .filter(|s| !s.is_empty() && s != "all");
    let library_id_filter = query
        .library_id
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string);

    // Load version targets (optionally scoped to library_id)
    let mut vt_q = version_targets::Entity::find();
    if let Some(ref lib_id) = library_id_filter {
        vt_q = vt_q.filter(version_targets::Column::LibraryId.eq(lib_id));
    }
    let all_targets = vt_q
        .all(&state.db)
        .await
        .map_err(|e| AppError::Internal(e.into()))?;

    let mut targets_by_item: HashMap<String, Vec<version_targets::Model>> = HashMap::new();
    let mut allowed_vt_ids: HashSet<String> = HashSet::new();
    for vt in all_targets {
        allowed_vt_ids.insert(vt.id.clone());
        targets_by_item
            .entry(vt.media_item_id.clone())
            .or_default()
            .push(vt);
    }

    if allowed_vt_ids.is_empty() {
        return Ok((start_str, end_str, Vec::new()));
    }

    // Load media items (filtered by media_type if specified)
    let mut item_q = media_items::Entity::find();
    if let Some(ref mt) = media_type_filter {
        item_q = item_q.filter(media_items::Column::MediaType.eq(mt));
    }
    let items_map: HashMap<String, media_items::Model> = item_q
        .all(&state.db)
        .await
        .map_err(|e| AppError::Internal(e.into()))?
        .into_iter()
        .filter(|m| targets_by_item.contains_key(&m.id))
        .map(|m| (m.id.clone(), m))
        .collect();

    if items_map.is_empty() {
        return Ok((start_str, end_str, Vec::new()));
    }

    // Load existing files (projected columns only — skips media_info_json blobs)
    let all_files: Vec<(String, Option<String>)> = media_files::Entity::find()
        .select_only()
        .column(media_files::Column::VersionTargetId)
        .column(media_files::Column::EpisodeId)
        .into_tuple()
        .all(&state.db)
        .await
        .map_err(|e| AppError::Internal(e.into()))?;
    let mut movie_targets_with_file: HashSet<String> = HashSet::new();
    let mut ep_files_by_vt: HashSet<(String, String)> = HashSet::new();
    for (vt_id, ep_id) in all_files {
        if !allowed_vt_ids.contains(&vt_id) {
            continue;
        }
        if let Some(ep_id) = ep_id {
            ep_files_by_vt.insert((vt_id, ep_id));
        } else {
            movie_targets_with_file.insert(vt_id);
        }
    }

    // Load active tracked downloads to compute `downloading`
    let active_tracked = tracked_downloads::Entity::find()
        .filter(tracked_downloads::Column::State.is_in([
            "queued",
            "downloading",
            "relocating",
            "importing",
        ]))
        .all(&state.db)
        .await
        .map_err(|e| AppError::Internal(e.into()))?;
    let mut downloading_targets: HashSet<String> = HashSet::new();
    let mut downloading_eps: HashSet<(String, String)> = HashSet::new();
    for t in active_tracked {
        if let Some(vt_id) = t.version_target_id
            && allowed_vt_ids.contains(&vt_id)
        {
            let ep_ids: Vec<String> =
                serde_json::from_str(&t.episode_ids_json).unwrap_or_default();
            if ep_ids.is_empty() {
                downloading_targets.insert(vt_id);
            } else {
                for ep_id in ep_ids {
                    downloading_eps.insert((vt_id.clone(), ep_id));
                }
            }
        }
    }

    let mut events: Vec<CalendarEvent> = Vec::new();

    // 1. Episodes in [start_str, end_str]
    let want_series = media_type_filter
        .as_deref()
        .is_none_or(|mt| mt == "tv" || mt == "anime");
    if want_series {
        let eps = episodes::Entity::find()
            .filter(episodes::Column::AirDate.gte(&start_str))
            .filter(episodes::Column::AirDate.lte(&end_str))
            .order_by_asc(episodes::Column::AirDate)
            .all(&state.db)
            .await
            .map_err(|e| AppError::Internal(e.into()))?;

        // Load per-episode monitoring flags only for episodes in this window
        let ep_ids_in_window: Vec<String> = eps.iter().map(|e| e.id.clone()).collect();
        let mut vte_map: HashMap<(String, String), bool> = HashMap::new();
        if !ep_ids_in_window.is_empty() {
            let vtes = version_target_episodes::Entity::find()
                .filter(version_target_episodes::Column::EpisodeId.is_in(ep_ids_in_window))
                .all(&state.db)
                .await
                .map_err(|e| AppError::Internal(e.into()))?;
            for vte in vtes {
                vte_map.insert((vte.version_target_id, vte.episode_id), vte.monitored);
            }
        }

        for ep in eps {
            let Some(item) = items_map.get(&ep.media_item_id) else {
                continue;
            };
            let Some(vts) = targets_by_item.get(&item.id) else {
                continue;
            };
            let Some(air_date) = ep.air_date.clone() else {
                continue;
            };

            let monitored = vts.iter().any(|vt| {
                vt.monitored
                    && vte_map
                        .get(&(vt.id.clone(), ep.id.clone()))
                        .copied()
                        .unwrap_or(ep.season_number > 0)
            });
            let has_file = vts
                .iter()
                .any(|vt| ep_files_by_vt.contains(&(vt.id.clone(), ep.id.clone())));
            let downloading = vts.iter().any(|vt| {
                downloading_targets.contains(&vt.id)
                    || downloading_eps.contains(&(vt.id.clone(), ep.id.clone()))
            });

            if !include_unmonitored && !monitored && !has_file && !downloading {
                continue;
            }

            let aired = ep
                .air_timestamp
                .map(|ts| ts.with_timezone(&Utc) <= now_utc)
                .unwrap_or_else(|| air_date.as_str() <= today_str.as_str());

            let status = if has_file {
                "downloaded"
            } else if downloading {
                "downloading"
            } else if !monitored {
                "unmonitored"
            } else if aired {
                "missing"
            } else {
                "upcoming"
            };

            let mut lib_ids: Vec<String> = vts.iter().map(|vt| vt.library_id.clone()).collect();
            lib_ids.sort();
            lib_ids.dedup();

            events.push(CalendarEvent {
                id: format!("ep:{}", ep.id),
                kind: "episode".to_string(),
                media_type: item.media_type.clone(),
                release_kind: "air_date".to_string(),
                date: air_date,
                air_timestamp: ep.air_timestamp.map(|dt| dt.with_timezone(&Utc).to_rfc3339()),
                media_item_id: item.id.clone(),
                media_title: item.title.clone(),
                year: item.year,
                poster_url: item.poster_url.clone(),
                network_name: item.network_name.clone(),
                episode_id: Some(ep.id),
                season_number: Some(ep.season_number),
                episode_number: Some(ep.episode_number),
                episode_title: ep.title,
                overview: ep.overview,
                library_ids: lib_ids,
                monitored,
                has_file,
                downloading,
                status: status.to_string(),
            });
        }
    }

    // 2. Movies with release dates in [start_str, end_str]
    let want_movies = media_type_filter.as_deref().is_none_or(|mt| mt == "movies");
    if want_movies {
        for item in items_map.values().filter(|m| m.media_type == "movies") {
            let Some(vts) = targets_by_item.get(&item.id) else {
                continue;
            };
            let monitored = vts.iter().any(|vt| vt.monitored);
            let has_file = vts.iter().any(|vt| movie_targets_with_file.contains(&vt.id));
            let downloading = vts.iter().any(|vt| downloading_targets.contains(&vt.id));

            if !include_unmonitored && !monitored && !has_file && !downloading {
                continue;
            }

            let mut lib_ids: Vec<String> = vts.iter().map(|vt| vt.library_id.clone()).collect();
            lib_ids.sort();
            lib_ids.dedup();

            let release_dates: [(&str, Option<&str>); 3] = [
                ("in_cinemas", item.in_cinemas_date.as_deref()),
                ("digital", item.digital_release_date.as_deref()),
                ("physical", item.physical_release_date.as_deref()),
            ];

            for (release_kind, raw_date) in release_dates {
                let Some(date_str) = raw_date.and_then(|d| d.trim().get(0..10)) else {
                    continue;
                };
                if date_str < start_str.as_str() || date_str > end_str.as_str() {
                    continue;
                }

                let status = if has_file {
                    "downloaded"
                } else if downloading {
                    "downloading"
                } else if !monitored {
                    "unmonitored"
                } else if date_str <= today_str.as_str() {
                    "missing"
                } else {
                    "upcoming"
                };

                events.push(CalendarEvent {
                    id: format!("movie:{}:{release_kind}", item.id),
                    kind: "movie".to_string(),
                    media_type: "movies".to_string(),
                    release_kind: release_kind.to_string(),
                    date: date_str.to_string(),
                    air_timestamp: None,
                    media_item_id: item.id.clone(),
                    media_title: item.title.clone(),
                    year: item.year,
                    poster_url: item.poster_url.clone(),
                    network_name: None,
                    episode_id: None,
                    season_number: None,
                    episode_number: None,
                    episode_title: None,
                    overview: item.overview.clone(),
                    library_ids: lib_ids.clone(),
                    monitored,
                    has_file,
                    downloading,
                    status: status.to_string(),
                });
            }
        }
    }

    events.sort_by(|a, b| {
        a.date
            .cmp(&b.date)
            .then_with(|| a.air_timestamp.cmp(&b.air_timestamp))
            .then_with(|| a.media_title.to_ascii_lowercase().cmp(&b.media_title.to_ascii_lowercase()))
            .then_with(|| a.season_number.cmp(&b.season_number))
            .then_with(|| a.episode_number.cmp(&b.episode_number))
            .then_with(|| a.release_kind.cmp(&b.release_kind))
    });

    Ok((start_str, end_str, events))
}

static CALENDAR_CACHE: OnceLock<moka::future::Cache<String, Arc<CalendarResponse>>> =
    OnceLock::new();

fn calendar_cache() -> &'static moka::future::Cache<String, Arc<CalendarResponse>> {
    CALENDAR_CACHE.get_or_init(|| {
        moka::future::Cache::builder()
            .max_capacity(64)
            .time_to_live(StdDuration::from_secs(30))
            .build()
    })
}

pub fn invalidate_calendar_cache() {
    if let Some(cache) = CALENDAR_CACHE.get() {
        cache.invalidate_all();
    }
}

/// Unified movie release & episode air-date calendar (JSON).
#[utoipa::path(
    get,
    path = "/api/v1/calendar",
    tag = "Calendar",
    params(CalendarQuery),
    security(("BearerAuth" = []), ("ApiKeyAuth" = [])),
    responses(
        (status = 200, description = "Unified calendar events", body = CalendarResponse),
        (status = 403, description = "Requires calendar.view", body = ErrorEnvelope)
    )
)]
pub(crate) async fn list_calendar_events(
    State(state): State<Arc<AppState>>,
    auth: AuthUser,
    Query(query): Query<CalendarQuery>,
) -> Result<Json<Arc<CalendarResponse>>, AppError> {
    auth.require_permission("calendar.view")?;
    let db_scope = state
        .config
        .database_url
        .as_deref()
        .map(str::to_string)
        .unwrap_or_else(|| state.config.config_dir.display().to_string());
    let cache_key = format!(
        "{}|{}|{}|{}|{}|{}",
        db_scope,
        query.start.as_deref().unwrap_or(""),
        query.end.as_deref().unwrap_or(""),
        query.library_id.as_deref().unwrap_or(""),
        query.media_type.as_deref().unwrap_or(""),
        query.include_unmonitored.unwrap_or(false),
    );
    if let Some(cached) = calendar_cache().get(&cache_key).await {
        return Ok(Json(cached));
    }
    let (start, end, events) = query_calendar_events(&state, &query, 7, 35).await?;
    let shared = Arc::new(CalendarResponse { start, end, events });
    calendar_cache().insert(cache_key, Arc::clone(&shared)).await;
    Ok(Json(shared))
}

fn ical_escape(raw: &str) -> String {
    raw.replace('\\', "\\\\")
        .replace('\r', "")
        .replace('\n', "\\n")
        .replace(',', "\\,")
        .replace(';', "\\;")
}

/// Fold an RFC 5545 content line at 75 UTF-8 octets using `\r\n ` continuation.
fn ical_fold_line(line: &str) -> String {
    const MAX_OCTETS: usize = 75;
    if line.len() <= MAX_OCTETS {
        return line.to_string();
    }
    let mut out = String::with_capacity(line.len() + (line.len() / MAX_OCTETS) * 3);
    let mut current_octets = 0usize;
    for ch in line.chars() {
        let ch_len = ch.len_utf8();
        if current_octets > 0 && current_octets + ch_len > MAX_OCTETS {
            out.push_str("\r\n ");
            current_octets = 1; // leading space counts toward the 75-octet limit
        }
        out.push(ch);
        current_octets += ch_len;
    }
    out
}

fn push_ical_line(buf: &mut String, line: &str) {
    buf.push_str(&ical_fold_line(line));
    buf.push_str("\r\n");
}

/// Extractor for `/api/v1/calendar/feed.ics` that accepts `?apikey=` query auth
/// (for external calendar apps like Apple Calendar, Google Calendar, Outlook, Home Assistant)
/// in addition to standard `AuthUser` auth (session cookie, `X-Api-Key` header, forward-auth).
pub(crate) struct CalendarFeedAuth(AuthUser);

impl FromRequestParts<Arc<AppState>> for CalendarFeedAuth {
    type Rejection = AppError;

    async fn from_request_parts(
        parts: &mut Parts,
        state: &Arc<AppState>,
    ) -> Result<Self, Self::Rejection> {
        if let Some(query) = parts.uri.query() {
            for (k, v) in url::form_urlencoded::parse(query.as_bytes()) {
                if k.eq_ignore_ascii_case("apikey") {
                    let trimmed = v.trim();
                    if trimmed.is_empty() {
                        return Err(AppError::Unauthorized("Invalid API key".to_string()));
                    }
                    let user = authenticate_api_key(state, trimmed).await?;
                    return Ok(Self(user));
                }
            }
        }
        let user = AuthUser::from_request_parts(parts, state).await?;
        Ok(Self(user))
    }
}

/// iCal (`.ics`) subscription feed for external calendar clients (also accepts `?apikey=`).
#[utoipa::path(
    get,
    path = "/api/v1/calendar/feed.ics",
    tag = "Calendar",
    params(CalendarQuery),
    security(("BearerAuth" = []), ("ApiKeyAuth" = [])),
    responses(
        (status = 200, description = "RFC 5545 iCalendar feed", content_type = "text/calendar"),
        (status = 403, description = "Requires calendar.view", body = ErrorEnvelope)
    )
)]
pub(crate) async fn calendar_ical_feed(
    State(state): State<Arc<AppState>>,
    CalendarFeedAuth(auth): CalendarFeedAuth,
    Query(query): Query<CalendarQuery>,
) -> Result<Response, AppError> {
    auth.require_permission("calendar.view")?;
    let (_start, _end, events) = query_calendar_events(&state, &query, 30, 90).await?;

    let dtstamp = Utc::now().format("%Y%m%dT%H%M%SZ").to_string();
    let mut ics = String::from(
        "BEGIN:VCALENDAR\r\nVERSION:2.0\r\nPRODID:-//Marquee//Media Calendar//EN\r\nCALSCALE:GREGORIAN\r\nMETHOD:PUBLISH\r\nX-WR-CALNAME:Marquee Releases\r\n",
    );

    for ev in events {
        let uid = format!("{}@marquee", ev.id.replace(':', "-"));
        let date_compact = ev.date.replace('-', "");
        let dtend_compact = NaiveDate::parse_from_str(&ev.date, "%Y-%m-%d")
            .ok()
            .and_then(|d| d.succ_opt())
            .map(|d| d.format("%Y%m%d").to_string());
        let summary = if ev.kind == "episode" {
            let s = ev.season_number.unwrap_or(0);
            let e = ev.episode_number.unwrap_or(0);
            let ep_t = ev.episode_title.as_deref().unwrap_or("").trim();
            if ep_t.is_empty() {
                format!("{} - S{:02}E{:02}", ev.media_title, s, e)
            } else {
                format!("{} - S{:02}E{:02} - {}", ev.media_title, s, e, ep_t)
            }
        } else {
            let label = match ev.release_kind.as_str() {
                "in_cinemas" => "In Cinemas",
                "digital" => "Digital Release",
                "physical" => "Physical Release",
                _ => "Release",
            };
            format!("{} ({label})", ev.media_title)
        };

        ics.push_str("BEGIN:VEVENT\r\n");
        push_ical_line(&mut ics, &format!("UID:{}", ical_escape(&uid)));
        push_ical_line(&mut ics, &format!("DTSTAMP:{dtstamp}"));
        push_ical_line(&mut ics, &format!("DTSTART;VALUE=DATE:{date_compact}"));
        if let Some(end_compact) = dtend_compact {
            push_ical_line(&mut ics, &format!("DTEND;VALUE=DATE:{end_compact}"));
        }
        push_ical_line(&mut ics, &format!("SUMMARY:{}", ical_escape(&summary)));
        if let Some(ov) = ev.overview.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
            let snippet: String = ov.chars().take(400).collect();
            push_ical_line(&mut ics, &format!("DESCRIPTION:{}", ical_escape(&snippet)));
        }
        ics.push_str("END:VEVENT\r\n");
    }

    ics.push_str("END:VCALENDAR\r\n");

    Ok((
        StatusCode::OK,
        [
            (
                header::CONTENT_TYPE,
                HeaderValue::from_static("text/calendar; charset=utf-8"),
            ),
            (
                header::CONTENT_DISPOSITION,
                HeaderValue::from_static("inline; filename=\"marquee-calendar.ics\""),
            ),
        ],
        ics,
    )
        .into_response())
}

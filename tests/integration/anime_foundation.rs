use axum::{
    body::Body,
    http::{Method, Request, StatusCode, header},
};
use chrono::Utc;
use sea_orm::{ActiveModelTrait, ColumnTrait, EntityTrait, QueryFilter, Set};
use serde_json::{Value, json};
use std::path::Path;
use tower::ServiceExt;
use uuid::Uuid;
use wiremock::{
    Mock, MockServer, ResponseTemplate,
    matchers::{header as match_header, method, path, query_param},
};

use marquee::{
    db::{
        entities::{episodes, indexers, libraries, media_items, root_folders, seasons},
        settings_store::set_setting,
    },
    library::{
        anime::{SETTING_ANILIST_URL, SETTING_FRIBB_URL, SETTING_XEM_BASE_URL},
        parser::{is_anime_extra_filename, is_video_file, parse_release_name},
        tmdb::{SETTING_TMDB_API_KEY, SETTING_TMDB_BASE_URL},
    },
};

use crate::common::{TestApp, body_json, extract_cookie_pair};

fn json_request(method: Method, uri: &str, cookie: Option<&str>, body: Value) -> Request<Body> {
    let mut b = Request::builder()
        .method(method)
        .uri(uri)
        .header(header::CONTENT_TYPE, "application/json")
        .header("x-requested-with", "Marquee");
    if let Some(c) = cookie {
        b = b.header(header::COOKIE, c);
    }
    b.body(Body::from(body.to_string())).unwrap()
}

async fn setup_admin(app: &TestApp) -> String {
    let res = app
        .router
        .clone()
        .oneshot(json_request(
            Method::POST,
            "/api/v1/auth/setup",
            None,
            json!({
                "username": "animeadmin",
                "password": "SuperSecret123!",
                "display_name": "Anime Admin"
            }),
        ))
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::CREATED);
    extract_cookie_pair(&res)
}

#[test]
fn anime_fansub_and_batch_parser_handles_notorious_patterns() {
    // 1. One Piece absolute numbering + CRC32
    let op = parse_release_name("[SubsPlease] One Piece - 1122 (1080p) [A1B2C3D4].mkv");
    assert_eq!(op.title, "One Piece");
    assert_eq!(op.release_group.as_deref(), Some("SubsPlease"));
    assert_eq!(op.absolute_episode, Some(1122));
    assert_eq!(op.absolute_episode_end, None);
    assert_eq!(op.resolution.as_deref(), Some("1080p"));
    assert_eq!(op.crc32.as_deref(), Some("A1B2C3D4"));
    assert!(!op.is_extra);
    assert!(!op.is_batch);

    // 2. Multi-dash cour title + v2 revision (Bleach: TYBW)
    let tybw = parse_release_name(
        "[SubsPlease] Bleach - Thousand-Year Blood War - 01v2 (1080p) [DEADBEEF].mkv",
    );
    assert_eq!(tybw.title, "Bleach - Thousand-Year Blood War");
    assert_eq!(tybw.absolute_episode, Some(1));
    assert_eq!(tybw.revision.version, 2);
    assert_eq!(tybw.crc32.as_deref(), Some("DEADBEEF"));

    // 3. Blu-ray Batch pack with 10-bit + Dual Audio
    let batch = parse_release_name(
        "[Judas] Frieren - 01-28 (BD 1080p HEVC 10bit Dual Audio) [Batch]",
    );
    assert_eq!(batch.title, "Frieren");
    assert_eq!(batch.release_group.as_deref(), Some("Judas"));
    assert_eq!(batch.absolute_episode, Some(1));
    assert_eq!(batch.absolute_episode_end, Some(28));
    assert!(batch.is_batch);
    assert_eq!(batch.quality_source.as_deref(), Some("BluRay"));
    assert_eq!(batch.video_codec.as_deref(), Some("HEVC"));
    assert_eq!(batch.bit_depth, Some(10));
    assert!(batch.dual_audio);

    // 4. Pixel-dimensions resolution + FLAC + Uncensored
    let toradora = parse_release_name(
        "[TaigaSubs] Toradora! - 01v2 (1280x720 H.264 FLAC Uncensored) [1234ABCD].mkv",
    );
    assert_eq!(toradora.resolution.as_deref(), Some("720p"));
    assert_eq!(toradora.audio_codec.as_deref(), Some("FLAC"));
    assert!(toradora.uncensored);
    assert_eq!(toradora.revision.version, 2);

    // 5. Anime BD extras (NCOP / NCED / Creditless / PV) are flagged and skipped by scanner
    let ncop = parse_release_name("[Group] Frieren - NCOP01 (BD 1080p) [ABCDEF12].mkv");
    assert!(ncop.is_extra);
    assert!(is_anime_extra_filename("Frieren - NCED02v2.mkv"));
    assert!(is_anime_extra_filename("Creditless Opening 1.mkv"));
    assert!(!is_video_file(Path::new("Frieren - NCOP01.mkv")));
    assert!(is_video_file(Path::new("[SubsPlease] Frieren - 01 (1080p).mkv")));
}

#[tokio::test]
async fn anime_phase1_sync_enrich_episode_groups_and_dual_search() {
    let app = TestApp::new().await;
    let cookie = setup_admin(&app).await;
    let mock = MockServer::start().await;

    // Configure wiremock endpoints for Fribb, AniList, TheXEM, and TMDB
    set_setting(
        &app.state.db,
        &app.state.secret_key,
        SETTING_FRIBB_URL,
        &format!("{}/fribb/anime-list-full.json", mock.uri()),
        false,
    )
    .await
    .unwrap();
    set_setting(
        &app.state.db,
        &app.state.secret_key,
        SETTING_ANILIST_URL,
        &format!("{}/anilist", mock.uri()),
        false,
    )
    .await
    .unwrap();
    set_setting(
        &app.state.db,
        &app.state.secret_key,
        SETTING_XEM_BASE_URL,
        &format!("{}/xem", mock.uri()),
        false,
    )
    .await
    .unwrap();
    set_setting(
        &app.state.db,
        &app.state.secret_key,
        SETTING_TMDB_BASE_URL,
        &format!("{}/tmdb", mock.uri()),
        false,
    )
    .await
    .unwrap();
    set_setting(
        &app.state.db,
        &app.state.secret_key,
        SETTING_TMDB_API_KEY,
        "test-tmdb-key",
        true,
    )
    .await
    .unwrap();

    // 1. Mock Fribb anime-lists (first call 200 with ETag, second call with If-None-Match -> 304)
    Mock::given(method("GET"))
        .and(path("/fribb/anime-list-full.json"))
        .and(match_header("if-none-match", "\"fribb-v1\""))
        .respond_with(ResponseTemplate::new(304))
        .mount(&mock)
        .await;

    Mock::given(method("GET"))
        .and(path("/fribb/anime-list-full.json"))
        .respond_with(
            ResponseTemplate::new(200)
                .insert_header("etag", "\"fribb-v1\"")
                .set_body_json(json!([
                    {
                        "type": "TV",
                        "anilist_id": 116674,
                        "anidb_id": 15449,
                        "mal_id": 41467,
                        "themoviedb_id": 30984,
                        "thetvdb_id": 74796,
                        "imdb_id": "tt0434665"
                    }
                ])),
        )
        .mount(&mock)
        .await;

    // 2. Mock AniList GraphQL
    Mock::given(method("POST"))
        .and(path("/anilist"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "data": {
                "Media": {
                    "id": 116674,
                    "idMal": 41467,
                    "format": "TV",
                    "status": "FINISHED",
                    "episodes": 13,
                    "title": {
                        "romaji": "BLEACH: Sennen Kessen-hen",
                        "english": "Bleach - Thousand-Year Blood War",
                        "native": "BLEACH 千年血戦篇"
                    },
                    "synonyms": ["Bleach TYBW"],
                    "nextAiringEpisode": null,
                    "relations": { "edges": [] }
                }
            }
        })))
        .mount(&mock)
        .await;

    // 3. Mock TheXEM (TVDB S17E01 -> Scene S01E01 / abs 1)
    Mock::given(method("GET"))
        .and(path("/xem/map/all"))
        .and(query_param("id", "74796"))
        .and(query_param("origin", "tvdb"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "result": "success",
            "data": [
                {
                    "tvdb": { "season": 17, "episode": 1, "absolute": 367 },
                    "scene": { "season": 1, "episode": 1, "absolute": 1 }
                }
            ]
        })))
        .mount(&mock)
        .await;

    // 4. Mock TMDB Episode Groups
    Mock::given(method("GET"))
        .and(path("/tmdb/tv/30984/episode_groups"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "results": [
                {
                    "id": "grp-story-arc",
                    "name": "Story Arcs",
                    "description": "Grouped by manga arc",
                    "type": 5,
                    "episode_count": 13,
                    "group_count": 1
                }
            ]
        })))
        .mount(&mock)
        .await;

    Mock::given(method("GET"))
        .and(path("/tmdb/tv/episode_group/grp-story-arc"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "id": "grp-story-arc",
            "name": "Story Arcs",
            "description": "Grouped by manga arc",
            "type": 5,
            "groups": [
                {
                    "order": 1,
                    "name": "Thousand-Year Blood War",
                    "episodes": [
                        {
                            "order": 0,
                            "episode_number": 1,
                            "name": "The Blood Warfare",
                            "overview": "Quincies attack Soul Society.",
                            "air_date": "2022-10-11",
                            "runtime": 24
                        }
                    ]
                }
            ]
        })))
        .mount(&mock)
        .await;

    // 5. Sync Fribb mappings (200 -> upserted 1, then 304 -> skipped_not_modified)
    let res = app
        .router
        .clone()
        .oneshot(json_request(
            Method::POST,
            "/api/v1/settings/metadata/anime/sync-mappings",
            Some(&cookie),
            json!({}),
        ))
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let sync1 = body_json(res).await;
    assert_eq!(sync1["skipped_not_modified"], false);
    assert_eq!(sync1["upserted"], 1);

    let res = app
        .router
        .clone()
        .oneshot(json_request(
            Method::POST,
            "/api/v1/settings/metadata/anime/sync-mappings",
            Some(&cookie),
            json!({}),
        ))
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let sync2 = body_json(res).await;
    assert_eq!(sync2["skipped_not_modified"], true);

    // 6. Seed an Anime library + Bleach media item with TVDB S17E01
    let now = Utc::now().fixed_offset();
    let lib_id = Uuid::new_v4().to_string();
    libraries::ActiveModel {
        id: Set(lib_id.clone()),
        name: Set("Anime".to_string()),
        media_type: Set("anime".to_string()),
        default_tier: Set("1080p".to_string()),
        default_quality_profile_id: Set(None),
        scan_quality_profile_mode: Set("none".to_string()),
        scan_quality_profile_id: Set(None),
        default_monitor_preset: Set("all".to_string()),
        default_minimum_availability: Set("released".to_string()),
        default_use_season_folders: Set(true),
        monitor_on_scan: Set(false),
        default_tags_json: Set("[]".to_string()),
        enabled: Set(true),
        created_at: Set(now),
        updated_at: Set(now),
    }
    .insert(&app.state.db)
    .await
    .unwrap();

    root_folders::ActiveModel {
        id: Set(Uuid::new_v4().to_string()),
        library_id: Set(lib_id),
        path: Set("/tmp/anime".to_string()),
        is_default: Set(true),
        created_at: Set(now),
    }
    .insert(&app.state.db)
    .await
    .unwrap();

    let item_id = Uuid::new_v4().to_string();
    media_items::ActiveModel {
        id: Set(item_id.clone()),
        media_type: Set("anime".to_string()),
        tmdb_id: Set(Some(30984)),
        tvdb_id: Set(None),
        imdb_id: Set(None),
        title: Set("Bleach".to_string()),
        sort_title: Set("bleach".to_string()),
        year: Set(Some(2004)),
        overview: Set(None),
        status: Set("continuing".to_string()),
        poster_url: Set(None),
        backdrop_url: Set(None),
        runtime_mins: Set(Some(24)),
        genres: Set(None),
        content_rating: Set(None),
        original_language: Set(Some("ja".to_string())),
        in_cinemas_date: Set(None),
        digital_release_date: Set(None),
        physical_release_date: Set(None),
        minimum_availability: Set("released".to_string()),
        collection_tmdb_id: Set(None),
        collection_name: Set(None),
        series_type: Set("anime".to_string()),
        use_season_folders: Set(true),
        broadcast_type: Set(None),
        network_name: Set(None),
        tvmaze_id: Set(None),
        anilist_id: Set(None),
        anidb_id: Set(None),
        mal_id: Set(None),
        episode_ordering: Set("tmdb_aired".to_string()),
        tmdb_episode_group_id: Set(None),
        aliases_json: Set("[]".to_string()),
        tags_json: Set("[]".to_string()),
        last_metadata_sync_at: Set(None),
        created_at: Set(now),
        updated_at: Set(now),
    }
    .insert(&app.state.db)
    .await
    .unwrap();

    let season_id = Uuid::new_v4().to_string();
    seasons::ActiveModel {
        id: Set(season_id.clone()),
        media_item_id: Set(item_id.clone()),
        season_number: Set(17),
        name: Set(Some("Season 17".to_string())),
        overview: Set(None),
        poster_url: Set(None),
        air_date: Set(None),
    }
    .insert(&app.state.db)
    .await
    .unwrap();

    let ep_id = Uuid::new_v4().to_string();
    episodes::ActiveModel {
        id: Set(ep_id.clone()),
        media_item_id: Set(item_id.clone()),
        season_id: Set(season_id),
        season_number: Set(17),
        episode_number: Set(1),
        absolute_number: Set(Some(367)),
        scene_season_number: Set(None),
        scene_episode_number: Set(None),
        scene_absolute_number: Set(None),
        title: Set(Some("The Blood Warfare".to_string())),
        overview: Set(None),
        air_date: Set(Some("2022-10-11".to_string())),
        air_timestamp: Set(None),
        runtime_mins: Set(Some(24)),
    }
    .insert(&app.state.db)
    .await
    .unwrap();

    // 7. Enrich anime item -> resolves Fribb IDs + AniList aliases + TheXEM scene numbering
    let res = app
        .router
        .clone()
        .oneshot(json_request(
            Method::POST,
            &format!("/api/v1/library/items/{item_id}/anime-enrich"),
            Some(&cookie),
            json!({}),
        ))
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let enrich = body_json(res).await;
    assert_eq!(enrich["anilist_id"], 116674);
    assert_eq!(enrich["anidb_id"], 15449);
    assert_eq!(enrich["mal_id"], 41467);
    assert_eq!(enrich["tvdb_id"], 74796);
    assert_eq!(enrich["xem_episodes_mapped"], 1);
    assert!(enrich["aliases_count"].as_u64().unwrap() >= 3);

    let ep_row = episodes::Entity::find_by_id(&ep_id)
        .one(&app.state.db)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(ep_row.scene_season_number, Some(1));
    assert_eq!(ep_row.scene_episode_number, Some(1));
    assert_eq!(ep_row.scene_absolute_number, Some(1));

    // 8. Verify Indexer Presets endpoint includes AnimeTosho & Nyaa.si
    let res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::GET)
                .uri("/api/v1/indexers/presets")
                .header(header::COOKIE, &cookie)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let presets: Vec<Value> = serde_json::from_value(body_json(res).await).unwrap();
    assert!(presets.iter().any(|p| p["id"] == "animetosho_torznab"));
    assert!(presets.iter().any(|p| p["id"] == "nyaa_prowlarr"));

    // 9. Dual-format Anime Search: matches `[SubsPlease] Bleach - Thousand-Year Blood War - 01`
    // via AniList alias + TheXEM scene numbering, while rejecting `NCOP01` extra!
    let torznab_xml = r#"<?xml version="1.0" encoding="UTF-8"?>
<rss version="2.0" xmlns:torznab="http://torznab.com/schemas/2015/feed">
  <channel>
    <item>
      <title>[SubsPlease] Bleach - Thousand-Year Blood War - 01 (1080p) [A1B2C3D4].mkv</title>
      <guid>nyaa-tybw-01</guid>
      <enclosure url="https://example.invalid/tybw-01.torrent" length="1400000000" type="application/x-bittorrent" />
      <torznab:attr name="seeders" value="420" />
    </item>
    <item>
      <title>[Group] Bleach - Thousand-Year Blood War - NCOP01 (BD 1080p) [CAFEBABE].mkv</title>
      <guid>nyaa-tybw-ncop01</guid>
      <enclosure url="https://example.invalid/ncop01.torrent" length="120000000" type="application/x-bittorrent" />
      <torznab:attr name="seeders" value="50" />
    </item>
  </channel>
</rss>"#;

    Mock::given(method("GET"))
        .and(path("/torznab/api"))
        .respond_with(ResponseTemplate::new(200).set_body_string(torznab_xml))
        .mount(&mock)
        .await;

    indexers::ActiveModel {
        id: Set(Uuid::new_v4().to_string()),
        name: Set("AnimeTosho Mock".to_string()),
        protocol: Set("torznab".to_string()),
        base_url: Set(format!("{}/torznab", mock.uri())),
        api_key_enc: Set(None),
        categories_json: Set("[5070]".to_string()),
        enabled: Set(true),
        enable_rss: Set(true),
        enable_interactive_search: Set(true),
        enable_automatic_search: Set(true),
        priority: Set(10),
        rate_limit_per_min: Set(60),
        minimum_seeders: Set(1),
        use_proxy: Set(false),
        tags_json: Set("[]".to_string()),
        download_client_id: Set(None),
        api_path: Set("/api".to_string()),
        additional_params: Set(None),
        retention_days: Set(None),
        allow_insecure_tls: Set(false),
        seed_ratio_limit: Set(None),
        seed_time_limit_mins: Set(None),
        season_pack_seed_time_mins: Set(None),
        freeleech_mode: Set("none".to_string()),
        skip_stalled_strikes: Set(false),
        last_rss_pub_date: Set(None),
        last_rss_guid: Set(None),
        total_queries: Set(0),
        total_failures: Set(0),
        last_checked_at: Set(None),
        last_error: Set(None),
        consecutive_failures: Set(0),
        backoff_until: Set(None),
        avg_response_ms: Set(0),
        created_at: Set(now),
        updated_at: Set(now),
    }
    .insert(&app.state.db)
    .await
    .unwrap();

    let res = app
        .router
        .clone()
        .oneshot(json_request(
            Method::POST,
            "/api/v1/indexers/search",
            Some(&cookie),
            json!({
                "media_item_id": item_id,
                "episode_ids": [ep_id],
                "season": 17,
                "episode": 1
            }),
        ))
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let search = body_json(res).await;
    let releases = search["releases"].as_array().unwrap();
    let tybw_rel = releases
        .iter()
        .find(|r| r["release"]["guid"] == "nyaa-tybw-01")
        .expect("SubsPlease TYBW release should be present");
    assert_eq!(
        tybw_rel["accepted"], true,
        "SubsPlease TYBW release should be accepted via AniList alias + XEM scene mapping; rejections: {:?}",
        tybw_rel["rejection_reasons"]
    );
    let ncop_rel = releases
        .iter()
        .find(|r| r["release"]["guid"] == "nyaa-tybw-ncop01")
        .expect("NCOP release should be present");
    assert_eq!(ncop_rel["accepted"], false);

    // 10. List & apply TMDB Episode Group
    let res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::GET)
                .uri(format!("/api/v1/library/items/{item_id}/episode-groups"))
                .header(header::COOKIE, &cookie)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let groups: Vec<Value> = serde_json::from_value(body_json(res).await).unwrap();
    assert_eq!(groups.len(), 1);
    assert_eq!(groups[0]["id"], "grp-story-arc");
    assert_eq!(groups[0]["group_type_label"], "Story Arc");

    let res = app
        .router
        .clone()
        .oneshot(json_request(
            Method::POST,
            &format!("/api/v1/library/items/{item_id}/episode-ordering"),
            Some(&cookie),
            json!({
                "episode_ordering": "tmdb_episode_group",
                "tmdb_episode_group_id": "grp-story-arc"
            }),
        ))
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let updated_view = body_json(res).await;
    assert_eq!(updated_view["episode_ordering"], "tmdb_episode_group");
    assert_eq!(updated_view["tmdb_episode_group_id"], "grp-story-arc");

    let arc_eps = episodes::Entity::find()
        .filter(episodes::Column::MediaItemId.eq(&item_id))
        .filter(episodes::Column::SeasonNumber.eq(1))
        .all(&app.state.db)
        .await
        .unwrap();
    assert_eq!(arc_eps.len(), 1);
    assert_eq!(arc_eps[0].title.as_deref(), Some("The Blood Warfare"));
}

#[test]
fn anime_phase2_dual_audio_upgrade_and_raw_rejection() {
    use marquee::quality::{
        QualityProfile, QualityTierConfig,
        scorer::{ScoreContext, is_upgrade, score_release_with_context},
        simple::SimpleProfileConfig,
    };

    let mut profile = QualityProfile {
        id: "p-anime-dual".to_string(),
        name: "Anime Dual Audio".to_string(),
        media_type: "anime".to_string(),
        source: "simple".to_string(),
        external_id: None,
        upgrade_allowed: true,
        cutoff_quality: "Bluray-1080p".to_string(),
        min_format_score: 0,
        cutoff_format_score: 10_000,
        min_upgrade_increment: 1,
        qualities: vec![
            QualityTierConfig {
                name: "Bluray-1080p".to_string(),
                allowed: true,
                group: None,
                min_mb_per_min: None,
                max_mb_per_min: None,
            },
            QualityTierConfig {
                name: "WEBDL-1080p".to_string(),
                allowed: true,
                group: None,
                min_mb_per_min: None,
                max_mb_per_min: None,
            },
            QualityTierConfig {
                name: "WEBRip-1080p".to_string(),
                allowed: true,
                group: None,
                min_mb_per_min: None,
                max_mb_per_min: None,
            },
        ],
        format_scores: Default::default(),
        simple_config: SimpleProfileConfig::for_anime_preset("dual_audio"),
    };
    profile.upgrade_allowed = true;

    let ctx = ScoreContext {
        size_bytes: None,
        runtime_mins: Some(24),
        indexer_flags: &[],
        original_language: Some("ja"),
        community_bad_groups: &[],
        seadex_match: None,
    };

    let weekly_sub = score_release_with_context(
        "[SubsPlease] Frieren - 01 (1080p WEB-DL) [A1B2C3D4].mkv",
        &profile,
        &[],
        &ctx,
    );
    assert!(weekly_sub.accepted, "Weekly SubsPlease should be accepted");

    let dual_audio_bd = score_release_with_context(
        "[Judas] Frieren - 01 (BD 1080p HEVC 10bit Dual Audio) [DEADBEEF].mkv",
        &profile,
        &[],
        &ctx,
    );
    assert!(dual_audio_bd.accepted, "Dual Audio BD should be accepted");
    assert!(dual_audio_bd.custom_format_score >= 2000);
    assert!(
        is_upgrade(&weekly_sub, &dual_audio_bd, &profile).should_upgrade,
        "Dual Audio BD should upgrade weekly Subbed"
    );

    let raw_release = score_release_with_context(
        "[RawGroup] Frieren - 01 (1080p WEB-DL RAW).mkv",
        &profile,
        &[],
        &ctx,
    );
    assert!(!raw_release.accepted, "RAW release without subs should be rejected");
}

#[tokio::test]
async fn anime_phase2_seadex_badges_scoring_and_batch_pack_import() {
    use marquee::{
        automation::cdh::build_import_plan,
        db::entities::version_targets,
        library::{
            importer::{ImportFileRequest, ImportMode, import_downloaded_file},
            media_management::MediaManagementConfig,
        },
        quality::{seadex::SETTING_SEADEX_BASE_URL, simple::SimpleProfileConfig},
    };

    let app = TestApp::new().await;
    let cookie = setup_admin(&app).await;
    let mock = MockServer::start().await;

    set_setting(
        &app.state.db,
        &app.state.secret_key,
        SETTING_SEADEX_BASE_URL,
        &mock.uri(),
        false,
    )
    .await
    .unwrap();

    // 1. Verify GET /api/v1/quality/anime-presets returns all 3 curated presets
    let res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::GET)
                .uri("/api/v1/quality/anime-presets")
                .header(header::COOKIE, &cookie)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let presets: Vec<Value> = serde_json::from_value(body_json(res).await).unwrap();
    assert_eq!(presets.len(), 3);
    assert!(presets.iter().any(|p| p["id"] == "archival_bd"));

    // 2. Mock SeaDex PocketBase API for Frieren (alID = 154587)
    Mock::given(method("GET"))
        .and(path("/api/collections/entries/records"))
        .and(query_param("filter", "(alID=154587)"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "items": [
                {
                    "alID": 154587,
                    "notes": "Vodes has best video & typesetting.",
                    "expand": {
                        "trs": [
                            {
                                "id": "tr1",
                                "releaseGroup": "Vodes",
                                "infoHash": "0123456789abcdef0123456789abcdef01234567",
                                "isBest": true,
                                "dualAudio": true,
                                "tracker": "Nyaa"
                            }
                        ]
                    }
                }
            ]
        })))
        .mount(&mock)
        .await;

    // 3. Create Archival BD Quality Profile via API
    let res = app
        .router
        .clone()
        .oneshot(json_request(
            Method::POST,
            "/api/v1/quality/profiles",
            Some(&cookie),
            json!({
                "name": "Anime Archival",
                "media_type": "anime",
                "upgrade_allowed": true,
                "cutoff_quality": "Bluray-1080p",
                "qualities": [
                    { "name": "Bluray-1080p", "allowed": true },
                    { "name": "WEBDL-1080p", "allowed": true }
                ],
                "simple_config": SimpleProfileConfig::for_anime_preset("archival_bd").unwrap()
            }),
        ))
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::CREATED);
    let profile_id = body_json(res).await["id"].as_str().unwrap().to_string();

    // 4. Seed Anime library, Frieren item (alID=154587), episodes 1 & 2, and version target
    let now = Utc::now().fixed_offset();
    let lib_root = app._tmp.path().join("anime_lib");
    std::fs::create_dir_all(&lib_root).unwrap();

    let lib_id = Uuid::new_v4().to_string();
    libraries::ActiveModel {
        id: Set(lib_id.clone()),
        name: Set("Anime".to_string()),
        media_type: Set("anime".to_string()),
        default_tier: Set("1080p".to_string()),
        default_quality_profile_id: Set(Some(profile_id.clone())),
        scan_quality_profile_mode: Set("none".to_string()),
        scan_quality_profile_id: Set(None),
        default_monitor_preset: Set("all".to_string()),
        default_minimum_availability: Set("released".to_string()),
        default_use_season_folders: Set(true),
        monitor_on_scan: Set(false),
        default_tags_json: Set("[]".to_string()),
        enabled: Set(true),
        created_at: Set(now),
        updated_at: Set(now),
    }
    .insert(&app.state.db)
    .await
    .unwrap();

    let rf_id = Uuid::new_v4().to_string();
    root_folders::ActiveModel {
        id: Set(rf_id.clone()),
        library_id: Set(lib_id.clone()),
        path: Set(lib_root.to_string_lossy().to_string()),
        is_default: Set(true),
        created_at: Set(now),
    }
    .insert(&app.state.db)
    .await
    .unwrap();

    let item_id = Uuid::new_v4().to_string();
    let item = media_items::ActiveModel {
        id: Set(item_id.clone()),
        media_type: Set("anime".to_string()),
        tmdb_id: Set(Some(209867)),
        tvdb_id: Set(None),
        imdb_id: Set(None),
        title: Set("Frieren".to_string()),
        sort_title: Set("frieren".to_string()),
        year: Set(Some(2023)),
        overview: Set(None),
        status: Set("continuing".to_string()),
        poster_url: Set(None),
        backdrop_url: Set(None),
        runtime_mins: Set(Some(24)),
        genres: Set(None),
        content_rating: Set(None),
        original_language: Set(Some("ja".to_string())),
        in_cinemas_date: Set(None),
        digital_release_date: Set(None),
        physical_release_date: Set(None),
        minimum_availability: Set("released".to_string()),
        collection_tmdb_id: Set(None),
        collection_name: Set(None),
        series_type: Set("anime".to_string()),
        use_season_folders: Set(true),
        broadcast_type: Set(None),
        network_name: Set(None),
        tvmaze_id: Set(None),
        anilist_id: Set(Some(154587)),
        anidb_id: Set(None),
        mal_id: Set(None),
        episode_ordering: Set("tmdb_aired".to_string()),
        tmdb_episode_group_id: Set(None),
        aliases_json: Set("[]".to_string()),
        tags_json: Set("[]".to_string()),
        last_metadata_sync_at: Set(None),
        created_at: Set(now),
        updated_at: Set(now),
    }
    .insert(&app.state.db)
    .await
    .unwrap();

    let season_id = Uuid::new_v4().to_string();
    seasons::ActiveModel {
        id: Set(season_id.clone()),
        media_item_id: Set(item_id.clone()),
        season_number: Set(1),
        name: Set(Some("Season 1".to_string())),
        overview: Set(None),
        poster_url: Set(None),
        air_date: Set(None),
    }
    .insert(&app.state.db)
    .await
    .unwrap();

    let mut ep_ids = Vec::new();
    for ep_num in 1..=2 {
        let eid = Uuid::new_v4().to_string();
        episodes::ActiveModel {
            id: Set(eid.clone()),
            media_item_id: Set(item_id.clone()),
            season_id: Set(season_id.clone()),
            season_number: Set(1),
            episode_number: Set(ep_num),
            absolute_number: Set(Some(ep_num)),
            scene_season_number: Set(None),
            scene_episode_number: Set(None),
            scene_absolute_number: Set(None),
            title: Set(Some(format!("Episode {ep_num}"))),
            overview: Set(None),
            air_date: Set(Some("2023-09-29".to_string())),
            air_timestamp: Set(None),
            runtime_mins: Set(Some(24)),
        }
        .insert(&app.state.db)
        .await
        .unwrap();
        ep_ids.push(eid);
    }

    let vt_id = Uuid::new_v4().to_string();
    version_targets::ActiveModel {
        id: Set(vt_id.clone()),
        media_item_id: Set(item_id.clone()),
        library_id: Set(lib_id),
        root_folder_id: Set(rf_id),
        label: Set("1080p".to_string()),
        folder_path: Set("Frieren (2023)".to_string()),
        quality_profile_id: Set(Some(profile_id.clone())),
        monitored: Set(true),
        monitor_preset: Set("all".to_string()),
        edition: Set(None),
        minimum_availability: Set(None),
        tags_json: Set("[]".to_string()),
        cutoff_met: Set(None),
        created_at: Set(now),
        updated_at: Set(now),
    }
    .insert(&app.state.db)
    .await
    .unwrap();

    // 5. GET /api/v1/library/items/{id}/seadex returns SeaDex recommendations
    let res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::GET)
                .uri(format!("/api/v1/library/items/{item_id}/seadex"))
                .header(header::COOKIE, &cookie)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let sd = body_json(res).await;
    assert_eq!(sd["anilist_id"], 154587);
    assert_eq!(sd["releases"][0]["release_group"], "Vodes");
    assert_eq!(sd["releases"][0]["is_best"], true);

    // 6. Search ranks SeaDex Best (`Vodes`) above non-SeaDex (`RandomGrp`)
    let torznab_xml = r#"<?xml version="1.0" encoding="UTF-8"?>
<rss version="2.0" xmlns:torznab="http://torznab.com/schemas/2015/feed">
  <channel>
    <item>
      <title>[RandomGrp] Frieren - 01 (BD 1080p) [1111AAAA].mkv</title>
      <guid>nyaa-frieren-random</guid>
      <enclosure url="https://example.invalid/random.torrent" length="900000000" type="application/x-bittorrent" />
      <torznab:attr name="seeders" value="200" />
    </item>
    <item>
      <title>[Vodes] Frieren - 01 (BD 1080p 10bit FLAC Dual Audio) [2222BBBB].mkv</title>
      <guid>nyaa-frieren-vodes</guid>
      <enclosure url="https://example.invalid/vodes.torrent" length="1200000000" type="application/x-bittorrent" />
      <torznab:attr name="seeders" value="150" />
    </item>
  </channel>
</rss>"#;

    Mock::given(method("GET"))
        .and(path("/torznab/api"))
        .respond_with(ResponseTemplate::new(200).set_body_string(torznab_xml))
        .mount(&mock)
        .await;

    indexers::ActiveModel {
        id: Set(Uuid::new_v4().to_string()),
        name: Set("Nyaa Mock".to_string()),
        protocol: Set("torznab".to_string()),
        base_url: Set(format!("{}/torznab", mock.uri())),
        api_key_enc: Set(None),
        categories_json: Set("[5070]".to_string()),
        enabled: Set(true),
        enable_rss: Set(true),
        enable_interactive_search: Set(true),
        enable_automatic_search: Set(true),
        priority: Set(10),
        rate_limit_per_min: Set(60),
        minimum_seeders: Set(1),
        use_proxy: Set(false),
        tags_json: Set("[]".to_string()),
        download_client_id: Set(None),
        api_path: Set("/api".to_string()),
        additional_params: Set(None),
        retention_days: Set(None),
        allow_insecure_tls: Set(false),
        seed_ratio_limit: Set(None),
        seed_time_limit_mins: Set(None),
        season_pack_seed_time_mins: Set(None),
        freeleech_mode: Set("none".to_string()),
        skip_stalled_strikes: Set(false),
        last_rss_pub_date: Set(None),
        last_rss_guid: Set(None),
        total_queries: Set(0),
        total_failures: Set(0),
        last_checked_at: Set(None),
        last_error: Set(None),
        consecutive_failures: Set(0),
        backoff_until: Set(None),
        avg_response_ms: Set(0),
        created_at: Set(now),
        updated_at: Set(now),
    }
    .insert(&app.state.db)
    .await
    .unwrap();

    let res = app
        .router
        .clone()
        .oneshot(json_request(
            Method::POST,
            "/api/v1/indexers/search",
            Some(&cookie),
            json!({
                "media_item_id": item_id,
                "version_target_id": vt_id,
                "episode_ids": [ep_ids[0]],
                "season": 1,
                "episode": 1
            }),
        ))
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let search = body_json(res).await;
    let releases = search["releases"].as_array().unwrap();
    assert_eq!(releases[0]["release"]["guid"], "nyaa-frieren-vodes");
    assert_eq!(releases[0]["seadex"]["is_best"], true);
    assert!(
        releases[0]["evaluation"]["custom_format_score"]
            .as_i64()
            .unwrap()
            >= 3000
    );

    // 7. Batch Pack Importer: skips NCOP/Extras subdirs and preserves `.ass` sidecars
    let dl_dir = app._tmp.path().join("batch_torrent");
    let s1_dir = dl_dir.join("Season 01");
    let extras_dir = dl_dir.join("Extras");
    std::fs::create_dir_all(&s1_dir).unwrap();
    std::fs::create_dir_all(&extras_dir).unwrap();

    let ep1_path = s1_dir.join("[Judas] Frieren - 01 (BD 1080p).mkv");
    let ep1_ass = s1_dir.join("[Judas] Frieren - 01 (BD 1080p).eng.ass");
    let ep2_path = s1_dir.join("[Judas] Frieren - 02 (BD 1080p).mkv");
    let ncop_path = extras_dir.join("[Judas] Frieren - NCOP01 (BD 1080p).mkv");
    let pv_path = extras_dir.join("PV01.mkv");
    for p in [&ep1_path, &ep2_path, &ncop_path, &pv_path] {
        std::fs::write(p, b"fake-video-bytes").unwrap();
    }
    std::fs::write(&ep1_ass, b"[Script Info]\nTitle: Frieren Ep 1").unwrap();

    let plan = build_import_plan(
        &app.state.db,
        &item,
        &[ep1_path.clone(), ep2_path.clone(), ncop_path, pv_path],
        Some("[Judas] Frieren - 01-02 (BD 1080p) [Batch]"),
    )
    .await
    .unwrap()
    .expect("batch import plan should skip extras and match episodes 1 & 2");
    assert_eq!(plan.len(), 2);
    assert_eq!(plan[0].1.as_deref(), Some(ep_ids[0].as_str()));
    assert_eq!(plan[1].1.as_deref(), Some(ep_ids[1].as_str()));

    let mut mm_cfg = MediaManagementConfig::preset_trash();
    mm_cfg.use_ffprobe = false;
    let imported = import_downloaded_file(
        &app.state.db,
        &mm_cfg,
        &ImportFileRequest {
            source_path: ep1_path.to_string_lossy().to_string(),
            version_target_id: vt_id,
            episode_id: Some(ep_ids[0].clone()),
            mode: Some(ImportMode::Copy),
            release_title: Some("[Judas] Frieren - 01 (BD 1080p).mkv".to_string()),
        },
    )
    .await
    .unwrap();
    assert_eq!(
        imported.sidecars_imported.len(),
        1,
        "matching .eng.ass subtitle sidecar should be imported"
    );
    assert!(imported.sidecars_imported[0].ends_with(".eng.ass"));
}

#[tokio::test]
async fn anime_phase3_tvdb_user_pin_and_anilist_relations() {
    let app = TestApp::new().await;
    let cookie = setup_admin(&app).await;
    let mock = MockServer::start().await;

    // 1. Mock TVDB v4 `/login` endpoint
    Mock::given(method("POST"))
        .and(path("/v4/login"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "status": "success",
            "data": { "token": "eyJhbGciOiJIUzI1NiIsInR5cCI6IkpXVCJ9.mock" }
        })))
        .mount(&mock)
        .await;

    // Save TVDB v4 project key + user PIN + custom base URL
    let res = app
        .router
        .clone()
        .oneshot(json_request(
            Method::PUT,
            "/api/v1/settings/metadata",
            Some(&cookie),
            json!({
                "tvdb_api_key": "tvdb-project-key-123",
                "tvdb_pin": "SUB-PIN-9999",
                "tvdb_base_url": format!("{}/v4", mock.uri())
            }),
        ))
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let view = body_json(res).await;
    assert_eq!(view["tvdb_configured"], true);
    assert_eq!(view["tvdb_pin_configured"], true);
    // Secrets are never leaked back in metadata settings response
    assert!(view.get("tvdb_api_key").is_none());
    assert!(view.get("tvdb_pin").is_none());

    // Test saved TVDB credentials via POST /api/v1/settings/metadata/tvdb/test
    let res = app
        .router
        .clone()
        .oneshot(json_request(
            Method::POST,
            "/api/v1/settings/metadata/tvdb/test",
            Some(&cookie),
            json!({}),
        ))
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let test_out = body_json(res).await;
    assert_eq!(test_out["ok"], true);
    assert_eq!(test_out["mode"], "user_pin");

    // 2. Mock AniList GraphQL relations (linking Season 1 -> Mugen Train movie in local DB)
    set_setting(
        &app.state.db,
        &app.state.secret_key,
        SETTING_ANILIST_URL,
        &format!("{}/anilist", mock.uri()),
        false,
    )
    .await
    .unwrap();

    Mock::given(method("POST"))
        .and(path("/anilist"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "data": {
                "Media": {
                    "id": 101922,
                    "idMal": 38000,
                    "format": "TV",
                    "status": "FINISHED",
                    "episodes": 26,
                    "title": {
                        "romaji": "Kimetsu no Yaiba",
                        "english": "Demon Slayer: Kimetsu no Yaiba",
                        "native": "鬼滅の刃"
                    },
                    "synonyms": [],
                    "nextAiringEpisode": null,
                    "relations": {
                        "edges": [
                            {
                                "relationType": "SEQUEL",
                                "node": {
                                    "id": 112151,
                                    "format": "MOVIE",
                                    "title": {
                                        "romaji": "Kimetsu no Yaiba: Mugen Ressha-hen",
                                        "english": "Demon Slayer: Mugen Train"
                                    }
                                }
                            },
                            {
                                "relationType": "SIDE_STORY",
                                "node": {
                                    "id": 999999,
                                    "format": "OVA",
                                    "title": {
                                        "romaji": "Kimetsu Gakuen",
                                        "english": "Demon Slayer Academy"
                                    }
                                }
                            }
                        ]
                    }
                }
            }
        })))
        .mount(&mock)
        .await;

    let now = Utc::now().fixed_offset();
    let s1_id = Uuid::new_v4().to_string();
    let movie_id = Uuid::new_v4().to_string();
    for (id, mtype, title, al_id) in [
        (&s1_id, "anime", "Demon Slayer", 101922),
        (&movie_id, "movies", "Demon Slayer: Mugen Train", 112151),
    ] {
        media_items::ActiveModel {
            id: Set(id.clone()),
            media_type: Set(mtype.to_string()),
            tmdb_id: Set(None),
            tvdb_id: Set(None),
            imdb_id: Set(None),
            title: Set(title.to_string()),
            sort_title: Set(title.to_ascii_lowercase()),
            year: Set(Some(2019)),
            overview: Set(None),
            status: Set("released".to_string()),
            poster_url: Set(None),
            backdrop_url: Set(None),
            runtime_mins: Set(Some(24)),
            genres: Set(None),
            content_rating: Set(None),
            original_language: Set(Some("ja".to_string())),
            in_cinemas_date: Set(None),
            digital_release_date: Set(None),
            physical_release_date: Set(None),
            minimum_availability: Set("released".to_string()),
            collection_tmdb_id: Set(None),
            collection_name: Set(None),
            series_type: Set("anime".to_string()),
            use_season_folders: Set(true),
            broadcast_type: Set(None),
            network_name: Set(None),
            tvmaze_id: Set(None),
            anilist_id: Set(Some(al_id)),
            anidb_id: Set(None),
            mal_id: Set(None),
            episode_ordering: Set("tmdb_aired".to_string()),
            tmdb_episode_group_id: Set(None),
            aliases_json: Set("[]".to_string()),
            tags_json: Set("[]".to_string()),
            last_metadata_sync_at: Set(None),
            created_at: Set(now),
            updated_at: Set(now),
        }
        .insert(&app.state.db)
        .await
        .unwrap();
    }

    let res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::GET)
                .uri(format!("/api/v1/library/items/{s1_id}/anime-relations"))
                .header(header::COOKIE, &cookie)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let rels: Vec<Value> = serde_json::from_value(body_json(res).await).unwrap();
    assert_eq!(rels.len(), 2);
    assert_eq!(rels[0]["relation_type"], "SEQUEL");
    assert_eq!(rels[0]["local_media_item_id"], movie_id);
    assert_eq!(rels[1]["relation_type"], "SIDE_STORY");
    assert!(rels[1]["local_media_item_id"].is_null());
}

#[tokio::test]
async fn creating_anime_library_auto_seeds_anime_simple_profiles_idempotently() {
    let app = TestApp::new().await;
    let cookie = setup_admin(&app).await;

    let temp_dir = tempfile::tempdir().unwrap();
    let movies_dir = temp_dir.path().join("movies");
    let anime_dir_1 = temp_dir.path().join("anime1");
    let anime_dir_2 = temp_dir.path().join("anime2");
    std::fs::create_dir_all(&movies_dir).unwrap();
    std::fs::create_dir_all(&anime_dir_1).unwrap();
    std::fs::create_dir_all(&anime_dir_2).unwrap();

    // 1. Creating a Movies library must NOT pre-seed Anime Simple profiles
    let res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/api/v1/libraries")
                .header(header::COOKIE, &cookie)
                .header("x-requested-with", "Marquee")
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(
                    json!({
                        "name": "Movies",
                        "media_type": "movies",
                        "root_paths": [movies_dir.to_string_lossy().to_string()]
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::CREATED);

    let list_profiles = |router: axum::Router, cookie: String| async move {
        let r = router
            .oneshot(
                Request::builder()
                    .method(Method::GET)
                    .uri("/api/v1/quality/profiles")
                    .header(header::COOKIE, cookie)
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(r.status(), StatusCode::OK);
        serde_json::from_value::<Vec<Value>>(body_json(r).await).unwrap()
    };

    let before = list_profiles(app.router.clone(), cookie.clone()).await;
    assert!(
        !before.iter().any(|p| p["media_type"] == "anime"),
        "Anime Simple profiles should not be seeded before an anime library exists"
    );

    // 2. Creating an Anime library automatically pre-seeds all 3 Anime Simple profiles
    let res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/api/v1/libraries")
                .header(header::COOKIE, &cookie)
                .header("x-requested-with", "Marquee")
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(
                    json!({
                        "name": "Anime",
                        "media_type": "anime",
                        "root_paths": [anime_dir_1.to_string_lossy().to_string()]
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::CREATED);

    let after_first = list_profiles(app.router.clone(), cookie.clone()).await;
    let anime_profiles: Vec<&Value> = after_first
        .iter()
        .filter(|p| p["media_type"] == "anime" && p["source"] == "simple")
        .collect();
    assert_eq!(anime_profiles.len(), 3);
    for p in &anime_profiles {
        assert_eq!(p["cutoff_format_score"], 0);
        assert_eq!(p["simple_config"]["enabled"], true);
        assert!(p["simple_config"]["anime_preset"].is_string());
    }

    // 3. Creating a second Anime library is idempotent (no duplicate profiles)
    let res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/api/v1/libraries")
                .header(header::COOKIE, &cookie)
                .header("x-requested-with", "Marquee")
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(
                    json!({
                        "name": "Anime Movies",
                        "media_type": "anime",
                        "root_paths": [anime_dir_2.to_string_lossy().to_string()]
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::CREATED);

    let after_second = list_profiles(app.router.clone(), cookie.clone()).await;
    let anime_count = after_second
        .iter()
        .filter(|p| p["media_type"] == "anime" && p["source"] == "simple")
        .count();
    assert_eq!(anime_count, 3);
}

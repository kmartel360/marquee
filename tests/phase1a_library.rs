mod common;

use axum::{
    body::Body,
    http::{Method, Request, StatusCode, header},
};
use common::{TestApp, body_json, extract_cookie_pair};
use marquee::{
    db::settings_store::set_setting,
    library::{
        parser::{is_video_file, parse_release_name},
        tmdb::SETTING_TMDB_BASE_URL,
    },
};
use serde_json::json;
use std::path::Path;
use tempfile::TempDir;
use tower::ServiceExt;
use wiremock::{
    Mock, MockServer, ResponseTemplate,
    matchers::{method, path},
};

async fn setup_admin(app: &TestApp) -> String {
    let req = Request::builder()
        .method(Method::POST)
        .uri("/api/v1/auth/setup")
        .header("content-type", "application/json")
        .header("x-requested-with", "Marquee")
        .body(Body::from(
            json!({
                "username": "admin",
                "password": "supersecurepassword"
            })
            .to_string(),
        ))
        .unwrap();
    let res = app.router.clone().oneshot(req).await.unwrap();
    assert_eq!(res.status(), StatusCode::CREATED);
    extract_cookie_pair(&res)
}

#[test]
fn release_parser_extracts_movie_tv_and_anime_metadata() {
    let movie = parse_release_name(
        "Dune.Part.Two.2024.{edition-IMAX}.2160p.UHD.BluRay.REMUX.DV.HDR10.TrueHD.Atmos.7.1.HEVC-FraMeSToR.mkv",
    );
    assert_eq!(movie.title, "Dune Part Two");
    assert_eq!(movie.year, Some(2024));
    assert_eq!(movie.resolution.as_deref(), Some("2160p"));
    assert_eq!(movie.quality_source.as_deref(), Some("REMUX"));
    assert_eq!(movie.hdr_format.as_deref(), Some("DV HDR10"));
    assert_eq!(movie.video_codec.as_deref(), Some("HEVC"));
    assert_eq!(movie.audio_codec.as_deref(), Some("TrueHD Atmos"));
    assert_eq!(movie.audio_channels.as_deref(), Some("7.1"));
    assert_eq!(movie.edition.as_deref(), Some("IMAX"));
    assert_eq!(movie.release_group.as_deref(), Some("FraMeSToR"));

    let tv = parse_release_name("Severance.S02E03.1080p.WEB-DL.DDP5.1.H.265-NTb.mkv");
    assert_eq!(tv.title, "Severance");
    assert_eq!(tv.season, Some(2));
    assert_eq!(tv.episode, Some(3));
    assert_eq!(tv.resolution.as_deref(), Some("1080p"));
    assert_eq!(tv.quality_source.as_deref(), Some("WEB-DL"));
    assert_eq!(tv.release_group.as_deref(), Some("NTb"));

    let anime = parse_release_name("[SubsPlease] Frieren - 01 (1080p).mkv");
    assert_eq!(anime.title, "Frieren");
    assert_eq!(anime.absolute_episode, Some(1));
    assert_eq!(anime.release_group.as_deref(), Some("SubsPlease"));

    assert!(!is_video_file(Path::new("movie-sample.mkv")));
    assert!(is_video_file(Path::new("Dune (2024).mkv")));
}

#[tokio::test]
async fn libraries_fs_browser_tmdb_enrichment_and_multi_version_scan() {
    let mock_tmdb = MockServer::start().await;
    let app = TestApp::new().await;
    let cookie = setup_admin(&app).await;

    // Point TMDB client to wiremock & save test key
    set_setting(
        &app.state.db,
        &app.state.secret_key,
        SETTING_TMDB_BASE_URL,
        &mock_tmdb.uri(),
        false,
    )
    .await
    .unwrap();

    Mock::given(method("GET"))
        .and(path("/configuration"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({ "images": {} })))
        .mount(&mock_tmdb)
        .await;

    Mock::given(method("GET"))
        .and(path("/search/movie"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "results": [{
                "id": 693134,
                "title": "Dune: Part Two",
                "release_date": "2024-02-27",
                "overview": "Follow the mythic journey of Paul Atreides.",
                "poster_path": "/dune2.jpg",
                "backdrop_path": "/dune2-bg.jpg"
            }]
        })))
        .mount(&mock_tmdb)
        .await;

    // Test & save TMDB key
    let res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/api/v1/settings/metadata/tmdb/test")
                .header("content-type", "application/json")
                .header("x-requested-with", "Marquee")
                .header(header::COOKIE, &cookie)
                .body(Body::from(json!({ "api_key": "tmdb-test-key" }).to_string()))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);

    let res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::PUT)
                .uri("/api/v1/settings/metadata")
                .header("content-type", "application/json")
                .header("x-requested-with", "Marquee")
                .header(header::COOKIE, &cookie)
                .body(Body::from(
                    json!({ "tmdb_api_key": "tmdb-test-key" }).to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);

    // Create temp media directories for 1080p Movies, 4K Movies, and Music
    let media_root = TempDir::new().unwrap();
    let movies_1080 = media_root.path().join("movies");
    let movies_4k = media_root.path().join("movies-4k");
    let music_dir = media_root.path().join("music");
    std::fs::create_dir_all(movies_1080.join("Dune Part Two (2024)")).unwrap();
    std::fs::create_dir_all(movies_4k.join("Dune Part Two (2024)")).unwrap();
    std::fs::create_dir_all(&music_dir).unwrap();

    std::fs::write(
        movies_1080
            .join("Dune Part Two (2024)")
            .join("Dune.Part.Two.2024.1080p.BluRay.x264-GRP.mkv"),
        b"fake-1080p-bytes",
    )
    .unwrap();
    std::fs::write(
        movies_4k
            .join("Dune Part Two (2024)")
            .join("Dune.Part.Two.2024.2160p.REMUX.DV.HDR10.TrueHD.Atmos.7.1.HEVC-FraMeSToR.mkv"),
        b"fake-4k-remux-bytes",
    )
    .unwrap();

    // Browse temp media directory via FS browser API
    let browse_url = format!(
        "/api/v1/system/fs/browse?path={}",
        url::form_urlencoded::byte_serialize(media_root.path().to_string_lossy().as_bytes())
            .collect::<String>()
    );
    let res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .uri(&browse_url)
                .header(header::COOKIE, &cookie)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let browse = body_json(res).await;
    assert_eq!(browse["directories"].as_array().unwrap().len(), 3);

    // Create 3 libraries: Movies (1080p), 4K Movies (4K), and Music (Lossless)
    for (name, mtype, tier, path) in [
        ("Movies", "movies", "1080p", movies_1080.to_string_lossy().to_string()),
        ("4K Movies", "movies", "4K", movies_4k.to_string_lossy().to_string()),
        ("Music", "music", "Lossless", music_dir.to_string_lossy().to_string()),
    ] {
        let res = app
            .router
            .clone()
            .oneshot(
                Request::builder()
                    .method(Method::POST)
                    .uri("/api/v1/libraries")
                    .header("content-type", "application/json")
                    .header("x-requested-with", "Marquee")
                    .header(header::COOKIE, &cookie)
                    .body(Body::from(
                        json!({
                            "name": name,
                            "media_type": mtype,
                            "default_tier": tier,
                            "root_paths": [path]
                        })
                        .to_string(),
                    ))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(res.status(), StatusCode::CREATED);
    }

    // Run read-only scan across all libraries
    let res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/api/v1/libraries/scan-all")
                .header("x-requested-with", "Marquee")
                .header(header::COOKIE, &cookie)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let scan = body_json(res).await;
    assert_eq!(scan["files_indexed"], 2);

    // Verify Multi-Version unification: 1 unified media_item with 2 version_targets (1080p + 4K)!
    let res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/v1/library/items")
                .header(header::COOKIE, &cookie)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let items = body_json(res).await;
    assert_eq!(items.as_array().unwrap().len(), 1);
    assert_eq!(items[0]["title"], "Dune: Part Two");
    assert_eq!(items[0]["tmdb_id"], 693134);
    assert_eq!(items[0]["versions"].as_array().unwrap().len(), 2);

    // Re-scan must be idempotent (still 1 item, 2 versions, 1 file each)
    let res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/api/v1/libraries/scan-all")
                .header("x-requested-with", "Marquee")
                .header(header::COOKIE, &cookie)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);

    let res = app
        .router
        .oneshot(
            Request::builder()
                .uri("/api/v1/library/items")
                .header(header::COOKIE, &cookie)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    let items_after = body_json(res).await;
    assert_eq!(items_after.as_array().unwrap().len(), 1);
    assert_eq!(items_after[0]["versions"].as_array().unwrap().len(), 2);
}

#[tokio::test]
async fn unified_search_combines_local_library_and_tmdb_multi_search() {
    let mock_tmdb = MockServer::start().await;
    let app = TestApp::new().await;
    let cookie = setup_admin(&app).await;

    // 1. Without TMDB configured, unified search still works cleanly.
    let res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/v1/library/search?q=dune")
                .header(header::COOKIE, &cookie)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let body = body_json(res).await;
    assert_eq!(body["tmdb_configured"], false);
    assert_eq!(body["library"].as_array().unwrap().len(), 0);
    assert_eq!(body["discover"].as_array().unwrap().len(), 0);

    // 2. Configure TMDB mock + API key.
    set_setting(
        &app.state.db,
        &app.state.secret_key,
        SETTING_TMDB_BASE_URL,
        &mock_tmdb.uri(),
        false,
    )
    .await
    .unwrap();

    let res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::PUT)
                .uri("/api/v1/settings/metadata")
                .header("content-type", "application/json")
                .header("x-requested-with", "Marquee")
                .header(header::COOKIE, &cookie)
                .body(Body::from(json!({ "tmdb_api_key": "test-key" }).to_string()))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);

    // Mock movie details so we can add Dune: Part Two to the local library.
    Mock::given(method("GET"))
        .and(path("/movie/693134"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "id": 693134,
            "title": "Dune: Part Two",
            "release_date": "2024-02-27",
            "overview": "Paul Atreides unites with the Fremen.",
            "status": "Released",
            "poster_path": "/dune2.jpg",
            "runtime": 166,
            "genres": [{ "name": "Science Fiction" }]
        })))
        .mount(&mock_tmdb)
        .await;

    let tmp_lib = TempDir::new().unwrap();
    let lib_res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/api/v1/libraries")
                .header("content-type", "application/json")
                .header("x-requested-with", "Marquee")
                .header(header::COOKIE, &cookie)
                .body(Body::from(
                    json!({
                        "name": "Movies",
                        "media_type": "movies",
                        "default_tier": "1080p",
                        "root_paths": [tmp_lib.path().to_string_lossy()]
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(lib_res.status(), StatusCode::CREATED);
    let lib_id = body_json(lib_res).await["id"].as_str().unwrap().to_string();

    let res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/api/v1/library/items")
                .header("content-type", "application/json")
                .header("x-requested-with", "Marquee")
                .header(header::COOKIE, &cookie)
                .body(Body::from(
                    json!({
                        "media_type": "movies",
                        "tmdb_id": 693134,
                        "library_ids": [lib_id]
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::CREATED);
    let created = body_json(res).await;
    let local_id = created["id"].as_str().unwrap().to_string();

    // Mock /search/multi returning a movie (owned), a TV show (not owned), and a person (filtered out).
    Mock::given(method("GET"))
        .and(path("/search/multi"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "results": [
                {
                    "id": 693134,
                    "media_type": "movie",
                    "title": "Dune: Part Two",
                    "release_date": "2024-02-27",
                    "overview": "Paul Atreides unites with the Fremen.",
                    "poster_path": "/dune2.jpg",
                    "vote_average": 8.3
                },
                {
                    "id": 90228,
                    "media_type": "tv",
                    "name": "Dune: Prophecy",
                    "first_air_date": "2024-11-17",
                    "overview": "Ten thousand years before Paul Atreides.",
                    "poster_path": "/prophecy.jpg",
                    "vote_average": 7.4
                },
                {
                    "id": 999999,
                    "media_type": "person",
                    "name": "Frank Herbert"
                }
            ]
        })))
        .mount(&mock_tmdb)
        .await;

    let res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/v1/library/search?q=dune")
                .header(header::COOKIE, &cookie)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let body = body_json(res).await;
    assert_eq!(body["tmdb_configured"], true);
    assert!(body["tmdb_error"].is_null());

    let lib = body["library"].as_array().unwrap();
    assert_eq!(lib.len(), 1);
    assert_eq!(lib[0]["id"], local_id);

    let discover = body["discover"].as_array().unwrap();
    // Person entry must be filtered out; 2 results remain.
    assert_eq!(discover.len(), 2);
    assert_eq!(discover[0]["tmdb_id"], 693134);
    assert_eq!(discover[0]["media_type"], "movies");
    assert_eq!(discover[0]["library_item_id"], local_id);
    assert_eq!(discover[1]["tmdb_id"], 90228);
    assert_eq!(discover[1]["media_type"], "tv");
    assert!(discover[1]["library_item_id"].is_null());
}

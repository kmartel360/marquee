use axum::{
    body::Body,
    http::{Method, Request, StatusCode, header},
};
use crate::common::{TestApp, body_json, extract_cookie_pair};
use marquee::{db::settings_store::set_setting, library::tmdb::SETTING_TMDB_BASE_URL};
use serde_json::json;
use std::time::Duration;
use tempfile::TempDir;
use tower::ServiceExt;
use wiremock::{
    Mock, MockServer, ResponseTemplate,
    matchers::{method, path, query_param},
};

async fn setup_admin_with_tmdb(app: &TestApp, mock_tmdb: &MockServer) -> String {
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
    let cookie = extract_cookie_pair(&res);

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
                .body(Body::from(
                    json!({ "tmdb_api_key": "tmdb-test-key" }).to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);

    cookie
}

#[tokio::test]
async fn background_scan_deep_metadata_and_tv_seasons_episode_linking() {
    let mock_tmdb = MockServer::start().await;
    let app = TestApp::new().await;
    let cookie = setup_admin_with_tmdb(&app, &mock_tmdb).await;

    // Mock movie search + deep movie details
    Mock::given(method("GET"))
        .and(path("/search/movie"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "results": [{
                "id": 693134,
                "title": "Dune: Part Two",
                "release_date": "2024-02-27",
                "overview": "Paul Atreides unites with the Fremen.",
                "poster_path": "/dune2.jpg",
                "backdrop_path": "/dune2-bg.jpg"
            }]
        })))
        .mount(&mock_tmdb)
        .await;

    Mock::given(method("GET"))
        .and(path("/movie/693134"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "id": 693134,
            "title": "Dune: Part Two",
            "release_date": "2024-02-27",
            "overview": "Paul Atreides unites with the Fremen.",
            "poster_path": "/dune2.jpg",
            "backdrop_path": "/dune2-bg.jpg",
            "runtime": 166,
            "status": "Released",
            "genres": [
                { "id": 878, "name": "Science Fiction" },
                { "id": 12, "name": "Adventure" }
            ],
            "external_ids": { "imdb_id": "tt15239678" },
            "release_dates": {
                "results": [{
                    "iso_3166_1": "US",
                    "release_dates": [{ "certification": "PG-13" }]
                }]
            }
        })))
        .mount(&mock_tmdb)
        .await;

    // Mock TV search + deep TV details + Season 1 episodes
    Mock::given(method("GET"))
        .and(path("/search/tv"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "results": [{
                "id": 95396,
                "name": "Severance",
                "first_air_date": "2022-02-18",
                "overview": "Mark leads a team of office workers whose memories have been surgically divided.",
                "poster_path": "/sev.jpg",
                "backdrop_path": "/sev-bg.jpg"
            }]
        })))
        .mount(&mock_tmdb)
        .await;

    Mock::given(method("GET"))
        .and(path("/tv/95396"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "id": 95396,
            "name": "Severance",
            "first_air_date": "2022-02-18",
            "overview": "Mark leads a team of office workers whose memories have been surgically divided.",
            "poster_path": "/sev.jpg",
            "backdrop_path": "/sev-bg.jpg",
            "episode_run_time": [50],
            "status": "Returning Series",
            "genres": [
                { "id": 18, "name": "Drama" },
                { "id": 9648, "name": "Mystery" }
            ],
            "external_ids": { "imdb_id": "tt11280740", "tvdb_id": 371980 },
            "content_ratings": {
                "results": [{ "iso_3166_1": "US", "rating": "TV-MA" }]
            },
            "seasons": [
                { "season_number": 0, "name": "Specials", "episode_count": 1, "poster_path": null },
                { "season_number": 1, "name": "Season 1", "episode_count": 3, "poster_path": "/sev-s1.jpg" }
            ]
        })))
        .mount(&mock_tmdb)
        .await;

    Mock::given(method("GET"))
        .and(path("/tv/95396/season/1"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "season_number": 1,
            "episodes": [
                {
                    "episode_number": 1,
                    "name": "Good News About Hell",
                    "overview": "Mark is promoted to lead a team.",
                    "air_date": "2022-02-18"
                },
                {
                    "episode_number": 2,
                    "name": "Half Loop",
                    "overview": "The team trains new hire Helly.",
                    "air_date": "2022-02-18"
                },
                {
                    "episode_number": 3,
                    "name": "In Perpetuity",
                    "overview": "Mark takes the team on a field trip.",
                    "air_date": "2022-02-25"
                }
            ]
        })))
        .mount(&mock_tmdb)
        .await;

    // Create temp movie & TV media folders
    let media_root = TempDir::new().unwrap();
    let movies_dir = media_root.path().join("movies");
    let tv_dir = media_root.path().join("tv");
    std::fs::create_dir_all(movies_dir.join("Dune Part Two (2024)")).unwrap();
    std::fs::create_dir_all(tv_dir.join("Severance").join("Season 01")).unwrap();

    std::fs::write(
        movies_dir
            .join("Dune Part Two (2024)")
            .join("Dune.Part.Two.2024.2160p.UHD.BluRay.REMUX.DV.HDR10.mkv"),
        b"movie-data",
    )
    .unwrap();
    std::fs::write(
        tv_dir
            .join("Severance")
            .join("Season 01")
            .join("Severance.S01E01.1080p.WEB-DL.mkv"),
        b"ep1",
    )
    .unwrap();
    std::fs::write(
        tv_dir
            .join("Severance")
            .join("Season 01")
            .join("Severance.S01E02.1080p.WEB-DL.mkv"),
        b"ep2",
    )
    .unwrap();

    // Create Movies and TV libraries
    for (name, media_type, dir) in [
        ("Movies", "movies", &movies_dir),
        ("TV Shows", "tv", &tv_dir),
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
                            "media_type": media_type,
                            "root_paths": [dir.to_string_lossy()]
                        })
                        .to_string(),
                    ))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(res.status(), StatusCode::CREATED);
    }

    // Trigger async background scan-all
    let res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/api/v1/libraries/scan-all?background=true")
                .header("x-requested-with", "Marquee")
                .header(header::COOKIE, &cookie)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::ACCEPTED);
    let accepted = body_json(res).await;
    let job_id = accepted["job_id"].as_str().unwrap().to_string();

    // Poll scan status until completed
    let mut completed = false;
    for _ in 0..40 {
        let res = app
            .router
            .clone()
            .oneshot(
                Request::builder()
                    .uri("/api/v1/libraries/scan/status")
                    .header(header::COOKIE, &cookie)
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(res.status(), StatusCode::OK);
        let status = body_json(res).await;
        if let Some(job) = status
            .as_array()
            .unwrap()
            .iter()
            .find(|j| j["job_id"] == job_id)
            && job["status"] == "completed"
        {
            completed = true;
            assert!(job["summary"]["files_indexed"].as_u64().unwrap() >= 3);
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert!(completed, "background scan job did not complete in time");

    // Fetch library items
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
    let items_json = body_json(res).await;
    let items = items_json.as_array().unwrap();
    assert_eq!(items.len(), 2);

    let movie_id = items
        .iter()
        .find(|i| i["media_type"] == "movies")
        .unwrap()["id"]
        .as_str()
        .unwrap()
        .to_string();
    let tv_id = items
        .iter()
        .find(|i| i["media_type"] == "tv")
        .unwrap()["id"]
        .as_str()
        .unwrap()
        .to_string();

    // Verify deep movie metadata
    let res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .uri(format!("/api/v1/library/items/{movie_id}"))
                .header(header::COOKIE, &cookie)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let movie_detail = body_json(res).await;
    assert_eq!(movie_detail["imdb_id"], "tt15239678");
    assert_eq!(movie_detail["runtime_mins"], 166);
    assert_eq!(movie_detail["content_rating"], "PG-13");
    assert_eq!(movie_detail["genres"][0], "Science Fiction");

    // Verify TV deep metadata + Season 1 episodes + file linking
    let res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .uri(format!("/api/v1/library/items/{tv_id}"))
                .header(header::COOKIE, &cookie)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let tv_detail = body_json(res).await;
    assert_eq!(tv_detail["imdb_id"], "tt11280740");
    assert_eq!(tv_detail["tvdb_id"], 371980);
    assert_eq!(tv_detail["content_rating"], "TV-MA");
    assert_eq!(tv_detail["runtime_mins"], 50);

    let seasons = tv_detail["seasons"].as_array().unwrap();
    assert_eq!(seasons.len(), 2);
    let season1 = seasons
        .iter()
        .find(|s| s["season_number"] == 1)
        .expect("Season 1 should be present");
    let episodes = season1["episodes"].as_array().unwrap();
    assert_eq!(episodes.len(), 3);
    assert_eq!(episodes[0]["title"], "Good News About Hell");
    assert_eq!(episodes[0]["has_file"], true);
    assert_eq!(episodes[1]["title"], "Half Loop");
    assert_eq!(episodes[1]["has_file"], true);
    assert_eq!(episodes[2]["title"], "In Perpetuity");
    assert_eq!(episodes[2]["has_file"], false);
}

#[tokio::test]
async fn tmdb_search_add_title_with_multiple_targets_and_fix_match() {
    let mock_tmdb = MockServer::start().await;
    let app = TestApp::new().await;
    let cookie = setup_admin_with_tmdb(&app, &mock_tmdb).await;

    Mock::given(method("GET"))
        .and(path("/search/movie"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "results": [{
                "id": 157336,
                "title": "Interstellar",
                "release_date": "2014-11-05",
                "overview": "A team of explorers travel through a wormhole.",
                "poster_path": "/interstellar.jpg",
                "backdrop_path": "/interstellar-bg.jpg"
            }]
        })))
        .mount(&mock_tmdb)
        .await;

    Mock::given(method("GET"))
        .and(path("/movie/157336"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "id": 157336,
            "title": "Interstellar",
            "release_date": "2014-11-05",
            "overview": "A team of explorers travel through a wormhole.",
            "poster_path": "/interstellar.jpg",
            "backdrop_path": "/interstellar-bg.jpg",
            "runtime": 169,
            "status": "Released",
            "genres": [{ "id": 878, "name": "Science Fiction" }],
            "external_ids": { "imdb_id": "tt0816692" },
            "release_dates": {
                "results": [{
                    "iso_3166_1": "US",
                    "release_dates": [{ "certification": "PG-13" }]
                }]
            }
        })))
        .mount(&mock_tmdb)
        .await;

    Mock::given(method("GET"))
        .and(path("/movie/27205"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "id": 27205,
            "title": "Inception",
            "release_date": "2010-07-15",
            "overview": "Cobb steals secrets from dreams.",
            "poster_path": "/inception.jpg",
            "backdrop_path": "/inception-bg.jpg",
            "runtime": 148,
            "status": "Released",
            "genres": [{ "id": 28, "name": "Action" }],
            "external_ids": { "imdb_id": "tt1375666" },
            "release_dates": {
                "results": [{
                    "iso_3166_1": "US",
                    "release_dates": [{ "certification": "PG-13" }]
                }]
            }
        })))
        .mount(&mock_tmdb)
        .await;

    // Create two movie libraries (1080p + 4K)
    let root = TempDir::new().unwrap();
    let mut lib_ids = Vec::new();
    for (name, sub) in [("Movies 1080p", "movies"), ("Movies 4K", "movies-4k")] {
        let dir = root.path().join(sub);
        std::fs::create_dir_all(&dir).unwrap();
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
                            "media_type": "movies",
                            "root_paths": [dir.to_string_lossy()]
                        })
                        .to_string(),
                    ))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(res.status(), StatusCode::CREATED);
        lib_ids.push(body_json(res).await["id"].as_str().unwrap().to_string());
    }

    // 1. TMDB search endpoint
    let res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/v1/library/tmdb/search?q=Interstellar&media_type=movies")
                .header(header::COOKIE, &cookie)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let search_json = body_json(res).await;
    assert_eq!(search_json[0]["tmdb_id"], 157336);

    // 2. Add New Title targeting both libraries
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
                        "tmdb_id": 157336,
                        "media_type": "movies",
                        "library_ids": lib_ids,
                        "monitored": true
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::CREATED);
    let added = body_json(res).await;
    let item_id = added["id"].as_str().unwrap().to_string();
    assert_eq!(added["title"], "Interstellar");
    assert_eq!(added["imdb_id"], "tt0816692");
    assert_eq!(added["runtime_mins"], 169);
    assert_eq!(added["versions"].as_array().unwrap().len(), 2);

    // 3. Fix Match -> switch item to Inception (27205)
    let res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri(format!("/api/v1/library/items/{item_id}/match"))
                .header("content-type", "application/json")
                .header("x-requested-with", "Marquee")
                .header(header::COOKIE, &cookie)
                .body(Body::from(
                    json!({
                        "tmdb_id": 27205,
                        "media_type": "movies"
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let fixed = body_json(res).await;
    assert_eq!(fixed["title"], "Inception");
    assert_eq!(fixed["tmdb_id"], 27205);
    assert_eq!(fixed["imdb_id"], "tt1375666");
    assert_eq!(fixed["runtime_mins"], 148);
}

#[tokio::test]
async fn scanner_applies_library_defaults_for_availability_season_folders_and_monitor_preset() {
    let app = TestApp::new().await;
    let res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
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
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::CREATED);
    let cookie = extract_cookie_pair(&res);

    let tmp = TempDir::new().unwrap();
    let movies_root = tmp.path().join("movies");
    let movie_dir = movies_root.join("Dune (2021)");
    std::fs::create_dir_all(&movie_dir).unwrap();
    std::fs::write(movie_dir.join("Dune (2021) 1080p.mkv"), b"movie").unwrap();

    let tv_root = tmp.path().join("tv");
    let show_dir = tv_root.join("Silo (2023)");
    std::fs::create_dir_all(&show_dir).unwrap();
    std::fs::write(show_dir.join("Silo.S01E01.1080p.mkv"), b"ep1").unwrap();
    std::fs::write(show_dir.join("Silo.S01E02.1080p.mkv"), b"ep2").unwrap();

    // 1. Movie library with default_minimum_availability = "in_cinemas"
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
                        "name": "Movies",
                        "media_type": "movies",
                        "default_minimum_availability": "in_cinemas",
                        "root_paths": [movies_root.to_string_lossy()]
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::CREATED);
    let movies_lib_id = body_json(res).await["id"].as_str().unwrap().to_string();

    // 2. TV library with default_use_season_folders = false and default_monitor_preset = "pilot"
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
                        "name": "TV",
                        "media_type": "tv",
                        "default_use_season_folders": false,
                        "default_monitor_preset": "pilot",
                        "root_paths": [tv_root.to_string_lossy()]
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::CREATED);
    let tv_lib_id = body_json(res).await["id"].as_str().unwrap().to_string();

    // Scan both libraries
    for lib_id in [&movies_lib_id, &tv_lib_id] {
        let res = app
            .router
            .clone()
            .oneshot(
                Request::builder()
                    .method(Method::POST)
                    .uri(format!("/api/v1/libraries/{lib_id}/scan"))
                    .header("x-requested-with", "Marquee")
                    .header(header::COOKIE, &cookie)
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(res.status(), StatusCode::OK);
    }

    // Verify movie inherited default_minimum_availability = "in_cinemas"
    let res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .uri(format!("/api/v1/library/items?library_id={movies_lib_id}"))
                .header(header::COOKIE, &cookie)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let movies = body_json(res).await;
    assert_eq!(movies[0]["minimum_availability"], "in_cinemas");

    // Verify TV show inherited default_use_season_folders = false and applied "pilot" monitor preset
    let res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .uri(format!("/api/v1/library/items?library_id={tv_lib_id}"))
                .header(header::COOKIE, &cookie)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let shows = body_json(res).await;
    let show_id = shows[0]["id"].as_str().unwrap().to_string();

    let res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .uri(format!("/api/v1/library/items/{show_id}"))
                .header(header::COOKIE, &cookie)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let show_detail = body_json(res).await;
    assert_eq!(show_detail["use_season_folders"], false);
    assert_eq!(show_detail["versions"][0]["monitor_preset"], "pilot");

    let eps = show_detail["seasons"][0]["episodes"].as_array().unwrap();
    assert_eq!(eps.len(), 2);
    let ep1 = eps.iter().find(|e| e["episode_number"] == 1).unwrap();
    let ep2 = eps.iter().find(|e| e["episode_number"] == 2).unwrap();
    assert_eq!(
        ep1["version_status"][0]["monitored"], true,
        "pilot preset must monitor S01E01 on initial scan"
    );
    assert_eq!(
        ep2["version_status"][0]["monitored"], false,
        "pilot preset must unmonitor S01E02 on initial scan"
    );
}

#[tokio::test]
async fn fix_match_merges_unmatched_movie_into_existing_tmdb_title_as_version() {
    let app = TestApp::new().await;

    // Mock TMDB: "Leon The Professional" matches TMDB #101, while "Leon Unmatched Cut" returns empty
    let tmdb_mock = MockServer::start().await;
    let cookie = setup_admin_with_tmdb(&app, &tmdb_mock).await;
    Mock::given(method("GET"))
        .and(path("/search/movie"))
        .and(query_param("query", "Leon The Professional"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "results": [{
                "id": 101,
                "title": "Léon: The Professional",
                "release_date": "1994-09-14",
                "overview": "Hitman and apprentice.",
                "poster_path": "/leon.jpg",
                "backdrop_path": null
            }]
        })))
        .mount(&tmdb_mock)
        .await;

    Mock::given(method("GET"))
        .and(path("/search/movie"))
        .and(query_param("query", "Leon Unmatched Cut"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "results": []
        })))
        .mount(&tmdb_mock)
        .await;

    Mock::given(method("GET"))
        .and(path("/movie/101"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "id": 101,
            "title": "Léon: The Professional",
            "release_date": "1994-09-14",
            "overview": "Hitman and apprentice.",
            "runtime": 110,
            "imdb_id": "tt0110413",
            "status": "Released",
            "genres": [{"id": 80, "name": "Crime"}],
            "poster_path": "/leon.jpg",
            "backdrop_path": null
        })))
        .mount(&tmdb_mock)
        .await;

    // Create two movie folders on disk: one auto-matches TMDB #101, one stays unmatched
    let media_dir = TempDir::new().unwrap();
    let dir1 = media_dir.path().join("Leon The Professional (1994)");
    let dir2 = media_dir.path().join("Leon Unmatched Cut");
    std::fs::create_dir_all(&dir1).unwrap();
    std::fs::create_dir_all(&dir2).unwrap();
    std::fs::write(
        dir1.join("Leon.The.Professional.1994.1080p.BluRay.mkv"),
        b"1080p-bytes",
    )
    .unwrap();
    std::fs::write(
        dir2.join("Leon.Unmatched.Cut.2160p.Remux.mkv"),
        b"2160p-bytes",
    )
    .unwrap();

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
                        "name": "Movies",
                        "media_type": "movies",
                        "root_paths": [media_dir.path().to_string_lossy()]
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::CREATED);
    let lib_id = body_json(res).await["id"].as_str().unwrap().to_string();

    let res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri(format!("/api/v1/libraries/{lib_id}/scan"))
                .header("x-requested-with", "Marquee")
                .header(header::COOKIE, &cookie)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);

    // Verify we have 1 matched item (TMDB #101) and 1 unmatched item
    let res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .uri(format!("/api/v1/library/items?library_id={lib_id}"))
                .header(header::COOKIE, &cookie)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let items = body_json(res).await;
    let items_arr = items.as_array().unwrap();
    assert_eq!(items_arr.len(), 2);

    let matched_item = items_arr.iter().find(|i| i["tmdb_id"] == 101).unwrap();
    let unmatched_item = items_arr.iter().find(|i| i["tmdb_id"].is_null()).unwrap();
    let matched_id = matched_item["id"].as_str().unwrap().to_string();
    let unmatched_id = unmatched_item["id"].as_str().unwrap().to_string();

    // Commit Match on the unmatched item to TMDB #101 -> should merge as a second version!
    let res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri(format!("/api/v1/library/items/{unmatched_id}/match"))
                .header("content-type", "application/json")
                .header("x-requested-with", "Marquee")
                .header(header::COOKIE, &cookie)
                .body(Body::from(json!({ "tmdb_id": 101 }).to_string()))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let merged = body_json(res).await;
    assert_eq!(merged["id"], matched_id);
    assert_eq!(merged["tmdb_id"], 101);
    assert_eq!(merged["title"], "Léon: The Professional");

    let versions = merged["versions"].as_array().unwrap();
    assert_eq!(versions.len(), 2, "merged movie must keep both versions");
    let labels: Vec<&str> = versions
        .iter()
        .map(|v| v["label"].as_str().unwrap())
        .collect();
    assert_ne!(labels[0], labels[1], "merged version labels must be disambiguated");
    assert!(
        labels.iter().any(|l| l.contains("2160p")),
        "expected resolution hint in disambiguated label, got {labels:?}"
    );
    let total_files: usize = versions
        .iter()
        .map(|v| v["files"].as_array().unwrap().len())
        .sum();
    assert_eq!(total_files, 2, "both movie files must be preserved after merge");

    // Old unmatched media_item must be deleted
    let res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .uri(format!("/api/v1/library/items/{unmatched_id}"))
                .header(header::COOKIE, &cookie)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::NOT_FOUND);

    // Unmatched queue must now be empty
    let res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/v1/library/unmatched")
                .header(header::COOKIE, &cookie)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let unmatched_resp = body_json(res).await;
    assert_eq!(unmatched_resp["total_count"], 0);
}

#[tokio::test]
async fn tmdb_search_supports_direct_tmdb_id_prefix_and_url() {
    let app = TestApp::new().await;
    let tmdb_mock = MockServer::start().await;
    let cookie = setup_admin_with_tmdb(&app, &tmdb_mock).await;

    Mock::given(method("GET"))
        .and(path("/movie/101"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "id": 101,
            "title": "Léon: The Professional",
            "release_date": "1994-09-14",
            "overview": "Hitman and apprentice.",
            "runtime": 110,
            "imdb_id": "tt0110413",
            "status": "Released",
            "genres": [],
            "poster_path": "/leon.jpg",
            "backdrop_path": null
        })))
        .mount(&tmdb_mock)
        .await;

    Mock::given(method("GET"))
        .and(path("/search/movie"))
        .and(query_param("query", "101"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "results": [{
                "id": 11674,
                "title": "101 Dalmatians",
                "release_date": "1996-11-27",
                "overview": "Puppies.",
                "poster_path": null,
                "backdrop_path": null
            }]
        })))
        .mount(&tmdb_mock)
        .await;

    Mock::given(method("GET"))
        .and(path("/tv/1396"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "id": 1396,
            "name": "Breaking Bad",
            "first_air_date": "2008-01-20",
            "overview": "Chemistry teacher.",
            "status": "Ended",
            "genres": [],
            "seasons": [],
            "poster_path": "/bb.jpg",
            "backdrop_path": null
        })))
        .mount(&tmdb_mock)
        .await;

    // 1. Bare numeric movie ID: puts exact TMDB #101 first AND keeps text hits ("101 Dalmatians")
    let res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/v1/library/tmdb/search?media_type=movies&q=101")
                .header(header::COOKIE, &cookie)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let hits = body_json(res).await;
    let arr = hits.as_array().unwrap();
    assert_eq!(arr.len(), 2);
    assert_eq!(arr[0]["tmdb_id"], 101);
    assert_eq!(arr[0]["title"], "Léon: The Professional");
    assert_eq!(arr[1]["tmdb_id"], 11674);

    // 2. Explicit formats: tmdb:101, #101, and full TMDB URL return only the exact match
    for raw_q in [
        "tmdb%3A101",
        "%23101",
        "https%3A%2F%2Fwww.themoviedb.org%2Fmovie%2F101-leon-the-professional",
    ] {
        let res = app
            .router
            .clone()
            .oneshot(
                Request::builder()
                    .uri(format!("/api/v1/library/tmdb/search?media_type=movies&q={raw_q}"))
                    .header(header::COOKIE, &cookie)
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(res.status(), StatusCode::OK);
        let hits = body_json(res).await;
        let arr = hits.as_array().unwrap();
        assert_eq!(arr.len(), 1, "query {raw_q} should return exact match");
        assert_eq!(arr[0]["tmdb_id"], 101);
    }

    // 3. TV lookup by explicit TMDB ID
    let res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/v1/library/tmdb/search?media_type=tv&q=tmdb%3A1396")
                .header(header::COOKIE, &cookie)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let hits = body_json(res).await;
    let arr = hits.as_array().unwrap();
    assert_eq!(arr.len(), 1);
    assert_eq!(arr[0]["tmdb_id"], 1396);
    assert_eq!(arr[0]["title"], "Breaking Bad");
}

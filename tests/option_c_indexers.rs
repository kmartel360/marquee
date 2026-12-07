mod common;

use axum::{
    body::Body,
    http::{Method, Request, StatusCode, header},
};
use common::{TestApp, body_json, extract_cookie_pair};
use serde_json::json;
use tower::ServiceExt;
use wiremock::{
    Mock, MockServer, ResponseTemplate,
    matchers::{method, path, query_param},
};

async fn setup_admin(app: &TestApp) -> String {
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
    extract_cookie_pair(&res)
}

#[tokio::test]
async fn newznab_torznab_caps_interactive_search_scoring_and_backoff() {
    let mock = MockServer::start().await;
    let app = TestApp::new().await;
    let cookie = setup_admin(&app).await;

    // 1. Mock Newznab ?t=caps and ?t=movie
    Mock::given(method("GET"))
        .and(path("/usenet/api"))
        .and(query_param("t", "caps"))
        .respond_with(ResponseTemplate::new(200).set_body_string(
            r#"<?xml version="1.0" encoding="UTF-8"?>
<caps>
  <searching>
    <search available="yes"/>
    <tv-search available="yes"/>
    <movie-search available="yes"/>
  </searching>
  <categories>
    <category id="2000" name="Movies"/>
    <category id="5000" name="TV"/>
  </categories>
</caps>"#,
        ))
        .mount(&mock)
        .await;

    Mock::given(method("GET"))
        .and(path("/usenet/api"))
        .and(query_param("t", "movie"))
        .respond_with(ResponseTemplate::new(200).set_body_string(
            r#"<?xml version="1.0" encoding="UTF-8"?>
<rss version="2.0" xmlns:newznab="http://www.newznab.com/DTD/2010/feeds/attributes/">
  <channel>
    <item>
      <title>Dune.Part.Two.2024.2160p.UHD.BluRay.REMUX.DV.HDR10.TrueHD.Atmos.7.1.HEVC-FraMeSToR</title>
      <guid>nzb-remux-1</guid>
      <pubDate>Sat, 05 Dec 2026 12:00:00 +0000</pubDate>
      <link>https://nzb.example/get/1.nzb?apikey=secret123</link>
      <enclosure url="https://nzb.example/get/1.nzb?apikey=secret123" length="72000000000" type="application/x-nzb"/>
      <newznab:attr name="category" value="2045"/>
      <newznab:attr name="size" value="72000000000"/>
      <newznab:attr name="language" value="English"/>
    </item>
    <item>
      <title>Dune.Part.Two.2024.2160p.WEB-DL.HDCAM-BADGRP</title>
      <guid>nzb-cam-2</guid>
      <link>https://nzb.example/get/2.nzb</link>
      <enclosure url="https://nzb.example/get/2.nzb" length="4000000000" type="application/x-nzb"/>
    </item>
  </channel>
</rss>"#,
        ))
        .mount(&mock)
        .await;

    // 2. Mock Torznab ?t=movie (1 healthy high-seeder WEB-DL + 1 low-seeder Bluray)
    Mock::given(method("GET"))
        .and(path("/torrent/api"))
        .and(query_param("t", "movie"))
        .respond_with(ResponseTemplate::new(200).set_body_string(
            r#"<?xml version="1.0" encoding="UTF-8"?>
<rss version="2.0" xmlns:torznab="http://torznab.com/schemas/2015/feed">
  <channel>
    <item>
      <title>Dune.Part.Two.2024.2160p.WEB-DL.DDP5.1.H.265-NTb</title>
      <guid>tor-webdl-1</guid>
      <link>magnet:?xt=urn:btih:webdl1</link>
      <size>18000000000</size>
      <torznab:attr name="seeders" value="50"/>
      <torznab:attr name="peers" value="62"/>
      <torznab:attr name="downloadvolumefactor" value="0"/>
    </item>
    <item>
      <title>Dune.Part.Two.2024.2160p.BluRay.HEVC-LOWSEED</title>
      <guid>tor-lowseed-2</guid>
      <link>magnet:?xt=urn:btih:lowseed2</link>
      <size>32000000000</size>
      <torznab:attr name="seeders" value="1"/>
      <torznab:attr name="peers" value="2"/>
    </item>
  </channel>
</rss>"#,
        ))
        .mount(&mock)
        .await;

    // 3. Mock flaky indexer returning HTTP 500
    Mock::given(method("GET"))
        .and(path("/flaky/api"))
        .respond_with(ResponseTemplate::new(500))
        .mount(&mock)
        .await;

    // Test ?t=caps endpoint directly
    let res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/api/v1/indexers/test")
                .header("content-type", "application/json")
                .header("x-requested-with", "Marquee")
                .header(header::COOKIE, &cookie)
                .body(Body::from(
                    json!({
                        "base_url": format!("{}/usenet", mock.uri()),
                        "api_key": "secret-nzb-key"
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let caps = body_json(res).await;
    assert_eq!(caps["movie_search_available"], true);
    assert_eq!(caps["categories"].as_array().unwrap().len(), 2);

    // Create all 3 indexers
    for (name, proto, sub, min_seeders) in [
        ("NZBgeek Mock", "newznab", "usenet", 0),
        ("Prowlarr Mock", "torznab", "torrent", 5),
        ("Flaky Mock", "newznab", "flaky", 0),
    ] {
        let res = app
            .router
            .clone()
            .oneshot(
                Request::builder()
                    .method(Method::POST)
                    .uri("/api/v1/indexers")
                    .header("content-type", "application/json")
                    .header("x-requested-with", "Marquee")
                    .header(header::COOKIE, &cookie)
                    .body(Body::from(
                        json!({
                            "name": name,
                            "protocol": proto,
                            "base_url": format!("{}/{sub}", mock.uri()),
                            "api_key": "super-secret-api-key",
                            "categories": [2000],
                            "minimum_seeders": min_seeders
                        })
                        .to_string(),
                    ))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(res.status(), StatusCode::CREATED);
        let created = body_json(res).await;
        assert_eq!(created["has_api_key"], true);
        assert!(created.get("api_key").is_none());
        assert!(created.get("api_key_enc").is_none());
    }

    // Grab seeded "Remux 2160p" profile ID
    let res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/v1/quality/profiles")
                .header(header::COOKIE, &cookie)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    let profiles = body_json(res).await;
    let remux_profile_id = profiles
        .as_array()
        .unwrap()
        .iter()
        .find(|p| p["name"] == "Remux 2160p")
        .unwrap()["id"]
        .as_str()
        .unwrap()
        .to_string();

    // Run Interactive Search #1
    let res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/api/v1/indexers/search")
                .header("content-type", "application/json")
                .header("x-requested-with", "Marquee")
                .header(header::COOKIE, &cookie)
                .body(Body::from(
                    json!({
                        "query": "Dune Part Two 2024",
                        "search_type": "movie",
                        "quality_profile_id": remux_profile_id
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let search = body_json(res).await;
    let releases = search["releases"].as_array().unwrap();
    assert_eq!(releases.len(), 4);

    // #1: Remux-2160p with DV+HDR10 + TrueHD Atmos (+2000, accepted)
    assert_eq!(releases[0]["accepted"], true);
    assert_eq!(releases[0]["quality"], "Remux-2160p");
    assert_eq!(releases[0]["languages"][0], "English");
    assert!(releases[0]["release"]["age_hours"].as_f64().is_some());
    assert!(releases[0]["release"]["download_url"]
        .as_str()
        .unwrap()
        .contains("REDACTED"));
    assert_eq!(releases[0]["evaluation"]["quality"], "Remux-2160p");
    assert_eq!(releases[0]["evaluation"]["custom_format_score"], 2000);

    // #2: WEBDL-2160p (50 seeders, accepted)
    assert_eq!(releases[1]["accepted"], true);
    assert_eq!(releases[1]["evaluation"]["quality"], "WEBDL-2160p");
    assert_eq!(releases[1]["release"]["seeders"], 50);

    // #3 & #4: Rejected (low seeders + HDCAM)
    assert_eq!(releases[2]["accepted"], false);
    assert_eq!(releases[3]["accepted"], false);
    let lowseed = releases
        .iter()
        .find(|r| r["release"]["guid"] == "tor-lowseed-2")
        .unwrap();
    assert!(
        lowseed["rejection_reasons"][0]
            .as_str()
            .unwrap()
            .contains("minimum required is 5")
    );

    // Run Interactive Search #2 -> Flaky indexer must be skipped due to automatic backoff!
    let res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/api/v1/indexers/search")
                .header("content-type", "application/json")
                .header("x-requested-with", "Marquee")
                .header(header::COOKIE, &cookie)
                .body(Body::from(
                    json!({
                        "query": "Dune Part Two 2024",
                        "search_type": "movie"
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let search2 = body_json(res).await;
    let flaky_status = search2["indexer_statuses"]
        .as_array()
        .unwrap()
        .iter()
        .find(|s| s["indexer_name"] == "Flaky Mock")
        .unwrap();
    assert_eq!(flaky_status["status"], "skipped_backoff");

    // Reset health on Flaky Mock -> healthy becomes true again
    let flaky_id = flaky_status["indexer_id"].as_str().unwrap();
    let res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri(format!("/api/v1/indexers/{flaky_id}/reset-health"))
                .header("x-requested-with", "Marquee")
                .header(header::COOKIE, &cookie)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let reset = body_json(res).await;
    assert_eq!(reset["healthy"], true);
    assert_eq!(reset["consecutive_failures"], 0);

    // Register a mock SABnzbd client so auto-search can grab the top accepted NZB release
    Mock::given(method("GET"))
        .and(path("/sab/api"))
        .and(query_param("mode", "addurl"))
        .and(query_param("name", "https://nzb.example/get/1.nzb?apikey=secret123"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "status": true,
            "nzo_ids": ["SABnzbd_nzo_auto1"]
        })))
        .mount(&mock)
        .await;

    let res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/api/v1/downloads/clients")
                .header("content-type", "application/json")
                .header("x-requested-with", "Marquee")
                .header(header::COOKIE, &cookie)
                .body(Body::from(
                    json!({
                        "name": "SAB Mock",
                        "client_type": "sabnzbd",
                        "base_url": format!("{}/sab", mock.uri()),
                        "secret": "sab-api-key"
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::CREATED);

    // Run Auto Search -> should grab top accepted Remux-2160p release using unredacted URL
    let res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/api/v1/indexers/auto-search")
                .header("content-type", "application/json")
                .header("x-requested-with", "Marquee")
                .header(header::COOKIE, &cookie)
                .body(Body::from(
                    json!({
                        "query": "Dune Part Two 2024",
                        "search_type": "movie",
                        "quality_profile_id": remux_profile_id
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let auto_res = body_json(res).await;
    // Only SABnzbd (usenet) is configured, so the Torznab indexer is skipped cleanly.
    assert_eq!(auto_res["total_found"], 2);
    assert_eq!(auto_res["accepted_count"], 1);
    assert_eq!(auto_res["grabbed"]["quality"], "Remux-2160p");
    assert_eq!(auto_res["grabbed"]["custom_format_score"], 2000);
    assert_eq!(auto_res["grabbed"]["client_name"], "SAB Mock");
    assert_eq!(auto_res["grabbed"]["external_id"], "SABnzbd_nzo_auto1");

    // Run Auto Search with an unmatched edition -> should return grabbed: null
    let res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/api/v1/indexers/auto-search")
                .header("content-type", "application/json")
                .header("x-requested-with", "Marquee")
                .header(header::COOKIE, &cookie)
                .body(Body::from(
                    json!({
                        "query": "Dune Part Two 2024",
                        "search_type": "movie",
                        "quality_profile_id": remux_profile_id,
                        "edition": "Director's Cut"
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let auto_none = body_json(res).await;
    assert!(auto_none["grabbed"].is_null());
    assert_eq!(auto_none["accepted_count"], 0);
}

#[tokio::test]
async fn prowlarr_pull_sync_imports_indexers_and_download_clients_idempotently() {
    let mock = MockServer::start().await;
    let app = TestApp::new().await;
    let cookie = setup_admin(&app).await;

    Mock::given(method("GET"))
        .and(path("/api/v1/system/status"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "appName": "Prowlarr",
            "version": "1.32.0"
        })))
        .mount(&mock)
        .await;

    Mock::given(method("GET"))
        .and(path("/api/v1/tag"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!([
            { "id": 1, "label": "4k" },
            { "id": 2, "label": "usenet" }
        ])))
        .mount(&mock)
        .await;

    Mock::given(method("GET"))
        .and(path("/api/v1/indexer"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!([
            {
                "id": 7,
                "name": "NZBgeek",
                "enable": true,
                "protocol": "usenet",
                "priority": 10,
                "tags": [2],
                "fields": [],
                "capabilities": {
                    "categories": [{ "id": 2000 }, { "id": 5000 }]
                }
            },
            {
                "id": 12,
                "name": "1337x",
                "enable": true,
                "protocol": "torrent",
                "priority": 25,
                "tags": [1],
                "fields": [{ "name": "minimumSeeders", "value": 5 }],
                "capabilities": {
                    "categories": [{ "id": 2000 }, { "id": 2045 }]
                }
            }
        ])))
        .mount(&mock)
        .await;

    Mock::given(method("GET"))
        .and(path("/api/v1/downloadclient"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!([
            {
                "name": "qBittorrent",
                "enable": true,
                "implementation": "QBittorrent",
                "priority": 1,
                "tags": [1],
                "fields": [
                    { "name": "host", "value": "qbittorrent" },
                    { "name": "port", "value": 8080 },
                    { "name": "useSsl", "value": false },
                    { "name": "username", "value": "admin" },
                    { "name": "password", "value": "********" },
                    { "name": "category", "value": "prowlarr-tv" }
                ]
            },
            {
                "name": "SABnzbd",
                "enable": true,
                "implementation": "Sabnzbd",
                "priority": 2,
                "tags": [2],
                "fields": [
                    { "name": "host", "value": "sabnzbd" },
                    { "name": "port", "value": 8080 },
                    { "name": "useSsl", "value": true },
                    { "name": "urlBase", "value": "/sab" },
                    { "name": "apiKey", "value": "sab-secret-123" }
                ]
            },
            {
                "name": "Aria2 Unsupported",
                "enable": true,
                "implementation": "Aria2",
                "priority": 5,
                "tags": [],
                "fields": [{ "name": "host", "value": "aria2" }]
            }
        ])))
        .mount(&mock)
        .await;

    // 1. Save Prowlarr config
    let res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::PUT)
                .uri("/api/v1/indexers/prowlarr")
                .header("content-type", "application/json")
                .header("x-requested-with", "Marquee")
                .header(header::COOKIE, &cookie)
                .body(Body::from(
                    json!({
                        "base_url": mock.uri(),
                        "api_key": "prowlarr-secret-key",
                        "sync_indexers": true,
                        "sync_download_clients": true
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let cfg = body_json(res).await;
    assert_eq!(cfg["has_api_key"], true);
    assert!(cfg.get("api_key").is_none());

    // 2. Test Prowlarr connection
    let res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/api/v1/indexers/prowlarr/test")
                .header("content-type", "application/json")
                .header("x-requested-with", "Marquee")
                .header(header::COOKIE, &cookie)
                .body(Body::from(json!({}).to_string()))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let test_res = body_json(res).await;
    assert_eq!(test_res["ok"], true);
    assert_eq!(test_res["version"], "1.32.0");
    assert_eq!(test_res["indexers_count"], 2);
    assert_eq!(test_res["download_clients_count"], 3);

    // 3. First Sync -> creates 2 indexers + 2 clients, skips 1 unsupported client
    let res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/api/v1/indexers/prowlarr/sync")
                .header("content-type", "application/json")
                .header("x-requested-with", "Marquee")
                .header(header::COOKIE, &cookie)
                .body(Body::from(json!({}).to_string()))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let sync1 = body_json(res).await;
    assert_eq!(sync1["indexers_created"], 2);
    assert_eq!(sync1["indexers_updated"], 0);
    assert_eq!(sync1["clients_created"], 2);
    assert_eq!(sync1["clients_updated"], 0);
    assert_eq!(sync1["clients_skipped"], 1);
    assert_eq!(sync1["warnings"].as_array().unwrap().len(), 2); // masked qBit secret + unsupported Aria2

    // Verify synced indexers & download clients exist
    let res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/v1/indexers")
                .header(header::COOKIE, &cookie)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    let idx_list = body_json(res).await;
    assert_eq!(idx_list.as_array().unwrap().len(), 2);
    assert_eq!(idx_list[0]["base_url"], format!("{}/7/api", mock.uri()));
    assert_eq!(idx_list[0]["protocol"], "newznab");
    assert_eq!(idx_list[0]["prowlarr_synced"], true);
    assert_eq!(idx_list[1]["minimum_seeders"], 5);
    assert_eq!(idx_list[1]["prowlarr_synced"], true);

    let res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/v1/downloads/clients")
                .header(header::COOKIE, &cookie)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    let dc_list = body_json(res).await;
    assert_eq!(dc_list.as_array().unwrap().len(), 2);
    assert_eq!(dc_list[0]["client_type"], "qbittorrent");
    assert_eq!(dc_list[0]["base_url"], "http://qbittorrent:8080");
    assert_eq!(dc_list[0]["has_secret"], false); // masked secret not stored
    assert_eq!(dc_list[1]["client_type"], "sabnzbd");
    assert_eq!(dc_list[1]["base_url"], "https://sabnzbd:8080/sab");
    assert_eq!(dc_list[1]["has_secret"], true);

    // 4. Second Sync -> idempotent update (0 created, 2 updated for each)
    let res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/api/v1/indexers/prowlarr/sync")
                .header("content-type", "application/json")
                .header("x-requested-with", "Marquee")
                .header(header::COOKIE, &cookie)
                .body(Body::from(json!({}).to_string()))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let sync2 = body_json(res).await;
    assert_eq!(sync2["indexers_created"], 0);
    assert_eq!(sync2["indexers_updated"], 2);
    assert_eq!(sync2["clients_created"], 0);
    assert_eq!(sync2["clients_updated"], 2);

    // 5. Add a native Marquee indexer and verify prowlarr_synced is false
    let res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/api/v1/indexers")
                .header("content-type", "application/json")
                .header("x-requested-with", "Marquee")
                .header(header::COOKIE, &cookie)
                .body(Body::from(
                    json!({
                        "name": "Native NZB",
                        "protocol": "newznab",
                        "base_url": "https://native.example",
                        "api_key": "native-secret",
                        "categories": [2000]
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::CREATED);
    let native_idx = body_json(res).await;
    assert_eq!(native_idx["prowlarr_synced"], false);

    // 6. Delete Prowlarr integration -> clears config and removes only Prowlarr-synced indexers
    let res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::DELETE)
                .uri("/api/v1/indexers/prowlarr")
                .header("x-requested-with", "Marquee")
                .header(header::COOKIE, &cookie)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let del_res = body_json(res).await;
    assert_eq!(del_res["removed_indexers"], 2);

    let res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/v1/indexers/prowlarr")
                .header(header::COOKIE, &cookie)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let cleared_cfg = body_json(res).await;
    assert_eq!(cleared_cfg["base_url"], "");
    assert_eq!(cleared_cfg["has_api_key"], false);
    assert!(cleared_cfg["last_sync_at"].is_null());
    assert!(cleared_cfg["last_sync_summary"].is_null());

    // Native indexer remains; Prowlarr-synced indexers are gone
    let res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/v1/indexers")
                .header(header::COOKIE, &cookie)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    let remaining_idx = body_json(res).await;
    assert_eq!(remaining_idx.as_array().unwrap().len(), 1);
    assert_eq!(remaining_idx[0]["name"], "Native NZB");
    assert_eq!(remaining_idx[0]["prowlarr_synced"], false);

    // Download clients remain intact
    let res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/v1/downloads/clients")
                .header(header::COOKIE, &cookie)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    let remaining_dc = body_json(res).await;
    assert_eq!(remaining_dc.as_array().unwrap().len(), 2);
}

#[tokio::test]
async fn indexer_parity_custom_api_path_retention_torrent_rss_and_client_override() {
    let mock = MockServer::start().await;
    let app = TestApp::new().await;
    let cookie = setup_admin(&app).await;

    // 1. Custom API path (/v2/api) + additional_params (extended=1) + retention_days filtering old NZBs
    Mock::given(method("GET"))
        .and(path("/custom-nzb/v2/api"))
        .and(query_param("t", "caps"))
        .respond_with(ResponseTemplate::new(200).set_body_string(
            r#"<?xml version="1.0"?><caps><server title="CustomNZB"/><categories><category id="2000" name="Movies"/></categories></caps>"#,
        ))
        .mount(&mock)
        .await;

    let recent_pub = chrono::Utc::now().to_rfc2822();
    let old_pub = (chrono::Utc::now() - chrono::Duration::days(1000)).to_rfc2822();
    Mock::given(method("GET"))
        .and(path("/custom-nzb/v2/api"))
        .and(query_param("t", "movie"))
        .and(query_param("extended", "1"))
        .respond_with(ResponseTemplate::new(200).set_body_string(format!(
            r#"<?xml version="1.0"?><rss version="2.0"><channel>
  <item>
    <title>Fresh.Movie.2025.1080p.WEB-DL-GRP</title>
    <guid>fresh-guid</guid>
    <pubDate>{recent_pub}</pubDate>
    <enclosure url="{}/dl/fresh.nzb" length="5000000000" type="application/x-nzb"/>
  </item>
  <item>
    <title>Ancient.Movie.2025.1080p.WEB-DL-OLD</title>
    <guid>ancient-guid</guid>
    <pubDate>{old_pub}</pubDate>
    <enclosure url="{}/dl/ancient.nzb" length="5000000000" type="application/x-nzb"/>
  </item>
</channel></rss>"#,
            mock.uri(),
            mock.uri()
        )))
        .mount(&mock)
        .await;

    // 2. Direct Torrent RSS feed (with query params in URL)
    Mock::given(method("GET"))
        .and(path("/fansub/rss"))
        .and(query_param("r", "1080"))
        .respond_with(ResponseTemplate::new(200).set_body_string(
            r#"<?xml version="1.0"?><rss version="2.0"><channel>
  <item>
    <title>[SubsPlease] Frieren - 01 (1080p)</title>
    <guid>frieren-01</guid>
    <link>magnet:?xt=urn:btih:1111222233334444</link>
  </item>
</channel></rss>"#,
        ))
        .mount(&mock)
        .await;

    // 3. Two SABnzbd clients (prio 1 default vs prio 10 override target)
    Mock::given(method("GET"))
        .and(path("/sab-override/api"))
        .and(query_param("mode", "addurl"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "status": true,
            "nzo_ids": ["SAB_OVERRIDE_NZO"]
        })))
        .mount(&mock)
        .await;

    let res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/api/v1/downloads/clients")
                .header("content-type", "application/json")
                .header("x-requested-with", "Marquee")
                .header(header::COOKIE, &cookie)
                .body(Body::from(
                    json!({
                        "name": "SAB Default",
                        "client_type": "sabnzbd",
                        "base_url": format!("{}/sab-default", mock.uri()),
                        "secret": "k1",
                        "priority": 1
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::CREATED);

    let res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/api/v1/downloads/clients")
                .header("content-type", "application/json")
                .header("x-requested-with", "Marquee")
                .header(header::COOKIE, &cookie)
                .body(Body::from(
                    json!({
                        "name": "SAB Dedicated",
                        "client_type": "sabnzbd",
                        "base_url": format!("{}/sab-override", mock.uri()),
                        "secret": "k2",
                        "priority": 10
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::CREATED);
    let override_client_id = body_json(res).await["id"].as_str().unwrap().to_string();

    // Create Newznab indexer with custom api_path, additional_params, retention_days=30, and download_client_id override
    let res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/api/v1/indexers")
                .header("content-type", "application/json")
                .header("x-requested-with", "Marquee")
                .header(header::COOKIE, &cookie)
                .body(Body::from(
                    json!({
                        "name": "CustomNZB",
                        "protocol": "newznab",
                        "base_url": format!("{}/custom-nzb", mock.uri()),
                        "api_key": "secret-key",
                        "api_path": "/v2/api",
                        "additional_params": "extended=1",
                        "retention_days": 30,
                        "download_client_id": override_client_id,
                        "categories": [2000],
                        "priority": 5
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::CREATED);
    let custom_idx = body_json(res).await;
    let custom_idx_id = custom_idx["id"].as_str().unwrap().to_string();
    assert_eq!(custom_idx["api_path"], "/v2/api");
    assert_eq!(custom_idx["retention_days"], 30);

    // Test custom api_path via /test
    let res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/api/v1/indexers/test")
                .header("content-type", "application/json")
                .header("x-requested-with", "Marquee")
                .header(header::COOKIE, &cookie)
                .body(Body::from(json!({ "id": custom_idx_id }).to_string()))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    assert_eq!(body_json(res).await["categories"][0]["id"], 2000);

    // Interactive search -> only Fresh.Movie should remain (Ancient.Movie filtered out by 30-day retention)
    let res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/api/v1/indexers/search")
                .header("content-type", "application/json")
                .header("x-requested-with", "Marquee")
                .header(header::COOKIE, &cookie)
                .body(Body::from(
                    json!({
                        "query": "Movie 2025",
                        "search_type": "movie"
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let search = body_json(res).await;
    let releases = search["releases"].as_array().unwrap();
    assert_eq!(releases.len(), 1);
    assert!(releases[0]["release"]["title"].as_str().unwrap().contains("Fresh.Movie"));

    // Grab release with indexer_id -> routes to SAB Dedicated (priority 10) instead of SAB Default (priority 1)!
    let res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/api/v1/downloads/grab")
                .header("content-type", "application/json")
                .header("x-requested-with", "Marquee")
                .header(header::COOKIE, &cookie)
                .body(Body::from(
                    json!({
                        "protocol": "usenet",
                        "indexer_id": custom_idx_id,
                        "release_token": releases[0]["release_token"],
                        "title": releases[0]["release"]["title"],
                        "media_type": "movies"
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::CREATED);
    let grab_res = body_json(res).await;
    assert_eq!(grab_res["client_name"], "SAB Dedicated");
    assert_eq!(grab_res["external_id"], "SAB_OVERRIDE_NZO");

    // Create & test Torrent RSS indexer with query params in URL
    let res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/api/v1/indexers")
                .header("content-type", "application/json")
                .header("x-requested-with", "Marquee")
                .header(header::COOKIE, &cookie)
                .body(Body::from(
                    json!({
                        "name": "SubsPlease RSS",
                        "protocol": "torrent_rss",
                        "base_url": format!("{}/fansub/rss?r=1080", mock.uri()),
                        "enable_rss": true,
                        "enable_automatic_search": false,
                        "enable_interactive_search": false
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::CREATED);
    let rss_id = body_json(res).await["id"].as_str().unwrap().to_string();

    let res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/api/v1/indexers/test")
                .header("content-type", "application/json")
                .header("x-requested-with", "Marquee")
                .header(header::COOKIE, &cookie)
                .body(Body::from(json!({ "id": rss_id }).to_string()))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    assert!(
        body_json(res).await["server_title"]
            .as_str()
            .unwrap()
            .contains("1 items")
    );
}

#[tokio::test]
async fn auto_search_skips_unconfigured_protocol_and_grabs_torrent() {
    let app = TestApp::new().await;
    let cookie = setup_admin(&app).await;
    let mock = MockServer::start().await;

    // Usenet indexer returning a top-scoring Remux release
    let nzb_rss = r#"<?xml version="1.0" encoding="UTF-8"?>
<rss version="2.0" xmlns:newznab="http://www.newznab.com/DTD/2010/feeds/attributes/">
  <channel>
    <item>
      <title>Inception.2010.2160p.UHD.BluRay.REMUX.HEVC.Atmos-GROUP</title>
      <guid>nzb-inception-1</guid>
      <enclosure url="https://nzb.example.com/get/inception.nzb" length="55000000000" type="application/x-nzb" />
      <newznab:attr name="category" value="2000" />
    </item>
  </channel>
</rss>"#;

    Mock::given(method("GET"))
        .and(path("/nzb/api"))
        .respond_with(
            ResponseTemplate::new(200)
                .insert_header("content-type", "application/xml")
                .set_body_string(nzb_rss),
        )
        .mount(&mock)
        .await;

    // Torrent indexer returning a WEBDL release
    let tor_rss = r#"<?xml version="1.0" encoding="UTF-8"?>
<rss version="2.0" xmlns:torznab="http://torznab.com/schemas/2015/feed">
  <channel>
    <item>
      <title>Inception.2010.1080p.WEB-DL.DDP5.1.H264-GROUP</title>
      <guid>tor-inception-1</guid>
      <enclosure url="magnet:?xt=urn:btih:0123456789abcdef0123456789abcdef01234567" length="8500000000" type="application/x-bittorrent" />
      <torznab:attr name="category" value="2000" />
      <torznab:attr name="seeders" value="42" />
      <torznab:attr name="peers" value="50" />
    </item>
  </channel>
</rss>"#;

    Mock::given(method("GET"))
        .and(path("/tor/api"))
        .respond_with(
            ResponseTemplate::new(200)
                .insert_header("content-type", "application/xml")
                .set_body_string(tor_rss),
        )
        .mount(&mock)
        .await;

    // Mock qBittorrent (torrent-only download client; NO usenet client configured)
    Mock::given(method("POST"))
        .and(path("/qbit/api/v2/auth/login"))
        .respond_with(
            ResponseTemplate::new(200)
                .insert_header("set-cookie", "SID=mock_sid; Path=/")
                .set_body_string("Ok."),
        )
        .mount(&mock)
        .await;

    Mock::given(method("POST"))
        .and(path("/qbit/api/v2/torrents/add"))
        .respond_with(ResponseTemplate::new(200).set_body_string("Ok."))
        .mount(&mock)
        .await;

    // Register both Usenet (newznab) and Torrent (torznab) indexers
    for (name, protocol, subpath) in [
        ("Mock Usenet", "newznab", "/nzb"),
        ("Mock Torrent", "torznab", "/tor"),
    ] {
        let res = app
            .router
            .clone()
            .oneshot(
                Request::builder()
                    .method(Method::POST)
                    .uri("/api/v1/indexers")
                    .header("content-type", "application/json")
                    .header("x-requested-with", "Marquee")
                    .header(header::COOKIE, &cookie)
                    .body(Body::from(
                        json!({
                            "name": name,
                            "protocol": protocol,
                            "base_url": format!("{}{}", mock.uri(), subpath),
                            "api_key": "k",
                            "enabled": true,
                            "enable_automatic_search": true,
                            "enable_interactive_search": true,
                            "minimum_seeders": 1
                        })
                        .to_string(),
                    ))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(res.status(), StatusCode::CREATED);
    }

    // Register ONLY a torrent download client (qBittorrent)
    let res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/api/v1/downloads/clients")
                .header("content-type", "application/json")
                .header("x-requested-with", "Marquee")
                .header(header::COOKIE, &cookie)
                .body(Body::from(
                    json!({
                        "name": "qBittorrent Mock",
                        "client_type": "qbittorrent",
                        "base_url": format!("{}/qbit", mock.uri()),
                        "username": "admin",
                        "secret": "pass",
                        "enabled": true
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::CREATED);

    // Auto-search must skip the unconfigured Usenet indexer and grab the Torrent release cleanly
    let res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/api/v1/indexers/auto-search")
                .header("content-type", "application/json")
                .header("x-requested-with", "Marquee")
                .header(header::COOKIE, &cookie)
                .body(Body::from(
                    json!({
                        "query": "Inception 2010",
                        "search_type": "movie"
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let auto_body = body_json(res).await;
    assert_eq!(auto_body["grabbed"]["protocol"], "torznab");
    assert_eq!(auto_body["grabbed"]["client_name"], "qBittorrent Mock");
    let skipped_nzb = auto_body["indexer_statuses"]
        .as_array()
        .unwrap()
        .iter()
        .find(|s| s["indexer_name"] == "Mock Usenet")
        .expect("Mock Usenet status should be present");
    assert_eq!(skipped_nzb["status"], "skipped_no_client");

    // Interactive search still shows both releases, flagging Usenet as rejected due to missing client
    let res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/api/v1/indexers/search")
                .header("content-type", "application/json")
                .header("x-requested-with", "Marquee")
                .header(header::COOKIE, &cookie)
                .body(Body::from(
                    json!({
                        "query": "Inception 2010",
                        "search_type": "movie"
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let interactive_body = body_json(res).await;
    let releases = interactive_body["releases"].as_array().unwrap();
    assert_eq!(releases.len(), 2);
    let tor_rel = releases
        .iter()
        .find(|r| r["release"]["protocol"] == "torznab")
        .unwrap();
    assert_eq!(tor_rel["accepted"], true);
    let nzb_rel = releases
        .iter()
        .find(|r| r["release"]["protocol"] == "newznab")
        .unwrap();
    assert_eq!(nzb_rel["accepted"], false);
    assert!(
        nzb_rel["rejection_reasons"]
            .as_array()
            .unwrap()
            .iter()
            .any(|m| m.as_str().unwrap_or("").contains("No enabled 'usenet' download client"))
    );
}

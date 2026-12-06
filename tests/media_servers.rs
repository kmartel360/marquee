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
    matchers::{header as match_header, method, path, query_param},
};

async fn setup_admin(app: &TestApp) -> String {
    let res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/api/v1/auth/setup")
                .header(header::CONTENT_TYPE, "application/json")
                .header("x-requested-with", "Marquee")
                .body(Body::from(
                    json!({
                        "username": "msadmin",
                        "email": "msadmin@example.com",
                        "password": "StrongPassword123!"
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
async fn plex_and_jellyfin_connections_test_path_mapping_and_refresh() {
    let mock_plex = MockServer::start().await;
    let mock_jf = MockServer::start().await;

    // Mock Plex root, sections, and targeted partial refresh
    Mock::given(method("GET"))
        .and(path("/"))
        .and(match_header("x-plex-token", "plex-secret-token-123"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "MediaContainer": {
                "friendlyName": "Home Plex",
                "version": "1.41.0.8994"
            }
        })))
        .mount(&mock_plex)
        .await;

    Mock::given(method("GET"))
        .and(path("/library/sections"))
        .and(match_header("x-plex-token", "plex-secret-token-123"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "MediaContainer": {
                "Directory": [
                    {
                        "key": "1",
                        "title": "Movies",
                        "type": "movie",
                        "Location": [{ "path": "/plex-movies" }]
                    }
                ]
            }
        })))
        .mount(&mock_plex)
        .await;

    Mock::given(method("GET"))
        .and(path("/library/sections/1/refresh"))
        .and(query_param("path", "/plex-movies/Dune (2024)"))
        .and(match_header("x-plex-token", "plex-secret-token-123"))
        .respond_with(ResponseTemplate::new(200))
        .expect(1)
        .mount(&mock_plex)
        .await;

    // Mock Jellyfin System/Info, VirtualFolders, targeted update, and full refresh
    Mock::given(method("GET"))
        .and(path("/System/Info"))
        .and(match_header("x-emby-token", "jf-secret-key-456"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "ServerName": "Home Jellyfin",
            "Version": "10.10.3"
        })))
        .mount(&mock_jf)
        .await;

    Mock::given(method("GET"))
        .and(path("/Library/VirtualFolders"))
        .and(match_header("x-emby-token", "jf-secret-key-456"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!([
            {
                "ItemId": "lib-1",
                "Name": "4K Movies",
                "CollectionType": "movies",
                "Locations": ["/media/movies"]
            }
        ])))
        .mount(&mock_jf)
        .await;

    Mock::given(method("POST"))
        .and(path("/Library/Media/Updated"))
        .and(match_header("x-emby-token", "jf-secret-key-456"))
        .respond_with(ResponseTemplate::new(204))
        .expect(1)
        .mount(&mock_jf)
        .await;

    Mock::given(method("POST"))
        .and(path("/Library/Refresh"))
        .and(match_header("x-emby-token", "jf-secret-key-456"))
        .respond_with(ResponseTemplate::new(204))
        .expect(1)
        .mount(&mock_jf)
        .await;

    let app = TestApp::new().await;
    let cookie = setup_admin(&app).await;

    // 1. SSRF guardrail rejects cloud metadata URL
    let res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/api/v1/media-servers")
                .header(header::CONTENT_TYPE, "application/json")
                .header("x-requested-with", "Marquee")
                .header(header::COOKIE, &cookie)
                .body(Body::from(
                    json!({
                        "name": "Bad SSRF",
                        "server_type": "plex",
                        "base_url": "http://169.254.169.254/latest/meta-data/",
                        "api_token": "tok"
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::BAD_REQUEST);

    // 2. Create Plex server with path mapping
    let res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/api/v1/media-servers")
                .header(header::CONTENT_TYPE, "application/json")
                .header("x-requested-with", "Marquee")
                .header(header::COOKIE, &cookie)
                .body(Body::from(
                    json!({
                        "name": "Main Plex",
                        "server_type": "plex",
                        "base_url": mock_plex.uri(),
                        "api_token": "plex-secret-token-123",
                        "path_mappings": [
                            { "local_prefix": "/data/movies", "remote_prefix": "/plex-movies" }
                        ]
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::CREATED);
    let plex_view = body_json(res).await;
    assert_eq!(plex_view["has_api_token"], true);
    assert!(!plex_view.to_string().contains("plex-secret-token-123"));
    let plex_id = plex_view["id"].as_str().unwrap().to_string();

    // 3. Test saved Plex connection
    let res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/api/v1/media-servers/test")
                .header(header::CONTENT_TYPE, "application/json")
                .header("x-requested-with", "Marquee")
                .header(header::COOKIE, &cookie)
                .body(Body::from(json!({ "id": plex_id }).to_string()))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let test_out = body_json(res).await;
    assert_eq!(test_out["server_name"], "Home Plex");
    assert_eq!(test_out["libraries"][0]["name"], "Movies");

    // 4. Trigger targeted Plex refresh with path mapping translation
    let res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri(format!("/api/v1/media-servers/{plex_id}/refresh"))
                .header(header::CONTENT_TYPE, "application/json")
                .header("x-requested-with", "Marquee")
                .header(header::COOKIE, &cookie)
                .body(Body::from(
                    json!({ "path": "/data/movies/Dune (2024)/Dune.mkv" }).to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let refresh_out = body_json(res).await;
    assert_eq!(refresh_out["status"], "ok");
    assert!(
        refresh_out["detail"]
            .as_str()
            .unwrap()
            .contains("/plex-movies/Dune (2024)")
    );

    // 5. Create Jellyfin server, test, targeted update, and full refresh
    let res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/api/v1/media-servers")
                .header(header::CONTENT_TYPE, "application/json")
                .header("x-requested-with", "Marquee")
                .header(header::COOKIE, &cookie)
                .body(Body::from(
                    json!({
                        "name": "Main Jellyfin",
                        "server_type": "jellyfin",
                        "base_url": mock_jf.uri(),
                        "api_token": "jf-secret-key-456"
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::CREATED);
    let jf_id = body_json(res).await["id"].as_str().unwrap().to_string();

    let res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/api/v1/media-servers/test")
                .header(header::CONTENT_TYPE, "application/json")
                .header("x-requested-with", "Marquee")
                .header(header::COOKIE, &cookie)
                .body(Body::from(json!({ "id": jf_id }).to_string()))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    assert_eq!(body_json(res).await["server_name"], "Home Jellyfin");

    // Targeted Jellyfin update
    let res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri(format!("/api/v1/media-servers/{jf_id}/refresh"))
                .header(header::CONTENT_TYPE, "application/json")
                .header("x-requested-with", "Marquee")
                .header(header::COOKIE, &cookie)
                .body(Body::from(
                    json!({ "path": "/media/movies/Dune (2024)/Dune.mkv" }).to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);

    // Full Jellyfin refresh
    let res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri(format!("/api/v1/media-servers/{jf_id}/refresh"))
                .header(header::CONTENT_TYPE, "application/json")
                .header("x-requested-with", "Marquee")
                .header(header::COOKIE, &cookie)
                .body(Body::from(json!({}).to_string()))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);

    // 6. Delete Plex server
    let res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::DELETE)
                .uri(format!("/api/v1/media-servers/{plex_id}"))
                .header("x-requested-with", "Marquee")
                .header(header::COOKIE, &cookie)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::NO_CONTENT);
}

#[tokio::test]
async fn plex_pin_oauth_discovery_test_and_save() {
    let mock_plex_tv = MockServer::start().await;
    let mock_pms = MockServer::start().await;

    // 1. Mock Plex.tv PIN creation
    Mock::given(method("POST"))
        .and(path("/api/v2/pins"))
        .and(query_param("strong", "true"))
        .respond_with(ResponseTemplate::new(201).set_body_json(json!({
            "id": 987654,
            "code": "ABCD-1234",
            "authToken": null
        })))
        .expect(1)
        .mount(&mock_plex_tv)
        .await;

    // 2. First poll returns pending (authToken: null)
    Mock::given(method("GET"))
        .and(path("/api/v2/pins/987654"))
        .and(query_param("code", "ABCD-1234"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "id": 987654,
            "code": "ABCD-1234",
            "authToken": null
        })))
        .up_to_n_times(1)
        .mount(&mock_plex_tv)
        .await;

    // 3. Second poll returns authorized account token
    Mock::given(method("GET"))
        .and(path("/api/v2/pins/987654"))
        .and(query_param("code", "ABCD-1234"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "id": 987654,
            "code": "ABCD-1234",
            "authToken": "plex-account-token-xyz"
        })))
        .mount(&mock_plex_tv)
        .await;

    // 4. Mock Plex.tv resources discovery (owned server, shared server, and a non-server client)
    Mock::given(method("GET"))
        .and(path("/api/v2/resources"))
        .and(match_header("x-plex-token", "plex-account-token-xyz"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!([
            {
                "name": "Friend Plex",
                "clientIdentifier": "machine-shared",
                "provides": "server",
                "productVersion": "1.40.0",
                "owned": false,
                "accessToken": "shared-token-999",
                "connections": [
                    { "uri": "https://remote.example.com:32400", "local": false, "relay": false, "protocol": "https" }
                ]
            },
            {
                "name": "Living Room Apple TV",
                "clientIdentifier": "client-atv",
                "provides": "client,player",
                "productVersion": "8.0",
                "owned": true,
                "connections": []
            },
            {
                "name": "Home Plex",
                "clientIdentifier": "machine-owned",
                "provides": "server",
                "productVersion": "1.41.2",
                "owned": true,
                "accessToken": "owned-server-token-secret",
                "connections": [
                    { "uri": "https://relay.plex.direct:443", "local": false, "relay": true, "protocol": "https" },
                    { "uri": "https://remote.plex.direct:32400", "local": false, "relay": false, "protocol": "https" },
                    { "uri": mock_pms.uri(), "local": true, "relay": false, "protocol": "http" }
                ]
            }
        ])))
        .expect(1)
        .mount(&mock_plex_tv)
        .await;

    // 5. Mock local Plex Media Server endpoints verifying the server-specific token is used
    Mock::given(method("GET"))
        .and(path("/"))
        .and(match_header("x-plex-token", "owned-server-token-secret"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "MediaContainer": {
                "friendlyName": "Home Plex",
                "version": "1.41.2"
            }
        })))
        .mount(&mock_pms)
        .await;

    Mock::given(method("GET"))
        .and(path("/library/sections"))
        .and(match_header("x-plex-token", "owned-server-token-secret"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "MediaContainer": {
                "Directory": [
                    {
                        "key": "1",
                        "title": "Movies",
                        "type": "movie",
                        "Location": [{ "path": "/movies" }]
                    }
                ]
            }
        })))
        .mount(&mock_pms)
        .await;

    Mock::given(method("GET"))
        .and(path("/library/sections/all/refresh"))
        .and(match_header("x-plex-token", "owned-server-token-secret"))
        .respond_with(ResponseTemplate::new(200))
        .expect(1)
        .mount(&mock_pms)
        .await;

    let app = TestApp::new().await;
    let cookie = setup_admin(&app).await;

    // Point Plex API base URL to mock_plex_tv while keeping Plex login auth disabled
    let cfg = marquee::auth::plex::PlexConfig {
        enabled: false,
        api_base_url: mock_plex_tv.uri(),
        ..Default::default()
    };
    marquee::auth::plex::save_config(&app.state.db, &app.state.secret_key, &cfg)
        .await
        .unwrap();

    // Start Plex discovery PIN
    let res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/api/v1/media-servers/plex/pin")
                .header("x-requested-with", "Marquee")
                .header(header::COOKIE, &cookie)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let pin_body = body_json(res).await;
    assert_eq!(pin_body["pin_id"], 987654);
    assert_eq!(pin_body["code"], "ABCD-1234");
    assert!(
        pin_body["auth_url"]
            .as_str()
            .unwrap()
            .starts_with("https://app.plex.tv/auth#?")
    );

    // First poll -> pending
    let res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::GET)
                .uri("/api/v1/media-servers/plex/pin/987654")
                .header(header::COOKIE, &cookie)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    assert_eq!(body_json(res).await["status"], "pending");

    // Second poll -> authenticated + discovered servers (no raw tokens leaked)
    let res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::GET)
                .uri("/api/v1/media-servers/plex/pin/987654")
                .header(header::COOKIE, &cookie)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let poll_body = body_json(res).await;
    let poll_raw = poll_body.to_string();
    assert!(!poll_raw.contains("plex-account-token-xyz"));
    assert!(!poll_raw.contains("owned-server-token-secret"));
    assert!(!poll_raw.contains("shared-token-999"));

    assert_eq!(poll_body["status"], "authenticated");
    let discovery_token = poll_body["discovery_token"].as_str().unwrap().to_string();
    let servers = poll_body["servers"].as_array().unwrap();
    assert_eq!(servers.len(), 2);
    // Owned server sorted first
    assert_eq!(servers[0]["name"], "Home Plex");
    assert_eq!(servers[0]["machine_id"], "machine-owned");
    assert_eq!(servers[0]["owned"], true);
    // Local non-relay connection sorted first, relay last
    let conns = servers[0]["connections"].as_array().unwrap();
    assert_eq!(conns[0]["uri"], mock_pms.uri());
    assert_eq!(conns[0]["local"], true);
    assert_eq!(conns[2]["relay"], true);

    // Test connection using discovery_token + machine_id (no manual api_token)
    let res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/api/v1/media-servers/test")
                .header(header::CONTENT_TYPE, "application/json")
                .header("x-requested-with", "Marquee")
                .header(header::COOKIE, &cookie)
                .body(Body::from(
                    json!({
                        "server_type": "plex",
                        "base_url": mock_pms.uri(),
                        "plex_discovery_token": discovery_token,
                        "plex_machine_id": "machine-owned"
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    assert_eq!(body_json(res).await["server_name"], "Home Plex");

    // Save server using discovery_token + machine_id
    let res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/api/v1/media-servers")
                .header(header::CONTENT_TYPE, "application/json")
                .header("x-requested-with", "Marquee")
                .header(header::COOKIE, &cookie)
                .body(Body::from(
                    json!({
                        "name": "Home Plex",
                        "server_type": "plex",
                        "base_url": mock_pms.uri(),
                        "plex_discovery_token": discovery_token,
                        "plex_machine_id": "machine-owned"
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::CREATED);
    let created = body_json(res).await;
    assert_eq!(created["has_api_token"], true);
    assert!(!created.to_string().contains("owned-server-token-secret"));
    let created_id = created["id"].as_str().unwrap().to_string();

    // Trigger refresh using the persisted encrypted token
    let res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri(format!("/api/v1/media-servers/{created_id}/refresh"))
                .header(header::CONTENT_TYPE, "application/json")
                .header("x-requested-with", "Marquee")
                .header(header::COOKIE, &cookie)
                .body(Body::from(json!({}).to_string()))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    assert_eq!(body_json(res).await["status"], "ok");
}

#[tokio::test]
async fn media_server_triggers_refresh_all_case_insensitive_plex_and_stale_health_reset() {
    let mock_plex = MockServer::start().await;
    let mock_jf = MockServer::start().await;

    // Plex server with Windows-style mixed-case location
    Mock::given(method("GET"))
        .and(path("/"))
        .and(match_header("x-plex-token", "plex-tok"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "MediaContainer": {
                "friendlyName": "WinPlex",
                "version": "1.42.0"
            }
        })))
        .mount(&mock_plex)
        .await;

    Mock::given(method("GET"))
        .and(path("/library/sections"))
        .and(match_header("x-plex-token", "plex-tok"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "MediaContainer": {
                "Directory": [
                    {
                        "key": "3",
                        "title": "Movies",
                        "type": "movie",
                        "Location": [{ "path": "D:\\Movies" }]
                    }
                ]
            }
        })))
        .mount(&mock_plex)
        .await;

    Mock::given(method("GET"))
        .and(path("/library/sections/3/refresh"))
        .and(query_param("path", "d:/movies/Alien (1979)"))
        .and(match_header("x-plex-token", "plex-tok"))
        .respond_with(ResponseTemplate::new(200))
        .expect(1)
        .mount(&mock_plex)
        .await;

    Mock::given(method("GET"))
        .and(path("/library/sections/all/refresh"))
        .and(match_header("x-plex-token", "plex-tok"))
        .respond_with(ResponseTemplate::new(200))
        .expect(1)
        .mount(&mock_plex)
        .await;

    // Jellyfin server expecting UpdateType = "Deleted"
    Mock::given(method("POST"))
        .and(path("/Library/Media/Updated"))
        .and(match_header("x-emby-token", "jf-tok"))
        .and(wiremock::matchers::body_json(json!({
            "Updates": [
                {
                    "Path": "/media/movies/Alien (1979)/Alien.mkv",
                    "UpdateType": "Deleted"
                }
            ]
        })))
        .respond_with(ResponseTemplate::new(204))
        .expect(1)
        .mount(&mock_jf)
        .await;

    Mock::given(method("POST"))
        .and(path("/Library/Refresh"))
        .and(match_header("x-emby-token", "jf-tok"))
        .respond_with(ResponseTemplate::new(204))
        .expect(1)
        .mount(&mock_jf)
        .await;

    let app = TestApp::new().await;
    let cookie = setup_admin(&app).await;

    // Create Plex server with notify_on_rename=false, notify_on_delete=true
    let res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/api/v1/media-servers")
                .header(header::CONTENT_TYPE, "application/json")
                .header("x-requested-with", "Marquee")
                .header(header::COOKIE, &cookie)
                .body(Body::from(
                    json!({
                        "name": "Win Plex",
                        "server_type": "plex",
                        "base_url": mock_plex.uri(),
                        "api_token": "plex-tok",
                        "notify_on_rename": false,
                        "notify_on_delete": true
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::CREATED);
    let plex = body_json(res).await;
    assert_eq!(plex["notify_on_rename"], false);
    assert_eq!(plex["notify_on_delete"], true);
    let plex_id = plex["id"].as_str().unwrap().to_string();

    // Test with explicit matching fields still persists server_name & server_version
    let res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/api/v1/media-servers/test")
                .header(header::CONTENT_TYPE, "application/json")
                .header("x-requested-with", "Marquee")
                .header(header::COOKIE, &cookie)
                .body(Body::from(
                    json!({
                        "id": plex_id,
                        "server_type": "plex",
                        "base_url": mock_plex.uri(),
                        "allow_insecure_tls": false
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);

    // Verify server_name & last_status persisted in list
    let res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::GET)
                .uri("/api/v1/media-servers")
                .header(header::COOKIE, &cookie)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    let list = body_json(res).await;
    assert_eq!(list[0]["server_name"], "WinPlex");
    assert_eq!(list[0]["server_version"], "1.42.0");
    assert_eq!(list[0]["last_status"], "ok");

    // Case-insensitive Plex targeted refresh (D:\Movies vs d:/movies/Alien (1979)/Alien.mkv)
    let res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri(format!("/api/v1/media-servers/{plex_id}/refresh"))
                .header(header::CONTENT_TYPE, "application/json")
                .header("x-requested-with", "Marquee")
                .header(header::COOKIE, &cookie)
                .body(Body::from(
                    json!({ "path": "d:/movies/Alien (1979)/Alien.mkv" }).to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);

    // Create Jellyfin server and trigger delete event refresh
    let res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/api/v1/media-servers")
                .header(header::CONTENT_TYPE, "application/json")
                .header("x-requested-with", "Marquee")
                .header(header::COOKIE, &cookie)
                .body(Body::from(
                    json!({
                        "name": "JF Server",
                        "server_type": "jellyfin",
                        "base_url": mock_jf.uri(),
                        "api_token": "jf-tok"
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::CREATED);
    let jf_id = body_json(res).await["id"].as_str().unwrap().to_string();

    let res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri(format!("/api/v1/media-servers/{jf_id}/refresh"))
                .header(header::CONTENT_TYPE, "application/json")
                .header("x-requested-with", "Marquee")
                .header(header::COOKIE, &cookie)
                .body(Body::from(
                    json!({
                        "path": "/media/movies/Alien (1979)/Alien.mkv",
                        "event": "delete"
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);

    // Refresh All hits both enabled servers
    let res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/api/v1/media-servers/refresh-all")
                .header("x-requested-with", "Marquee")
                .header(header::COOKIE, &cookie)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let all_out = body_json(res).await;
    assert_eq!(all_out.as_array().unwrap().len(), 2);

    // Updating base_url clears stale server_name & last_status
    let res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::PUT)
                .uri(format!("/api/v1/media-servers/{plex_id}"))
                .header(header::CONTENT_TYPE, "application/json")
                .header("x-requested-with", "Marquee")
                .header(header::COOKIE, &cookie)
                .body(Body::from(
                    json!({
                        "name": "Win Plex",
                        "server_type": "plex",
                        "base_url": "http://127.0.0.1:32400",
                        "notify_on_rename": true,
                        "notify_on_delete": true
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let updated = body_json(res).await;
    assert!(updated["server_name"].is_null());
    assert!(updated["last_status"].is_null());
    assert_eq!(updated["notify_on_rename"], true);
}

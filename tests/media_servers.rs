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

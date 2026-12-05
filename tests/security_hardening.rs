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
    matchers::{method, path},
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
                        "username": "secadmin",
                        "email": "secadmin@example.com",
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
async fn api_keys_cannot_mint_keys_or_manage_sessions() {
    let app = TestApp::new().await;
    let cookie = setup_admin(&app).await;

    // 1. Browser session creates a scoped read-only API key
    let res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/api/v1/security/api-keys")
                .header(header::CONTENT_TYPE, "application/json")
                .header("x-requested-with", "Marquee")
                .header(header::COOKIE, &cookie)
                .body(Body::from(
                    json!({
                        "name": "homepage-widget",
                        "scopes": ["library.view"]
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::CREATED);
    let created = body_json(res).await;
    let raw_key = created["raw_key"].as_str().unwrap().to_string();
    let key_id = created["key"]["id"].as_str().unwrap().to_string();

    // 2. Scoped API key still works for its allowed endpoint (/api/v1/auth/me)
    let res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/v1/auth/me")
                .header("x-api-key", &raw_key)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);

    // 3. Scoped API key CANNOT mint a new (unrestricted) API key
    let res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/api/v1/security/api-keys")
                .header(header::CONTENT_TYPE, "application/json")
                .header("x-api-key", &raw_key)
                .body(Body::from(
                    json!({ "name": "escalated-key", "scopes": null }).to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::FORBIDDEN);

    // 4. Scoped API key CANNOT list or delete API keys, nor revoke sessions
    let res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::DELETE)
                .uri(format!("/api/v1/security/api-keys/{key_id}"))
                .header("x-api-key", &raw_key)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::FORBIDDEN);

    let res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/api/v1/security/sessions/revoke-all")
                .header("x-api-key", &raw_key)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::FORBIDDEN);
}

#[tokio::test]
async fn empty_api_key_header_cannot_bypass_csrf_or_fall_through_to_cookie() {
    let app = TestApp::new().await;
    let cookie = setup_admin(&app).await;

    // Empty X-Api-Key without X-Requested-With must be rejected by CSRF guard on POST
    let res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/api/v1/security/sessions/revoke-all")
                .header(header::COOKIE, &cookie)
                .header("x-api-key", "   ")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::FORBIDDEN);

    // Empty X-Api-Key on GET must NOT silently fall through to session cookie
    let res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/v1/auth/me")
                .header(header::COOKIE, &cookie)
                .header("x-api-key", "")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn indexer_search_redacts_apikey_and_passkey_from_release_urls() {
    let mock = MockServer::start().await;
    let rss_xml = r#"<?xml version="1.0" encoding="UTF-8"?>
<rss version="2.0" xmlns:newznab="http://www.newznab.com/DTD/2010/feeds/attributes/">
  <channel>
    <item>
      <title>Dune.Part.Two.2024.2160p.WEB-DL.DDP5.1.Atmos.DV.H.265-FLUX</title>
      <guid>https://indexer.example/details/123?apikey=SUPER_SECRET_KEY_123</guid>
      <comments>https://indexer.example/info/123?passkey=TRACKER_PASSKEY_999</comments>
      <enclosure url="https://indexer.example/api?t=get&amp;id=123&amp;apikey=SUPER_SECRET_KEY_123&amp;passkey=TRACKER_PASSKEY_999" length="15000000000" type="application/x-nzb"/>
    </item>
  </channel>
</rss>"#;

    Mock::given(method("GET"))
        .and(path("/api"))
        .respond_with(ResponseTemplate::new(200).set_body_string(rss_xml))
        .mount(&mock)
        .await;

    let app = TestApp::new().await;
    let cookie = setup_admin(&app).await;

    let res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/api/v1/indexers")
                .header(header::CONTENT_TYPE, "application/json")
                .header("x-requested-with", "Marquee")
                .header(header::COOKIE, &cookie)
                .body(Body::from(
                    json!({
                        "name": "Secret Indexer",
                        "protocol": "newznab",
                        "base_url": mock.uri(),
                        "api_key": "SUPER_SECRET_KEY_123"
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
                .uri("/api/v1/indexers/search")
                .header(header::CONTENT_TYPE, "application/json")
                .header("x-requested-with", "Marquee")
                .header(header::COOKIE, &cookie)
                .body(Body::from(json!({ "query": "Dune" }).to_string()))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let body = body_json(res).await;
    let body_text = body.to_string();
    assert!(
        !body_text.contains("SUPER_SECRET_KEY_123"),
        "apikey leaked in interactive search response: {body_text}"
    );
    assert!(
        !body_text.contains("TRACKER_PASSKEY_999"),
        "passkey leaked in interactive search response: {body_text}"
    );
    let dl = body["releases"][0]["release"]["download_url"]
        .as_str()
        .unwrap();
    assert!(dl.contains("t=get"));
    assert!(dl.contains("apikey=REDACTED"));
    assert!(dl.contains("passkey=REDACTED"));

    // Server-side opaque release_token still resolves the raw URL for future download clients
    let token = body["releases"][0]["release_token"].as_str().unwrap();
    assert!(!token.is_empty());
    let cached = app
        .state
        .release_tokens
        .resolve(token)
        .await
        .expect("release token should resolve server-side");
    assert!(cached.raw_download_url.contains("SUPER_SECRET_KEY_123"));
    assert!(cached.raw_download_url.contains("TRACKER_PASSKEY_999"));
}

#[tokio::test]
async fn frame_ancestors_rejects_csp_injection() {
    let app = TestApp::new().await;
    let cookie = setup_admin(&app).await;

    let res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::PUT)
                .uri("/api/v1/settings/general")
                .header(header::CONTENT_TYPE, "application/json")
                .header("x-requested-with", "Marquee")
                .header(header::COOKIE, &cookie)
                .body(Body::from(
                    json!({
                        "public_url": null,
                        "trusted_proxies": "",
                        "frame_ancestors": "'self'; script-src *"
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn login_does_not_enumerate_disabled_accounts() {
    let app = TestApp::new().await;
    let cookie = setup_admin(&app).await;

    // Create a second user and disable them
    let res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/api/v1/iam/users")
                .header(header::CONTENT_TYPE, "application/json")
                .header("x-requested-with", "Marquee")
                .header(header::COOKIE, &cookie)
                .body(Body::from(
                    json!({
                        "username": "disableduser",
                        "password": "Password123!",
                        "role_names": ["User"]
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::CREATED);
    let user_id = body_json(res).await["id"].as_str().unwrap().to_string();

    let res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::PATCH)
                .uri(format!("/api/v1/iam/users/{user_id}"))
                .header(header::CONTENT_TYPE, "application/json")
                .header("x-requested-with", "Marquee")
                .header(header::COOKIE, &cookie)
                .body(Body::from(json!({ "disabled": true }).to_string()))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);

    // Login as disabled user must return identical 401 Invalid username or password
    let res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/api/v1/auth/login")
                .header(header::CONTENT_TYPE, "application/json")
                .header("x-requested-with", "Marquee")
                .body(Body::from(
                    json!({
                        "username": "disableduser",
                        "password": "Password123!"
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::UNAUTHORIZED);
    let err = body_json(res).await;
    assert_eq!(err["error"], "Invalid username or password");
}

#[tokio::test]
async fn cf_connecting_ip_cannot_spoof_client_ip_when_xff_present() {
    use axum::http::HeaderMap;
    use marquee::{
        config::parse_trusted_proxies,
        middleware::proxy::RequestContext,
        runtime_config::RuntimeProxyConfig,
    };
    use std::net::{IpAddr, Ipv4Addr};

    let cfg = RuntimeProxyConfig {
        public_url: None,
        public_origin: None,
        base_path: String::new(),
        trusted_proxies: parse_trusted_proxies("172.16.0.0/12").unwrap(),
        frame_ancestors: "'none'".to_string(),
    };

    let mut headers = HeaderMap::new();
    headers.insert("x-forwarded-for", "198.51.100.42".parse().unwrap());
    headers.insert("cf-connecting-ip", "203.0.113.99".parse().unwrap());

    let peer = IpAddr::V4(Ipv4Addr::new(172, 18, 0, 5));
    let ctx = RequestContext::from_runtime_headers(&cfg, peer, &headers);
    assert_eq!(ctx.client_ip, IpAddr::V4(Ipv4Addr::new(198, 51, 100, 42)));
}

#[tokio::test]
async fn csp_header_omits_unsafe_inline_in_script_src() {
    let app = TestApp::new().await;
    let res = app
        .router
        .clone()
        .oneshot(Request::builder().uri("/").body(Body::empty()).unwrap())
        .await
        .unwrap();
    let csp = res
        .headers()
        .get(header::CONTENT_SECURITY_POLICY)
        .expect("CSP header must be present")
        .to_str()
        .unwrap();
    assert!(
        csp.contains("script-src 'self';"),
        "expected strict script-src 'self' without 'unsafe-inline', got: {csp}"
    );
    assert!(
        csp.contains("object-src 'none';"),
        "expected object-src 'none' in CSP, got: {csp}"
    );
    assert!(res.headers().contains_key("permissions-policy"));
    assert_eq!(
        res.headers()
            .get("cross-origin-opener-policy")
            .and_then(|v| v.to_str().ok()),
        Some("same-origin")
    );
    assert_eq!(
        res.headers()
            .get("cross-origin-resource-policy")
            .and_then(|v| v.to_str().ok()),
        Some("same-origin")
    );
    assert_eq!(
        res.headers()
            .get("cross-origin-embedder-policy")
            .and_then(|v| v.to_str().ok()),
        Some("credentialless")
    );
}

#[tokio::test]
async fn cloud_metadata_ssrf_urls_are_blocked() {
    let app = TestApp::new().await;
    let cookie = setup_admin(&app).await;

    for blocked in [
        "http://169.254.169.254/latest/meta-data/",
        "http://metadata.google.internal/computeMetadata/v1/",
        "file:///etc/passwd",
    ] {
        let res = app
            .router
            .clone()
            .oneshot(
                Request::builder()
                    .method(Method::POST)
                    .uri("/api/v1/indexers/test")
                    .header(header::CONTENT_TYPE, "application/json")
                    .header("x-requested-with", "Marquee")
                    .header(header::COOKIE, &cookie)
                    .body(Body::from(json!({ "base_url": blocked }).to_string()))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(
            res.status(),
            StatusCode::BAD_REQUEST,
            "expected {blocked} to be rejected"
        );
    }
}

#[tokio::test]
async fn import_rejects_files_inside_config_dir_and_system_dirs() {
    let app = TestApp::new().await;
    let cookie = setup_admin(&app).await;

    let secret_file = app.state.config.config_dir.join("secret.key");
    for blocked in [
        secret_file.to_string_lossy().to_string(),
        "/etc/passwd".to_string(),
    ] {
        let res = app
            .router
            .clone()
            .oneshot(
                Request::builder()
                    .method(Method::POST)
                    .uri("/api/v1/media-management/import")
                    .header(header::CONTENT_TYPE, "application/json")
                    .header("x-requested-with", "Marquee")
                    .header(header::COOKIE, &cookie)
                    .body(Body::from(
                        json!({
                            "source_path": blocked,
                            "version_target_id": "nonexistent"
                        })
                        .to_string(),
                    ))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(res.status(), StatusCode::FORBIDDEN);
    }
}

#[tokio::test]
async fn outbound_http_errors_do_not_leak_api_keys() {
    let app = TestApp::new().await;
    let secret = "ULTRA_SECRET_KEY_DO_NOT_LOG_987654";

    // Connect to an unbound local port so reqwest fails with a transport error
    let indexer_err = marquee::indexers::client::test_indexer(
        &app.state.http_client,
        "http://127.0.0.1:1",
        Some(secret),
    )
    .await
    .unwrap_err();
    let indexer_debug = format!("{indexer_err:?}");
    assert!(
        !indexer_debug.contains(secret),
        "indexer error chain leaked API key: {indexer_debug}"
    );

    let tmdb_err = marquee::library::tmdb::test_api_key(
        &app.state.http_client,
        "http://127.0.0.1:1",
        secret,
    )
    .await
    .unwrap_err();
    let tmdb_debug = format!("{tmdb_err:?}");
    assert!(
        !tmdb_debug.contains(secret),
        "TMDB error chain leaked API key: {tmdb_debug}"
    );
}

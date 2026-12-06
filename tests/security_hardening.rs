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

#[tokio::test]
async fn multi_header_xff_and_ipv4_mapped_ipv6_proxy_matching() {
    use axum::http::HeaderMap;
    use marquee::{
        config::parse_trusted_proxies,
        middleware::proxy::RequestContext,
        runtime_config::RuntimeProxyConfig,
    };
    use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};

    let cfg = RuntimeProxyConfig {
        public_url: None,
        public_origin: None,
        base_path: String::new(),
        trusted_proxies: parse_trusted_proxies("172.16.0.0/12").unwrap(),
        frame_ancestors: "'none'".to_string(),
    };

    // Attacker sends a forged first XFF header; trusted proxy appends a second XFF header.
    let mut headers = HeaderMap::new();
    headers.append("x-forwarded-for", "1.2.3.4".parse().unwrap());
    headers.append("x-forwarded-for", "198.51.100.77".parse().unwrap());
    headers.insert("x-forwarded-proto", "https".parse().unwrap());

    // Dual-stack IPv6 bind delivers IPv4 proxies as ::ffff:172.18.0.5
    let mapped_peer = IpAddr::V6(Ipv6Addr::new(0, 0, 0, 0, 0, 0xffff, 0xac12, 0x0005));
    let ctx = RequestContext::from_runtime_headers(&cfg, mapped_peer, &headers);
    assert!(ctx.is_trusted_proxy, "IPv4-mapped IPv6 peer must match IPv4 CIDR");
    assert!(ctx.is_https);
    assert_eq!(ctx.client_ip, IpAddr::V4(Ipv4Addr::new(198, 51, 100, 77)));
}

#[tokio::test]
async fn empty_api_key_scopes_array_is_rejected() {
    let app = TestApp::new().await;
    let cookie = setup_admin(&app).await;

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
                    json!({ "name": "Empty Scopes Key", "scopes": [] }).to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn cannot_disable_last_external_provider_or_trusted_proxies_when_local_login_off() {
    let app = TestApp::new().await;
    let cookie = setup_admin(&app).await;

    // Configure trusted proxy + enable Forward-Auth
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
                        "trusted_proxies": "127.0.0.1/32",
                        "frame_ancestors": "'none'"
                    })
                    .to_string(),
                ))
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
                .uri("/api/v1/settings/auth/forward-auth")
                .header(header::CONTENT_TYPE, "application/json")
                .header("x-requested-with", "Marquee")
                .header(header::COOKIE, &cookie)
                .body(Body::from(
                    json!({
                        "enabled": true,
                        "preset": "authelia",
                        "auto_provision": true,
                        "default_role": "Admin"
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);

    // Now disable local login (allowed because Forward-Auth is enabled)
    let res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::PUT)
                .uri("/api/v1/settings/auth/local")
                .header(header::CONTENT_TYPE, "application/json")
                .header("x-requested-with", "Marquee")
                .header(header::COOKIE, &cookie)
                .body(Body::from(json!({ "enabled": false }).to_string()))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);

    // Attempting to disable Forward-Auth now must be rejected (would lock out all logins)
    let res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::PUT)
                .uri("/api/v1/settings/auth/forward-auth")
                .header(header::CONTENT_TYPE, "application/json")
                .header("x-requested-with", "Marquee")
                .header(header::COOKIE, &cookie)
                .body(Body::from(
                    json!({
                        "enabled": false,
                        "preset": "authelia",
                        "auto_provision": true,
                        "default_role": "Admin"
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::BAD_REQUEST);

    // Attempting to clear trusted_proxies now must also be rejected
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
                        "frame_ancestors": "'none'"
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
async fn hot_reloaded_public_url_updates_auth_status_and_session_cookie_path() {
    let app = TestApp::new().await;
    let cookie = setup_admin(&app).await;

    // Hot-reload PUBLIC_URL with a subpath via Settings -> General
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
                        "public_url": "https://media.example.com/marquee",
                        "trusted_proxies": "",
                        "frame_ancestors": "'none'"
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);

    // /api/v1/auth/status must immediately reflect the updated base_path
    let res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/v1/auth/status")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let status = body_json(res).await;
    assert_eq!(status["base_path"], "/marquee");

    // Logging in must set the session cookie Path=/marquee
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
                    json!({ "username": "secadmin", "password": "StrongPassword123!" }).to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let set_cookie = res
        .headers()
        .get(header::SET_COOKIE)
        .unwrap()
        .to_str()
        .unwrap();
    assert!(
        set_cookie.contains("Path=/marquee"),
        "expected Path=/marquee in Set-Cookie, got: {set_cookie}"
    );
}

#[tokio::test]
async fn iam_no_privilege_escalation_for_delegated_user_manager() {
    let app = TestApp::new().await;
    let admin_cookie = setup_admin(&app).await;

    // Admin creates a second Admin so last-admin guardrails wouldn't mask privilege checks
    let res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/api/v1/iam/users")
                .header(header::CONTENT_TYPE, "application/json")
                .header("x-requested-with", "Marquee")
                .header(header::COOKIE, &admin_cookie)
                .body(Body::from(
                    json!({
                        "username": "secondadmin",
                        "password": "Password123!",
                        "role_names": ["Admin"]
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::CREATED);
    let second_admin_id = body_json(res).await["id"].as_str().unwrap().to_string();

    // Admin creates a delegated "User Manager" role with only system.users + library.view
    let res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/api/v1/iam/roles")
                .header(header::CONTENT_TYPE, "application/json")
                .header("x-requested-with", "Marquee")
                .header(header::COOKIE, &admin_cookie)
                .body(Body::from(
                    json!({
                        "name": "User Manager",
                        "description": "Delegated account management",
                        "permissions": ["system.users", "library.view", "calendar.view"]
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::CREATED);
    let mgr_role_id = body_json(res).await["id"].as_str().unwrap().to_string();

    // Create delegated manager user & log in as them
    let res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/api/v1/iam/users")
                .header(header::CONTENT_TYPE, "application/json")
                .header("x-requested-with", "Marquee")
                .header(header::COOKIE, &admin_cookie)
                .body(Body::from(
                    json!({
                        "username": "usermgr",
                        "password": "Password123!",
                        "role_names": ["User Manager"]
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::CREATED);
    let mgr_user_id = body_json(res).await["id"].as_str().unwrap().to_string();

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
                    json!({ "username": "usermgr", "password": "Password123!" }).to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let mgr_cookie = res
        .headers()
        .get(header::SET_COOKIE)
        .unwrap()
        .to_str()
        .unwrap()
        .split(';')
        .next()
        .unwrap()
        .to_string();

    // Vector 1: Cannot create a user with Admin role
    let res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/api/v1/iam/users")
                .header(header::CONTENT_TYPE, "application/json")
                .header("x-requested-with", "Marquee")
                .header(header::COOKIE, &mgr_cookie)
                .body(Body::from(
                    json!({
                        "username": "rogueadmin",
                        "password": "Password123!",
                        "role_names": ["Admin"]
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::FORBIDDEN);

    // Vector 2a: Cannot promote self to Admin via role_names
    let res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::PATCH)
                .uri(format!("/api/v1/iam/users/{mgr_user_id}"))
                .header(header::CONTENT_TYPE, "application/json")
                .header("x-requested-with", "Marquee")
                .header(header::COOKIE, &mgr_cookie)
                .body(Body::from(json!({ "role_names": ["Admin"] }).to_string()))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::FORBIDDEN);

    // Vector 2b: Cannot grant self system.settings via policy_overrides
    let res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::PATCH)
                .uri(format!("/api/v1/iam/users/{mgr_user_id}"))
                .header(header::CONTENT_TYPE, "application/json")
                .header("x-requested-with", "Marquee")
                .header(header::COOKIE, &mgr_cookie)
                .body(Body::from(
                    json!({
                        "policy_overrides": {
                            "grant_permissions": ["system.settings"],
                            "deny_permissions": []
                        }
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::FORBIDDEN);

    // Vector 3: Cannot create a role with wildcard "*" or unheld permission
    let res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/api/v1/iam/roles")
                .header(header::CONTENT_TYPE, "application/json")
                .header("x-requested-with", "Marquee")
                .header(header::COOKIE, &mgr_cookie)
                .body(Body::from(
                    json!({
                        "name": "SuperRole",
                        "permissions": ["*"]
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::FORBIDDEN);

    // Vector 4: Cannot edit own role to add system.settings
    let res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::PATCH)
                .uri(format!("/api/v1/iam/roles/{mgr_role_id}"))
                .header(header::CONTENT_TYPE, "application/json")
                .header("x-requested-with", "Marquee")
                .header(header::COOKIE, &mgr_cookie)
                .body(Body::from(
                    json!({ "permissions": ["system.users", "system.settings"] }).to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::FORBIDDEN);

    // Vector 5: Cannot disable or delete an Admin user even when 2 Admins exist
    let res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::PATCH)
                .uri(format!("/api/v1/iam/users/{second_admin_id}"))
                .header(header::CONTENT_TYPE, "application/json")
                .header("x-requested-with", "Marquee")
                .header(header::COOKIE, &mgr_cookie)
                .body(Body::from(json!({ "disabled": true }).to_string()))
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
                .method(Method::DELETE)
                .uri(format!("/api/v1/iam/users/{second_admin_id}"))
                .header("x-requested-with", "Marquee")
                .header(header::COOKIE, &mgr_cookie)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::FORBIDDEN);

    // Unknown permission string rejected with 400 Bad Request
    let res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/api/v1/iam/roles")
                .header(header::CONTENT_TYPE, "application/json")
                .header("x-requested-with", "Marquee")
                .header(header::COOKIE, &admin_cookie)
                .body(Body::from(
                    json!({
                        "name": "BogusRole",
                        "permissions": ["not.a.real.perm"]
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::BAD_REQUEST);

    // Legitimate delegation: User Manager CAN create a Viewer user
    let res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/api/v1/iam/users")
                .header(header::CONTENT_TYPE, "application/json")
                .header("x-requested-with", "Marquee")
                .header(header::COOKIE, &mgr_cookie)
                .body(Body::from(
                    json!({
                        "username": "regularviewer",
                        "password": "Password123!",
                        "role_names": ["Viewer"]
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::CREATED);
}

#[tokio::test]
async fn iam_builtin_roles_protected_disabled_admin_deletable_and_transactional_update() {
    let app = TestApp::new().await;
    let admin_cookie = setup_admin(&app).await;

    // 1. Built-in User role cannot be deleted
    let res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/v1/iam/roles")
                .header(header::COOKIE, &admin_cookie)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let roles_json = body_json(res).await;
    let user_role = roles_json["roles"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["name"] == "User")
        .unwrap();
    assert_eq!(user_role["is_builtin"], true);
    let user_role_id = user_role["id"].as_str().unwrap().to_string();

    let res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::DELETE)
                .uri(format!("/api/v1/iam/roles/{user_role_id}"))
                .header("x-requested-with", "Marquee")
                .header(header::COOKIE, &admin_cookie)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::BAD_REQUEST);

    // 2. Create a second Admin, disable them, then delete them while 1 active Admin remains
    let res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/api/v1/iam/users")
                .header(header::CONTENT_TYPE, "application/json")
                .header("x-requested-with", "Marquee")
                .header(header::COOKIE, &admin_cookie)
                .body(Body::from(
                    json!({
                        "username": "secondadmin2",
                        "password": "Password123!",
                        "role_names": ["Admin"]
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::CREATED);
    let second_admin_id = body_json(res).await["id"].as_str().unwrap().to_string();

    // Disable second admin (now 1 active admin remains)
    let res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::PATCH)
                .uri(format!("/api/v1/iam/users/{second_admin_id}"))
                .header(header::CONTENT_TYPE, "application/json")
                .header("x-requested-with", "Marquee")
                .header(header::COOKIE, &admin_cookie)
                .body(Body::from(json!({ "disabled": true }).to_string()))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);

    // Deleting the already-disabled second admin MUST succeed (1 active admin still exists)
    let res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::DELETE)
                .uri(format!("/api/v1/iam/users/{second_admin_id}"))
                .header("x-requested-with", "Marquee")
                .header(header::COOKIE, &admin_cookie)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::NO_CONTENT);

    // 3. Transactional update_user: invalid role_names must NOT leave disabled=true committed
    let res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/api/v1/iam/users")
                .header(header::CONTENT_TYPE, "application/json")
                .header("x-requested-with", "Marquee")
                .header(header::COOKIE, &admin_cookie)
                .body(Body::from(
                    json!({
                        "username": "txnuser",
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
    let txn_user_id = body_json(res).await["id"].as_str().unwrap().to_string();

    let res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::PATCH)
                .uri(format!("/api/v1/iam/users/{txn_user_id}"))
                .header(header::CONTENT_TYPE, "application/json")
                .header("x-requested-with", "Marquee")
                .header(header::COOKIE, &admin_cookie)
                .body(Body::from(
                    json!({
                        "disabled": true,
                        "role_names": ["NonExistentRole"]
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::BAD_REQUEST);

    // Verify user is still active (disabled == false)
    let res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/v1/iam/users")
                .header(header::COOKIE, &admin_cookie)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    let users_list = body_json(res).await;
    let txn_user = users_list
        .as_array()
        .unwrap()
        .iter()
        .find(|u| u["id"] == txn_user_id)
        .unwrap();
    assert_eq!(txn_user["disabled"], false);
}

#[tokio::test]
async fn p1_ssrf_recycle_bin_media_servers_rbac_and_notification_secret_isolation() {
    let app = TestApp::new().await;
    let admin_cookie = setup_admin(&app).await;

    // 1. Auth provider save endpoints block cloud metadata SSRF and incomplete enabled configs
    let res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::PUT)
                .uri("/api/v1/settings/auth/oidc")
                .header(header::CONTENT_TYPE, "application/json")
                .header("x-requested-with", "Marquee")
                .header(header::COOKIE, &admin_cookie)
                .body(Body::from(
                    json!({
                        "enabled": true,
                        "issuer_url": "http://169.254.169.254/latest/meta-data",
                        "client_id": "marquee"
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::BAD_REQUEST);

    let res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::PUT)
                .uri("/api/v1/settings/auth/oidc")
                .header(header::CONTENT_TYPE, "application/json")
                .header("x-requested-with", "Marquee")
                .header(header::COOKIE, &admin_cookie)
                .body(Body::from(
                    json!({
                        "enabled": true,
                        "issuer_url": "",
                        "client_id": ""
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::BAD_REQUEST);

    // 2. Download client create and test block cloud metadata SSRF
    let res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/api/v1/downloads/clients")
                .header(header::CONTENT_TYPE, "application/json")
                .header("x-requested-with", "Marquee")
                .header(header::COOKIE, &admin_cookie)
                .body(Body::from(
                    json!({
                        "name": "MetadataClient",
                        "client_type": "qbittorrent",
                        "base_url": "http://169.254.169.254/latest/meta-data"
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::BAD_REQUEST);

    let res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/api/v1/downloads/clients/test")
                .header(header::CONTENT_TYPE, "application/json")
                .header("x-requested-with", "Marquee")
                .header(header::COOKIE, &admin_cookie)
                .body(Body::from(
                    json!({
                        "client_type": "qbittorrent",
                        "base_url": "http://169.254.169.254/latest/meta-data"
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::BAD_REQUEST);

    // 3. Quality sync catalog blocks cloud metadata SSRF
    let res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/api/v1/quality/catalog")
                .header(header::CONTENT_TYPE, "application/json")
                .header("x-requested-with", "Marquee")
                .header(header::COOKIE, &admin_cookie)
                .body(Body::from(
                    json!({
                        "kind": "profilarr",
                        "repo_url": "http://169.254.169.254/latest/meta-data",
                        "branch": "main",
                        "media_type": "movies"
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::BAD_REQUEST);

    // 4. recycle_bin_path rejects root, system directories, and config_dir
    let mm_get = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/v1/media-management/settings")
                .header(header::COOKIE, &admin_cookie)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(mm_get.status(), StatusCode::OK);
    let mut mm_cfg = body_json(mm_get).await["config"].clone();

    for bad_path in ["/", "/etc/marquee-bin", app.state.config.config_dir.to_str().unwrap()] {
        mm_cfg["recycle_bin_path"] = json!(bad_path);
        let res = app
            .router
            .clone()
            .oneshot(
                Request::builder()
                    .method(Method::PUT)
                    .uri("/api/v1/media-management/settings")
                    .header(header::CONTENT_TYPE, "application/json")
                    .header("x-requested-with", "Marquee")
                    .header(header::COOKIE, &admin_cookie)
                    .body(Body::from(mm_cfg.to_string()))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(
            res.status(),
            StatusCode::BAD_REQUEST,
            "recycle_bin_path={bad_path} should be rejected"
        );
    }

    // 5. GET /api/v1/media-servers requires system.settings (Viewer gets 403)
    let res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/api/v1/iam/users")
                .header(header::CONTENT_TYPE, "application/json")
                .header("x-requested-with", "Marquee")
                .header(header::COOKIE, &admin_cookie)
                .body(Body::from(
                    json!({
                        "username": "msviewer",
                        "password": "Password123!",
                        "role_names": ["Viewer"]
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::CREATED);

    let login = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/api/v1/auth/login")
                .header(header::CONTENT_TYPE, "application/json")
                .header("x-requested-with", "Marquee")
                .body(Body::from(
                    json!({ "username": "msviewer", "password": "Password123!" }).to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(login.status(), StatusCode::OK);
    let viewer_cookie = extract_cookie_pair(&login);

    let res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/v1/media-servers")
                .header(header::COOKIE, &viewer_cookie)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::FORBIDDEN);

    // 6. Cross-provider secret isolation on POST /api/v1/notifications/test
    let mock = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/"))
        .respond_with(ResponseTemplate::new(200))
        .mount(&mock)
        .await;

    let create_notif = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/api/v1/notifications")
                .header(header::CONTENT_TYPE, "application/json")
                .header("x-requested-with", "Marquee")
                .header(header::COOKIE, &admin_cookie)
                .body(Body::from(
                    json!({
                        "name": "MyGotify",
                        "channel_type": "gotify",
                        "config": { "url": format!("{}/gotify", mock.uri()) },
                        "secrets": { "token": "super-secret-gotify-token" }
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(create_notif.status(), StatusCode::CREATED);
    let notif_id = body_json(create_notif).await["id"]
        .as_str()
        .unwrap()
        .to_string();

    // Switching channel_type to ntfy during /test must NOT forward Gotify's token
    let test_res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/api/v1/notifications/test")
                .header(header::CONTENT_TYPE, "application/json")
                .header("x-requested-with", "Marquee")
                .header(header::COOKIE, &admin_cookie)
                .body(Body::from(
                    json!({
                        "id": notif_id,
                        "channel_type": "ntfy",
                        "config": { "url": format!("{}/my-topic", mock.uri()) }
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(test_res.status(), StatusCode::OK);

    let received = mock.received_requests().await.unwrap();
    assert_eq!(received.len(), 1);
    assert!(
        !received[0].headers.contains_key("authorization"),
        "Gotify token must not leak into ntfy Authorization header"
    );
}

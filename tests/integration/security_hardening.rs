use axum::{
    body::Body,
    http::{Method, Request, StatusCode, header},
};
use crate::common::{TestApp, body_json, extract_cookie_pair};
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

#[tokio::test]
async fn delegated_settings_user_cannot_escalate_provider_roles_to_admin() {
    let app = TestApp::new().await;
    let admin_cookie = setup_admin(&app).await;

    // 1. Create a custom role with `system.settings` only (no `system.users`).
    let role_res = app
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
                        "name": "SettingsMgr",
                        "description": "Can edit settings only",
                        "permissions": ["system.settings"]
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(role_res.status(), StatusCode::CREATED);

    // 2. Create a user with SettingsMgr role and log in.
    let user_res = app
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
                        "username": "settings_mgr",
                        "email": "mgr@example.com",
                        "password": "StrongPassword123!",
                        "role_names": ["SettingsMgr"]
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(user_res.status(), StatusCode::CREATED);

    let login_res = app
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
                        "username": "settings_mgr",
                        "password": "StrongPassword123!"
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(login_res.status(), StatusCode::OK);
    let mgr_cookie = extract_cookie_pair(&login_res);

    // 3. Attempting to map OIDC group or default_role to Admin must return 403.
    let oidc_res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::PUT)
                .uri("/api/v1/settings/auth/oidc")
                .header(header::CONTENT_TYPE, "application/json")
                .header("x-requested-with", "Marquee")
                .header(header::COOKIE, &mgr_cookie)
                .body(Body::from(
                    json!({
                        "enabled": false,
                        "issuer_url": "https://idp.example.com",
                        "client_id": "marquee",
                        "default_role": "User",
                        "group_role_map": { "evil": "Admin" }
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(oidc_res.status(), StatusCode::FORBIDDEN);

    // 4. Attempting to set Plex or Jellyfin default_role to Admin must return 403.
    let plex_res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::PUT)
                .uri("/api/v1/settings/auth/plex")
                .header(header::CONTENT_TYPE, "application/json")
                .header("x-requested-with", "Marquee")
                .header(header::COOKIE, &mgr_cookie)
                .body(Body::from(
                    json!({
                        "enabled": false,
                        "default_role": "Admin"
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(plex_res.status(), StatusCode::FORBIDDEN);

    let jf_res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::PUT)
                .uri("/api/v1/settings/auth/jellyfin")
                .header(header::CONTENT_TYPE, "application/json")
                .header("x-requested-with", "Marquee")
                .header(header::COOKIE, &mgr_cookie)
                .body(Body::from(
                    json!({
                        "enabled": false,
                        "server_url": "http://jellyfin.local:8096",
                        "default_role": "Admin"
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(jf_res.status(), StatusCode::FORBIDDEN);
}

#[test]
fn trusted_proxies_rejects_wildcard_cidrs() {
    assert!(marquee::config::parse_trusted_proxies("0.0.0.0/0").is_err());
    assert!(marquee::config::parse_trusted_proxies("::/0").is_err());
    assert!(marquee::config::parse_trusted_proxies("10.0.0.0/8,0.0.0.0/0").is_err());
    assert!(marquee::config::parse_trusted_proxies("127.0.0.1/32,172.16.0.0/12").is_ok());
}

#[tokio::test]
async fn password_change_revokes_other_sessions_and_rotates_cookie() {
    let app = TestApp::new().await;
    let session_a = setup_admin(&app).await;

    // Create a second independent session (session B)
    let login_b = app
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
                        "username": "secadmin",
                        "password": "StrongPassword123!"
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(login_b.status(), StatusCode::OK);
    let session_b = extract_cookie_pair(&login_b);

    // Change password using session B
    let patch_res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::PATCH)
                .uri("/api/v1/auth/me")
                .header(header::CONTENT_TYPE, "application/json")
                .header("x-requested-with", "Marquee")
                .header(header::COOKIE, &session_b)
                .body(Body::from(
                    json!({
                        "current_password": "StrongPassword123!",
                        "new_password": "EvenStrongerPassword456!"
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(patch_res.status(), StatusCode::OK);
    let rotated_cookie = extract_cookie_pair(&patch_res);
    assert_ne!(rotated_cookie, session_b);

    // Session A must now be revoked (401)
    let check_a = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/v1/auth/me")
                .header(header::COOKIE, &session_a)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(check_a.status(), StatusCode::UNAUTHORIZED);

    // Old Session B token must also be revoked (401)
    let check_old_b = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/v1/auth/me")
                .header(header::COOKIE, &session_b)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(check_old_b.status(), StatusCode::UNAUTHORIZED);

    // Newly rotated cookie must work (200)
    let check_new = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/v1/auth/me")
                .header(header::COOKIE, &rotated_cookie)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(check_new.status(), StatusCode::OK);
}

#[tokio::test]
async fn plex_requires_server_machine_id_and_pin_ownership_proof() {
    let app = TestApp::new().await;
    let admin_cookie = setup_admin(&app).await;

    // 1. Enabling Plex without server_machine_id must be rejected (400)
    let bad_cfg = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::PUT)
                .uri("/api/v1/settings/auth/plex")
                .header(header::CONTENT_TYPE, "application/json")
                .header("x-requested-with", "Marquee")
                .header(header::COOKIE, &admin_cookie)
                .body(Body::from(
                    json!({
                        "enabled": true,
                        "server_machine_id": null
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(bad_cfg.status(), StatusCode::BAD_REQUEST);

    // 2. When enabled with a server_machine_id, /plex/callback without cookie/code is rejected
    let mock_plex = MockServer::start().await;
    let plex_cfg = marquee::auth::plex::PlexConfig {
        enabled: true,
        client_identifier: "marquee-sec-test".to_string(),
        server_machine_id: Some("pms-sec-123".to_string()),
        api_base_url: mock_plex.uri(),
        ..Default::default()
    };
    marquee::auth::plex::save_config(&app.state.db, &app.state.secret_key, &plex_cfg)
        .await
        .unwrap();
    app.state.plex_pins.insert(9001, "SECRET_CODE".to_string()).await;

    let hijack_res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/api/v1/auth/plex/callback")
                .header(header::CONTENT_TYPE, "application/json")
                .header("x-requested-with", "Marquee")
                .body(Body::from(json!({ "pin_id": 9001 }).to_string()))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(hijack_res.status(), StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn email_auto_linking_blocked_for_admin_accounts() {
    let app = TestApp::new().await;
    let _admin_cookie = setup_admin(&app).await;

    // External identity with verified email matching the Admin's email must be rejected
    // rather than silently auto-linking to a privileged Admin account.
    let res = marquee::auth::provisioning::resolve_or_provision_user(
        &app.state.db,
        marquee::auth::provisioning::ExternalIdentity {
            provider: "oidc".to_string(),
            subject: "ext-sub-999".to_string(),
            username: "external_user".to_string(),
            email: Some("secadmin@example.com".to_string()),
            email_verified: true,
            metadata: None,
        },
        marquee::auth::provisioning::ProvisionOptions {
            auto_provision: true,
            role_source: "oidc_group",
            desired_role_names: vec![],
            default_role_name: "User",
        },
    )
    .await;

    assert!(
        matches!(res, Err(marquee::error::AppError::Forbidden(_))),
        "Expected Forbidden when auto-linking external identity to Admin email, got: {res:?}"
    );
}

#[test]
fn public_url_rejects_credentials_query_fragment_and_dotdot() {
    assert!(marquee::config::parse_public_url("https://user:pass@marquee.example.com").is_err());
    assert!(marquee::config::parse_public_url("https://marquee.example.com/?foo=bar").is_err());
    assert!(marquee::config::parse_public_url("https://marquee.example.com/#frag").is_err());
    assert!(marquee::config::parse_public_url("https://marquee.example.com/a/../b").is_err());
    assert!(marquee::config::parse_public_url("https://marquee.example.com/marquee").is_ok());
}

#[test]
fn frame_ancestors_rejects_wildcard_and_unsafe_schemes() {
    assert!(marquee::runtime_config::validate_frame_ancestors("*").is_err());
    assert!(marquee::runtime_config::validate_frame_ancestors("'self' *").is_err());
    assert!(marquee::runtime_config::validate_frame_ancestors("javascript:alert(1)").is_err());
    assert!(marquee::runtime_config::validate_frame_ancestors("data:text/html").is_err());
    assert!(
        marquee::runtime_config::validate_frame_ancestors("'none' https://home.example.com")
            .is_err()
    );
    assert!(
        marquee::runtime_config::validate_frame_ancestors("'self' https://home.example.com")
            .is_ok()
    );
}

#[tokio::test]
async fn general_settings_returns_diagnostics_and_mounted_base_path() {
    let app = TestApp::new().await;
    let admin_cookie = setup_admin(&app).await;

    let res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/v1/settings/general")
                .header(header::COOKIE, &admin_cookie)
                .header("host", "marquee.local:9898")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let body = body_json(res).await;
    assert_eq!(body["mounted_base_path"], "");
    assert_eq!(body["base_path"], "");
    assert_eq!(body["effective_origin"], "http://marquee.local:9898");
    assert_eq!(body["is_https"], false);
    assert_eq!(body["observed_headers"]["host"], "marquee.local:9898");
    assert!(body["outbound_proxy_configured"].is_boolean());
}

#[tokio::test]
async fn iam_admin_password_reset_revokes_target_sessions_and_updates_email() {
    let app = TestApp::new().await;
    let admin_cookie = setup_admin(&app).await;

    // 1. Create a regular user
    let create_res = app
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
                        "username": "regular_user",
                        "email": "old@example.com",
                        "password": "OldPassword123!",
                        "role_names": ["User"]
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(create_res.status(), StatusCode::CREATED);
    let user_id = body_json(create_res).await["id"].as_str().unwrap().to_string();

    // 2. Log in as regular_user
    let login_res = app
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
                        "username": "regular_user",
                        "password": "OldPassword123!"
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(login_res.status(), StatusCode::OK);
    let user_cookie = extract_cookie_pair(&login_res);

    // 3. Admin resets password & updates email
    let patch_res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::PATCH)
                .uri(format!("/api/v1/iam/users/{user_id}"))
                .header(header::CONTENT_TYPE, "application/json")
                .header("x-requested-with", "Marquee")
                .header(header::COOKIE, &admin_cookie)
                .body(Body::from(
                    json!({
                        "email": "new@example.com",
                        "new_password": "ResetPassword456!"
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(patch_res.status(), StatusCode::OK);
    let patched = body_json(patch_res).await;
    assert_eq!(patched["email"], "new@example.com");

    // 4. Target user's old session must be revoked (401)
    let me_res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/v1/auth/me")
                .header(header::COOKIE, &user_cookie)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(me_res.status(), StatusCode::UNAUTHORIZED);

    // 5. Target user can log in with the new password
    let login_new = app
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
                        "username": "regular_user",
                        "password": "ResetPassword456!"
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(login_new.status(), StatusCode::OK);

    // 6. Verify legacy `requests.*` permissions are no longer in /api/v1/iam/roles
    let roles_res = app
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
    assert_eq!(roles_res.status(), StatusCode::OK);
    let roles_body = body_json(roles_res).await;
    let all_perms: Vec<&str> = roles_body["all_permissions"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|v| v.as_str())
        .collect();
    assert_eq!(all_perms.len(), 9);
    assert!(all_perms.iter().all(|p| !p.starts_with("requests.") && *p != "lists.manage"));
}

#[tokio::test]
async fn delegated_user_manager_cannot_revoke_admin_session_or_key_and_audit_resolves_usernames() {
    let app = TestApp::new().await;
    let admin_cookie = setup_admin(&app).await;

    // 1. Admin creates a scoped API key (with duplicate scope to verify deduplication)
    let key_res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/api/v1/security/api-keys")
                .header(header::CONTENT_TYPE, "application/json")
                .header("x-requested-with", "Marquee")
                .header(header::COOKIE, &admin_cookie)
                .body(Body::from(
                    json!({
                        "name": "AdminKey",
                        "scopes": ["library.view", "library.view"]
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(key_res.status(), StatusCode::CREATED);
    let key_json = body_json(key_res).await;
    let admin_key_id = key_json["key"]["id"].as_str().unwrap().to_string();
    assert_eq!(key_json["key"]["scopes"], json!(["library.view"]));

    // Get Admin's active session ID
    let sess_res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/v1/security/sessions")
                .header(header::COOKIE, &admin_cookie)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(sess_res.status(), StatusCode::OK);
    let admin_session_id = body_json(sess_res).await[0]["id"]
        .as_str()
        .unwrap()
        .to_string();

    // 2. Create a delegated user manager (system.users + system.audit only, NOT Admin)
    let role_res = app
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
                        "name": "UserOps",
                        "description": "Delegated user manager",
                        "permissions": ["system.users", "system.audit"]
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(role_res.status(), StatusCode::CREATED);

    let user_res = app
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
                        "username": "userops",
                        "password": "StrongPassword123!",
                        "role_names": ["UserOps"]
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(user_res.status(), StatusCode::CREATED);

    let login_res = app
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
                        "username": "userops",
                        "password": "StrongPassword123!"
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(login_res.status(), StatusCode::OK);
    let ops_cookie = extract_cookie_pair(&login_res);

    // 3. Delegated user manager must NOT be able to revoke Admin's session or delete Admin's API key
    let revoke_res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::DELETE)
                .uri(format!("/api/v1/security/sessions/{admin_session_id}"))
                .header("x-requested-with", "Marquee")
                .header(header::COOKIE, &ops_cookie)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(revoke_res.status(), StatusCode::FORBIDDEN);

    let del_key_res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::DELETE)
                .uri(format!("/api/v1/security/api-keys/{admin_key_id}"))
                .header("x-requested-with", "Marquee")
                .header(header::COOKIE, &ops_cookie)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(del_key_res.status(), StatusCode::FORBIDDEN);

    // 4. Audit log event_prefix filter + resolved username + scopes in details
    let audit_res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/v1/security/audit-logs?event_prefix=security.")
                .header(header::COOKIE, &ops_cookie)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(audit_res.status(), StatusCode::OK);
    let logs = body_json(audit_res).await;
    let arr = logs.as_array().unwrap();
    assert!(!arr.is_empty());
    assert!(arr.iter().all(|e| e["event_type"].as_str().unwrap().starts_with("security.")));
    let created_evt = arr
        .iter()
        .find(|e| e["event_type"] == "security.api_key.created")
        .expect("security.api_key.created audit event");
    assert_eq!(created_evt["username"], "secadmin");
    assert_eq!(created_evt["details"]["scopes"], json!(["library.view"]));
}

#[tokio::test]
async fn backup_endpoints_require_system_users_and_support_delete() {
    let app = TestApp::new().await;
    let admin_cookie = setup_admin(&app).await;

    // 1. Create a user with system.settings ONLY (no system.users)
    let role_res = app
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
                        "name": "SettingsOnly",
                        "description": "Settings without IAM",
                        "permissions": ["system.settings"]
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(role_res.status(), StatusCode::CREATED);

    let user_res = app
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
                        "username": "settings_only",
                        "password": "StrongPassword123!",
                        "role_names": ["SettingsOnly"]
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(user_res.status(), StatusCode::CREATED);

    let login_res = app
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
                        "username": "settings_only",
                        "password": "StrongPassword123!"
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(login_res.status(), StatusCode::OK);
    let limited_cookie = extract_cookie_pair(&login_res);

    // 2. Delegated system.settings user cannot create or upload-restore backups (403)
    let create_denied = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/api/v1/system/backups")
                .header("x-requested-with", "Marquee")
                .header(header::COOKIE, &limited_cookie)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(create_denied.status(), StatusCode::FORBIDDEN);

    let restore_denied = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/api/v1/system/backups/restore")
                .header("x-requested-with", "Marquee")
                .header(header::COOKIE, &limited_cookie)
                .body(Body::from("{}"))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(restore_denied.status(), StatusCode::FORBIDDEN);

    // 3. Admin creates, downloads, and deletes a backup cleanly
    let create_ok = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/api/v1/system/backups")
                .header("x-requested-with", "Marquee")
                .header(header::COOKIE, &admin_cookie)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(create_ok.status(), StatusCode::CREATED);
    let filename = body_json(create_ok).await["filename"]
        .as_str()
        .unwrap()
        .to_string();

    let dl_ok = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .uri(format!("/api/v1/system/backups/{filename}/download"))
                .header(header::COOKIE, &admin_cookie)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(dl_ok.status(), StatusCode::OK);

    let del_ok = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::DELETE)
                .uri(format!("/api/v1/system/backups/{filename}"))
                .header("x-requested-with", "Marquee")
                .header(header::COOKIE, &admin_cookie)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(del_ok.status(), StatusCode::NO_CONTENT);

    let list_after = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/v1/system/backups")
                .header(header::COOKIE, &admin_cookie)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(list_after.status(), StatusCode::OK);
    let remaining = body_json(list_after).await;
    assert!(
        remaining
            .as_array()
            .unwrap()
            .iter()
            .all(|b| b["filename"] != filename)
    );
}

#[tokio::test]
async fn iam_cannot_escalate_by_clearing_deny_overrides() {
    let app = TestApp::new().await;
    let admin_cookie = setup_admin(&app).await;

    // 1. Admin creates a role with system.users + library.delete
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
                        "name": "UserMgrWithDelete",
                        "description": "Can manage users and delete library files",
                        "permissions": ["system.users", "library.delete"]
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::CREATED);

    // 2. Admin creates a delegated user with that role, then denies `library.delete` via policy_overrides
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
                        "username": "delegated_mgr",
                        "password": "StrongPassword123!",
                        "role_names": ["UserMgrWithDelete"]
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::CREATED);
    let mgr_id = body_json(res).await["id"].as_str().unwrap().to_string();

    let res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::PATCH)
                .uri(format!("/api/v1/iam/users/{mgr_id}"))
                .header(header::CONTENT_TYPE, "application/json")
                .header("x-requested-with", "Marquee")
                .header(header::COOKIE, &admin_cookie)
                .body(Body::from(
                    json!({
                        "policy_overrides": {
                            "grant_permissions": [],
                            "deny_permissions": ["library.delete"]
                        }
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);

    // 3. Log in as delegated_mgr (has system.users, does NOT have library.delete)
    let login_res = app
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
                        "username": "delegated_mgr",
                        "password": "StrongPassword123!"
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(login_res.status(), StatusCode::OK);
    let mgr_cookie = extract_cookie_pair(&login_res);

    // 4. delegated_mgr tries to clear their own policy_overrides to null -> must be 403 Forbidden
    let res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::PATCH)
                .uri(format!("/api/v1/iam/users/{mgr_id}"))
                .header(header::CONTENT_TYPE, "application/json")
                .header("x-requested-with", "Marquee")
                .header(header::COOKIE, &mgr_cookie)
                .body(Body::from(json!({ "policy_overrides": null }).to_string()))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::FORBIDDEN);

    // 5. delegated_mgr tries to overwrite deny_permissions with [] -> must also be 403 Forbidden
    let res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::PATCH)
                .uri(format!("/api/v1/iam/users/{mgr_id}"))
                .header(header::CONTENT_TYPE, "application/json")
                .header("x-requested-with", "Marquee")
                .header(header::COOKIE, &mgr_cookie)
                .body(Body::from(
                    json!({
                        "policy_overrides": {
                            "grant_permissions": [],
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
}

#[tokio::test]
async fn plex_fail_closed_defaults_and_authenticated_account_linking() {
    use wiremock::matchers::{header as mock_header, method, path};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    // 1. Safer defaults: shared users and auto-provisioning are off by default.
    let defaults = marquee::auth::plex::PlexConfig::default();
    assert!(!defaults.allow_shared_users);
    assert!(!defaults.auto_provision);

    let mock_plex = MockServer::start().await;
    let app = TestApp::new().await;

    // Create local Admin via setup.
    let setup = app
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
                        "username": "localadmin",
                        "email": "admin@example.com",
                        "password": "StrongPassword123!"
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(setup.status(), StatusCode::CREATED);
    let admin_cookie = extract_cookie_pair(&setup);
    let admin_id = body_json(setup).await["id"].as_str().unwrap().to_string();

    // 2. Fail-closed: if a legacy DB config has enabled=true with empty server_machine_id,
    //    /api/v1/auth/plex/callback must reject with 403 Forbidden (never skip verification).
    let broken_cfg = marquee::auth::plex::PlexConfig {
        enabled: true,
        client_identifier: "marquee-test-client".to_string(),
        server_machine_id: None,
        api_base_url: mock_plex.uri(),
        ..Default::default()
    };
    marquee::auth::plex::save_config(&app.state.db, &app.state.secret_key, &broken_cfg)
        .await
        .unwrap();
    app.state.plex_pins.insert(7001, "CODE7001".to_string()).await;

    let fail_closed = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/api/v1/auth/plex/callback")
                .header(header::CONTENT_TYPE, "application/json")
                .header("x-requested-with", "Marquee")
                .body(Body::from(
                    json!({ "pin_id": 7001, "code": "CODE7001" }).to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(fail_closed.status(), StatusCode::FORBIDDEN);

    // 3. Configure valid Plex server with auto_provision=false and allow_shared_users=false.
    let plex_cfg = marquee::auth::plex::PlexConfig {
        enabled: true,
        client_identifier: "marquee-test-client".to_string(),
        server_machine_id: Some("pms-owner-99".to_string()),
        allow_shared_users: false,
        auto_provision: false,
        api_base_url: mock_plex.uri(),
        ..Default::default()
    };
    marquee::auth::plex::save_config(&app.state.db, &app.state.secret_key, &plex_cfg)
        .await
        .unwrap();

    Mock::given(method("POST"))
        .and(path("/api/v2/pins"))
        .respond_with(ResponseTemplate::new(201).set_body_json(json!({
            "id": 8181,
            "code": "LINK81",
            "authToken": null
        })))
        .mount(&mock_plex)
        .await;

    Mock::given(method("GET"))
        .and(path("/api/v2/pins/8181"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "id": 8181,
            "code": "LINK81",
            "authToken": "plex-owner-tok"
        })))
        .mount(&mock_plex)
        .await;

    Mock::given(method("GET"))
        .and(path("/api/v2/user"))
        .and(mock_header("X-Plex-Token", "plex-owner-tok"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "id": 555123,
            "username": "plex_kevin",
            "email": "kevin@plex.test"
        })))
        .mount(&mock_plex)
        .await;

    Mock::given(method("GET"))
        .and(path("/api/v2/resources"))
        .and(mock_header("X-Plex-Token", "plex-owner-tok"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!([
            { "clientIdentifier": "pms-owner-99", "owned": true }
        ])))
        .mount(&mock_plex)
        .await;

    // 4. Local Admin links Plex account via /api/v1/auth/plex/link/pin + callback.
    let link_pin_res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/api/v1/auth/plex/link/pin")
                .header("x-requested-with", "Marquee")
                .header(header::COOKIE, &admin_cookie)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(link_pin_res.status(), StatusCode::OK);
    let pin_cookie = extract_cookie_pair(&link_pin_res);
    let combined_cookie = format!("{admin_cookie}; {pin_cookie}");

    let link_cb_res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/api/v1/auth/plex/link/callback")
                .header(header::CONTENT_TYPE, "application/json")
                .header("x-requested-with", "Marquee")
                .header(header::COOKIE, &combined_cookie)
                .body(Body::from(json!({ "pin_id": 8181 }).to_string()))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(link_cb_res.status(), StatusCode::OK);
    let linked_body = body_json(link_cb_res).await;
    assert_eq!(linked_body["pending"], false);
    assert_eq!(linked_body["identity"]["provider"], "plex");
    assert_eq!(linked_body["identity"]["username"], "plex_kevin");

    // 5. GET /api/v1/auth/identities lists the linked Plex identity.
    let list_res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::GET)
                .uri("/api/v1/auth/identities")
                .header(header::COOKIE, &admin_cookie)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(list_res.status(), StatusCode::OK);
    let list_json = body_json(list_res).await;
    assert_eq!(list_json.as_array().unwrap().len(), 1);
    assert_eq!(list_json[0]["subject"], "555123");

    // 6. Now sign in with Plex (with auto_provision=false): must log into the SAME
    //    existing localadmin account without creating a duplicate user.
    app.state.plex_pins.insert(8181, "LINK81".to_string()).await;
    let login_res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/api/v1/auth/plex/callback")
                .header(header::CONTENT_TYPE, "application/json")
                .header("x-requested-with", "Marquee")
                .body(Body::from(
                    json!({ "pin_id": 8181, "code": "LINK81" }).to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(login_res.status(), StatusCode::OK);
    let login_json = body_json(login_res).await;
    assert_eq!(login_json["user"]["id"], admin_id);
    assert_eq!(login_json["user"]["username"], "localadmin");

    // 7. Unlink Plex identity (allowed because localadmin has a local password).
    let unlink_res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::DELETE)
                .uri("/api/v1/auth/identities/plex")
                .header("x-requested-with", "Marquee")
                .header(header::COOKIE, &admin_cookie)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(unlink_res.status(), StatusCode::NO_CONTENT);
}

#[tokio::test]
async fn plex_explicit_server_user_discovery_grant_and_revoke() {
    use wiremock::matchers::{header as mock_header, method, path};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    let mock_plex = MockServer::start().await;
    let app = TestApp::new().await;
    let admin_cookie = setup_admin(&app).await;

    // Configure Plex with strict defaults (allow_shared_users=false, auto_provision=false).
    let plex_cfg = marquee::auth::plex::PlexConfig {
        enabled: true,
        client_identifier: "marquee-test-client".to_string(),
        server_machine_id: Some("pms-main-1".to_string()),
        server_name: Some("Home Plex".to_string()),
        allow_shared_users: false,
        auto_provision: false,
        api_base_url: mock_plex.uri(),
        ..Default::default()
    };
    marquee::auth::plex::save_config(&app.state.db, &app.state.secret_key, &plex_cfg)
        .await
        .unwrap();

    // Mock admin discovery PIN + server resources + owner profile + shared users XML.
    Mock::given(method("POST"))
        .and(path("/api/v2/pins"))
        .respond_with(ResponseTemplate::new(201).set_body_json(json!({
            "id": 9100,
            "code": "DISC91",
            "authToken": null
        })))
        .mount(&mock_plex)
        .await;

    Mock::given(method("GET"))
        .and(path("/api/v2/pins/9100"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "id": 9100,
            "code": "DISC91",
            "authToken": "admin-plex-tok"
        })))
        .mount(&mock_plex)
        .await;

    Mock::given(method("GET"))
        .and(path("/api/v2/resources"))
        .and(mock_header("X-Plex-Token", "admin-plex-tok"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!([
            {
                "name": "Home Plex",
                "clientIdentifier": "pms-main-1",
                "provides": "server",
                "productVersion": "1.41.0",
                "owned": true,
                "accessToken": "srv-tok-1",
                "connections": []
            }
        ])))
        .mount(&mock_plex)
        .await;

    Mock::given(method("GET"))
        .and(path("/api/v2/user"))
        .and(mock_header("X-Plex-Token", "admin-plex-tok"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "id": 1001,
            "username": "owner_kevin",
            "email": "kevin@plex.test"
        })))
        .mount(&mock_plex)
        .await;

    Mock::given(method("GET"))
        .and(path("/api/users"))
        .and(mock_header("X-Plex-Token", "admin-plex-tok"))
        .respond_with(ResponseTemplate::new(200).set_body_string(
            r#"<?xml version="1.0" encoding="UTF-8"?>
            <MediaContainer>
              <User id="2002" title="alice_friend" username="alice_friend" email="alice@plex.test" thumb="https://plex.tv/a.png">
                <Server machineIdentifier="pms-main-1" name="Home Plex"/>
              </User>
              <User id="3003" title="bob_other_server" username="bob_other_server" email="bob@plex.test">
                <Server machineIdentifier="pms-other-999" name="Other Plex"/>
              </User>
            </MediaContainer>"#,
        ))
        .mount(&mock_plex)
        .await;

    // Mock Alice's Plex sign-in PIN + user + resources.
    Mock::given(method("GET"))
        .and(path("/api/v2/pins/9200"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "id": 9200,
            "code": "ALICE92",
            "authToken": "alice-plex-tok"
        })))
        .mount(&mock_plex)
        .await;

    Mock::given(method("GET"))
        .and(path("/api/v2/user"))
        .and(mock_header("X-Plex-Token", "alice-plex-tok"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "id": 2002,
            "username": "alice_friend",
            "email": "alice@plex.test"
        })))
        .mount(&mock_plex)
        .await;

    Mock::given(method("GET"))
        .and(path("/api/v2/resources"))
        .and(mock_header("X-Plex-Token", "alice-plex-tok"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!([
            { "clientIdentifier": "pms-main-1", "owned": false }
        ])))
        .mount(&mock_plex)
        .await;

    // 1. Before any explicit grant, Alice (shared friend on pms-main-1) is DENIED (403).
    app.state.plex_pins.insert(9200, "ALICE92".to_string()).await;
    let denied_res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/api/v1/auth/plex/callback")
                .header(header::CONTENT_TYPE, "application/json")
                .header("x-requested-with", "Marquee")
                .body(Body::from(
                    json!({ "pin_id": 9200, "code": "ALICE92" }).to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(denied_res.status(), StatusCode::FORBIDDEN);

    // 2. Admin signs in via discovery PIN and lists server users for pms-main-1.
    let pin_res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/api/v1/settings/auth/plex/discovery/pin")
                .header("x-requested-with", "Marquee")
                .header(header::COOKIE, &admin_cookie)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(pin_res.status(), StatusCode::OK);

    let poll_res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::GET)
                .uri("/api/v1/settings/auth/plex/discovery/pin/9100")
                .header(header::COOKIE, &admin_cookie)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(poll_res.status(), StatusCode::OK);
    let poll_json = body_json(poll_res).await;
    assert_eq!(poll_json["status"], "authenticated");
    let dt = poll_json["discovery_token"].as_str().unwrap().to_string();

    let users_res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::GET)
                .uri(format!(
                    "/api/v1/settings/auth/plex/users?discovery_token={dt}&machine_id=pms-main-1"
                ))
                .header(header::COOKIE, &admin_cookie)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(users_res.status(), StatusCode::OK);
    let users_json = body_json(users_res).await;
    let server_users = users_json["server_users"].as_array().unwrap();
    // Owner + Alice on pms-main-1; Bob on pms-other-999 must NOT be included.
    assert_eq!(server_users.len(), 2);
    assert_eq!(server_users[0]["plex_id"], "1001");
    assert_eq!(server_users[0]["is_owner"], true);
    assert_eq!(server_users[1]["plex_id"], "2002");
    assert_eq!(server_users[1]["username"], "alice_friend");

    // 3. Admin explicitly grants Alice access as a Viewer.
    let grant_res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/api/v1/settings/auth/plex/users/grant")
                .header(header::CONTENT_TYPE, "application/json")
                .header("x-requested-with", "Marquee")
                .header(header::COOKIE, &admin_cookie)
                .body(Body::from(
                    json!({
                        "plex_id": "2002",
                        "plex_username": "alice_friend",
                        "plex_email": "alice@plex.test",
                        "role_name": "Viewer"
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(grant_res.status(), StatusCode::OK);
    let grant_json = body_json(grant_res).await;
    assert_eq!(grant_json["username"], "alice_friend");
    assert_eq!(grant_json["roles"], json!(["Viewer"]));

    // 4. Alice can now sign in via Plex even though allow_shared_users=false & auto_provision=false!
    app.state.plex_pins.insert(9200, "ALICE92".to_string()).await;
    let allowed_res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/api/v1/auth/plex/callback")
                .header(header::CONTENT_TYPE, "application/json")
                .header("x-requested-with", "Marquee")
                .body(Body::from(
                    json!({ "pin_id": 9200, "code": "ALICE92" }).to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(allowed_res.status(), StatusCode::OK);
    let allowed_json = body_json(allowed_res).await;
    assert_eq!(allowed_json["user"]["username"], "alice_friend");
    assert_eq!(allowed_json["user"]["roles"], json!(["Viewer"]));

    // 5. Admin revokes Alice's Plex access -> Alice is immediately denied again (403).
    let revoke_res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::DELETE)
                .uri("/api/v1/settings/auth/plex/users/2002")
                .header("x-requested-with", "Marquee")
                .header(header::COOKIE, &admin_cookie)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(revoke_res.status(), StatusCode::NO_CONTENT);

    app.state.plex_pins.insert(9200, "ALICE92".to_string()).await;
    let revoked_login = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/api/v1/auth/plex/callback")
                .header(header::CONTENT_TYPE, "application/json")
                .header("x-requested-with", "Marquee")
                .body(Body::from(
                    json!({ "pin_id": 9200, "code": "ALICE92" }).to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(revoked_login.status(), StatusCode::FORBIDDEN);
}

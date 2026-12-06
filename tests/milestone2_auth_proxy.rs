mod common;

use std::net::{IpAddr, Ipv4Addr, SocketAddr};

use axum::{
    body::Body,
    extract::ConnectInfo,
    http::{HeaderMap, HeaderValue, Method, Request, StatusCode, header},
};
use common::{TestApp, body_json, extract_cookie_pair};
use marquee::{
    auth::{
        permissions::{
            ALL_PERMISSIONS, ROLE_ADMIN, UserPolicyOverrides, compute_effective_permissions,
            ensure_not_last_admin,
        },
        recovery,
    },
    config::{Config, LogFormat, parse_trusted_proxies},
    crypto::{SecretKey, SecretKeySource, sha256_hex},
    db::{
        entities::{api_keys, roles},
        settings_store::{SETTING_LOCAL_AUTH_ENABLED, get_bool_setting, set_setting},
    },
    middleware::proxy::RequestContext,
};
use sea_orm::{ActiveModelTrait, EntityTrait, Set};
use serde_json::json;
use tempfile::TempDir;
use tower::ServiceExt;

#[test]
fn aead_encrypt_decrypt_and_secret_key_file_lifecycle() {
    let tmp = TempDir::new().unwrap();
    let key1 = SecretKey::load_or_create(None, tmp.path()).unwrap();
    assert_eq!(key1.source, SecretKeySource::File);

    let key2 = SecretKey::load_or_create(None, tmp.path()).unwrap();
    let ct = key1.encrypt("oidc-super-secret").unwrap();
    assert_ne!(ct, "oidc-super-secret");
    assert_eq!(key2.decrypt(&ct).unwrap(), "oidc-super-secret");

    let mut tampered = ct.clone();
    tampered.push('A');
    assert!(key2.decrypt(&tampered).is_err());
}

#[test]
fn trusted_proxy_right_to_left_xff_prevents_spoofing() {
    let tmp = TempDir::new().unwrap();
    let config = Config {
        config_dir: tmp.path().to_path_buf(),
        database_url: None,
        bind_addr: "127.0.0.1:0".parse().unwrap(),
        public_url: None,
        public_origin: None,
        base_path: String::new(),
        trusted_proxies: parse_trusted_proxies("172.16.0.0/12,127.0.0.1/32").unwrap(),
        secret_key_env: None,
        frame_ancestors: "'none'".to_string(),
        log_format: LogFormat::Pretty,
    };

    let mut headers = HeaderMap::new();
    headers.insert(
        "x-forwarded-for",
        HeaderValue::from_static("1.2.3.4, 203.0.113.9, 172.18.0.5"),
    );
    headers.insert("x-forwarded-proto", HeaderValue::from_static("https"));
    headers.insert(
        "x-forwarded-host",
        HeaderValue::from_static("marquee.example.com"),
    );

    let trusted_ctx =
        RequestContext::from_headers(&config, IpAddr::V4(Ipv4Addr::new(172, 18, 0, 2)), &headers);
    assert!(trusted_ctx.is_trusted_proxy);
    assert_eq!(
        trusted_ctx.client_ip,
        IpAddr::V4(Ipv4Addr::new(203, 0, 113, 9))
    );
    assert!(trusted_ctx.is_https);
    assert_eq!(
        trusted_ctx.effective_host.as_deref(),
        Some("marquee.example.com")
    );

    let untrusted_ctx =
        RequestContext::from_headers(&config, IpAddr::V4(Ipv4Addr::new(198, 51, 100, 7)), &headers);
    assert!(!untrusted_ctx.is_trusted_proxy);
    assert_eq!(
        untrusted_ctx.client_ip,
        IpAddr::V4(Ipv4Addr::new(198, 51, 100, 7))
    );
    assert!(!untrusted_ctx.is_https);
}

#[tokio::test]
async fn setup_login_me_logout_and_last_admin_protection() {
    let app = TestApp::new().await;

    let all_roles = roles::Entity::find().all(&app.state.db).await.unwrap();
    assert_eq!(all_roles.len(), 4);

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
    assert_eq!(status["setup_required"], true);

    let setup_req = Request::builder()
        .method(Method::POST)
        .uri("/api/v1/auth/setup")
        .header("content-type", "application/json")
        .header("x-requested-with", "Marquee")
        .header("host", "127.0.0.1:8989")
        .header("origin", "http://127.0.0.1:8989")
        .body(Body::from(
            json!({
                "username": "admin",
                "email": "admin@example.com",
                "password": "supersecurepassword"
            })
            .to_string(),
        ))
        .unwrap();

    let res = app.router.clone().oneshot(setup_req).await.unwrap();
    assert_eq!(res.status(), StatusCode::CREATED);
    let set_cookie = res
        .headers()
        .get(header::SET_COOKIE)
        .unwrap()
        .to_str()
        .unwrap()
        .to_string();
    assert!(set_cookie.contains("HttpOnly"));
    assert!(set_cookie.contains("SameSite=Lax"));
    assert!(!set_cookie.contains("Secure"));

    let cookie_pair = extract_cookie_pair(&res);
    let created = body_json(res).await;
    let admin_id = created["id"].as_str().unwrap().to_string();
    assert_eq!(created["username"], "admin");
    assert_eq!(created["roles"], json!(["Admin"]));
    assert_eq!(
        created["permissions"].as_array().unwrap().len(),
        ALL_PERMISSIONS.len()
    );

    assert!(ensure_not_last_admin(&app.state.db, &admin_id).await.is_err());

    let dup_setup = Request::builder()
        .method(Method::POST)
        .uri("/api/v1/auth/setup")
        .header("content-type", "application/json")
        .header("x-requested-with", "Marquee")
        .body(Body::from(
            json!({
                "username": "attacker",
                "password": "supersecurepassword"
            })
            .to_string(),
        ))
        .unwrap();
    let res = app.router.clone().oneshot(dup_setup).await.unwrap();
    assert_eq!(res.status(), StatusCode::CONFLICT);

    let me_req = Request::builder()
        .uri("/api/v1/auth/me")
        .header(header::COOKIE, &cookie_pair)
        .body(Body::empty())
        .unwrap();
    let res = app.router.clone().oneshot(me_req).await.unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let me = body_json(res).await;
    assert_eq!(me["username"], "admin");

    let logout_req = Request::builder()
        .method(Method::POST)
        .uri("/api/v1/auth/logout")
        .header("x-requested-with", "Marquee")
        .header(header::COOKIE, &cookie_pair)
        .body(Body::empty())
        .unwrap();
    let res = app.router.clone().oneshot(logout_req).await.unwrap();
    assert_eq!(res.status(), StatusCode::NO_CONTENT);

    let me_after = Request::builder()
        .uri("/api/v1/auth/me")
        .header(header::COOKIE, &cookie_pair)
        .body(Body::empty())
        .unwrap();
    let res = app.router.clone().oneshot(me_after).await.unwrap();
    assert_eq!(res.status(), StatusCode::UNAUTHORIZED);

    let login_req = Request::builder()
        .method(Method::POST)
        .uri("/api/v1/auth/login")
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
    let res = app.router.clone().oneshot(login_req).await.unwrap();
    assert_eq!(res.status(), StatusCode::OK);

    set_setting(
        &app.state.db,
        &app.state.secret_key,
        SETTING_LOCAL_AUTH_ENABLED,
        "false",
        false,
    )
    .await
    .unwrap();
    assert!(
        !get_bool_setting(
            &app.state.db,
            &app.state.secret_key,
            SETTING_LOCAL_AUTH_ENABLED,
            true
        )
        .await
        .unwrap()
    );
    recovery::reset_auth(&app.state.db, &app.state.secret_key)
        .await
        .unwrap();
    assert!(
        get_bool_setting(
            &app.state.db,
            &app.state.secret_key,
            SETTING_LOCAL_AUTH_ENABLED,
            false
        )
        .await
        .unwrap()
    );

    recovery::reset_password(&app.state.db, &app.state.sessions, "admin", "newpassword123")
        .await
        .unwrap();

    let login_new = Request::builder()
        .method(Method::POST)
        .uri("/api/v1/auth/login")
        .header("content-type", "application/json")
        .header("x-requested-with", "Marquee")
        .body(Body::from(
            json!({
                "username": "admin",
                "password": "newpassword123"
            })
            .to_string(),
        ))
        .unwrap();
    let res = app.router.clone().oneshot(login_new).await.unwrap();
    assert_eq!(res.status(), StatusCode::OK);
}

#[tokio::test]
async fn csrf_guard_blocks_missing_header_and_bad_origin() {
    let app =
        TestApp::with_options(Some("https://marquee.example.com"), Some("127.0.0.1/32"), 100)
            .await;

    let missing_hdr = Request::builder()
        .method(Method::POST)
        .uri("/api/v1/auth/login")
        .header("content-type", "application/json")
        .body(Body::from(r#"{"username":"a","password":"b"}"#))
        .unwrap();
    let res = app.router.clone().oneshot(missing_hdr).await.unwrap();
    assert_eq!(res.status(), StatusCode::FORBIDDEN);

    let bad_origin = Request::builder()
        .method(Method::POST)
        .uri("/api/v1/auth/login")
        .header("content-type", "application/json")
        .header("x-requested-with", "Marquee")
        .header("host", "192.168.1.50:8989")
        .header("origin", "https://evil.example.net")
        .body(Body::from(r#"{"username":"a","password":"b"}"#))
        .unwrap();
    let res = app.router.clone().oneshot(bad_origin).await.unwrap();
    assert_eq!(res.status(), StatusCode::FORBIDDEN);
}

#[tokio::test]
async fn subpath_routing_and_https_secure_cookie_work() {
    let app = TestApp::with_options(
        Some("https://home.example.com/marquee"),
        Some("172.16.0.0/12"),
        100,
    )
    .await;

    let res = app
        .router
        .clone()
        .oneshot(Request::builder().uri("/healthz").body(Body::empty()).unwrap())
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);

    // Both /marquee and /marquee/ must serve the SPA (regression test for Axum 0.8 nest trailing-slash 404).
    for spa_uri in ["/marquee", "/marquee/"] {
        let res = app
            .router
            .clone()
            .oneshot(Request::builder().uri(spa_uri).body(Body::empty()).unwrap())
            .await
            .unwrap();
        assert_eq!(
            res.status(),
            StatusCode::OK,
            "expected 200 OK for subpath SPA route {spa_uri}"
        );
    }

    let mut req = Request::builder()
        .method(Method::POST)
        .uri("/marquee/api/v1/auth/setup")
        .header("content-type", "application/json")
        .header("x-requested-with", "Marquee")
        .header("x-forwarded-proto", "https")
        .header("x-forwarded-host", "home.example.com")
        .header("origin", "https://home.example.com")
        .body(Body::from(
            json!({
                "username": "admin",
                "password": "supersecurepassword"
            })
            .to_string(),
        ))
        .unwrap();
    req.extensions_mut().insert(ConnectInfo(SocketAddr::from((
        Ipv4Addr::new(172, 18, 0, 5),
        44321,
    ))));

    let res = app.router.clone().oneshot(req).await.unwrap();
    assert_eq!(res.status(), StatusCode::CREATED);
    assert!(res.headers().get("strict-transport-security").is_some());

    let set_cookie = res
        .headers()
        .get(header::SET_COOKIE)
        .unwrap()
        .to_str()
        .unwrap();
    assert!(set_cookie.contains("Secure"));
    assert!(set_cookie.contains("Path=/marquee"));
}

#[tokio::test]
async fn auth_rate_limiter_enforces_per_ip_limit() {
    let app = TestApp::with_options(None, None, 2).await;

    for i in 0..3 {
        let req = Request::builder()
            .method(Method::POST)
            .uri("/api/v1/auth/login")
            .header("content-type", "application/json")
            .header("x-requested-with", "Marquee")
            .body(Body::from(
                json!({ "username": "nobody", "password": "wrongpassword" }).to_string(),
            ))
            .unwrap();
        let res = app.router.clone().oneshot(req).await.unwrap();
        if i < 2 {
            assert_eq!(res.status(), StatusCode::UNAUTHORIZED);
        } else {
            assert_eq!(res.status(), StatusCode::TOO_MANY_REQUESTS);
        }
    }
}

#[test]
fn rbac_multi_role_union_and_overrides() {
    let now = chrono::Utc::now().fixed_offset();
    let user_role = roles::Model {
        id: "r1".to_string(),
        name: "User".to_string(),
        description: String::new(),
        is_system: false,
        permissions: r#"["library.view","requests.create.movie"]"#.to_string(),
        policy: "{}".to_string(),
        created_at: now,
        updated_at: now,
    };
    let vip_role = roles::Model {
        id: "r2".to_string(),
        name: "4K VIP".to_string(),
        description: String::new(),
        is_system: false,
        permissions: r#"["requests.auto_approve.movie","calendar.view"]"#.to_string(),
        policy: "{}".to_string(),
        created_at: now,
        updated_at: now,
    };

    let overrides = UserPolicyOverrides {
        grant_permissions: vec!["queue.view".to_string()],
        deny_permissions: vec!["calendar.view".to_string()],
        ..Default::default()
    };

    let perms = compute_effective_permissions(&[user_role, vip_role], Some(&overrides));
    assert!(perms.contains("library.view"));
    assert!(perms.contains("requests.create.movie"));
    assert!(perms.contains("requests.auto_approve.movie"));
    assert!(perms.contains("queue.view"));
    assert!(!perms.contains("calendar.view"));

    // System Admin role cannot have permissions stripped via deny_permissions.
    let admin_role = roles::Model {
        id: "r-admin".to_string(),
        name: ROLE_ADMIN.to_string(),
        description: String::new(),
        is_system: true,
        permissions: r#"["*"]"#.to_string(),
        policy: "{}".to_string(),
        created_at: now,
        updated_at: now,
    };
    let admin_overrides = UserPolicyOverrides {
        deny_permissions: vec!["system.settings".to_string(), "system.users".to_string()],
        ..Default::default()
    };
    let admin_perms = compute_effective_permissions(&[admin_role], Some(&admin_overrides));
    assert_eq!(admin_perms.len(), ALL_PERMISSIONS.len());
    assert!(admin_perms.contains("system.settings"));
}

#[tokio::test]
async fn api_key_authentication_scopes_and_csrf_bypass() {
    let app = TestApp::new().await;

    // Create initial admin
    let setup_req = Request::builder()
        .method(Method::POST)
        .uri("/api/v1/auth/setup")
        .header("content-type", "application/json")
        .header("x-requested-with", "Marquee")
        .body(Body::from(
            json!({ "username": "admin", "password": "supersecurepassword" }).to_string(),
        ))
        .unwrap();
    let res = app.router.clone().oneshot(setup_req).await.unwrap();
    assert_eq!(res.status(), StatusCode::CREATED);
    let admin_id = body_json(res).await["id"].as_str().unwrap().to_string();

    // Insert a scoped API key directly
    let raw_key = "mq_live_test_api_key_secret_12345";
    let now = chrono::Utc::now().fixed_offset();
    api_keys::ActiveModel {
        id: Set("key-1".to_string()),
        user_id: Set(admin_id),
        name: Set("Homepage Widget".to_string()),
        key_prefix: Set("mq_live_".to_string()),
        key_hash: Set(sha256_hex(raw_key)),
        scopes: Set(Some(r#"["library.view","queue.view"]"#.to_string())),
        last_used_at: Set(None),
        created_at: Set(now),
    }
    .insert(&app.state.db)
    .await
    .unwrap();

    // 1. Valid scoped API key returns auth_method=api_key and narrowed permissions
    let me_req = Request::builder()
        .uri("/api/v1/auth/me")
        .header("x-api-key", raw_key)
        .body(Body::empty())
        .unwrap();
    let res = app.router.clone().oneshot(me_req).await.unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let me = body_json(res).await;
    assert_eq!(me["auth_method"], "api_key");
    assert_eq!(me["permissions"], json!(["library.view", "queue.view"]));

    // 2. Invalid API key returns 401
    let bad_req = Request::builder()
        .uri("/api/v1/auth/me")
        .header("x-api-key", "mq_live_invalid")
        .body(Body::empty())
        .unwrap();
    let res = app.router.clone().oneshot(bad_req).await.unwrap();
    assert_eq!(res.status(), StatusCode::UNAUTHORIZED);

    // 3. API key bypasses CSRF guard on POST (no X-Requested-With header needed)
    let post_with_key = Request::builder()
        .method(Method::POST)
        .uri("/api/v1/logs/client")
        .header("content-type", "application/json")
        .header("x-api-key", raw_key)
        .body(Body::from(json!({ "message": "api key post test" }).to_string()))
        .unwrap();
    let res = app.router.oneshot(post_with_key).await.unwrap();
    assert_eq!(res.status(), StatusCode::NO_CONTENT);
}

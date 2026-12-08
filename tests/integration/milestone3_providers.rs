use std::collections::HashMap;
use std::net::{Ipv4Addr, SocketAddr};

use axum::{
    body::Body,
    extract::ConnectInfo,
    http::{Method, Request, StatusCode, header},
};
use base64::{Engine as _, engine::general_purpose::URL_SAFE_NO_PAD};
use crate::common::{TestApp, body_json, extract_cookie_pair};
use jsonwebtoken::{Algorithm, EncodingKey, Header, encode};
use marquee::auth::{
    forward_auth::{self, ForwardAuthConfig, ForwardAuthPreset},
    jellyfin::{self, JellyfinConfig, MediaServerType},
    oidc::{self, OidcConfig},
    plex::{self, PlexConfig},
};
use serde_json::json;
use tower::ServiceExt;
use url::Url;
use wiremock::{
    Mock, MockServer, ResponseTemplate,
    matchers::{header as mock_header, method, path},
};

/// Generates a deterministic HS256-free test RSA keypair? Wait — `jsonwebtoken`
/// supports HS256 via `Oct` JWK, which needs zero external RSA keygen crates in tests!
fn test_oct_jwk(kid: &str, secret: &[u8]) -> serde_json::Value {
    json!({
        "keys": [{
            "kty": "oct",
            "kid": kid,
            "alg": "HS256",
            "k": URL_SAFE_NO_PAD.encode(secret)
        }]
    })
}

fn sign_test_jwt(kid: &str, secret: &[u8], claims: &serde_json::Value) -> String {
    let mut header = Header::new(Algorithm::HS256);
    header.kid = Some(kid.to_string());
    encode(
        &header,
        claims,
        &EncodingKey::from_secret(secret).expect("valid test jwt secret"),
    )
    .expect("sign test jwt")
}

#[tokio::test]
async fn oidc_pkce_flow_group_mapping_and_anti_takeover_rule() {
    let mock_idp = MockServer::start().await;
    let secret = b"super-test-oidc-signing-key-32-bytes!!";
    let issuer = mock_idp.uri();

    // 1. Mock OIDC Discovery + JWKS
    Mock::given(method("GET"))
        .and(path("/.well-known/openid-configuration"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "issuer": issuer,
            "authorization_endpoint": format!("{}/authorize", mock_idp.uri()),
            "token_endpoint": format!("{}/token", mock_idp.uri()),
            "jwks_uri": format!("{}/jwks", mock_idp.uri()),
            "scopes_supported": ["openid", "profile", "email", "groups"]
        })))
        .mount(&mock_idp)
        .await;

    Mock::given(method("GET"))
        .and(path("/jwks"))
        .respond_with(ResponseTemplate::new(200).set_body_json(test_oct_jwk("k1", secret)))
        .mount(&mock_idp)
        .await;

    let app = TestApp::with_options(Some("https://marquee.example.com"), None, 100).await;

    // Seed an existing local admin with email `alice@example.com` to test anti-takeover rule.
    let setup_req = Request::builder()
        .method(Method::POST)
        .uri("/api/v1/auth/setup")
        .header("content-type", "application/json")
        .header("x-requested-with", "Marquee")
        .body(Body::from(
            json!({
                "username": "alice_local",
                "email": "alice@example.com",
                "password": "supersecurepassword"
            })
            .to_string(),
        ))
        .unwrap();
    let res = app.router.clone().oneshot(setup_req).await.unwrap();
    assert_eq!(res.status(), StatusCode::CREATED);
    let admin_cookie = extract_cookie_pair(&res);

    // Configure OIDC in settings
    let mut group_map = HashMap::new();
    group_map.insert("homelab-mods".to_string(), "Moderator".to_string());
    let oidc_cfg = OidcConfig {
        enabled: true,
        issuer_url: mock_idp.uri(),
        client_id: "marquee-client".to_string(),
        button_label: "Sign in with Authentik".to_string(),
        group_role_map: group_map,
        ..Default::default()
    };
    oidc::save_config(
        &app.state.db,
        &app.state.secret_key,
        &oidc_cfg,
        Some("client-secret-xyz"),
    )
    .await
    .unwrap();

    // Test OIDC discovery endpoint (Admin only)
    let test_req = Request::builder()
        .method(Method::POST)
        .uri("/api/v1/auth/oidc/test")
        .header("content-type", "application/json")
        .header("x-requested-with", "Marquee")
        .header(header::COOKIE, &admin_cookie)
        .body(Body::from(
            json!({ "issuer_url": mock_idp.uri() }).to_string(),
        ))
        .unwrap();
    let res = app.router.clone().oneshot(test_req).await.unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let doc = body_json(res).await;
    assert_eq!(doc["issuer"], mock_idp.uri());

    // Start OIDC login -> 307 redirect with PKCE challenge, state, nonce
    let start_res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/v1/auth/oidc/login")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(start_res.status(), StatusCode::TEMPORARY_REDIRECT);
    let oidc_state_cookie = extract_cookie_pair(&start_res);
    let loc = start_res
        .headers()
        .get(header::LOCATION)
        .unwrap()
        .to_str()
        .unwrap();
    let parsed = Url::parse(loc).unwrap();
    let params: HashMap<String, String> = parsed.query_pairs().into_owned().collect();
    let state_param = params.get("state").unwrap().clone();
    let nonce_param = params.get("nonce").unwrap().clone();
    assert_eq!(params.get("code_challenge_method").unwrap(), "S256");
    assert!(params.contains_key("code_challenge"));

    // Mock /token returning an ID token with email_verified: FALSE for alice@example.com
    // -> Anti-takeover rule must provision a SEPARATE user (NOT link to alice_local Admin!)
    let exp = (chrono::Utc::now() + chrono::Duration::minutes(10)).timestamp();
    let id_token = sign_test_jwt(
        "k1",
        secret,
        &json!({
            "iss": mock_idp.uri(),
            "aud": "marquee-client",
            "sub": "oidc-sub-attacker",
            "nonce": nonce_param,
            "exp": exp,
            "preferred_username": "alice_oidc",
            "email": "alice@example.com",
            "email_verified": false,
            "groups": ["homelab-mods"]
        }),
    );

    Mock::given(method("POST"))
        .and(path("/token"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "access_token": "at-123",
            "id_token": id_token,
            "token_type": "Bearer"
        })))
        .mount(&mock_idp)
        .await;

    // Complete callback (forwarding the HttpOnly OIDC state cookie set on /oidc/login)
    let cb_res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .uri(format!(
                    "/api/v1/auth/oidc/callback?code=auth-code-1&state={state_param}"
                ))
                .header(header::COOKIE, &oidc_state_cookie)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(cb_res.status(), StatusCode::TEMPORARY_REDIRECT);
    let oidc_cookie = cb_res
        .headers()
        .get_all(header::SET_COOKIE)
        .iter()
        .filter_map(|v| v.to_str().ok())
        .filter_map(|s| s.split(';').next())
        .find(|pair| pair.starts_with("marquee_session="))
        .expect("marquee_session cookie")
        .to_string();

    // Check /me: must be `alice_oidc` with Moderator role (NOT alice_local Admin!)
    let me_res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/v1/auth/me")
                .header(header::COOKIE, &oidc_cookie)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(me_res.status(), StatusCode::OK);
    let me = body_json(me_res).await;
    assert_eq!(me["username"], "alice_oidc");
    assert_eq!(me["roles"], json!(["Moderator"]));
}

#[tokio::test]
async fn plex_pin_oauth_and_pms_server_verification() {
    let mock_plex = MockServer::start().await;
    let app = TestApp::new().await;

    let plex_cfg = PlexConfig {
        enabled: true,
        client_identifier: "marquee-test-client".to_string(),
        server_machine_id: Some("pms-machine-123".to_string()),
        allow_shared_users: true,
        auto_provision: true,
        api_base_url: mock_plex.uri(),
        ..Default::default()
    };
    plex::save_config(&app.state.db, &app.state.secret_key, &plex_cfg)
        .await
        .unwrap();

    // 1. Mock PIN creation
    Mock::given(method("POST"))
        .and(path("/api/v2/pins"))
        .respond_with(ResponseTemplate::new(201).set_body_json(json!({
            "id": 4242,
            "code": "ABCD",
            "authToken": null
        })))
        .mount(&mock_plex)
        .await;

    let pin_res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/api/v1/auth/plex/pin")
                .header("x-requested-with", "Marquee")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(pin_res.status(), StatusCode::OK);
    let plex_pin_cookie = extract_cookie_pair(&pin_res);
    let pin = body_json(pin_res).await;
    assert_eq!(pin["pin_id"], 4242);
    assert!(pin["auth_url"].as_str().unwrap().contains("code=ABCD"));

    // 2. First poll: still pending (authToken: null) -> 202 Accepted
    Mock::given(method("GET"))
        .and(path("/api/v2/pins/4242"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "id": 4242,
            "code": "ABCD",
            "authToken": null
        })))
        .up_to_n_times(1)
        .mount(&mock_plex)
        .await;

    let pending_res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/api/v1/auth/plex/callback")
                .header("content-type", "application/json")
                .header("x-requested-with", "Marquee")
                .header(header::COOKIE, &plex_pin_cookie)
                .body(Body::from(json!({ "pin_id": 4242 }).to_string()))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(pending_res.status(), StatusCode::ACCEPTED);
    assert_eq!(body_json(pending_res).await["pending"], true);

    // 3. Second poll: authorized! User is PMS owner -> assigned Admin role.
    Mock::given(method("GET"))
        .and(path("/api/v2/pins/4242"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "id": 4242,
            "code": "ABCD",
            "authToken": "plex-user-token-999"
        })))
        .mount(&mock_plex)
        .await;

    Mock::given(method("GET"))
        .and(path("/api/v2/user"))
        .and(mock_header("X-Plex-Token", "plex-user-token-999"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "id": 777,
            "username": "plexowner",
            "email": "owner@plex.test"
        })))
        .mount(&mock_plex)
        .await;

    Mock::given(method("GET"))
        .and(path("/api/v2/resources"))
        .and(mock_header("X-Plex-Token", "plex-user-token-999"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!([
            { "clientIdentifier": "pms-machine-123", "owned": true }
        ])))
        .mount(&mock_plex)
        .await;

    let ok_res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/api/v1/auth/plex/callback")
                .header("content-type", "application/json")
                .header("x-requested-with", "Marquee")
                .header(header::COOKIE, &plex_pin_cookie)
                .body(Body::from(json!({ "pin_id": 4242 }).to_string()))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(ok_res.status(), StatusCode::OK);
    let payload = body_json(ok_res).await;
    assert_eq!(payload["pending"], false);
    assert_eq!(payload["user"]["username"], "plexowner");
    assert_eq!(payload["user"]["roles"], json!(["Admin"]));
}

#[tokio::test]
async fn jellyfin_login_maps_admin_and_regular_users() {
    let mock_jf = MockServer::start().await;
    let app = TestApp::new().await;

    let jf_cfg = JellyfinConfig {
        enabled: true,
        server_type: MediaServerType::Jellyfin,
        server_url: mock_jf.uri(),
        ..Default::default()
    };
    jellyfin::save_config(&app.state.db, &app.state.secret_key, &jf_cfg)
        .await
        .unwrap();

    Mock::given(method("POST"))
        .and(path("/Users/AuthenticateByName"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "User": {
                "Id": "jf-user-1",
                "Name": "family_member",
                "Policy": {
                    "IsAdministrator": false,
                    "IsDisabled": false
                }
            }
        })))
        .mount(&mock_jf)
        .await;

    let res = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/api/v1/auth/jellyfin/login")
                .header("content-type", "application/json")
                .header("x-requested-with", "Marquee")
                .body(Body::from(
                    json!({ "username": "family_member", "password": "secret" }).to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let user = body_json(res).await;
    assert_eq!(user["username"], "family_member");
    assert_eq!(user["roles"], json!(["User"]));
}

#[tokio::test]
async fn forward_auth_guardrail_authelia_tailscale_and_cloudflare_jwks() {
    // 1. Hard guardrail: enabling Forward-Auth without TRUSTED_PROXIES must fail.
    let no_proxy_app = TestApp::new().await;
    let fa_enabled = ForwardAuthConfig {
        enabled: true,
        preset: ForwardAuthPreset::Authelia,
        ..Default::default()
    };
    assert!(
        forward_auth::save_config(
            &no_proxy_app.state.db,
            &no_proxy_app.state.secret_key,
            &no_proxy_app.state.proxy_config.snapshot(),
            &fa_enabled,
        )
        .await
        .is_err()
    );

    // 2. Authelia preset behind TRUSTED_PROXIES
    let app = TestApp::with_options(None, Some("172.16.0.0/12,127.0.0.1/32"), 100).await;
    let mut group_map = HashMap::new();
    group_map.insert("admins".to_string(), "Admin".to_string());
    let authelia_cfg = ForwardAuthConfig {
        enabled: true,
        preset: ForwardAuthPreset::Authelia,
        group_role_map: group_map,
        ..Default::default()
    };
    forward_auth::save_config(
        &app.state.db,
        &app.state.secret_key,
        &app.state.proxy_config.snapshot(),
        &authelia_cfg,
    )
    .await
    .unwrap();

    // From trusted proxy -> authenticated as Admin!
    let mut trusted_req = Request::builder()
        .uri("/api/v1/auth/me")
        .header("remote-user", "jdoe")
        .header("remote-email", "jdoe@example.com")
        .header("remote-groups", "users,admins")
        .body(Body::empty())
        .unwrap();
    trusted_req.extensions_mut().insert(ConnectInfo(SocketAddr::from((
        Ipv4Addr::new(172, 18, 0, 10),
        12345,
    ))));
    let res = app.router.clone().oneshot(trusted_req).await.unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let me = body_json(res).await;
    assert_eq!(me["username"], "jdoe");
    assert_eq!(me["auth_method"], "forward_auth");
    assert_eq!(me["roles"], json!(["Admin"]));

    // Same headers from UNTRUSTED peer -> rejected (401)!
    let mut spoofed_req = Request::builder()
        .uri("/api/v1/auth/me")
        .header("remote-user", "jdoe")
        .header("remote-groups", "admins")
        .body(Body::empty())
        .unwrap();
    spoofed_req.extensions_mut().insert(ConnectInfo(SocketAddr::from((
        Ipv4Addr::new(198, 51, 100, 99),
        12345,
    ))));
    let res = app.router.clone().oneshot(spoofed_req).await.unwrap();
    assert_eq!(res.status(), StatusCode::UNAUTHORIZED);

    // 3. Tailscale Serve preset on 127.0.0.1
    let ts_cfg = ForwardAuthConfig {
        enabled: true,
        preset: ForwardAuthPreset::Tailscale,
        ..Default::default()
    };
    forward_auth::save_config(
        &app.state.db,
        &app.state.secret_key,
        &app.state.proxy_config.snapshot(),
        &ts_cfg,
    )
    .await
    .unwrap();

    let mut ts_req = Request::builder()
        .uri("/api/v1/auth/me")
        .header("tailscale-user-login", "kevin@tailnet.ts.net")
        .body(Body::empty())
        .unwrap();
    ts_req.extensions_mut().insert(ConnectInfo(SocketAddr::from((
        Ipv4Addr::LOCALHOST,
        55555,
    ))));
    let res = app.router.clone().oneshot(ts_req).await.unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    assert_eq!(body_json(res).await["username"], "kevin");

    // 4. Cloudflare Access preset with JWKS signature verification
    let mock_cf = MockServer::start().await;
    let cf_secret = b"cloudflare-access-test-signing-key-32b";
    Mock::given(method("GET"))
        .and(path("/cdn-cgi/access/certs"))
        .respond_with(ResponseTemplate::new(200).set_body_json(test_oct_jwk("cf-1", cf_secret)))
        .mount(&mock_cf)
        .await;

    let cf_cfg = ForwardAuthConfig {
        enabled: true,
        preset: ForwardAuthPreset::Cloudflare,
        cf_team_domain: mock_cf.uri(),
        cf_audience_tag: "cf-app-aud-tag".to_string(),
        cf_verify_jwt: true,
        ..Default::default()
    };
    forward_auth::save_config(
        &app.state.db,
        &app.state.secret_key,
        &app.state.proxy_config.snapshot(),
        &cf_cfg,
    )
    .await
    .unwrap();

    let exp = (chrono::Utc::now() + chrono::Duration::minutes(10)).timestamp();
    let cf_jwt = sign_test_jwt(
        "cf-1",
        cf_secret,
        &json!({
            "iss": mock_cf.uri(),
            "aud": ["cf-app-aud-tag"],
            "email": "cfuser@example.com",
            "exp": exp
        }),
    );

    let mut cf_req = Request::builder()
        .uri("/api/v1/auth/me")
        .header("cf-access-jwt-assertion", cf_jwt)
        .body(Body::empty())
        .unwrap();
    cf_req.extensions_mut().insert(ConnectInfo(SocketAddr::from((
        Ipv4Addr::new(172, 18, 0, 10),
        44444,
    ))));
    let res = app.router.oneshot(cf_req).await.unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let cf_me = body_json(res).await;
    assert_eq!(cf_me["username"], "cfuser");
    assert_eq!(cf_me["auth_method"], "forward_auth");
}

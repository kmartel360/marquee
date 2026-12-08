#![allow(dead_code)]

use std::sync::Arc;

use axum::{Router, http::header, response::Response};
use http_body_util::BodyExt;
use marquee::{
    auth::{
        forward_auth::JwksCache,
        oidc::OidcFlowStore,
        plex::PlexPinStore,
        session::SessionStore,
    },
    config::{Config, LogFormat, parse_public_url, parse_trusted_proxies},
    crypto::SecretKey,
    db,
    events::{EventBus, ScanJobStore},
    http_client::HttpClientFactory,
    indexers::ReleaseTokenStore,
    logging::LogReloadHandle,
    media_servers::PlexDiscoveryStore,
    middleware::rate_limit::new_auth_rate_limiter,
    routes::{AppState, build_router},
    runtime_config::ProxyConfigStore,
    tasks::{TaskDeps, TaskRegistry},
};
use serde_json::Value;
use tempfile::TempDir;

pub struct TestApp {
    pub router: Router,
    pub state: Arc<AppState>,
    pub _tmp: TempDir,
}

impl TestApp {
    pub async fn new() -> Self {
        Self::with_options(None, None, 100).await
    }

    pub async fn with_read_only() -> Self {
        Self::with_options_and_read_only(None, None, 100, true).await
    }

    pub async fn with_options(
        public_url: Option<&str>,
        trusted_proxies: Option<&str>,
        auth_rate_limit_burst: u32,
    ) -> Self {
        Self::with_options_and_read_only(public_url, trusted_proxies, auth_rate_limit_burst, false)
            .await
    }

    pub async fn with_options_and_read_only(
        public_url: Option<&str>,
        trusted_proxies: Option<&str>,
        auth_rate_limit_burst: u32,
        read_only_mode: bool,
    ) -> Self {
        let tmp = TempDir::new().expect("create tempdir");
        let (parsed_url, public_origin, base_path) = match public_url {
            Some(raw) => parse_public_url(raw).expect("valid public_url"),
            None => (None, None, String::new()),
        };
        let proxies = match trusted_proxies {
            Some(raw) => parse_trusted_proxies(raw).expect("valid trusted_proxies"),
            None => vec![],
        };

        let database_url = std::env::var("TEST_DATABASE_URL")
            .ok()
            .filter(|v| !v.trim().is_empty());

        let config = Config {
            config_dir: tmp.path().to_path_buf(),
            database_url,
            bind_addr: "127.0.0.1:0".parse().unwrap(),
            public_url: parsed_url,
            public_origin,
            base_path,
            trusted_proxies: proxies,
            secret_key_env: None,
            frame_ancestors: "'none'".to_string(),
            log_format: LogFormat::Pretty,
            read_only_mode,
        };

        let db = db::connect_and_migrate(&config)
            .await
            .expect("connect and migrate");
        let secret_key = Arc::new(
            SecretKey::load_or_create(None, &config.config_dir).expect("load secret key"),
        );

        let http_client = HttpClientFactory::from_config_dir(&config.config_dir);
        let log_reload = LogReloadHandle::noop(&config.config_dir);
        let proxy_config = ProxyConfigStore::from_env_config(&config);
        let config_arc = Arc::new(config);
        let sessions = SessionStore::new();
        let events = EventBus::new();
        let release_tokens = ReleaseTokenStore::new();
        let tasks = TaskRegistry::new(TaskDeps {
            db: db.clone(),
            sessions: sessions.clone(),
            config: config_arc.clone(),
            secret_key: secret_key.clone(),
            http_client: http_client.clone(),
            events: events.clone(),
            release_tokens: release_tokens.clone(),
        });

        let state = Arc::new(AppState {
            config: config_arc,
            proxy_config,
            db,
            secret_key,
            sessions,
            auth_rate_limiter: new_auth_rate_limiter(auth_rate_limit_burst, auth_rate_limit_burst),
            client_log_rate_limiter: new_auth_rate_limiter(100, 100),
            http_client,
            oidc_flows: OidcFlowStore::new(),
            plex_pins: PlexPinStore::new(),
            plex_discovery: PlexDiscoveryStore::new(),
            jwks_cache: JwksCache::new(),
            tasks,
            log_reload,
            events,
            scan_jobs: ScanJobStore::new(),
            release_tokens,
            started_at: chrono::Utc::now(),
            api_key_touch_cache: marquee::routes::new_api_key_touch_cache(),
        });

        let router = build_router(state.clone());
        Self {
            router,
            state,
            _tmp: tmp,
        }
    }
}

pub async fn body_json(res: Response) -> Value {
    let bytes = res.into_body().collect().await.unwrap().to_bytes();
    serde_json::from_slice(&bytes).unwrap()
}

pub fn extract_cookie_pair(res: &Response) -> String {
    let raw = res
        .headers()
        .get(header::SET_COOKIE)
        .expect("Set-Cookie header")
        .to_str()
        .unwrap();
    raw.split(';').next().unwrap().to_string()
}

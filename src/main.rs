use std::io::{self, Write};
use std::net::SocketAddr;
use std::sync::Arc;

use anyhow::{Context, Result};
use clap::{Parser, Subcommand};

use marquee::{
    auth::{
        forward_auth::JwksCache,
        oidc::OidcFlowStore,
        plex::PlexPinStore,
        recovery,
        session::SessionStore,
    },
    config::Config,
    crypto::SecretKey,
    db,
    events::{EventBus, ScanJobStore},
    http_client::HttpClientFactory,
    indexers::ReleaseTokenStore,
    logging::{self, LogReloadHandle},
    media_servers::PlexDiscoveryStore,
    middleware::rate_limit::new_auth_rate_limiter,
    routes::{self, AppState},
    runtime_config::ProxyConfigStore,
    tasks::{TaskDeps, TaskRegistry},
};

#[derive(Debug, Parser)]
#[command(
    name = "marquee",
    version,
    about = "Self-contained media management foundation"
)]
struct Cli {
    #[command(subcommand)]
    command: Option<Commands>,
}

#[derive(Debug, Subcommand)]
enum Commands {
    /// Start the Marquee HTTP server (default)
    Serve,
    /// Re-enable local password login and disable broken external auth lockouts
    ResetAuth,
    /// Reset a local user's password
    ResetPassword {
        /// Username to reset
        username: String,
        /// Optional new password (if omitted, reads from stdin)
        #[arg(long)]
        password: Option<String>,
    },
}

#[tokio::main]
async fn main() -> Result<()> {
    let cli = Cli::parse();
    let config = Config::from_env()?;
    let (_log_guard, log_reload) = logging::init_logging(&config.config_dir, config.log_format)?;

    match cli.command.unwrap_or(Commands::Serve) {
        Commands::Serve => run_server(config, log_reload).await,
        Commands::ResetAuth => {
            let db = db::connect_and_migrate(&config).await?;
            let secret_key =
                SecretKey::load_or_create(config.secret_key_env.as_deref(), &config.config_dir)?;
            recovery::reset_auth(&db, &secret_key).await?;
            println!("Local password login re-enabled and external auth lockouts disabled.");
            Ok(())
        }
        Commands::ResetPassword { username, password } => {
            let new_password = match password {
                Some(pw) => pw,
                None => {
                    print!("Enter new password for '{username}' (min 8 chars): ");
                    io::stdout().flush()?;
                    let mut buf = String::new();
                    io::stdin().read_line(&mut buf)?;
                    buf.trim_end_matches(&['\r', '\n'][..]).to_string()
                }
            };
            let db = db::connect_and_migrate(&config).await?;
            let sessions = SessionStore::new();
            recovery::reset_password(&db, &sessions, &username, &new_password).await?;
            println!("Password updated for '{username}' and active sessions revoked.");
            Ok(())
        }
    }
}

async fn run_server(config: Config, log_reload: LogReloadHandle) -> Result<()> {
    let bind_addr = config.bind_addr;
    let db = db::connect_and_migrate(&config).await?;
    let secret_key = Arc::new(SecretKey::load_or_create(
        config.secret_key_env.as_deref(),
        &config.config_dir,
    )?);
    let http_client = HttpClientFactory::from_config_dir(&config.config_dir);
    let proxy_config = ProxyConfigStore::from_env_config(&config);
    proxy_config.load_overrides(&db, &secret_key).await?;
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
    if let Ok(auto_cfg) =
        marquee::automation::config::load_automation_config(&db, &secret_key).await
    {
        tasks
            .set_interval("completed_download_handling", auto_cfg.cdh_interval_secs)
            .await;
        tasks
            .set_interval("rss_sync", auto_cfg.rss_interval_secs)
            .await;
        tasks
            .set_interval("missing_upgrade_sweep", auto_cfg.sweep_interval_secs)
            .await;
    }
    tasks.clone().spawn_scheduler();

    let auth_rate_limiter = new_auth_rate_limiter(20, 10);
    let client_log_rate_limiter = new_auth_rate_limiter(60, 20);
    marquee::middleware::rate_limit::spawn_rate_limiter_cleanup(vec![
        auth_rate_limiter.clone(),
        client_log_rate_limiter.clone(),
    ]);

    let state = Arc::new(AppState {
        config: config_arc,
        proxy_config,
        db,
        secret_key,
        sessions,
        auth_rate_limiter,
        client_log_rate_limiter,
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
        api_key_touch_cache: routes::new_api_key_touch_cache(),
    });

    let app = routes::build_router(state);
    let listener = tokio::net::TcpListener::bind(bind_addr)
        .await
        .with_context(|| format!("Failed to bind to {bind_addr}"))?;

    tracing::info!(
        version = env!("CARGO_PKG_VERSION"),
        addr = %bind_addr,
        "marquee listening"
    );

    axum::serve(
        listener,
        app.into_make_service_with_connect_info::<SocketAddr>(),
    )
    .with_graceful_shutdown(shutdown_signal())
    .await
    .context("HTTP server exited with error")?;

    tracing::info!("marquee shut down cleanly");
    Ok(())
}

async fn shutdown_signal() {
    let ctrl_c = async {
        let _ = tokio::signal::ctrl_c().await;
    };

    #[cfg(unix)]
    let terminate = async {
        if let Ok(mut sig) =
            tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())
        {
            sig.recv().await;
        }
    };

    #[cfg(not(unix))]
    let terminate = std::future::pending::<()>();

    tokio::select! {
        _ = ctrl_c => {}
        _ = terminate => {}
    }
}

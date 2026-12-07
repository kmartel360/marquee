use std::sync::Arc;

use axum::{
    Json, Router,
    http::StatusCode,
    middleware,
    routing::post,
};
use serde::Deserialize;

use crate::{
    auth::extractor::AuthUser,
    error::AppError,
    middleware::{proxy::RequestContext, rate_limit::auth_rate_limit_middleware},
    routes::AppState,
};

const MAX_MSG_LEN: usize = 1024;
const MAX_STACK_LEN: usize = 4096;
const MAX_FIELD_LEN: usize = 256;

#[derive(Debug, Deserialize)]
pub struct ClientLogEntry {
    #[serde(default = "default_level")]
    pub level: String,
    #[serde(default = "default_source")]
    pub source: String,
    pub message: String,
    pub route: Option<String>,
    pub stack: Option<String>,
    pub request_id: Option<String>,
    pub status: Option<u16>,
}

fn default_level() -> String {
    "error".to_string()
}

fn default_source() -> String {
    "ui".to_string()
}

pub fn router(state: Arc<AppState>) -> Router<Arc<AppState>> {
    Router::new()
        .route("/client", post(ingest_client_log))
        .route_layer(middleware::from_fn_with_state(
            state.client_log_rate_limiter.clone(),
            auth_rate_limit_middleware,
        ))
}

async fn ingest_client_log(
    auth: AuthUser,
    ctx: RequestContext,
    Json(entry): Json<ClientLogEntry>,
) -> Result<StatusCode, AppError> {
    let message = redact_secrets(&truncate(&entry.message, MAX_MSG_LEN));
    if message.trim().is_empty() {
        return Err(AppError::BadRequest("Log message cannot be empty".to_string()));
    }

    let source = truncate(&entry.source, MAX_FIELD_LEN);
    let route = entry
        .route
        .as_deref()
        .map(|s| redact_secrets(&truncate(s, MAX_FIELD_LEN)));
    let stack = entry
        .stack
        .as_deref()
        .map(|s| redact_secrets(&truncate(s, MAX_STACK_LEN)));
    let req_id = entry
        .request_id
        .as_deref()
        .map(|s| truncate(s, MAX_FIELD_LEN));
    let client_ip = ctx.client_ip.to_string();
    let user_agent = truncate(ctx.user_agent.as_deref().unwrap_or(""), MAX_FIELD_LEN);
    let user_id = auth.user.id.as_str();

    match entry.level.to_ascii_lowercase().as_str() {
        "warn" | "warning" => {
            tracing::warn!(
                target: "marquee::ui",
                user_id = %user_id,
                source = %source,
                route = route.as_deref().unwrap_or(""),
                correlated_request_id = req_id.as_deref().unwrap_or(""),
                http_status = entry.status,
                client_ip = %client_ip,
                user_agent = %user_agent,
                stack = stack.as_deref().unwrap_or(""),
                "{message}"
            );
        }
        "info" => {
            tracing::info!(
                target: "marquee::ui",
                user_id = %user_id,
                source = %source,
                route = route.as_deref().unwrap_or(""),
                correlated_request_id = req_id.as_deref().unwrap_or(""),
                http_status = entry.status,
                client_ip = %client_ip,
                "{message}"
            );
        }
        _ => {
            tracing::error!(
                target: "marquee::ui",
                user_id = %user_id,
                source = %source,
                route = route.as_deref().unwrap_or(""),
                correlated_request_id = req_id.as_deref().unwrap_or(""),
                http_status = entry.status,
                client_ip = %client_ip,
                user_agent = %user_agent,
                stack = stack.as_deref().unwrap_or(""),
                "{message}"
            );
        }
    }

    Ok(StatusCode::NO_CONTENT)
}

fn truncate(s: &str, max_bytes: usize) -> String {
    // Flatten CR/LF and strip control characters to prevent log forging in line-oriented logs.
    let sanitized: String = s
        .chars()
        .map(|c| match c {
            '\r' | '\n' => ' ',
            c if c.is_control() => ' ',
            other => other,
        })
        .collect();
    if sanitized.len() <= max_bytes {
        return sanitized;
    }
    let mut end = max_bytes;
    while !sanitized.is_char_boundary(end) {
        end -= 1;
    }
    format!("{}…", &sanitized[..end])
}

/// Redact common sensitive tokens (query parameters, Bearer tokens, API keys) from log strings.
pub(crate) fn redact_secrets(input: &str) -> String {
    use std::sync::OnceLock;
    use regex::Regex;

    static QUERY_SECRET_RE: OnceLock<Regex> = OnceLock::new();
    static BEARER_RE: OnceLock<Regex> = OnceLock::new();
    static HEADER_SECRET_RE: OnceLock<Regex> = OnceLock::new();

    let query_re = QUERY_SECRET_RE.get_or_init(|| {
        Regex::new(
            r"(?i)([?&](?:apikey|api_key|passkey|token|access_token|secret|password)=)([^&\s\x22\x27]+)",
        )
        .expect("valid query secret regex")
    });
    let bearer_re = BEARER_RE.get_or_init(|| {
        Regex::new(r"(?i)(Authorization\s*:\s*Bearer\s+)([^\s\x22\x27,]+)")
            .expect("valid bearer regex")
    });
    let header_re = HEADER_SECRET_RE.get_or_init(|| {
        Regex::new(r"(?i)(X-Api-Key\s*:\s*)([^\s\x22\x27,]+)")
            .expect("valid api-key header regex")
    });

    let s = query_re.replace_all(input, "${1}[REDACTED]");
    let s = bearer_re.replace_all(&s, "${1}[REDACTED]");
    header_re.replace_all(&s, "${1}[REDACTED]").into_owned()
}

use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};
use std::num::NonZeroU32;
use std::sync::Arc;

use axum::{
    extract::{Request, State},
    middleware::Next,
    response::{IntoResponse, Response},
};
use governor::{Quota, RateLimiter, clock::DefaultClock, state::keyed::DefaultKeyedStateStore};

use crate::{error::AppError, middleware::proxy::RequestContext};

pub type IpRateLimiter = RateLimiter<IpAddr, DefaultKeyedStateStore<IpAddr>, DefaultClock>;

/// Normalize IPv6 addresses to their `/64` network prefix so an attacker with a `/64` allocation
/// cannot rotate interface identifiers to bypass per-IP rate limiting.
fn normalize_rate_limit_ip(ip: IpAddr) -> IpAddr {
    match ip {
        IpAddr::V4(_) => ip,
        IpAddr::V6(v6) => {
            let segs = v6.segments();
            IpAddr::V6(Ipv6Addr::new(segs[0], segs[1], segs[2], segs[3], 0, 0, 0, 0))
        }
    }
}

pub fn new_auth_rate_limiter(per_minute: u32, burst: u32) -> Arc<IpRateLimiter> {
    let quota = Quota::per_minute(
        NonZeroU32::new(per_minute.max(1)).expect("non-zero rate limit"),
    )
    .allow_burst(NonZeroU32::new(burst.max(1)).expect("non-zero burst"));
    Arc::new(RateLimiter::keyed(quota))
}

/// Periodically evicts expired IP buckets so the keyed rate limiter cannot grow unbounded.
pub fn spawn_rate_limiter_cleanup(limiters: Vec<Arc<IpRateLimiter>>) {
    tokio::spawn(async move {
        let mut ticker = tokio::time::interval(std::time::Duration::from_secs(300));
        ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        loop {
            ticker.tick().await;
            for limiter in &limiters {
                limiter.retain_recent();
                limiter.shrink_to_fit();
            }
        }
    });
}

pub async fn auth_rate_limit_middleware(
    State(limiter): State<Arc<IpRateLimiter>>,
    req: Request,
    next: Next,
) -> Response {
    let ip = normalize_rate_limit_ip(
        req.extensions()
            .get::<RequestContext>()
            .map(|ctx| ctx.client_ip)
            .unwrap_or(IpAddr::V4(Ipv4Addr::LOCALHOST)),
    );

    if limiter.check_key(&ip).is_err() {
        tracing::warn!(client_ip = %ip, "auth rate limit exceeded");
        return AppError::TooManyRequests(
            "Too many authentication attempts. Please try again shortly.".to_string(),
        )
        .into_response();
    }

    next.run(req).await
}

// TAG: surface=blockchain owner=blockchain-team rule=BC-001
//! Testnet Agent Bridge
//!
//! Translates simulation agent actions into Substrate extrinsics
//! for the `FreshCredit` testnet.

#![forbid(unsafe_code)]

mod bridge;
mod cors;
mod handlers;
mod metrics;
mod types;

use axum::{
    extract::Request,
    http::{header, HeaderMap, HeaderValue, StatusCode},
    middleware::{self, Next},
    response::Response,
    routing::{get, post},
    Router,
};
use sha2::{Digest, Sha256};
use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::RwLock;
use tracing::info;

use crate::bridge::AgentBridge;
use crate::cors::cors_layer;
use crate::handlers::{
    anchor_handler, collect_metrics_handler, compare_agents_handler, get_analysis_handler,
    health_handler, verify_handler,
};

/// Constant-time API key check for privileged bridge routes (`/anchor`, `/metrics/*`).
/// Fails closed in production (`ENVIRONMENT=production`) if `BRIDGE_API_KEY` is unset;
/// when `BRIDGE_API_KEY` is configured in any environment, requires matching `x-api-key`
/// or `Authorization: Bearer <key>`.
fn verify_bridge_api_key(headers: &HeaderMap, expected_key: Option<&str>, is_prod: bool) -> bool {
    let Some(expected) = expected_key.filter(|k| !k.is_empty()) else {
        return !is_prod;
    };
    let provided = headers
        .get("x-api-key")
        .and_then(|v| v.to_str().ok())
        .or_else(|| {
            headers
                .get(axum::http::header::AUTHORIZATION)
                .and_then(|v| v.to_str().ok())
                .and_then(|s| {
                    let t = s.trim_start();
                    if t.get(..6)?.eq_ignore_ascii_case("bearer") && t[6..].starts_with(' ') {
                        let tok = t[6..].trim();
                        (!tok.is_empty()).then_some(tok)
                    } else {
                        None
                    }
                })
        });
    let Some(token) = provided else {
        return false;
    };
    let a = Sha256::digest(token.as_bytes());
    let b = Sha256::digest(expected.as_bytes());
    let mut diff = 0u8;
    for (x, y) in a.iter().zip(b.iter()) {
        diff |= x ^ y;
    }
    diff == 0
}

fn is_truthy_flag(val: &str) -> bool {
    matches!(
        val.trim().to_ascii_lowercase().as_str(),
        "1" | "true" | "yes" | "on"
    )
}

fn is_hosted_runtime() -> bool {
    let env_val = std::env::var("ENVIRONMENT")
        .or_else(|_| std::env::var("HOSTED_ENV"))
        .unwrap_or_default()
        .trim()
        .to_ascii_lowercase();
    matches!(env_val.as_str(), "production" | "prod" | "staging")
        || std::env::var("PRODUCTION").is_ok_and(|v| is_truthy_flag(&v))
        || std::env::var("K_SERVICE").is_ok_and(|v| !v.trim().is_empty())
        || std::env::var("CLOUD_RUN_JOB").is_ok_and(|v| !v.trim().is_empty())
        || std::env::var("KUBERNETES_SERVICE_HOST").is_ok_and(|v| !v.trim().is_empty())
}

async fn require_bridge_auth(req: Request, next: Next) -> Result<Response, StatusCode> {
    let expected = std::env::var("BRIDGE_API_KEY").ok();
    let hosted = is_hosted_runtime();
    if verify_bridge_api_key(req.headers(), expected.as_deref(), hosted) {
        Ok(next.run(req).await)
    } else if hosted && expected.as_deref().is_none_or(str::is_empty) {
        Err(StatusCode::SERVICE_UNAVAILABLE)
    } else {
        Err(StatusCode::UNAUTHORIZED)
    }
}

/// Get service seed from environment
/// SECURITY: Returns error in hosted/production/staging runtimes if not set (CRITICAL-001)
fn get_service_seed() -> anyhow::Result<String> {
    if let Ok(seed) = std::env::var("SERVICE_ACCOUNT_SEED") {
        Ok(seed)
    } else {
        // Check if we're in a hosted runtime (production, staging, Cloud Run, Kubernetes)
        // TAG: surface=blockchain owner=blockchain-team rule=BC-001
        if is_hosted_runtime() {
            return Err(anyhow::anyhow!(
                "SERVICE_ACCOUNT_SEED must be set in hosted/production environment"
            ));
        }

        // Development fallback with warning
        tracing::warn!("SECURITY: Using default //Alice seed - NEVER use in production!");
        tracing::warn!("Set SERVICE_ACCOUNT_SEED environment variable");
        Ok("//Alice".to_string())
    }
}

const MAX_BRIDGE_BODY_BYTES: usize = 1024 * 1024;
const BRIDGE_REQUEST_TIMEOUT_SECS: u64 = 30;

async fn security_and_timeout_middleware(req: Request, next: Next) -> Result<Response, StatusCode> {
    let Ok(mut resp) = tokio::time::timeout(
        Duration::from_secs(BRIDGE_REQUEST_TIMEOUT_SECS),
        next.run(req),
    )
    .await
    else {
        return Err(StatusCode::REQUEST_TIMEOUT);
    };
    let headers = resp.headers_mut();
    headers.insert(
        header::X_CONTENT_TYPE_OPTIONS,
        HeaderValue::from_static("nosniff"),
    );
    headers.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    headers.insert(header::X_FRAME_OPTIONS, HeaderValue::from_static("DENY"));
    Ok(resp)
}

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    // Initialize tracing
    tracing_subscriber::fmt::init();

    // Get configuration from environment
    let testnet_ws_url =
        std::env::var("TESTNET_WS_URL").unwrap_or_else(|_| "ws://localhost:9944".to_string());
    let service_seed = get_service_seed()?;
    let bind_addr = std::env::var("BIND_ADDR").unwrap_or_else(|_| "0.0.0.0:8080".to_string());

    info!("Starting Testnet Agent Bridge");
    info!("Connecting to testnet at {}", testnet_ws_url);

    // Create bridge
    let bridge = Arc::new(RwLock::new(AgentBridge::new(testnet_ws_url, service_seed)));

    // Build router: /health is public; /anchor, /verify, /metrics/* enforce BRIDGE_API_KEY auth
    let protected = Router::new()
        // TAG: surface=blockchain owner=blockchain-team rule=BC-001
        .route("/anchor", post(anchor_handler))
        .route("/verify/:hash", get(verify_handler))
        .route("/metrics/collect", post(collect_metrics_handler))
        .route("/metrics/compare", post(compare_agents_handler))
        .route("/metrics/analysis", get(get_analysis_handler))
        .route_layer(middleware::from_fn(require_bridge_auth));

    let app = Router::new()
        .route("/health", get(health_handler))
        .merge(protected)
        .layer(middleware::from_fn(security_and_timeout_middleware))
        .layer(cors_layer())
        .layer(tower_http::limit::RequestBodyLimitLayer::new(
            MAX_BRIDGE_BODY_BYTES,
        ))
        .layer(axum::extract::DefaultBodyLimit::max(MAX_BRIDGE_BODY_BYTES))
        .layer(tower_http::trace::TraceLayer::new_for_http())
        .with_state(bridge);

    // Start server
    let addr: SocketAddr = bind_addr.parse()?;
    info!("Agent bridge listening on {}", addr);

    let listener = tokio::net::TcpListener::bind(addr).await?;
    axum::serve(listener, app).await?;

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    // Environment variables are process-global; serialize env-mutating tests.
    static ENV_LOCK: Mutex<()> = Mutex::new(());

    #[test]
    fn test_get_service_seed_with_env() {
        let _guard = ENV_LOCK.lock().unwrap();
        // Save current state
        let previous = std::env::var("SERVICE_ACCOUNT_SEED").ok();
        std::env::set_var("SERVICE_ACCOUNT_SEED", "//Bob");
        // Remove ENVIRONMENT if set to avoid production branch
        let prev_env = std::env::var("ENVIRONMENT").ok();
        std::env::remove_var("ENVIRONMENT");

        let seed = get_service_seed().unwrap();
        assert_eq!(seed, "//Bob");
        // TAG: surface=blockchain owner=blockchain-team rule=BC-001

        // Restore
        match previous {
            Some(v) => std::env::set_var("SERVICE_ACCOUNT_SEED", v),
            None => std::env::remove_var("SERVICE_ACCOUNT_SEED"),
        }
        match prev_env {
            Some(v) => std::env::set_var("ENVIRONMENT", v),
            None => std::env::remove_var("ENVIRONMENT"),
        }
    }

    #[test]
    fn test_get_service_seed_fallback() {
        let _guard = ENV_LOCK.lock().unwrap();
        // Save current state
        let previous = std::env::var("SERVICE_ACCOUNT_SEED").ok();
        let prev_env = std::env::var("ENVIRONMENT").ok();

        std::env::remove_var("SERVICE_ACCOUNT_SEED");
        std::env::remove_var("ENVIRONMENT");

        let seed = get_service_seed().unwrap();
        assert_eq!(seed, "//Alice");

        // Restore
        match previous {
            Some(v) => std::env::set_var("SERVICE_ACCOUNT_SEED", v),
            None => std::env::remove_var("SERVICE_ACCOUNT_SEED"),
        }
        match prev_env {
            Some(v) => std::env::set_var("ENVIRONMENT", v),
            None => std::env::remove_var("ENVIRONMENT"),
        }
    }

    #[test]
    fn test_bridge_auth_fail_closed_in_prod_and_when_key_set() {
        let empty = HeaderMap::new();
        assert!(!verify_bridge_api_key(&empty, None, true));
        assert!(verify_bridge_api_key(&empty, None, false));
        assert!(!verify_bridge_api_key(&empty, Some("secret-123"), false));

        let mut bad = HeaderMap::new();
        bad.insert("x-api-key", "wrong".parse().unwrap());
        assert!(!verify_bridge_api_key(&bad, Some("secret-123"), true));

        let mut good = HeaderMap::new();
        good.insert("x-api-key", "secret-123".parse().unwrap());
        assert!(verify_bridge_api_key(&good, Some("secret-123"), true));
    }
    // TAG: surface=blockchain owner=blockchain-team rule=BC-001
}

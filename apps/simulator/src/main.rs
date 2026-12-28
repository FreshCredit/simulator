// TAG: surface=simulation owner=research-team rule=SIM-001
//! Agent Society Simulator - Standalone Service
//!
//! SIM-001: This service has ZERO dependencies on sim-core or product crates.
//! SIM-002: UI reads artifacts only - no simulation engine logic.
//!
//! Architecture:
//! - Standalone Axum server (like apps/blockchain)
//! - Serves static files (HTML, CSS, JS)
//! - Fetches artifacts from sim-service API or GCS
//! - PUBLIC ACCESS: No authentication required (research/academic tool)
//! - Deployed to separate Cloud Run service
//!
//! Note: Resource limits for job submission are enforced by sim-service backend,
//! not by this public UI service.

#![forbid(unsafe_code)]

use axum::{
    extract::DefaultBodyLimit,
    http::{header::HeaderName, HeaderValue},
    routing::{get, post},
    Router,
};
use clap::Parser;
use std::sync::Arc;
use tokio::net::TcpListener;
use tower_http::compression::predicate::Predicate;
use tower_http::cors::CorsLayer;
use tower_http::services::ServeDir;
use tower_http::set_header::SetResponseHeaderLayer;
use tracing::info;

mod handlers;
mod types;

use types::{AppState, Args};
// TAG: surface=simulation owner=research-team rule=SIM-001

/// Returns true when running in a hosted/production environment.
fn is_hosted_env() -> bool {
    let env_prod = std::env::var("ENVIRONMENT")
        .or_else(|_| std::env::var("APP_ENV"))
        .or_else(|_| std::env::var("RUST_ENV"))
        .is_ok_and(|v| {
            matches!(
                v.trim().to_ascii_lowercase().as_str(),
                "production" | "prod" | "staging"
            )
        });
    let prod_flag =
        std::env::var("PRODUCTION").is_ok_and(|v| matches!(v.trim(), "1" | "true" | "TRUE"));
    let cloud_managed = std::env::var("FLY_APP_NAME").is_ok_and(|v| !v.trim().is_empty())
        || std::env::var("K_SERVICE").is_ok_and(|v| !v.trim().is_empty())
        || std::env::var("RAILWAY_ENVIRONMENT").is_ok_and(|v| !v.trim().is_empty());
    env_prod || prod_flag || cloud_managed
}

/// CORS layer configuration - environment-aware
/// P1-SECURITY: Restricted origins to prevent CSRF attacks
fn cors_layer(is_hosted: bool) -> CorsLayer {
    use tower_http::cors::AllowOrigin;
    use tower_http::cors::AllowPrivateNetwork;

    let allowed_origins = if is_hosted {
        AllowOrigin::list([
            HeaderValue::from_static("https://freshcredit.com"),
            HeaderValue::from_static("https://app.freshcredit.com"),
            HeaderValue::from_static("https://testnet.freshcredit.com"),
        ])
    } else {
        // Development: restrict to known local origins
        AllowOrigin::list([
            HeaderValue::from_static("http://localhost:3000"),
            HeaderValue::from_static("http://localhost:3001"),
            HeaderValue::from_static("http://localhost:5173"),
            HeaderValue::from_static("http://127.0.0.1:3000"),
            HeaderValue::from_static("http://127.0.0.1:3001"),
            HeaderValue::from_static("http://127.0.0.1:5173"),
        ])
    };

    let base = CorsLayer::new()
        // TAG: surface=simulation owner=research-team rule=SIM-001
        .allow_origin(allowed_origins)
        .allow_methods([
            http::Method::GET,
            http::Method::POST,
            http::Method::PUT,
            http::Method::DELETE,
        ])
        .allow_headers([
            http::header::CONTENT_TYPE,
            http::header::AUTHORIZATION,
            http::header::ACCEPT,
        ]);

    if is_hosted {
        base
    } else {
        base.allow_private_network(AllowPrivateNetwork::yes())
    }
}

// ============================================================================
// Router Setup
// ============================================================================

const SIMULATOR_LLMS_TXT: &str = "\
# FreshCredit Simulator

> Interactive multi-agent credit network, CLICS-4, and neural-biomechanical simulation surface.

## Endpoints
- [Simulator UI](https://simulator.freshcredit.com/): Interactive 3D and time-series simulation workbench
- [Health](https://simulator.freshcredit.com/health): Simulator service health probe
";

async fn llms_txt() -> impl axum::response::IntoResponse {
    (
        [(http::header::CONTENT_TYPE, "text/plain; charset=utf-8")],
        SIMULATOR_LLMS_TXT,
    )
}

fn create_router(state: Arc<AppState>) -> Router {
    let is_hosted = is_hosted_env();
    // CORS layer for API endpoints
    let cors = cors_layer(is_hosted);

    let router = Router::new()
        // ARCH-001: Enforce body size limit globally
        .layer(DefaultBodyLimit::max(types::MAX_BODY_SIZE))
        // Main page
        .route("/", get(handlers::index))
        .route("/llms.txt", get(llms_txt))
        // Health check
        .route("/health", get(handlers::health))
        // API proxy routes (forward to sim-service)
        // TAG: surface=simulation owner=research-team rule=SIM-001
        // Live simulation stream and lifecycle control routes (CRITICAL)
        .route("/api/live", get(handlers::live_stream))
        .route("/api/live/restart", post(handlers::restart_simulation))
        .route("/api/live/intervention", post(handlers::live_intervention))
        .route("/api/live/pause", post(handlers::pause_simulation))
        .route("/api/live/resume", post(handlers::resume_simulation))
        .route("/api/live/stop", post(handlers::stop_simulation))
        .route("/api/live/status", get(handlers::get_simulation_status))
        .route("/api/live/speed", post(handlers::set_speed))
        .route("/api/live/speed", get(handlers::get_speed))
        .route(
            "/api/live/state/export",
            get(handlers::export_simulation_state),
        )
        .route(
            "/api/live/state/import",
            post(handlers::import_simulation_state),
        )
        .route("/api/live/report", get(handlers::get_simulation_report))
        .route("/api/ai/stream", get(handlers::ai_stream))
        .route("/api/ai/chat", post(handlers::ai_chat))
        // Artifact routes
        .route("/api/runs", get(handlers::list_runs))
        .route("/api/runs/:run_id/manifest", get(handlers::get_manifest))
        .route("/api/runs/:run_id/metrics", get(handlers::get_run_metrics))
        .route(
            "/api/runs/:run_id/replay/:tick",
            get(handlers::get_replay_frame),
        )
        .route(
            "/api/runs/:run_id/figures/:file",
            get(handlers::get_run_figure),
        )
        .route("/api/health/dashboard", get(handlers::get_health_dashboard))
        // Neural data routes
        .route(
            "/api/neural/agent/:agent_id",
            get(handlers::get_neural_agent),
        )
        .route(
            "/api/neural/population",
            get(handlers::get_neural_population),
        )
        // PDE4B configuration routes
        .route(
            "/api/config/pde4b",
            get(handlers::get_pde4b_config).post(handlers::update_pde4b_config),
        )
        .route("/api/stats/lambda", get(handlers::get_lambda_stats))
        // Battery evaluator routes (live sim-core mechanistic & protocol models)
        .route("/api/batteries", get(handlers::list_batteries))
        .route(
            "/api/batteries/:id/evaluate",
            post(handlers::evaluate_battery),
        )
        // Experiment routes
        .route("/api/experiments", get(handlers::list_experiments))
        .route("/api/experiments/:exp_id", get(handlers::get_experiment))
        .route(
            "/api/experiments/:exp_id/schema",
            get(handlers::get_experiment_schema),
        )
        .route(
            "/api/experiments/:exp_id/runs",
            post(handlers::launch_experiment),
        )
        .route(
            "/api/experiment-runs/:run_id",
            get(handlers::get_experiment_run_status),
        )
        .route(
            "/api/experiment-runs/:run_id/stream",
            get(handlers::stream_experiment_progress),
        )
        // Validation routes
        .route("/api/validate", post(handlers::run_validation))
        // Public simulation leaderboard proxy
        .route("/api/leaderboard", get(handlers::get_leaderboard));

    let static_dir = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("static");
    let static_service = if static_dir.is_dir() {
        ServeDir::new(static_dir)
    } else {
        ServeDir::new("static")
    };
    let static_router = Router::new().nest_service("/", static_service).layer(
        axum::middleware::from_fn(
            |req: axum::http::Request<axum::body::Body>, next: axum::middleware::Next| async move {
                let mut res = next.run(req).await;
                if res.status().is_success() {
                    res.headers_mut().insert(
                        axum::http::header::CACHE_CONTROL,
                        HeaderValue::from_static("public, max-age=2592000, immutable"),
                    );
                }
                res
            },
        ),
    );

    router
        // Static files (CSS, JS) with >= 30-day success-only Cache-Control
        .nest("/static", static_router)
        .layer(
            tower_http::compression::CompressionLayer::new()
                .quality(tower_http::compression::CompressionLevel::Fastest)
                .compress_when(
                    tower_http::compression::predicate::DefaultPredicate::new()
                        .and(tower_http::compression::predicate::SizeAbove::new(256))
                        .and(
                            tower_http::compression::predicate::NotForContentType::const_new(
                                "video/",
                            ),
                        )
                        .and(
                            tower_http::compression::predicate::NotForContentType::const_new(
                                "application/wasm",
                            ),
                        ),
                ),
        )
        .layer(cors)
        // P1-SECURITY: Allow this service to be embedded as a credentialless
        // cross-origin iframe from the staging/production web app.
        .layer(SetResponseHeaderLayer::overriding(
            HeaderName::from_static("cross-origin-resource-policy"),
            HeaderValue::from_static("cross-origin"),
        ))
        .layer(SetResponseHeaderLayer::if_not_present(
            HeaderName::from_static("x-content-type-options"),
            HeaderValue::from_static("nosniff"),
        ))
        .layer(SetResponseHeaderLayer::if_not_present(
            HeaderName::from_static("x-xss-protection"),
            HeaderValue::from_static("0"),
        ))
        .layer(SetResponseHeaderLayer::if_not_present(
            HeaderName::from_static("referrer-policy"),
            HeaderValue::from_static("strict-origin-when-cross-origin"),
        ))
        .layer(SetResponseHeaderLayer::if_not_present(
            HeaderName::from_static("content-security-policy"),
            HeaderValue::from_static(if is_hosted {
                "default-src 'self'; \
                 script-src 'self' 'wasm-unsafe-eval'; \
                 style-src 'self' 'unsafe-inline' https://fonts.googleapis.com; \
                 font-src 'self' https://fonts.gstatic.com; \
                 img-src 'self' data: https: blob:; \
                 connect-src 'self' https: wss:; \
                 frame-ancestors 'self' https://freshcredit.com https://app.freshcredit.com https://app-staging.freshcredit.com;"
            } else {
                "default-src 'self'; \
                 script-src 'self' 'wasm-unsafe-eval'; \
                 style-src 'self' 'unsafe-inline' https://fonts.googleapis.com; \
                 font-src 'self' https://fonts.gstatic.com; \
                 img-src 'self' data: https: blob:; \
                 connect-src 'self' http://localhost:* http://127.0.0.1:* ws://localhost:* ws://127.0.0.1:* https: wss:; \
                 frame-ancestors 'self' https://freshcredit.com https://app.freshcredit.com https://app-staging.freshcredit.com http://localhost:*;"
            }),
        ))
        .with_state(state)
}

// ============================================================================
// Main Entry Point
// TAG: surface=simulation owner=research-team rule=SIM-001
// ============================================================================

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let args = Args::parse();

    // Initialize logging
    let log_level = if args.verbose { "debug" } else { "info" };
    tracing_subscriber::fmt()
        .with_env_filter(format!("simulator={log_level},tower_http=info"))
        .init();

    info!("Starting Agent Society Simulator");
    info!("Port: {}", args.port);
    info!("sim-service URL: {}", args.sim_service_url);

    // Create resilient HTTP client with bounded connect and request timeouts
    let http_client = reqwest::Client::builder()
        .connect_timeout(std::time::Duration::from_secs(10))
        .timeout(std::time::Duration::from_secs(30))
        .build()?;

    // Create application state
    let sim_service_api_key = std::env::var("SIM_SERVICE_API_KEY")
        .ok()
        .filter(|s| !s.is_empty());
    let state = Arc::new(AppState {
        sim_service_url: args.sim_service_url,
        sim_service_api_key,
        http_client,
    });

    // Create router with bounded 60s server-side request timeout
    let app = create_router(state).layer(tower_http::timeout::TimeoutLayer::new(
        std::time::Duration::from_secs(60),
    ));

    // Start server
    let addr = format!("0.0.0.0:{}", args.port);
    let listener = TcpListener::bind(&addr).await?;
    info!("Listening on http://{}", addr);

    axum::serve(listener, app).await?;
    // TAG: surface=simulation owner=research-team rule=SIM-001

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{Arc, Mutex, MutexGuard};

    /// Serializes tests that mutate the process-wide `PRODUCTION` env var
    /// (cargo test runs tests on multiple threads by default).
    static ENV_LOCK: Mutex<()> = Mutex::new(());

    fn env_lock() -> MutexGuard<'static, ()> {
        ENV_LOCK
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    #[test]
    fn test_cors_layer_development() {
        let _guard = env_lock();
        std::env::remove_var("PRODUCTION");
        std::env::remove_var("ENVIRONMENT");
        let _layer = cors_layer(false);
    }

    #[test]
    fn test_cors_layer_production() {
        let _guard = env_lock();
        std::env::set_var("PRODUCTION", "1");
        assert!(is_hosted_env());
        let _layer = cors_layer(true);
        std::env::remove_var("PRODUCTION");
    }

    #[tokio::test]
    async fn test_hosted_router_omits_pna_and_tightens_csp_and_xss_zero() {
        let state = Arc::new(AppState {
            sim_service_url: "http://127.0.0.1:8082".to_string(),
            sim_service_api_key: None,
            http_client: reqwest::Client::builder()
                .timeout(std::time::Duration::from_secs(10))
                .build()
                .unwrap(),
        });
        let router = {
            let _guard = env_lock();
            std::env::set_var("ENVIRONMENT", "production");
            let r = create_router(state);
            std::env::remove_var("ENVIRONMENT");
            r
        };
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });

        let client = reqwest::Client::builder()
            .timeout(std::time::Duration::from_secs(10))
            .build()
            .unwrap();
        let resp = client
            .request(
                reqwest::Method::OPTIONS,
                format!("http://{addr}/api/experiments"),
            )
            .header("Origin", "https://app.freshcredit.com")
            .header("Access-Control-Request-Method", "GET")
            .header("Access-Control-Request-Private-Network", "true")
            .send()
            .await
            .unwrap();
        assert!(
            resp.headers()
                .get("access-control-allow-private-network")
                .is_none(),
            "Hosted simulator must never emit Access-Control-Allow-Private-Network"
        );
        let llms = client
            .get(format!("http://{addr}/llms.txt"))
            .send()
            .await
            .unwrap();
        assert_eq!(llms.headers().get("x-xss-protection").unwrap(), "0");
        let csp = llms
            .headers()
            .get("content-security-policy")
            .unwrap()
            .to_str()
            .unwrap();
        assert!(csp.contains("connect-src 'self' https: wss:;"));
        assert!(!csp.contains("http://localhost"));
    }

    #[test]
    fn test_create_router() {
        let state = Arc::new(AppState {
            sim_service_url: "http://localhost:8082".to_string(),
            sim_service_api_key: None,
            http_client: reqwest::Client::builder()
                .timeout(std::time::Duration::from_secs(10))
                .build()
                .unwrap(),
        });
        let router = create_router(state);
        let _ = router;
    }
    // TAG: surface=simulation owner=research-team rule=SIM-001
}

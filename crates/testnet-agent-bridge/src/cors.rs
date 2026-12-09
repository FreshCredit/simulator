// TAG: surface=blockchain owner=blockchain-team rule=BC-001
// POT-005: CORS layer builder helper
use tower_http::cors::{AllowOrigin, CorsLayer};

/// CORS layer configuration - environment-aware
/// P1-SECURITY: Restricted origins to prevent CSRF attacks
pub fn cors_layer() -> CorsLayer {
    // Allow specific origins via ALLOWED_ORIGINS or safe localhost defaults
    // P1-SECURITY: Never use AllowOrigin::any() - even in development
    let configured: Vec<axum::http::HeaderValue> = std::env::var("ALLOWED_ORIGINS")
        .map(|s| {
            s.split(',')
                .map(str::trim)
                .filter(|o| !o.is_empty() && *o != "*")
                .filter_map(|o| o.parse().ok())
                .collect()
        })
        .unwrap_or_default();

    let allowed_origins = if configured.is_empty() {
        let defaults: Vec<_> = [
            "http://localhost:3000",
            "http://localhost:3001",
            "http://localhost:5173",
            "http://127.0.0.1:3000",
            "http://127.0.0.1:3001",
            "http://127.0.0.1:5173",
        ]
        .iter()
        .filter_map(|o| o.parse().ok())
        .collect();
        AllowOrigin::list(defaults)
    } else {
        AllowOrigin::list(configured)
    };

    CorsLayer::new()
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
            http::HeaderName::from_static("x-api-key"),
        ])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_cors_layer_does_not_panic() {
        let layer = cors_layer();
        // Verify it returns a CorsLayer (type check at compile time)
        let _ = layer;
    }
    // TAG: surface=blockchain owner=blockchain-team rule=BC-001
}

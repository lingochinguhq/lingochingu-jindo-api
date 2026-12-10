use std::time::Duration;

use axum::Router;
use axum::extract::{Request, State};
use axum::http::{HeaderValue, Method, StatusCode, header};
use axum::middleware::{self, Next};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use tower_http::compression::CompressionLayer;
use tower_http::cors::{Any, CorsLayer};
use tower_http::limit::RequestBodyLimitLayer;
use tower_http::timeout::TimeoutLayer;
use tower_http::trace::TraceLayer;
use uuid::Uuid;

use crate::AppState;
use crate::api::handlers::{create_translation, health_check, openapi_json};
use crate::error::ApiError;

const MAX_REQUEST_BODY_BYTES: usize = 1024 * 1024; // 1 MiB

/// Builds the full Jindo HTTP router with tracing, timeout, CORS, gzip compression,
/// 1 MiB body limit, and B2B Bearer auth on `/v1/*` routes (leaving `/health` and `/openapi.json` public).
pub fn create_router(state: AppState) -> Router {
    let timeout = Duration::from_secs(state.config.request_timeout_secs.max(1));
    let cors = build_cors_layer(&state.config.cors_allowed_origins);

    let v1_routes = Router::new()
        .route("/translations", post(create_translation))
        .route_layer(middleware::from_fn_with_state(
            state.clone(),
            bearer_auth_middleware,
        ));

    Router::new()
        .route("/health", get(health_check))
        .route("/openapi.json", get(openapi_json))
        .nest("/v1", v1_routes)
        .with_state(state)
        .layer(CompressionLayer::new())
        .layer(cors)
        .layer(TimeoutLayer::with_status_code(
            StatusCode::GATEWAY_TIMEOUT,
            timeout,
        ))
        .layer(RequestBodyLimitLayer::new(MAX_REQUEST_BODY_BYTES))
        .layer(TraceLayer::new_for_http())
}

/// Validates `Authorization: Bearer <token>` against `config.api_keys` when non-empty.
/// Returns `401 Unauthorized` with Jindo's [`ApiErrorResponse`] (`code: "UNAUTHORIZED"`) on failure.
async fn bearer_auth_middleware(
    State(state): State<AppState>,
    req: Request,
    next: Next,
) -> Response {
    if state.config.api_keys.is_empty() {
        return next.run(req).await;
    }

    let provided_token = req
        .headers()
        .get(header::AUTHORIZATION)
        .and_then(|val| val.to_str().ok())
        .and_then(|raw| raw.strip_prefix("Bearer "))
        .map(str::trim)
        .filter(|tok| !tok.is_empty());

    let is_authorized = match provided_token {
        Some(token) => state
            .config
            .api_keys
            .iter()
            .any(|expected| constant_time_eq(token.as_bytes(), expected.as_bytes())),
        None => false,
    };

    if !is_authorized {
        return ApiError::Unauthorized {
            request_id: Uuid::new_v4().to_string(),
            message: "Missing or invalid Bearer API key.".to_string(),
        }
        .into_response();
    }

    next.run(req).await
}

/// Constant-time byte slice equality to prevent timing side-channel leaks on API keys.
fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let mut diff = 0u8;
    for (&x, &y) in a.iter().zip(b.iter()) {
        diff |= x ^ y;
    }
    diff == 0
}

fn build_cors_layer(origins_cfg: &str) -> CorsLayer {
    let trimmed = origins_cfg.trim();
    let base = CorsLayer::new()
        .allow_methods([Method::GET, Method::POST, Method::OPTIONS])
        .allow_headers([header::CONTENT_TYPE, header::AUTHORIZATION, header::ACCEPT]);

    if trimmed == "*" || trimmed.is_empty() {
        base.allow_origin(Any)
    } else {
        let origins: Vec<HeaderValue> = trimmed
            .split(',')
            .filter_map(|origin| HeaderValue::from_str(origin.trim()).ok())
            .collect();
        if origins.is_empty() {
            base.allow_origin(Any)
        } else {
            base.allow_origin(origins)
        }
    }
}

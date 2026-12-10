use axum::Json;
use axum::extract::rejection::JsonRejection;
use axum::extract::{FromRequest, Request, State};
use uuid::Uuid;

use crate::AppState;
use crate::domain::languages::{supported_bidirectional_pairs, supported_language_codes};
use crate::domain::models::{
    HealthResponse, ProviderStatus, TranslationRequest, TranslationSuccessResponse,
};
use crate::error::ApiError;

/// Custom JSON extractor that maps Axum's [`JsonRejection`] onto Jindo's structured
/// [`ApiErrorResponse`] envelope instead of returning plain-text rejections.
pub struct ApiJson<T>(pub T);

impl<S, T> FromRequest<S> for ApiJson<T>
where
    axum::Json<T>: FromRequest<S, Rejection = JsonRejection>,
    S: Send + Sync,
{
    type Rejection = ApiError;

    async fn from_request(req: Request, state: &S) -> Result<Self, Self::Rejection> {
        match axum::Json::<T>::from_request(req, state).await {
            Ok(Json(value)) => Ok(Self(value)),
            Err(rejection) => Err(ApiError::InvalidRequest {
                request_id: Uuid::new_v4().to_string(),
                message: format!("Invalid JSON request payload: {}", rejection.body_text()),
            }),
        }
    }
}

/// Service health & beta language matrix status.
#[utoipa::path(
    get,
    path = "/health",
    tag = "System",
    responses(
        (status = 200, description = "Service health and beta language pair matrix", body = HealthResponse)
    )
)]
pub async fn health_check(State(state): State<AppState>) -> Json<HealthResponse> {
    let pairs = supported_bidirectional_pairs();
    let pair_count = pairs.len();

    Json(HealthResponse {
        status: "ok".to_string(),
        service: "jindo".to_string(),
        version: env!("CARGO_PKG_VERSION").to_string(),
        beta_languages: supported_language_codes(),
        supported_bidirectional_pairs: pairs,
        supported_pair_count: pair_count,
        providers: ProviderStatus {
            llm_provider: state.pipeline.llm_provider_name().to_string(),
            llm_model: state.pipeline.llm_model_name().to_string(),
            search_naver: state.pipeline.naver_status().to_string(),
            cache_backend: state.pipeline.cache_backend_name().to_string(),
            database_backend: state.pipeline.database_backend_name().to_string(),
        },
    })
}

/// Core creator-aware, multimodal social media translation endpoint.
#[utoipa::path(
    post,
    path = "/v1/translations",
    tag = "Translations",
    request_body = TranslationRequest,
    responses(
        (status = 200, description = "Translation completed", body = TranslationSuccessResponse),
        (status = 400, description = "Validation error or unsupported beta language pair", body = crate::domain::models::ApiErrorResponse),
        (status = 401, description = "Missing or invalid Bearer API key", body = crate::domain::models::ApiErrorResponse),
        (status = 413, description = "Payload too large", body = crate::domain::models::ApiErrorResponse),
        (status = 502, description = "Upstream translation synthesizer error", body = crate::domain::models::ApiErrorResponse),
    )
)]
pub async fn create_translation(
    State(state): State<AppState>,
    ApiJson(payload): ApiJson<TranslationRequest>,
) -> Result<Json<TranslationSuccessResponse>, ApiError> {
    let response = state.pipeline.translate(payload).await?;
    Ok(Json(response))
}

/// Serves the generated OpenAPI 3.1 specification as JSON.
pub async fn openapi_json() -> Json<utoipa::openapi::OpenApi> {
    use utoipa::OpenApi;
    Json(crate::api::docs::ApiDoc::openapi())
}

use utoipa::OpenApi;

use crate::api::handlers;
use crate::domain::models::{
    ApiErrorDetail, ApiErrorResponse, CreatorContext, DecodedSlang, HealthResponse,
    LanguagePairInfo, MediaItem, ProviderStatus, ResponseMeta, Surface, ThreadContext,
    TranslationContent, TranslationData, TranslationIntelligence, TranslationOptions,
    TranslationRequest, TranslationSuccessResponse,
};

#[derive(OpenApi)]
#[openapi(
    info(
        title = "Jindo Social Media Translation API",
        version = "0.1.0",
        description = "High-throughput, multimodal, creator-aware social media translation API supporting 7 English-pivoted bidirectional beta language pairs."
    ),
    paths(
        handlers::health_check,
        handlers::create_translation
    ),
    components(
        schemas(
            Surface,
            MediaItem,
            TranslationContent,
            CreatorContext,
            ThreadContext,
            TranslationOptions,
            TranslationRequest,
            DecodedSlang,
            TranslationIntelligence,
            TranslationData,
            ResponseMeta,
            TranslationSuccessResponse,
            ApiErrorDetail,
            ApiErrorResponse,
            LanguagePairInfo,
            ProviderStatus,
            HealthResponse
        )
    ),
    tags(
        (name = "System", description = "Health and capability discovery"),
        (name = "Translations", description = "Creator-aware multimodal social translation pipeline")
    )
)]
pub struct ApiDoc;

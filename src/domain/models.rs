use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

fn default_source_lang() -> String {
    "auto".to_string()
}

fn default_true() -> bool {
    true
}

fn default_fallback_mode() -> String {
    "literal".to_string()
}

/// Social media surface where the source content appears.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum Surface {
    PostCaption,
    Comment,
    Dm,
    Bio,
}

impl Surface {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::PostCaption => "post_caption",
            Self::Comment => "comment",
            Self::Dm => "dm",
            Self::Bio => "bio",
        }
    }
}

/// Attached media item providing multimodal visual/audio context.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub struct MediaItem {
    /// Media type such as `"image"` or `"video"`.
    #[serde(rename = "type")]
    pub media_type: String,
    pub url: String,
    #[serde(default)]
    pub thumbnail_url: Option<String>,
    #[serde(default)]
    pub audio_transcript: Option<String>,
}

/// Core text and optional multimodal content to translate.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub struct TranslationContent {
    pub text: String,
    #[serde(default)]
    pub media: Option<Vec<MediaItem>>,
}

/// Creator persona metadata used to preserve voice, tone, and niche terminology.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub struct CreatorContext {
    pub platform_user_id: String,
    #[serde(default)]
    pub handle: Option<String>,
    #[serde(default)]
    pub bio: Option<String>,
    #[serde(default)]
    pub niche_tags: Option<Vec<String>>,
}

/// Surrounding conversation thread context (parent post & top comments).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub struct ThreadContext {
    #[serde(default)]
    pub parent_text: Option<String>,
    #[serde(default)]
    pub top_comments: Option<Vec<String>>,
}

/// Request-level pipeline controls.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub struct TranslationOptions {
    #[serde(default = "default_true")]
    pub enable_local_search: bool,
    #[serde(default = "default_true")]
    pub include_cultural_notes: bool,
    #[serde(default = "default_fallback_mode")]
    pub fallback_mode: String,
}

impl Default for TranslationOptions {
    fn default() -> Self {
        Self {
            enable_local_search: true,
            include_cultural_notes: true,
            fallback_mode: default_fallback_mode(),
        }
    }
}

/// Request payload for `POST /v1/translations`.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct TranslationRequest {
    #[serde(default)]
    pub request_id: Option<String>,
    #[serde(default = "default_source_lang")]
    pub source_lang: String,
    pub target_lang: String,
    pub surface: Surface,
    pub content: TranslationContent,
    #[serde(default)]
    pub creator: Option<CreatorContext>,
    #[serde(default)]
    pub thread_context: Option<ThreadContext>,
    #[serde(default)]
    pub options: Option<TranslationOptions>,
}

/// Individual slang or internet-idiom term decoded via cache or regional search.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub struct DecodedSlang {
    pub term: String,
    pub meaning: String,
    pub source: String,
}

/// Multimodal, search, and cultural intelligence gathered during translation.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub struct TranslationIntelligence {
    pub visual_grounding_used: bool,
    pub visual_summary: Option<String>,
    pub local_search_triggered: bool,
    pub search_engine_used: Option<String>,
    pub decoded_slang: Vec<DecodedSlang>,
    pub cultural_note: Option<String>,
}

/// Core translation output payload.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ToSchema)]
pub struct TranslationData {
    pub detected_source_lang: String,
    pub target_lang: String,
    pub translated_text: String,
    pub literal_fallback: String,
    pub confidence_score: f32,
    pub tone: String,
    pub intelligence: TranslationIntelligence,
}

/// Execution telemetry attached to every successful response.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub struct ResponseMeta {
    pub cache_hit: bool,
    pub latency_ms: u64,
    pub tokens_billed: u32,
}

/// Success response envelope for `POST /v1/translations`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ToSchema)]
pub struct TranslationSuccessResponse {
    pub success: bool,
    pub request_id: String,
    pub data: TranslationData,
    pub meta: ResponseMeta,
}

/// Structured API error details.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub struct ApiErrorDetail {
    pub code: String,
    pub message: String,
    pub fallback_available: bool,
}

/// Error response envelope for all failed API requests.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub struct ApiErrorResponse {
    pub success: bool,
    pub request_id: String,
    pub error: ApiErrorDetail,
}

/// Language pair descriptor exposed in `GET /health`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub struct LanguagePairInfo {
    pub source: String,
    pub target: String,
}

/// Backend provider readiness snapshot for `GET /health`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub struct ProviderStatus {
    pub llm_provider: String,
    pub llm_model: String,
    pub search_naver: String,
    pub cache_backend: String,
    pub database_backend: String,
}

/// Response payload for `GET /health`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub struct HealthResponse {
    pub status: String,
    pub service: String,
    pub version: String,
    pub beta_languages: Vec<String>,
    pub supported_bidirectional_pairs: Vec<LanguagePairInfo>,
    pub supported_pair_count: usize,
    pub providers: ProviderStatus,
}

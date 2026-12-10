/**
 * Exact TypeScript contract mirroring Jindo Rust backend (`src/domain/models.rs`)
 * plus internal Chrome Extension messaging & settings schemas.
 */

export type SupportedPlatform = "instagram" | "x";

export type TargetLanguage = "en" | "ko" | "zh" | "ja" | "es" | "fr" | "ar" | "de";

export type Surface = "post_caption" | "comment" | "dm" | "bio";

export interface MediaItem {
  type: "image" | "video";
  url: string;
  thumbnail_url?: string;
  audio_transcript?: string;
}

export interface TranslationContent {
  text: string;
  media?: MediaItem[];
}

export interface CreatorContext {
  platform_user_id: string;
  handle?: string;
  bio?: string;
  niche_tags?: string[];
}

export interface ThreadContext {
  parent_text?: string;
  top_comments?: string[];
}

export interface TranslationOptions {
  enable_local_search: boolean;
  include_cultural_notes: boolean;
  fallback_mode: "literal" | string;
}

export interface TranslationRequest {
  request_id?: string;
  source_lang: string;
  target_lang: TargetLanguage;
  surface: Surface;
  content: TranslationContent;
  creator?: CreatorContext;
  thread_context?: ThreadContext;
  options?: TranslationOptions;
}

export interface DecodedSlang {
  term: string;
  meaning: string;
  source: string;
}

export interface TranslationIntelligence {
  visual_grounding_used: boolean;
  visual_summary: string | null;
  local_search_triggered: boolean;
  search_engine_used: string | null;
  decoded_slang: DecodedSlang[];
  cultural_note: string | null;
}

export interface TranslationData {
  detected_source_lang: string;
  target_lang: string;
  translated_text: string;
  literal_fallback: string;
  confidence_score: number;
  tone: string;
  intelligence: TranslationIntelligence;
}

export interface ResponseMeta {
  cache_hit: boolean;
  latency_ms: number;
  tokens_billed: number;
}

export interface TranslationResponse {
  success: true;
  request_id: string;
  data: TranslationData;
  meta: ResponseMeta;
}

export interface ApiErrorDetail {
  code: string;
  message: string;
  fallback_available: boolean;
}

export interface ApiErrorResponse {
  success: false;
  request_id: string;
  error: ApiErrorDetail;
}

export interface LanguagePairInfo {
  source: string;
  target: string;
}

export interface ProviderStatus {
  llm_provider: string;
  llm_model: string;
  search_naver: string;
  cache_backend: string;
  database_backend: string;
}

export interface HealthResponse {
  status: string;
  service: string;
  version: string;
  beta_languages: string[];
  supported_bidirectional_pairs: LanguagePairInfo[];
  supported_pair_count: number;
  providers: ProviderStatus;
}

/**
 * Extension user settings persisted in `chrome.storage.local`.
 */
export interface ExtensionSettings {
  apiUrl: string;
  apiKey: string;
  targetLang: TargetLanguage;
  enableLocalSearch: boolean;
  showCulturalBreakdown: boolean;
}

/**
 * Scraped social media post context extracted from Instagram or X DOM.
 */
export interface ScrapedPostContext {
  platform: SupportedPlatform;
  text: string;
  creatorHandle?: string;
  media: MediaItem[];
  topComments: string[];
  parentText?: string;
}

/**
 * Chrome Extension runtime message contracts.
 */
export interface TranslatePostMessage {
  type: "TRANSLATE_POST";
  payload: ScrapedPostContext;
}

export interface CheckHealthMessage {
  type: "CHECK_HEALTH";
  apiUrl?: string;
}

export type RuntimeRequestMessage = TranslatePostMessage | CheckHealthMessage;

export type TranslatePostResult =
  | {
      ok: true;
      response: TranslationResponse;
      settingsSnapshot: Pick<ExtensionSettings, "showCulturalBreakdown" | "targetLang">;
    }
  | {
      ok: false;
      error: ApiErrorResponse;
      httpStatus?: number;
    };

export type CheckHealthResult =
  | {
      ok: true;
      health: HealthResponse;
      latencyMs: number;
    }
  | {
      ok: false;
      message: string;
      httpStatus?: number;
    };

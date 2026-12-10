use std::net::IpAddr;
use std::sync::Arc;
use std::time::{Duration, Instant};

use base64::Engine;
use base64::engine::general_purpose::STANDARD as BASE64_STANDARD;
use reqwest::header::CONTENT_TYPE;
use sha2::{Digest, Sha256};
use tracing::{debug, info, warn};
use url::Url;
use uuid::Uuid;

use crate::clients::gemini::{InlineMedia, LlmSynthesizer, SynthesisInput};
use crate::clients::search::LocalSearchRouter;
use crate::config::AppConfig;
use crate::domain::languages::{BetaLanguage, resolve_and_validate_pair};
use crate::domain::models::{
    CreatorContext, DecodedSlang, MediaItem, ResponseMeta, ThreadContext, TranslationData,
    TranslationIntelligence, TranslationOptions, TranslationRequest, TranslationSuccessResponse,
};
use crate::error::ApiError;
use crate::storage::traits::{MetadataRepository, TranslationCache};

const MAX_TEXT_CHARS: usize = 10_000;
const MAX_MEDIA_ITEMS: usize = 10;

/// Maximum number of image/thumbnail URLs fetched concurrently for Gemini Vision grounding.
pub const MAX_VISION_IMAGES: usize = 2;
/// Hard per-image timeout for Vision media fetches.
pub const VISION_FETCH_TIMEOUT: Duration = Duration::from_millis(1500);
/// Hard per-image body size ceiling (4 MiB) to prevent memory exhaustion.
pub const MAX_VISION_IMAGE_BYTES: usize = 4 * 1024 * 1024;

/// Compressed multimodal & persona context output from Step B.
#[derive(Debug, Clone)]
struct StepBContext {
    persona_and_thread_prompt: String,
    visual_grounding_used: bool,
    visual_summary: Option<String>,
    inline_media: Vec<InlineMedia>,
    slang_context_hint: Option<String>,
    effective_creator: Option<CreatorContext>,
}

/// Core 3-tier social media translation orchestrator.
#[derive(Clone)]
pub struct TranslationPipeline {
    config: Arc<AppConfig>,
    cache: Arc<dyn TranslationCache>,
    repository: Arc<dyn MetadataRepository>,
    search_router: Arc<LocalSearchRouter>,
    llm: Arc<dyn LlmSynthesizer>,
    media_http: reqwest::Client,
}

impl TranslationPipeline {
    pub fn new(
        config: Arc<AppConfig>,
        cache: Arc<dyn TranslationCache>,
        repository: Arc<dyn MetadataRepository>,
        search_router: Arc<LocalSearchRouter>,
        llm: Arc<dyn LlmSynthesizer>,
        media_http: reqwest::Client,
    ) -> Self {
        Self {
            config,
            cache,
            repository,
            search_router,
            llm,
            media_http,
        }
    }

    pub fn llm_provider_name(&self) -> &'static str {
        self.llm.provider_name()
    }

    pub fn llm_model_name(&self) -> &str {
        self.llm.model_name()
    }

    pub fn naver_status(&self) -> &'static str {
        self.search_router.naver_status()
    }

    pub fn cache_backend_name(&self) -> &'static str {
        self.cache.backend_name()
    }

    pub fn database_backend_name(&self) -> &'static str {
        self.repository.backend_name()
    }

    /// Executes the 3-tier translation pipeline:
    /// - Step A: Cache Lookup (`hash(text + creator_id + target_lang)`)
    /// - Step B: Multimodal Vision Fetch + Persona Context Compression (run concurrently with Step A via `tokio::join!`)
    /// - Step C: Confidence Gate, Multi-Engine Regional Search Router, Slang Caching, and Gemini Vision/Text Synthesis
    pub async fn translate(
        &self,
        req: TranslationRequest,
    ) -> Result<TranslationSuccessResponse, ApiError> {
        let started = Instant::now();

        let request_id = req
            .request_id
            .as_deref()
            .map(str::trim)
            .filter(|id| !id.is_empty())
            .map(ToOwned::to_owned)
            .unwrap_or_else(|| Uuid::new_v4().to_string());

        // Validate payload integrity & SSRF-safe media URLs.
        validate_request(&request_id, &req)?;

        // Enforce 7 beta bidirectional language pairs (14 valid combinations).
        let lang_pair = resolve_and_validate_pair(
            &request_id,
            &req.source_lang,
            &req.target_lang,
            &req.content.text,
        )?;

        let options = req.options.clone().unwrap_or_default();
        let creator_id = req
            .creator
            .as_ref()
            .map(|c| c.platform_user_id.as_str())
            .unwrap_or("anonymous");

        let cache_key =
            compute_translation_cache_key(&req.content.text, creator_id, lang_pair.target.code());

        // Step A (Cache Lookup) + Step B (Multimodal Vision & Persona Context) concurrently via `tokio::join!`.
        let (cache_lookup_res, step_b) = tokio::join!(
            self.step_a_cache_lookup(&cache_key),
            self.step_b_multimodal_and_persona_context(&req),
        );

        if let Some(cached_data) = cache_lookup_res {
            let latency_ms = started.elapsed().as_millis() as u64;
            info!(
                request_id = %request_id,
                source = %lang_pair.source,
                target = %lang_pair.target,
                cache_hit = true,
                latency_ms,
                "Served translation from cache"
            );
            return Ok(TranslationSuccessResponse {
                success: true,
                request_id,
                data: cached_data,
                meta: ResponseMeta {
                    cache_hit: true,
                    latency_ms,
                    tokens_billed: 0,
                },
            });
        }

        // Step C (Confidence Gate, Regional Search Router, Slang Cache + Gemini Synthesis).
        let (data, tokens_billed) = self
            .step_c_confidence_gate_and_synthesize(
                &request_id,
                &req,
                lang_pair.source,
                lang_pair.target,
                &options,
                &step_b,
            )
            .await?;

        // Persist translation cache + creator profile concurrently via `tokio::join!`.
        let cache_write =
            self.cache
                .set_translation(&cache_key, &data, self.config.cache_ttl_secs);
        let creator_write = async {
            if let Some(ref creator) = step_b.effective_creator {
                self.repository.upsert_creator_profile(creator).await
            } else {
                Ok(())
            }
        };

        let (cache_res, repo_res) = tokio::join!(cache_write, creator_write);
        if let Err(err) = cache_res {
            warn!(request_id = %request_id, error = %err, "Failed to populate translation cache");
        }
        if let Err(err) = repo_res {
            warn!(request_id = %request_id, error = %err, "Failed to persist creator profile");
        }

        let latency_ms = started.elapsed().as_millis() as u64;
        info!(
            request_id = %request_id,
            source = %lang_pair.source,
            target = %lang_pair.target,
            cache_hit = false,
            local_search = data.intelligence.local_search_triggered,
            visual_grounding = data.intelligence.visual_grounding_used,
            vision_frames = step_b.inline_media.len(),
            latency_ms,
            tokens_billed,
            "Completed translation pipeline"
        );

        Ok(TranslationSuccessResponse {
            success: true,
            request_id,
            data,
            meta: ResponseMeta {
                cache_hit: false,
                latency_ms,
                tokens_billed,
            },
        })
    }

    /// Step A: Lookup hashed `(text + creator_id + target_lang)` in cache.
    async fn step_a_cache_lookup(&self, cache_key: &str) -> Option<TranslationData> {
        match self.cache.get_translation(cache_key).await {
            Ok(hit) => hit,
            Err(err) => {
                warn!(error = %err, "Translation cache lookup failed; continuing without cache");
                None
            }
        }
    }

    /// Step B: Concurrently hydrate creator persona metadata and asynchronously fetch up to 2
    /// validated image/thumbnail URLs (1.5s timeout, 4 MiB max, `image/*` check) for Gemini Vision,
    /// degrading gracefully on network errors.
    async fn step_b_multimodal_and_persona_context(&self, req: &TranslationRequest) -> StepBContext {
        let candidate_urls = select_vision_image_urls(req.content.media.as_deref());

        let creator_fut = async {
            match &req.creator {
                Some(incoming) => {
                    let stored = self
                        .repository
                        .get_creator_profile(&incoming.platform_user_id)
                        .await
                        .ok()
                        .flatten();
                    Some(merge_creator_context(incoming, stored))
                }
                None => None,
            }
        };

        let vision_fut = fetch_inline_media_batch(&self.media_http, &candidate_urls);

        let (hydrated_creator, inline_media) = tokio::join!(creator_fut, vision_fut);

        let (visual_grounding_used, visual_summary) =
            summarize_media(req.content.media.as_deref(), inline_media.len());

        let persona_and_thread_prompt = build_compressed_context_prompt(
            hydrated_creator.as_ref(),
            req.thread_context.as_ref(),
        );

        let slang_context_hint = hydrated_creator
            .as_ref()
            .and_then(|c| c.niche_tags.as_ref())
            .and_then(|tags| tags.first())
            .cloned();

        StepBContext {
            persona_and_thread_prompt,
            visual_grounding_used,
            visual_summary,
            inline_media,
            slang_context_hint,
            effective_creator: hydrated_creator,
        }
    }

    /// Step C: Detect slang candidates, apply confidence gate, route to regional search
    /// connectors when `options.enable_local_search` is true, cache learned terms, and synthesize
    /// the final translation via the configured LLM provider.
    async fn step_c_confidence_gate_and_synthesize(
        &self,
        request_id: &str,
        req: &TranslationRequest,
        source_lang: BetaLanguage,
        target_lang: BetaLanguage,
        options: &TranslationOptions,
        step_b: &StepBContext,
    ) -> Result<(TranslationData, u32), ApiError> {
        let candidates = extract_slang_candidates(&req.content.text, source_lang);
        let initial_confidence = estimate_initial_confidence(&req.content.text, &candidates);

        let mut decoded_slang: Vec<DecodedSlang> = Vec::new();
        let mut unresolved_terms: Vec<String> = Vec::new();

        // Check slang cache (Redis/Memory) and persistent glossary (Postgres/Memory) concurrently.
        for term in &candidates {
            let (cached_slang, stored_slang) = tokio::join!(
                self.cache.get_slang(source_lang.code(), term),
                self.repository.get_slang_entry(source_lang.code(), term),
            );

            if let Ok(Some(hit)) = cached_slang {
                decoded_slang.push(hit);
            } else if let Ok(Some(hit)) = stored_slang {
                // Warm cache for future hits.
                let _ = self
                    .cache
                    .set_slang(source_lang.code(), &hit, self.config.slang_cache_ttl_secs)
                    .await;
                decoded_slang.push(hit);
            } else {
                unresolved_terms.push(term.clone());
            }
        }

        let mut local_search_triggered = false;
        let mut search_engine_used: Option<String> = None;

        // Confidence gate: invoke regional search when enabled and confidence is below threshold
        // or unrecognized slang terms remain unresolved.
        let needs_local_search = options.enable_local_search
            && (!unresolved_terms.is_empty()
                || initial_confidence < self.config.slang_confidence_threshold);

        if needs_local_search
            && let Some(connector) = self.search_router.connector_for(source_lang)
        {
            let terms_to_query = if unresolved_terms.is_empty() {
                req.content
                    .text
                    .split_whitespace()
                    .take(1)
                    .map(ToOwned::to_owned)
                    .collect::<Vec<_>>()
            } else {
                unresolved_terms
            };

            if !terms_to_query.is_empty() {
                local_search_triggered = true;
                search_engine_used = Some(connector.engine_name().to_string());

                for term in terms_to_query {
                    debug!(
                        request_id = %request_id,
                        engine = connector.engine_name(),
                        term = %term,
                        "Routing unrecognized slang to regional search connector"
                    );
                    match connector
                        .lookup_slang(&term, step_b.slang_context_hint.as_deref())
                        .await
                    {
                        Ok(Some(learned)) => {
                            let (c_res, r_res) = tokio::join!(
                                self.cache.set_slang(
                                    source_lang.code(),
                                    &learned,
                                    self.config.slang_cache_ttl_secs,
                                ),
                                self.repository
                                    .record_learned_slang(source_lang.code(), &learned),
                            );
                            if let Err(err) = c_res {
                                warn!(error = %err, "Failed to cache learned slang term");
                            }
                            if let Err(err) = r_res {
                                warn!(error = %err, "Failed to persist learned slang term");
                            }
                            decoded_slang.push(learned);
                        }
                        Ok(None) => {}
                        Err(err) => {
                            warn!(
                                request_id = %request_id,
                                engine = connector.engine_name(),
                                error = %err,
                                "Regional search connector failed; proceeding without term"
                            );
                        }
                    }
                }
            }
        }

        let synthesis_input = SynthesisInput {
            source_lang,
            target_lang,
            surface: req.surface,
            original_text: req.content.text.clone(),
            persona_and_thread_prompt: step_b.persona_and_thread_prompt.clone(),
            visual_summary: step_b.visual_summary.clone(),
            inline_media: step_b.inline_media.clone(),
            decoded_slang: decoded_slang.clone(),
            include_cultural_notes: options.include_cultural_notes,
            fallback_mode: options.fallback_mode.clone(),
        };

        let synthesis = self.llm.synthesize(&synthesis_input).await.map_err(|err| {
            warn!(
                request_id = %request_id,
                provider = self.llm.provider_name(),
                error = ?err,
                "LLM synthesis failed"
            );
            ApiError::ExternalService {
                request_id: request_id.to_string(),
                message: "Translation synthesizer is temporarily unavailable.".to_string(),
                fallback_available: true,
            }
        })?;

        let data = TranslationData {
            detected_source_lang: source_lang.code().to_string(),
            target_lang: target_lang.code().to_string(),
            translated_text: synthesis.translated_text,
            literal_fallback: synthesis.literal_fallback,
            confidence_score: synthesis.confidence_score,
            tone: synthesis.tone,
            intelligence: TranslationIntelligence {
                visual_grounding_used: step_b.visual_grounding_used,
                visual_summary: step_b.visual_summary.clone(),
                local_search_triggered,
                search_engine_used,
                decoded_slang,
                cultural_note: synthesis.cultural_note,
            },
        };

        Ok((data, synthesis.tokens_billed))
    }
}

/// Selects up to [`MAX_VISION_IMAGES`] image or thumbnail URLs from attached media items.
pub fn select_vision_image_urls(media: Option<&[MediaItem]>) -> Vec<String> {
    let Some(items) = media else {
        return Vec::new();
    };

    let mut urls = Vec::with_capacity(MAX_VISION_IMAGES);
    for item in items {
        if urls.len() >= MAX_VISION_IMAGES {
            break;
        }
        let kind = item.media_type.trim().to_ascii_lowercase();
        if kind == "image" {
            urls.push(item.url.trim().to_string());
        } else if let Some(thumb) = item
            .thumbnail_url
            .as_deref()
            .map(str::trim)
            .filter(|t| !t.is_empty())
        {
            urls.push(thumb.to_string());
        }
    }
    urls
}

/// Concurrently fetches up to [`MAX_VISION_IMAGES`] image/thumbnail URLs and encodes them
/// as base64 [`InlineMedia`] for Gemini Vision, degrading gracefully on any error.
pub async fn fetch_inline_media_batch(
    client: &reqwest::Client,
    urls: &[String],
) -> Vec<InlineMedia> {
    match urls {
        [] => Vec::new(),
        [first] => fetch_single_inline_image(client, first)
            .await
            .into_iter()
            .collect(),
        [first, second, ..] => {
            let (a, b) = tokio::join!(
                fetch_single_inline_image(client, first),
                fetch_single_inline_image(client, second),
            );
            a.into_iter().chain(b).collect()
        }
    }
}

/// Fetches a single image URL with a 1.5s hard timeout, `image/jpeg` / `image/png` / `image/webp`
/// content-type allowlist, and a 4 MiB streaming body ceiling, degrading gracefully on any failure.
pub async fn fetch_single_inline_image(
    client: &reqwest::Client,
    url: &str,
) -> Option<InlineMedia> {
    let fetch_op = async {
        let mut response = match client.get(url).timeout(VISION_FETCH_TIMEOUT).send().await {
            Ok(resp) => resp,
            Err(err) => {
                warn!(url = %url, error = %err, "Vision media fetch failed; degrading gracefully");
                return None;
            }
        };

        if !response.status().is_success() {
            warn!(url = %url, status = %response.status(), "Vision media fetch returned non-200; degrading gracefully");
            return None;
        }

        let Some(raw_ct) = response
            .headers()
            .get(CONTENT_TYPE)
            .and_then(|v| v.to_str().ok())
        else {
            warn!(url = %url, "Vision media missing Content-Type header; skipping");
            return None;
        };
        let mime_type = raw_ct
            .split(';')
            .next()
            .unwrap_or_default()
            .trim()
            .to_ascii_lowercase();
        if !matches!(
            mime_type.as_str(),
            "image/jpeg" | "image/png" | "image/webp"
        ) {
            warn!(url = %url, content_type = %mime_type, "Unsupported Vision media Content-Type; skipping");
            return None;
        }

        if let Some(len) = response.content_length()
            && len as usize > MAX_VISION_IMAGE_BYTES
        {
            warn!(url = %url, content_length = len, "Vision image exceeds 4 MiB limit; skipping");
            return None;
        }

        let mut buffer = Vec::new();
        while let Ok(Some(chunk)) = response.chunk().await {
            if buffer.len().saturating_add(chunk.len()) > MAX_VISION_IMAGE_BYTES {
                warn!(url = %url, "Vision image stream exceeded 4 MiB limit; aborting");
                return None;
            }
            buffer.extend_from_slice(&chunk);
        }

        if buffer.is_empty() {
            return None;
        }

        Some(InlineMedia {
            mime_type,
            base64_data: BASE64_STANDARD.encode(&buffer),
        })
    };

    match tokio::time::timeout(VISION_FETCH_TIMEOUT, fetch_op).await {
        Ok(res) => res,
        Err(_) => {
            warn!(url = %url, "Vision image fetch timed out after 1.5s; degrading gracefully");
            None
        }
    }
}

/// Deterministic SHA-256 hex digest of `(text + creator_id + target_lang)`.
pub fn compute_translation_cache_key(text: &str, creator_id: &str, target_lang: &str) -> String {
    let mut hasher = Sha256::new();
    hasher.update(text.trim().as_bytes());
    hasher.update(b"\x1f");
    hasher.update(creator_id.trim().as_bytes());
    hasher.update(b"\x1f");
    hasher.update(target_lang.trim().to_ascii_lowercase().as_bytes());
    hex::encode(hasher.finalize())
}

fn validate_request(request_id: &str, req: &TranslationRequest) -> Result<(), ApiError> {
    let trimmed = req.content.text.trim();
    if trimmed.is_empty() {
        return Err(ApiError::InvalidRequest {
            request_id: request_id.to_string(),
            message: "content.text must not be empty.".to_string(),
        });
    }

    if trimmed.chars().count() > MAX_TEXT_CHARS {
        return Err(ApiError::PayloadTooLarge {
            request_id: request_id.to_string(),
            message: format!("content.text exceeds maximum length of {MAX_TEXT_CHARS} characters."),
        });
    }

    if let Some(media) = &req.content.media {
        if media.len() > MAX_MEDIA_ITEMS {
            return Err(ApiError::InvalidRequest {
                request_id: request_id.to_string(),
                message: format!("content.media supports at most {MAX_MEDIA_ITEMS} items."),
            });
        }
        for item in media {
            validate_media_url(request_id, &item.url, "content.media[].url")?;
            if let Some(thumb) = &item.thumbnail_url {
                validate_media_url(request_id, thumb, "content.media[].thumbnail_url")?;
            }
        }
    }

    Ok(())
}

/// Checks whether a parsed URL is safe from SSRF (public `http`/`https` host, non-loopback/private).
pub fn is_safe_public_url(parsed: &Url) -> bool {
    if !matches!(parsed.scheme(), "http" | "https") {
        return false;
    }

    let Some(host) = parsed.host_str() else {
        return false;
    };

    let lower = host.to_ascii_lowercase();
    if lower == "localhost" || lower.ends_with(".local") || lower.ends_with(".internal") {
        return false;
    }

    if let Ok(ip) = host.trim_matches(|c| c == '[' || c == ']').parse::<IpAddr>() {
        let is_restricted = match ip {
            IpAddr::V4(v4) => {
                v4.is_loopback()
                    || v4.is_private()
                    || v4.is_link_local()
                    || v4.is_unspecified()
            }
            IpAddr::V6(v6) => v6.is_loopback() || v6.is_unspecified(),
        };
        if is_restricted {
            return false;
        }
    }

    true
}

/// Validates that external media URLs use `http`/`https` and do not point to private/loopback
/// internal targets (SSRF defense-in-depth).
fn validate_media_url(request_id: &str, raw_url: &str, field: &str) -> Result<(), ApiError> {
    let parsed = Url::parse(raw_url.trim()).map_err(|_| ApiError::InvalidRequest {
        request_id: request_id.to_string(),
        message: format!("{field} must be a valid http(s) URL."),
    })?;

    if !is_safe_public_url(&parsed) {
        return Err(ApiError::InvalidRequest {
            request_id: request_id.to_string(),
            message: format!("{field} points to a disallowed scheme or internal/private host."),
        });
    }

    Ok(())
}

fn merge_creator_context(
    incoming: &CreatorContext,
    stored: Option<CreatorContext>,
) -> CreatorContext {
    match stored {
        Some(prev) => CreatorContext {
            platform_user_id: incoming.platform_user_id.clone(),
            handle: incoming.handle.clone().or(prev.handle),
            bio: incoming.bio.clone().or(prev.bio),
            niche_tags: incoming.niche_tags.clone().or(prev.niche_tags),
        },
        None => incoming.clone(),
    }
}

fn summarize_media(media: Option<&[MediaItem]>, fetched_vision_count: usize) -> (bool, Option<String>) {
    let Some(items) = media else {
        return (false, None);
    };
    if items.is_empty() {
        return (false, None);
    }

    let mut descriptions = Vec::with_capacity(items.len());
    for (idx, item) in items.iter().enumerate() {
        let kind = item.media_type.trim().to_ascii_lowercase();
        let host = Url::parse(&item.url)
            .ok()
            .and_then(|u| u.host_str().map(ToOwned::to_owned))
            .unwrap_or_else(|| "media-cdn".to_string());

        let mut detail = format!("#{} [{}] from {}", idx + 1, kind, host);
        if item.thumbnail_url.is_some() {
            detail.push_str(" (thumbnail grounded)");
        }
        if let Some(transcript) = item
            .audio_transcript
            .as_deref()
            .map(str::trim)
            .filter(|t| !t.is_empty())
        {
            let snippet: String = transcript.chars().take(140).collect();
            detail.push_str(&format!(" | audio transcript: \"{snippet}\""));
        }
        descriptions.push(detail);
    }

    let vision_note = if fetched_vision_count > 0 {
        format!(" ({fetched_vision_count} vision frame(s) attached)")
    } else {
        String::new()
    };

    (
        true,
        Some(format!(
            "Grounded on {} media item(s){vision_note}: {}",
            items.len(),
            descriptions.join("; ")
        )),
    )
}

fn build_compressed_context_prompt(
    creator: Option<&CreatorContext>,
    thread: Option<&ThreadContext>,
) -> String {
    let mut sections = Vec::new();

    if let Some(c) = creator {
        let mut parts = vec![format!("creator_id={}", c.platform_user_id)];
        if let Some(handle) = c
            .handle
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            parts.push(format!("handle={handle}"));
        }
        if let Some(bio) = c.bio.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
            let short_bio: String = bio.chars().take(160).collect();
            parts.push(format!("bio=\"{short_bio}\""));
        }
        if let Some(tags) = &c.niche_tags
            && !tags.is_empty()
        {
            parts.push(format!("niches=[{}]", tags.join(", ")));
        }
        sections.push(format!("Creator Persona: {}", parts.join(" | ")));
    }

    if let Some(t) = thread {
        let mut t_parts = Vec::new();
        if let Some(parent) = t
            .parent_text
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            let short_parent: String = parent.chars().take(200).collect();
            t_parts.push(format!("parent=\"{short_parent}\""));
        }
        if let Some(comments) = &t.top_comments {
            let compacted: Vec<String> = comments
                .iter()
                .map(|c| c.trim())
                .filter(|c| !c.is_empty())
                .take(3)
                .map(|c| format!("\"{}\"", c.chars().take(80).collect::<String>()))
                .collect();
            if !compacted.is_empty() {
                t_parts.push(format!("top_comments=[{}]", compacted.join(", ")));
            }
        }
        if !t_parts.is_empty() {
            sections.push(format!("Thread Context: {}", t_parts.join(" | ")));
        }
    }

    if sections.is_empty() {
        "No creator or thread metadata provided.".to_string()
    } else {
        sections.join("\n")
    }
}

/// Identifies candidate internet slang terms across all 7 non-English beta languages for
/// regional search lookup.
fn extract_slang_candidates(text: &str, source_lang: BetaLanguage) -> Vec<String> {
    let mut found = Vec::new();
    let lower = text.to_ascii_lowercase();

    match source_lang {
        BetaLanguage::Ko => {
            let terms = [
                "갓생",
                "레전드",
                "억까",
                "중꺾마",
                "느좋",
                "킹받네",
                "존맛탱",
                "꿀팁",
                "알잘딱깔센",
                "스불재",
                "점메추",
                "오운완",
                "ㅋㅋㅋ",
                "ㅠㅠ",
                "jmt",
            ];
            for term in terms {
                if (text.contains(term) || lower.contains(term))
                    && !found.iter().any(|e: &String| e.eq_ignore_ascii_case(term))
                {
                    found.push(term.to_string());
                }
            }
        }
        BetaLanguage::Zh => {
            for term in ["yyds", "绝绝子", "破防", "内卷", "躺平", "显眼包"] {
                if (text.contains(term) || lower.contains(term))
                    && !found.iter().any(|e: &String| e.eq_ignore_ascii_case(term))
                {
                    found.push(term.to_string());
                }
            }
        }
        BetaLanguage::Ja => {
            for term in ["草", "推し", "バズる", "エモい", "それな", "ぴえん"] {
                if text.contains(term) && !found.iter().any(|e| e == term) {
                    found.push(term.to_string());
                }
            }
        }
        BetaLanguage::Ar => {
            for term in ["فلة", "كفو", "رهيب", "حماس", "طنش", "والله"] {
                if text.contains(term) && !found.iter().any(|e| e == term) {
                    found.push(term.to_string());
                }
            }
        }
        BetaLanguage::Es | BetaLanguage::Fr | BetaLanguage::De => {
            let catalog: &[&str] = match source_lang {
                BetaLanguage::Es => &[
                    "chido", "neta", "pana", "chévere", "chevere", "jaja", "jajaja", "wey", "güey",
                    "fome",
                ],
                BetaLanguage::Fr => &[
                    "mdr", "chelou", "ouf", "seum", "kiffer", "dinguerie", "stylé",
                ],
                BetaLanguage::De => &["krass", "digga", "ehrenmann", "stabil", "lost", "geil"],
                _ => &[],
            };

            for token in text.split(|c: char| !c.is_alphabetic()) {
                if token.is_empty() {
                    continue;
                }
                let tok_lower = token.to_lowercase();
                if catalog.iter().any(|&c| c == tok_lower)
                    && !found.iter().any(|e| e.to_lowercase() == tok_lower)
                {
                    found.push(tok_lower);
                }
            }
        }
        BetaLanguage::En => {}
    }

    found
}

fn estimate_initial_confidence(text: &str, slang_candidates: &[String]) -> f32 {
    if !slang_candidates.is_empty() {
        return 0.65;
    }
    if text.contains('#') || text.contains("ㅋㅋ") || text.contains("www") {
        return 0.78;
    }
    0.92
}

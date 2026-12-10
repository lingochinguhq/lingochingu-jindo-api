use std::time::Duration;

use anyhow::{Context, Result, anyhow};
use async_trait::async_trait;
use serde::{Deserialize, Serialize};
use tracing::{debug, warn};

use crate::domain::languages::BetaLanguage;
use crate::domain::models::{DecodedSlang, Surface};

/// Base64-encoded image/thumbnail payload for Gemini Vision multimodal grounding.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InlineMedia {
    pub mime_type: String,
    pub base64_data: String,
}

/// Structured input handed to the LLM translation synthesizer.
#[derive(Debug, Clone)]
pub struct SynthesisInput {
    pub source_lang: BetaLanguage,
    pub target_lang: BetaLanguage,
    pub surface: Surface,
    pub original_text: String,
    pub persona_and_thread_prompt: String,
    pub visual_summary: Option<String>,
    pub inline_media: Vec<InlineMedia>,
    pub decoded_slang: Vec<DecodedSlang>,
    pub include_cultural_notes: bool,
    pub fallback_mode: String,
}

/// Structured synthesis result returned by the LLM provider.
#[derive(Debug, Clone)]
pub struct SynthesisOutput {
    pub translated_text: String,
    pub literal_fallback: String,
    pub confidence_score: f32,
    pub tone: String,
    pub cultural_note: Option<String>,
    pub tokens_billed: u32,
}

/// Abstract LLM synthesis interface supporting live Gemini API (text + Vision) and mock mode.
#[async_trait]
pub trait LlmSynthesizer: Send + Sync {
    fn provider_name(&self) -> &'static str;
    fn model_name(&self) -> &str;
    async fn synthesize(&self, input: &SynthesisInput) -> Result<SynthesisOutput>;
}

/// Live Google Gemini REST API client (`gemini-4-hydrogen`, `gemini-3.8-flash`,
/// `gemini-3.5-flash-lite`, etc.) with multimodal Vision `inlineData` and automatic
/// HTTP 503/429 fallback model support.
pub struct GeminiClient {
    http: reqwest::Client,
    api_key: String,
    model: String,
    fallback_model: Option<String>,
    base_url: String,
}

impl GeminiClient {
    pub fn new(http: reqwest::Client, api_key: String, model: String, base_url: String) -> Self {
        Self {
            http,
            api_key,
            model,
            fallback_model: None,
            base_url: base_url.trim_end_matches('/').to_string(),
        }
    }

    pub fn with_fallback_model(mut self, fallback_model: Option<String>) -> Self {
        self.fallback_model = fallback_model
            .map(|m| m.trim().to_string())
            .filter(|m| !m.is_empty() && m != &self.model);
        self
    }

    pub fn resolved_base_url(&self) -> &str {
        &self.base_url
    }

    pub fn build_prompt(input: &SynthesisInput) -> String {
        let slang_block = if input.decoded_slang.is_empty() {
            "None".to_string()
        } else {
            input
                .decoded_slang
                .iter()
                .map(|s| format!("- '{}' ({}): {}", s.term, s.source, s.meaning))
                .collect::<Vec<_>>()
                .join("\n")
        };

        let visual_block = input
            .visual_summary
            .as_deref()
            .unwrap_or("No visual media attached.");

        format!(
            concat!(
                "You are Jindo, a culturally fluent, creator-aware social media translation engine.\n",
                "Translate the source text from {src} ({src_name}) into {tgt} ({tgt_name}) for social surface '{surface}'.\n",
                "Preserve creator voice, internet register, emoji nuance, and conversational intent.\n",
                "If image/thumbnail frames are attached, use them to disambiguate pronouns, jokes, sarcasm, and visual references.\n\n",
                "CREATOR & THREAD CONTEXT:\n{persona}\n\n",
                "VISUAL / AUDIO GROUNDING:\n{visual}\n\n",
                "DECODED REGIONAL SLANG:\n{slang}\n\n",
                "SOURCE TEXT:\n{text}\n\n",
                "REQUIREMENTS:\n",
                "- Fallback mode: {fallback_mode}\n",
                "- Include cultural_note: {include_notes}\n",
                "- Respond ONLY with a valid JSON object matching this exact schema:\n",
                "{{\"translated_text\": string, \"literal_fallback\": string, \"confidence_score\": number (0.0..1.0), \"tone\": string, \"cultural_note\": string | null}}"
            ),
            src = input.source_lang.code(),
            src_name = input.source_lang.display_name(),
            tgt = input.target_lang.code(),
            tgt_name = input.target_lang.display_name(),
            surface = input.surface.as_str(),
            persona = input.persona_and_thread_prompt,
            visual = visual_block,
            slang = slang_block,
            text = input.original_text,
            fallback_mode = input.fallback_mode,
            include_notes = input.include_cultural_notes,
        )
    }

    /// Builds the full Gemini `generateContent` request payload, attaching `inlineData` parts
    /// for all fetched Vision frames to `contents[0].parts`.
    pub fn build_generate_request(input: &SynthesisInput) -> GeminiGenerateRequest {
        let mut parts = Vec::with_capacity(1 + input.inline_media.len());
        parts.push(GeminiPart::Text {
            text: Self::build_prompt(input),
        });

        for media in &input.inline_media {
            parts.push(GeminiPart::InlineData {
                inline_data: GeminiInlineData {
                    mime_type: media.mime_type.clone(),
                    data: media.base64_data.clone(),
                },
            });
        }

        GeminiGenerateRequest {
            contents: vec![GeminiContent {
                role: "user",
                parts,
            }],
            generation_config: GeminiGenerationConfig {
                response_mime_type: "application/json",
            },
        }
    }
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GeminiGenerateRequest {
    pub contents: Vec<GeminiContent>,
    pub generation_config: GeminiGenerationConfig,
}

#[derive(Debug, Serialize)]
pub struct GeminiContent {
    pub role: &'static str,
    pub parts: Vec<GeminiPart>,
}

/// Multimodal content part supporting both text prompts and Vision `inlineData`.
#[derive(Debug, Serialize)]
#[serde(untagged)]
pub enum GeminiPart {
    Text {
        text: String,
    },
    InlineData {
        #[serde(rename = "inlineData")]
        inline_data: GeminiInlineData,
    },
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GeminiInlineData {
    pub mime_type: String,
    pub data: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GeminiGenerationConfig {
    pub response_mime_type: &'static str,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct GeminiGenerateResponse {
    #[serde(default)]
    candidates: Vec<GeminiCandidate>,
    #[serde(default)]
    usage_metadata: Option<GeminiUsageMetadata>,
}

#[derive(Debug, Deserialize)]
struct GeminiCandidate {
    content: Option<GeminiCandidateContent>,
}

#[derive(Debug, Deserialize)]
struct GeminiCandidateContent {
    #[serde(default)]
    parts: Vec<GeminiCandidatePart>,
}

#[derive(Debug, Deserialize)]
struct GeminiCandidatePart {
    #[serde(default)]
    text: String,
    #[serde(default)]
    thought: bool,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct GeminiUsageMetadata {
    #[serde(default)]
    total_token_count: u32,
}

#[derive(Debug, Deserialize)]
struct GeminiStructuredPayload {
    translated_text: String,
    literal_fallback: String,
    confidence_score: f32,
    tone: String,
    #[serde(default)]
    cultural_note: Option<String>,
}

impl GeminiClient {
    async fn call_model(
        &self,
        model: &str,
        payload: &GeminiGenerateRequest,
        input: &SynthesisInput,
    ) -> std::result::Result<SynthesisOutput, (Option<u16>, anyhow::Error)> {
        let endpoint = format!("{}/models/{}:generateContent", self.base_url, model);

        debug!(
            model = %model,
            endpoint = %endpoint,
            inline_media_count = input.inline_media.len(),
            "Calling Gemini API"
        );

        let response = self
            .http
            .post(&endpoint)
            .timeout(Duration::from_secs(20))
            .header("x-goog-api-key", &self.api_key)
            .json(payload)
            .send()
            .await
            .context("Gemini API HTTP request failed")
            .map_err(|e| (None, e))?;

        let status = response.status();
        if !status.is_success() {
            let err_body = response.text().await.unwrap_or_default();
            return Err((
                Some(status.as_u16()),
                anyhow!(
                    "Gemini API ({model}) returned HTTP {}: {}",
                    status.as_u16(),
                    err_body.chars().take(300).collect::<String>()
                ),
            ));
        }

        let parsed: GeminiGenerateResponse = response
            .json()
            .await
            .context("failed to parse Gemini API response JSON")
            .map_err(|e| (None, e))?;

        let raw_text = parsed
            .candidates
            .into_iter()
            .find_map(|c| c.content)
            .and_then(|c| {
                // Skip reasoning/thought parts emitted by Gemini thinking models.
                c.parts
                    .into_iter()
                    .find(|p| !p.thought && !p.text.trim().is_empty())
            })
            .map(|p| p.text)
            .ok_or_else(|| (None, anyhow!("Gemini API returned empty candidates")))?;

        let cleaned_json = strip_json_markdown_fences(&raw_text);
        let structured: GeminiStructuredPayload = serde_json::from_str(cleaned_json)
            .with_context(|| {
                format!(
                    "failed to decode structured JSON from Gemini candidate text: {}",
                    cleaned_json.chars().take(200).collect::<String>()
                )
            })
            .map_err(|e| (None, e))?;

        let tokens_billed = parsed
            .usage_metadata
            .map(|u| u.total_token_count)
            .unwrap_or(0);

        Ok(SynthesisOutput {
            translated_text: structured.translated_text,
            literal_fallback: structured.literal_fallback,
            confidence_score: structured.confidence_score.clamp(0.0, 1.0),
            tone: structured.tone,
            cultural_note: if input.include_cultural_notes {
                structured.cultural_note
            } else {
                None
            },
            tokens_billed,
        })
    }
}

#[async_trait]
impl LlmSynthesizer for GeminiClient {
    fn provider_name(&self) -> &'static str {
        "gemini_live"
    }

    fn model_name(&self) -> &str {
        &self.model
    }

    async fn synthesize(&self, input: &SynthesisInput) -> Result<SynthesisOutput> {
        let payload = Self::build_generate_request(input);

        match self.call_model(&self.model, &payload, input).await {
            Ok(out) => Ok(out),
            Err((Some(status), err))
                if matches!(status, 429 | 503) && self.fallback_model.is_some() =>
            {
                let fallback = self.fallback_model.as_deref().unwrap();
                warn!(
                    primary_model = %self.model,
                    fallback_model = %fallback,
                    status,
                    error = %err,
                    "Primary Gemini model overloaded; failing over to fallback model"
                );
                self.call_model(fallback, &payload, input)
                    .await
                    .map_err(|(_, fallback_err)| fallback_err)
            }
            Err((_, err)) => Err(err),
        }
    }
}

/// Deterministic local mock synthesizer used when `GEMINI_API_KEY` is omitted.
pub struct MockGeminiClient {
    model: String,
}

impl MockGeminiClient {
    pub fn new(model: String) -> Self {
        Self { model }
    }

    fn infer_tone(surface: Surface, persona_prompt: &str) -> String {
        let lower_persona = persona_prompt.to_ascii_lowercase();
        if lower_persona.contains("comedy") || lower_persona.contains("meme") {
            return "playful_humorous".to_string();
        }
        if lower_persona.contains("fashion") || lower_persona.contains("beauty") {
            return "trendy_editorial".to_string();
        }
        match surface {
            Surface::PostCaption => "expressive_casual".to_string(),
            Surface::Comment => "conversational_witty".to_string(),
            Surface::Dm => "warm_direct".to_string(),
            Surface::Bio => "punchy_branded".to_string(),
        }
    }

    fn mock_translate_text(input: &SynthesisInput) -> (String, String) {
        let trimmed = input.original_text.trim();

        // Rich realistic translation when slang terms were decoded.
        if !input.decoded_slang.is_empty() && input.target_lang == BetaLanguage::En {
            let primary = &input.decoded_slang[0];
            let natural = match primary.term.as_str() {
                "갓생" => format!(
                    "Living that peak productive life today! ({trimmed} -> staying locked in and thriving)"
                ),
                "느좋" => format!("The vibes here are immaculate! (adapted from '{trimmed}')"),
                "레전드" => {
                    format!("Absolute legend status right here! (adapted from '{trimmed}')")
                }
                "yyds" | "YYDS" => format!("Certified GOAT energy! (adapted from '{trimmed}')"),
                "草" => format!("LMAO this is hilarious! (adapted from '{trimmed}')"),
                _ => format!("{} — {}", primary.meaning, trimmed),
            };
            let literal = format!(
                "[literal {src}->{tgt}] {trimmed}",
                src = input.source_lang.code(),
                tgt = input.target_lang.code(),
            );
            return (natural, literal);
        }

        let natural = match (input.source_lang, input.target_lang) {
            (BetaLanguage::Ko, BetaLanguage::En) => format!("Today's vibe is unmatched — {trimmed}"),
            (BetaLanguage::En, BetaLanguage::Ko) => format!("오늘 분위기 진짜 미쳤다 — {trimmed}"),
            (BetaLanguage::Zh, BetaLanguage::En) => format!("Such a great moment — {trimmed}"),
            (BetaLanguage::En, BetaLanguage::Zh) => format!("这波太绝了 — {trimmed}"),
            (BetaLanguage::Ja, BetaLanguage::En) => format!("Honestly loving this vibe — {trimmed}"),
            (BetaLanguage::En, BetaLanguage::Ja) => format!("この雰囲気最高すぎる — {trimmed}"),
            (BetaLanguage::Es, BetaLanguage::En) => format!("Love the energy here — {trimmed}"),
            (BetaLanguage::En, BetaLanguage::Es) => format!("Qué buena vibra — {trimmed}"),
            (BetaLanguage::Fr, BetaLanguage::En) => format!("Honestly such a vibe — {trimmed}"),
            (BetaLanguage::En, BetaLanguage::Fr) => format!("Franchement trop stylé — {trimmed}"),
            (BetaLanguage::Ar, BetaLanguage::En) => format!("Truly an awesome vibe — {trimmed}"),
            (BetaLanguage::En, BetaLanguage::Ar) => format!("أجواء رهيبة فعلاً — {trimmed}"),
            (BetaLanguage::De, BetaLanguage::En) => format!("Wildly good energy here — {trimmed}"),
            (BetaLanguage::En, BetaLanguage::De) => format!("Richtig starke Vibes — {trimmed}"),
            _ => format!(
                "[{src}->{tgt}] {trimmed}",
                src = input.source_lang.code(),
                tgt = input.target_lang.code(),
            ),
        };

        let literal = format!(
            "[literal {src}->{tgt}] {trimmed}",
            src = input.source_lang.code(),
            tgt = input.target_lang.code(),
        );

        (natural, literal)
    }
}

#[async_trait]
impl LlmSynthesizer for MockGeminiClient {
    fn provider_name(&self) -> &'static str {
        "gemini_mock"
    }

    fn model_name(&self) -> &str {
        &self.model
    }

    async fn synthesize(&self, input: &SynthesisInput) -> Result<SynthesisOutput> {
        let (translated_text, literal_fallback) = Self::mock_translate_text(input);
        let tone = Self::infer_tone(input.surface, &input.persona_and_thread_prompt);

        let mut confidence = 0.91_f32;
        if input.visual_summary.is_some() {
            confidence += 0.03;
        }
        if !input.inline_media.is_empty() {
            confidence += 0.02;
        }
        if !input.decoded_slang.is_empty() {
            confidence += 0.02;
        }
        confidence = confidence.clamp(0.0, 0.99);

        let cultural_note = if input.include_cultural_notes {
            if let Some(first_slang) = input.decoded_slang.first() {
                Some(format!(
                    "'{}' is regional social slang meaning: {}. Adapted for '{}' surface tone.",
                    first_slang.term,
                    first_slang.meaning,
                    input.surface.as_str()
                ))
            } else {
                Some(format!(
                    "Localized from {} to {} preserving '{}' social register.",
                    input.source_lang.display_name(),
                    input.target_lang.display_name(),
                    input.surface.as_str()
                ))
            }
        } else {
            None
        };

        // Approximate token billing based on prompt + output length + attached Vision frames.
        let approx_chars = input.original_text.len()
            + input.persona_and_thread_prompt.len()
            + input.visual_summary.as_ref().map_or(0, String::len)
            + translated_text.len();
        let vision_tokens = (input.inline_media.len() as u32) * 258;
        let tokens_billed = ((approx_chars / 4) as u32).max(32) + vision_tokens;

        Ok(SynthesisOutput {
            translated_text,
            literal_fallback,
            confidence_score: confidence,
            tone,
            cultural_note,
            tokens_billed,
        })
    }
}

/// Strips optional ```json ... ``` markdown fences around model JSON output.
fn strip_json_markdown_fences(raw: &str) -> &str {
    let trimmed = raw.trim();
    if let Some(rest) = trimmed.strip_prefix("```") {
        let rest = rest
            .strip_prefix("json")
            .or_else(|| rest.strip_prefix("JSON"))
            .unwrap_or(rest);
        let rest = rest.trim_start_matches(['\r', '\n']);
        if let Some(body) = rest.strip_suffix("```") {
            return body.trim();
        }
    }
    trimmed
}

use std::fmt;

use crate::domain::models::LanguagePairInfo;
use crate::error::ApiError;

/// The 8 languages participating in Jindo's 7 English-pivoted beta bidirectional pairs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum BetaLanguage {
    En,
    Zh,
    Ko,
    Ja,
    Es,
    Fr,
    Ar,
    De,
}

impl BetaLanguage {
    pub const ALL: [BetaLanguage; 8] = [
        BetaLanguage::En,
        BetaLanguage::Zh,
        BetaLanguage::Ko,
        BetaLanguage::Ja,
        BetaLanguage::Es,
        BetaLanguage::Fr,
        BetaLanguage::Ar,
        BetaLanguage::De,
    ];

    /// Non-English beta languages that pair bidirectionally with English.
    pub const NON_ENGLISH: [BetaLanguage; 7] = [
        BetaLanguage::Zh,
        BetaLanguage::Ko,
        BetaLanguage::Ja,
        BetaLanguage::Es,
        BetaLanguage::Fr,
        BetaLanguage::Ar,
        BetaLanguage::De,
    ];

    pub fn code(&self) -> &'static str {
        match self {
            Self::En => "en",
            Self::Zh => "zh",
            Self::Ko => "ko",
            Self::Ja => "ja",
            Self::Es => "es",
            Self::Fr => "fr",
            Self::Ar => "ar",
            Self::De => "de",
        }
    }

    pub fn display_name(&self) -> &'static str {
        match self {
            Self::En => "English",
            Self::Zh => "Chinese",
            Self::Ko => "Korean",
            Self::Ja => "Japanese",
            Self::Es => "Spanish",
            Self::Fr => "French",
            Self::Ar => "Arabic",
            Self::De => "German",
        }
    }

    pub fn parse(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "en" => Some(Self::En),
            "zh" => Some(Self::Zh),
            "ko" => Some(Self::Ko),
            "ja" => Some(Self::Ja),
            "es" => Some(Self::Es),
            "fr" => Some(Self::Fr),
            "ar" => Some(Self::Ar),
            "de" => Some(Self::De),
            _ => None,
        }
    }
}

impl fmt::Display for BetaLanguage {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.code())
    }
}

/// A validated directional beta language pair.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct ValidatedLanguagePair {
    pub source: BetaLanguage,
    pub target: BetaLanguage,
}

/// Returns all 14 valid directional beta language combinations (`en <-> {zh, ko, ja, es, fr, ar, de}`).
pub fn supported_bidirectional_pairs() -> Vec<LanguagePairInfo> {
    let mut pairs = Vec::with_capacity(BetaLanguage::NON_ENGLISH.len() * 2);
    for lang in BetaLanguage::NON_ENGLISH {
        pairs.push(LanguagePairInfo {
            source: BetaLanguage::En.code().to_string(),
            target: lang.code().to_string(),
        });
        pairs.push(LanguagePairInfo {
            source: lang.code().to_string(),
            target: BetaLanguage::En.code().to_string(),
        });
    }
    pairs
}

/// Returns all supported beta language codes.
pub fn supported_language_codes() -> Vec<String> {
    BetaLanguage::ALL
        .iter()
        .map(|l| l.code().to_string())
        .collect()
}

/// Checks whether `(source, target)` is one of the 14 supported beta bidirectional pairs.
pub fn is_supported_pair(source: BetaLanguage, target: BetaLanguage) -> bool {
    source != target && (source == BetaLanguage::En || target == BetaLanguage::En)
}

/// Resolves `"auto"` (if specified) and validates `(source_lang, target_lang)` against the
/// 7 beta bidirectional English-hub pairs.
///
/// Rejects unsupported languages, identical source/target pairs, or non-English-pivoted pairs
/// (such as `fr -> ko`) with [`ApiError::UnsupportedLanguagePair`].
pub fn resolve_and_validate_pair(
    request_id: &str,
    source_lang: &str,
    target_lang: &str,
    text: &str,
) -> Result<ValidatedLanguagePair, ApiError> {
    let normalized_source = source_lang.trim().to_ascii_lowercase();
    let normalized_target = target_lang.trim().to_ascii_lowercase();

    let Some(target) = BetaLanguage::parse(&normalized_target) else {
        return Err(ApiError::UnsupportedLanguagePair {
            request_id: request_id.to_string(),
            source_lang: normalized_source,
            target_lang: normalized_target,
        });
    };

    let source = if normalized_source == "auto" {
        detect_language_from_text(text, target)
    } else {
        match BetaLanguage::parse(&normalized_source) {
            Some(lang) => lang,
            None => {
                return Err(ApiError::UnsupportedLanguagePair {
                    request_id: request_id.to_string(),
                    source_lang: normalized_source,
                    target_lang: normalized_target,
                });
            }
        }
    };

    if !is_supported_pair(source, target) {
        return Err(ApiError::UnsupportedLanguagePair {
            request_id: request_id.to_string(),
            source_lang: source.code().to_string(),
            target_lang: target.code().to_string(),
        });
    }

    Ok(ValidatedLanguagePair { source, target })
}

/// Fast, deterministic Unicode-script and lexical detector for `source_lang = "auto"`.
pub fn detect_language_from_text(text: &str, target_hint: BetaLanguage) -> BetaLanguage {
    let mut has_hangul = false;
    let mut has_kana = false;
    let mut has_cjk = false;
    let mut has_arabic = false;

    for ch in text.chars() {
        match ch as u32 {
            // Hangul Jamo, Compatibility Jamo, Syllables
            0x1100..=0x11FF | 0x3130..=0x318F | 0xAC00..=0xD7AF => has_hangul = true,
            // Hiragana & Katakana
            0x3040..=0x30FF => has_kana = true,
            // CJK Unified Ideographs
            0x4E00..=0x9FFF | 0x3400..=0x4DBF => has_cjk = true,
            // Arabic script
            0x0600..=0x06FF | 0x0750..=0x077F | 0x08A0..=0x08FF => has_arabic = true,
            _ => {}
        }
    }

    if has_hangul {
        return BetaLanguage::Ko;
    }
    if has_kana {
        return BetaLanguage::Ja;
    }
    if has_cjk {
        return BetaLanguage::Zh;
    }
    if has_arabic {
        return BetaLanguage::Ar;
    }

    // Latin-script heuristics for Spanish, French, German, and English.
    let lower = text.to_ascii_lowercase();
    let has_spanish_chars = text
        .chars()
        .any(|c| matches!(c, 'ñ' | 'Ñ' | '¡' | '¿'));
    let has_german_chars = text
        .chars()
        .any(|c| matches!(c, 'ß' | 'ä' | 'ö' | 'ü' | 'Ä' | 'Ö' | 'Ü'));
    let has_french_chars = text
        .chars()
        .any(|c| matches!(c, 'ç' | 'Ç' | 'œ' | 'Œ' | 'à' | 'â' | 'ê' | 'î' | 'ô' | 'û' | 'è' | 'é'));

    if has_spanish_chars
        || contains_any_word(&lower, &["hola", "gracias", "qué", "que", "muy", "estoy", "jaja", "chido"])
    {
        return BetaLanguage::Es;
    }
    if has_german_chars
        || contains_any_word(&lower, &["hallo", "danke", "nicht", "und", "ich", "krass", "digga"])
    {
        return BetaLanguage::De;
    }
    if has_french_chars
        || contains_any_word(&lower, &["bonjour", "merci", "très", "c'est", "mdr", "trop", "frère"])
    {
        return BetaLanguage::Fr;
    }

    // Default Latin script to English.
    let _ = target_hint;
    BetaLanguage::En
}

fn contains_any_word(lower_text: &str, words: &[&str]) -> bool {
    lower_text
        .split(|c: char| !c.is_alphabetic() && c != '\'')
        .any(|token| !token.is_empty() && words.contains(&token))
}

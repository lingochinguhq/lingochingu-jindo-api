use lingo_chingu_api::domain::languages::{
    BetaLanguage, detect_language_from_text, resolve_and_validate_pair,
    supported_bidirectional_pairs,
};
use lingo_chingu_api::error::ApiError;

#[test]
fn all_14_bidirectional_beta_language_pairs_pass_validation() {
    let pairs = supported_bidirectional_pairs();
    assert_eq!(pairs.len(), 14, "expected 7 bidirectional pairs (14 directions)");

    let expected_pairs = [
        ("en", "zh"),
        ("zh", "en"),
        ("en", "ko"),
        ("ko", "en"),
        ("en", "ja"),
        ("ja", "en"),
        ("en", "es"),
        ("es", "en"),
        ("en", "fr"),
        ("fr", "en"),
        ("en", "ar"),
        ("ar", "en"),
        ("en", "de"),
        ("de", "en"),
    ];

    for (src, tgt) in expected_pairs {
        let validated = resolve_and_validate_pair("req-test", src, tgt, "sample text")
            .unwrap_or_else(|e| panic!("expected pair {src} -> {tgt} to pass, got error: {e}"));
        assert_eq!(validated.source.code(), src);
        assert_eq!(validated.target.code(), tgt);
    }
}

#[test]
fn unsupported_language_pairs_return_structured_error() {
    let invalid_pairs = [
        ("fr", "ko"),
        ("zh", "ja"),
        ("es", "de"),
        ("ar", "fr"),
        ("en", "en"),
        ("ko", "ko"),
        ("pt", "en"),
        ("en", "ru"),
        ("xx", "yy"),
    ];

    for (src, tgt) in invalid_pairs {
        let err = resolve_and_validate_pair("req-invalid", src, tgt, "sample text")
            .expect_err(&format!("expected {src} -> {tgt} to be rejected"));

        match err {
            ApiError::UnsupportedLanguagePair { ref request_id, .. } => {
                assert_eq!(request_id, "req-invalid");
                assert_eq!(err.code(), "UNSUPPORTED_LANGUAGE_PAIR");
                assert_eq!(err.status_code(), axum::http::StatusCode::BAD_REQUEST);
                assert!(!err.fallback_available());
            }
            other => panic!("expected UnsupportedLanguagePair for {src}->{tgt}, got {other:?}"),
        }
    }
}

#[test]
fn auto_language_detection_identifies_scripts_and_validates_pairs() {
    assert_eq!(
        detect_language_from_text("오늘 갓생 살았다 ㅋㅋㅋ", BetaLanguage::En),
        BetaLanguage::Ko
    );
    assert_eq!(
        detect_language_from_text("这波操作简直绝绝子", BetaLanguage::En),
        BetaLanguage::Zh
    );
    assert_eq!(
        detect_language_from_text("推しがバズって草", BetaLanguage::En),
        BetaLanguage::Ja
    );
    assert_eq!(
        detect_language_from_text("هذا رائع جداً", BetaLanguage::En),
        BetaLanguage::Ar
    );
    assert_eq!(
        detect_language_from_text("¡Hola! Qué chido video", BetaLanguage::En),
        BetaLanguage::Es
    );
    assert_eq!(
        detect_language_from_text("Bonjour frère, c'est trop stylé mdr", BetaLanguage::En),
        BetaLanguage::Fr
    );
    assert_eq!(
        detect_language_from_text("Hallo Digga, richtig krass!", BetaLanguage::En),
        BetaLanguage::De
    );

    // Auto-detected Korean -> French should be rejected as non-English-pivoted pair.
    let err = resolve_and_validate_pair("req-auto-bad", "auto", "fr", "오늘 느좋 카페 다녀옴")
        .expect_err("expected auto(ko) -> fr to be rejected");
    assert_eq!(err.code(), "UNSUPPORTED_LANGUAGE_PAIR");
}

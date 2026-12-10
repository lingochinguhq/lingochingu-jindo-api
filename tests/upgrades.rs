use std::collections::HashMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use axum::Router;
use axum::body::Body;
use axum::extract::Query;
use axum::http::{HeaderMap, Request, StatusCode, header};
use axum::response::IntoResponse;
use axum::routing::{get, post};
use base64::Engine;
use base64::engine::general_purpose::STANDARD as BASE64_STANDARD;
use http_body_util::BodyExt;
use serde_json::{Value, json};
use tokio::net::TcpListener;
use tower::ServiceExt;

use lingo_chingu_api::clients::gemini::{
    GeminiClient, InlineMedia, LlmSynthesizer, SynthesisInput,
};
use lingo_chingu_api::clients::search::{
    BaiduSearchConnector, LocalSearchRouter, NaverSearchConnector, RegionalSearchConnector,
    RegionalWebSlangConnector, SerpSearchConfig,
};
use lingo_chingu_api::config::{AppConfig, SerpSearchProvider};
use lingo_chingu_api::domain::languages::BetaLanguage;
use lingo_chingu_api::domain::models::Surface;
use lingo_chingu_api::services::pipeline::{
    MAX_VISION_IMAGE_BYTES, fetch_inline_media_batch, fetch_single_inline_image,
};
use lingo_chingu_api::{build_app, build_app_state, build_standalone_router};

async fn read_json(body: Body) -> Value {
    let bytes = body
        .collect()
        .await
        .expect("failed to collect response body")
        .to_bytes();
    serde_json::from_slice(&bytes).expect("response body was not valid JSON")
}

async fn spawn_test_server(router: Router) -> String {
    let listener = TcpListener::bind("127.0.0.1:0")
        .await
        .expect("failed to bind ephemeral port");
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        axum::serve(listener, router).await.unwrap();
    });
    format!("http://{addr}")
}

#[test]
fn search_router_routes_all_7_beta_languages_to_expected_regional_engines() {
    let http = reqwest::Client::new();
    let router = LocalSearchRouter::from_config(&AppConfig::default(), http);

    let expected = [
        (BetaLanguage::Ko, "naver"),
        (BetaLanguage::Zh, "baidu"),
        (BetaLanguage::Ja, "yahoo_chiebukuro_jp"),
        (BetaLanguage::Es, "regional_web_es"),
        (BetaLanguage::Fr, "regional_web_fr"),
        (BetaLanguage::Ar, "regional_web_ar"),
        (BetaLanguage::De, "gutefrage_de"),
    ];

    for (lang, engine) in expected {
        let connector = router
            .connector_for(lang)
            .unwrap_or_else(|| panic!("expected connector registered for {lang}"));
        assert_eq!(connector.engine_name(), engine, "engine mismatch for {lang}");
        assert_eq!(connector.supported_language(), lang);
    }
}

#[test]
fn regional_web_and_baidu_connectors_build_exact_site_boosted_queries_and_locales() {
    let http = reqwest::Client::new();

    // Chinese (Baidu direct + SERP Zhihu/Baike fallback)
    assert_eq!(
        BaiduSearchConnector::direct_baidu_query("绝绝子"),
        "绝绝子 什么意思 网络用语"
    );
    assert_eq!(
        BaiduSearchConnector::serp_fallback_query("绝绝子"),
        "(site:zhihu.com OR site:baike.baidu.com) \"绝绝子\" 什么意思"
    );

    // Google-default markets (ja, es, fr, ar, de)
    let cases = [
        (
            BetaLanguage::Ja,
            "草",
            "(site:chiebukuro.yahoo.co.jp OR site:dic.pixiv.net) \"草\" 意味",
            ("jp", "ja"),
            None,
        ),
        (
            BetaLanguage::Es,
            "chido",
            "(site:asihablamos.com OR site:rae.es) \"chido\" significado jerga",
            ("mx", "es"),
            None,
        ),
        (
            BetaLanguage::Es,
            "chido",
            "(site:asihablamos.com OR site:rae.es) \"chido\" significado jerga",
            ("es", "es"),
            Some("madrid"),
        ),
        (
            BetaLanguage::Fr,
            "chelou",
            "(site:jeuxvideo.com OR site:dico2rue.com) \"chelou\" signification argot",
            ("fr", "fr"),
            None,
        ),
        (
            BetaLanguage::Ar,
            "فلة",
            "(site:ar.mo3jam.com OR site:x.com) \"فلة\" معنى بالعامية",
            ("sa", "ar"),
            None,
        ),
        (
            BetaLanguage::Ar,
            "فلة",
            "(site:ar.mo3jam.com OR site:x.com) \"فلة\" معنى بالعامية",
            ("eg", "ar"),
            Some("cairo"),
        ),
        (
            BetaLanguage::De,
            "krass",
            "(site:gutefrage.net OR site:reddit.com/r/de) \"krass\" Bedeutung Jugendwort",
            ("de", "de"),
            None,
        ),
    ];

    for (lang, term, expected_query, expected_locale, hint) in cases {
        let conn = RegionalWebSlangConnector::new(
            lang,
            http.clone(),
            None,
            SerpSearchProvider::Serper,
            SerpSearchProvider::Serper.default_base_url().to_string(),
        );
        assert_eq!(conn.localized_query(term), expected_query);
        assert_eq!(conn.locale_params(hint), expected_locale);
    }
}

#[tokio::test]
async fn naver_connector_cascades_encyc_to_concurrent_kin_and_blog_with_sort_sim() {
    let kin_hits = Arc::new(AtomicUsize::new(0));
    let blog_hits = Arc::new(AtomicUsize::new(0));
    let kin_hits_clone = Arc::clone(&kin_hits);
    let blog_hits_clone = Arc::clone(&blog_hits);

    let mock_naver = Router::new()
        .route(
            "/encyc.json",
            get(|Query(params): Query<HashMap<String, String>>| async move {
                assert_eq!(params.get("display").map(String::as_str), Some("3"));
                assert_eq!(params.get("sort").map(String::as_str), Some("sim"));
                axum::Json(json!({ "items": [] }))
            }),
        )
        .route(
            "/kin.json",
            get(move |Query(params): Query<HashMap<String, String>>| {
                let hits = Arc::clone(&kin_hits_clone);
                async move {
                    hits.fetch_add(1, Ordering::SeqCst);
                    assert_eq!(params.get("query").map(String::as_str), Some("느좋 뜻"));
                    assert_eq!(params.get("display").map(String::as_str), Some("3"));
                    assert_eq!(params.get("sort").map(String::as_str), Some("sim"));
                    axum::Json(json!({
                        "items": [{
                            "title": "<b>느좋</b> 무슨 뜻인가요?",
                            "description": "<b>느좋</b>은 &quot;느낌 좋다&quot;의 줄임말입니다."
                        }]
                    }))
                }
            }),
        )
        .route(
            "/blog.json",
            get(move |Query(params): Query<HashMap<String, String>>| {
                let hits = Arc::clone(&blog_hits_clone);
                async move {
                    hits.fetch_add(1, Ordering::SeqCst);
                    assert_eq!(params.get("query").map(String::as_str), Some("느좋 뜻"));
                    assert_eq!(params.get("display").map(String::as_str), Some("3"));
                    assert_eq!(params.get("sort").map(String::as_str), Some("sim"));
                    axum::Json(json!({
                        "items": [{
                            "title": "블로그 정리",
                            "description": "<b>느좋</b> 카페 추천"
                        }]
                    }))
                }
            }),
        );

    let base_url = spawn_test_server(mock_naver).await;
    let connector = NaverSearchConnector::new(
        reqwest::Client::new(),
        base_url,
        Some("test-id".to_string()),
        Some("test-secret".to_string()),
        SerpSearchConfig::default(),
    );

    let decoded = connector
        .lookup_slang("느좋", None)
        .await
        .expect("lookup failed")
        .expect("expected decoded slang");

    assert_eq!(decoded.term, "느좋");
    assert_eq!(decoded.source, "naver_live_lookup");
    assert_eq!(decoded.meaning, "느좋은 \"느낌 좋다\"의 줄임말입니다.");
    assert!(!decoded.meaning.contains("<b>"));
    assert_eq!(kin_hits.load(Ordering::SeqCst), 1);
    assert_eq!(blog_hits.load(Ordering::SeqCst), 1);
}

#[tokio::test]
async fn naver_connector_falls_back_to_korean_serp_when_naver_keys_unset() {
    let mock_serper = Router::new().route(
        "/search",
        post(|headers: HeaderMap, axum::Json(body): axum::Json<Value>| async move {
            assert_eq!(
                headers.get("X-API-KEY").and_then(|v| v.to_str().ok()),
                Some("serper-kr-key")
            );
            assert_eq!(body["gl"], "kr");
            assert_eq!(body["hl"], "ko");
            assert_eq!(
                body["q"],
                "(site:kin.naver.com OR site:blog.naver.com OR site:namu.wiki) \"느좋\" 뜻"
            );
            axum::Json(json!({
                "organic": [{
                    "title": "느좋 - 나무위키",
                    "snippet": "<b>느좋</b>은 <b>느낌 좋다</b>의 줄임말로 분위기나 감성이 좋을 때 쓰는 신조어다."
                }]
            }))
        }),
    );

    let serp_url = format!("{}/search", spawn_test_server(mock_serper).await);

    // Verify router wiring via AppConfig marks Naver connector live with SERP key alone
    let cfg = AppConfig {
        serp_search_api_key: Some("serper-kr-key".to_string()),
        serp_search_provider: SerpSearchProvider::Serper,
        serp_search_base_url: serp_url,
        ..AppConfig::default()
    };
    let router = LocalSearchRouter::from_config(&cfg, reqwest::Client::new());
    assert_eq!(router.naver_status(), "live");

    let ko_connector = router
        .connector_for(BetaLanguage::Ko)
        .expect("expected Korean connector");
    assert_eq!(ko_connector.engine_name(), "naver");
    assert!(ko_connector.is_live());

    let decoded = ko_connector
        .lookup_slang("느좋", None)
        .await
        .expect("lookup failed")
        .expect("expected SERP fallback result");

    assert_eq!(decoded.term, "느좋");
    assert_eq!(decoded.source, "naver_serp_lookup");
    assert_eq!(
        decoded.meaning,
        "느좋은 느낌 좋다의 줄임말로 분위기나 감성이 좋을 때 쓰는 신조어다."
    );
    assert!(!decoded.meaning.contains("<b>"));
}

#[tokio::test]
async fn baidu_connector_cascades_to_serp_zhihu_baike_when_baidu_key_unset() {
    let mock_serper = Router::new().route(
        "/search",
        post(|headers: HeaderMap, axum::Json(body): axum::Json<Value>| async move {
            assert_eq!(
                headers.get("X-API-KEY").and_then(|v| v.to_str().ok()),
                Some("serper-test-key")
            );
            assert_eq!(
                body["q"],
                "(site:zhihu.com OR site:baike.baidu.com) \"绝绝子\" 什么意思"
            );
            assert_eq!(body["gl"], "cn");
            assert_eq!(body["hl"], "zh-cn");
            axum::Json(json!({
                "organic": [{
                    "title": "绝绝子是什么意思 - 知乎",
                    "snippet": "<b>绝绝子</b>是网络流行语，表示太绝了、非常好。"
                }]
            }))
        }),
    );

    let serp_url = format!("{}/search", spawn_test_server(mock_serper).await);
    let connector = BaiduSearchConnector::new(
        reqwest::Client::new(),
        None,
        "https://unused.baidu.invalid".to_string(),
        Some("serper-test-key".to_string()),
        SerpSearchProvider::Serper,
        serp_url,
    );

    assert_eq!(connector.engine_name(), "baidu");
    assert!(connector.is_live());

    let decoded = connector
        .lookup_slang("绝绝子", None)
        .await
        .expect("lookup failed")
        .expect("expected decoded slang");

    assert_eq!(decoded.term, "绝绝子");
    assert_eq!(decoded.source, "baidu_serp_lookup");
    assert_eq!(decoded.meaning, "绝绝子是网络流行语，表示太绝了、非常好。");
}

#[tokio::test]
async fn regional_web_connector_supports_both_serper_and_brave_providers() {
    let mock_server = Router::new()
        .route(
            "/serper",
            post(|headers: HeaderMap, axum::Json(body): axum::Json<Value>| async move {
                assert_eq!(
                    headers.get("X-API-KEY").and_then(|v| v.to_str().ok()),
                    Some("serper-key")
                );
                assert_eq!(body["gl"], "jp");
                assert_eq!(body["hl"], "ja");
                assert_eq!(
                    body["q"],
                    "(site:chiebukuro.yahoo.co.jp OR site:dic.pixiv.net) \"エモい\" 意味"
                );
                axum::Json(json!({
                    "organic": [{
                        "snippet": "<b>エモい</b>は感情が揺さぶられる様子を表す言葉。"
                    }]
                }))
            }),
        )
        .route(
            "/brave",
            get(|headers: HeaderMap, Query(params): Query<HashMap<String, String>>| async move {
                assert_eq!(
                    headers
                        .get("X-Subscription-Token")
                        .and_then(|v| v.to_str().ok()),
                    Some("brave-key")
                );
                assert_eq!(params.get("country").map(String::as_str), Some("de"));
                assert_eq!(params.get("search_lang").map(String::as_str), Some("de"));
                assert_eq!(
                    params.get("q").map(String::as_str),
                    Some("(site:gutefrage.net OR site:reddit.com/r/de) \"krass\" Bedeutung Jugendwort")
                );
                axum::Json(json!({
                    "web": {
                        "results": [{
                            "description": "<b>krass</b> bedeutet beeindruckend oder heftig."
                        }]
                    }
                }))
            }),
        );

    let base = spawn_test_server(mock_server).await;

    let ja_serper = RegionalWebSlangConnector::new(
        BetaLanguage::Ja,
        reqwest::Client::new(),
        Some("serper-key".to_string()),
        SerpSearchProvider::Serper,
        format!("{base}/serper"),
    );
    let ja_res = ja_serper
        .lookup_slang("エモい", None)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(ja_res.source, "yahoo_chiebukuro_jp_live");
    assert!(!ja_res.meaning.contains("<b>"));

    let de_brave = RegionalWebSlangConnector::new(
        BetaLanguage::De,
        reqwest::Client::new(),
        Some("brave-key".to_string()),
        SerpSearchProvider::Brave,
        format!("{base}/brave"),
    );
    let de_res = de_brave
        .lookup_slang("krass", None)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(de_res.source, "gutefrage_de_live");
    assert_eq!(de_res.meaning, "krass bedeutet beeindruckend oder heftig.");
}

#[tokio::test]
async fn all_7_beta_regional_slang_engines_trigger_over_http() {
    let app = build_standalone_router()
        .await
        .expect("failed to build standalone router");

    let cases = [
        ("ko", "오늘 갓생 살았다", "naver", "갓생"),
        ("zh", "这波操作绝绝子", "baidu", "绝绝子"),
        ("ja", "この動画マジでエモい", "yahoo_chiebukuro_jp", "エモい"),
        ("es", "Qué chido quedó este video pana", "regional_web_es", "chido"),
        ("fr", "C'est trop chelou cette histoire mdr", "regional_web_fr", "chelou"),
        ("ar", "الأجواء اليوم فلة والله", "regional_web_ar", "فلة"),
        ("de", "Digga das Setup ist richtig krass", "gutefrage_de", "krass"),
    ];

    for (src, text, expected_engine, expected_term) in cases {
        let payload = json!({
            "source_lang": src,
            "target_lang": "en",
            "surface": "comment",
            "content": { "text": text },
            "options": {
                "enable_local_search": true,
                "include_cultural_notes": true,
                "fallback_mode": "literal"
            }
        });

        let resp = app
            .clone()
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/v1/translations")
                    .header("content-type", "application/json")
                    .body(Body::from(payload.to_string()))
                    .unwrap(),
            )
            .await
            .unwrap();

        assert_eq!(resp.status(), StatusCode::OK, "failed for source {src}");
        let body = read_json(resp.into_body()).await;
        let intel = &body["data"]["intelligence"];
        assert_eq!(intel["local_search_triggered"], true, "source {src}");
        assert_eq!(intel["search_engine_used"], expected_engine, "source {src}");
        let slang = intel["decoded_slang"].as_array().unwrap();
        assert!(
            slang.iter().any(|s| s["term"] == expected_term),
            "expected term '{expected_term}' for source {src}, got {slang:?}"
        );
    }
}

#[test]
fn gemini_request_serializes_text_and_vision_inline_data_parts() {
    let input = SynthesisInput {
        source_lang: BetaLanguage::Ko,
        target_lang: BetaLanguage::En,
        surface: Surface::PostCaption,
        original_text: "이 카페 진짜 느좋이다".to_string(),
        persona_and_thread_prompt: "Creator Persona: handle=@seoul".to_string(),
        visual_summary: Some("Grounded on 2 images".to_string()),
        inline_media: vec![
            InlineMedia {
                mime_type: "image/jpeg".to_string(),
                base64_data: "aGVsbG8=".to_string(),
            },
            InlineMedia {
                mime_type: "image/webp".to_string(),
                base64_data: "d29ybGQ=".to_string(),
            },
        ],
        decoded_slang: vec![],
        include_cultural_notes: true,
        fallback_mode: "literal".to_string(),
    };

    let req = GeminiClient::build_generate_request(&input);
    let json_val = serde_json::to_value(&req).expect("failed to serialize Gemini request");
    let parts = json_val["contents"][0]["parts"]
        .as_array()
        .expect("contents[0].parts must be array");

    assert_eq!(json_val["contents"][0]["role"], "user");
    assert_eq!(parts.len(), 3);
    assert!(parts[0]["text"].is_string());
    assert_eq!(parts[1]["inlineData"]["mimeType"], "image/jpeg");
    assert_eq!(parts[1]["inlineData"]["data"], "aGVsbG8=");
    assert_eq!(parts[2]["inlineData"]["mimeType"], "image/webp");
    assert_eq!(parts[2]["inlineData"]["data"], "d29ybGQ=");
}

#[tokio::test]
async fn gemini_client_fails_over_on_503_and_parses_thinking_fenced_json() {
    let mock_gemini = Router::new()
        .route(
            "/models/gemini-4-hydrogen:generateContent",
            post(|| async {
                (
                    StatusCode::SERVICE_UNAVAILABLE,
                    axum::Json(json!({
                        "error": {
                            "code": 503,
                            "message": "This model is currently experiencing high demand.",
                            "status": "UNAVAILABLE"
                        }
                    })),
                )
            }),
        )
        .route(
            "/models/gemini-3.8-flash:generateContent",
            post(|headers: HeaderMap, axum::Json(body): axum::Json<Value>| async move {
                assert_eq!(
                    headers.get("x-goog-api-key").and_then(|v| v.to_str().ok()),
                    Some("AQ.Ab8RN6Test")
                );
                assert_eq!(body["contents"][0]["role"], "user");
                assert!(body["generationConfig"]["temperature"].is_null());
                axum::Json(json!({
                    "candidates": [{
                        "content": {
                            "parts": [
                                { "text": "internal reasoning...", "thought": true },
                                {
                                    "text": "```json\n{\"translated_text\":\"Immaculate vibes!\",\"literal_fallback\":\"Good feeling\",\"confidence_score\":0.95,\"tone\":\"playful_casual\",\"cultural_note\":\"느좋 is Korean slang.\"}\n```"
                                }
                            ]
                        }
                    }],
                    "usageMetadata": { "totalTokenCount": 142 }
                }))
            }),
        );

    let base_url = spawn_test_server(mock_gemini).await;
    let client = GeminiClient::new(
        reqwest::Client::new(),
        "AQ.Ab8RN6Test".to_string(),
        "gemini-4-hydrogen".to_string(),
        base_url,
    )
    .with_fallback_model(Some("gemini-3.8-flash".to_string()));

    let input = SynthesisInput {
        source_lang: BetaLanguage::Ko,
        target_lang: BetaLanguage::En,
        surface: Surface::PostCaption,
        original_text: "여기 진짜 느좋".to_string(),
        persona_and_thread_prompt: "No creator metadata".to_string(),
        visual_summary: None,
        inline_media: vec![],
        decoded_slang: vec![],
        include_cultural_notes: true,
        fallback_mode: "literal".to_string(),
    };

    let out = client
        .synthesize(&input)
        .await
        .expect("expected 503 failover to gemini-3.8-flash to succeed");
    assert_eq!(out.translated_text, "Immaculate vibes!");
    assert_eq!(out.literal_fallback, "Good feeling");
    assert_eq!(out.tokens_billed, 142);
    assert_eq!(out.cultural_note.as_deref(), Some("느좋 is Korean slang."));
}

#[tokio::test]
async fn vision_media_fetcher_enforces_mime_allowlist_size_limit_and_timeout_gracefully() {
    let png_bytes: Vec<u8> = vec![0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A];
    let webp_bytes: Vec<u8> = b"RIFF\x00\x00\x00\x00WEBP".to_vec();
    let png_clone = png_bytes.clone();
    let webp_clone = webp_bytes.clone();

    let mock_cdn = Router::new()
        .route(
            "/ok.png",
            get(move || {
                let bytes = png_clone.clone();
                async move { ([(header::CONTENT_TYPE, "image/png; charset=binary")], bytes) }
            }),
        )
        .route(
            "/ok.webp",
            get(move || {
                let bytes = webp_clone.clone();
                async move { ([(header::CONTENT_TYPE, "image/webp")], bytes) }
            }),
        )
        .route(
            "/vector.svg",
            get(|| async { ([(header::CONTENT_TYPE, "image/svg+xml")], "<svg/>") }),
        )
        .route(
            "/not-image.html",
            get(|| async { ([(header::CONTENT_TYPE, "text/html")], "<h1>nope</h1>") }),
        )
        .route(
            "/oversized.png",
            get(|| async {
                let huge = vec![0u8; MAX_VISION_IMAGE_BYTES + 1024];
                ([(header::CONTENT_TYPE, "image/png")], huge)
            }),
        )
        .route(
            "/slow.png",
            get(|| async {
                tokio::time::sleep(Duration::from_millis(2100)).await;
                ([(header::CONTENT_TYPE, "image/png")], vec![1u8, 2, 3]).into_response()
            }),
        );

    let base = spawn_test_server(mock_cdn).await;
    let client = reqwest::Client::new();

    // Concurrent batch fetches at most 2 images even when 3 URLs are passed
    let batch = fetch_inline_media_batch(
        &client,
        &[
            format!("{base}/ok.png"),
            format!("{base}/ok.webp"),
            format!("{base}/ok.png"),
        ],
    )
    .await;
    assert_eq!(batch.len(), 2);
    assert_eq!(batch[0].mime_type, "image/png");
    assert_eq!(batch[0].base64_data, BASE64_STANDARD.encode(&png_bytes));
    assert_eq!(batch[1].mime_type, "image/webp");
    assert_eq!(batch[1].base64_data, BASE64_STANDARD.encode(&webp_bytes));

    // Rejects unsupported MIME types (`image/svg+xml` and `text/html`) gracefully
    assert!(
        fetch_single_inline_image(&client, &format!("{base}/vector.svg"))
            .await
            .is_none()
    );
    assert!(
        fetch_single_inline_image(&client, &format!("{base}/not-image.html"))
            .await
            .is_none()
    );

    // Rejects > 4 MiB body gracefully
    assert!(
        fetch_single_inline_image(&client, &format!("{base}/oversized.png"))
            .await
            .is_none()
    );

    // Times out > 1.5s gracefully while still returning the fast sibling concurrently
    let mixed = fetch_inline_media_batch(
        &client,
        &[format!("{base}/ok.png"), format!("{base}/slow.png")],
    )
    .await;
    assert_eq!(mixed.len(), 1);
    assert_eq!(mixed[0].mime_type, "image/png");
}

#[tokio::test]
async fn bearer_auth_protects_v1_routes_while_keeping_health_and_openapi_public() {
    let config = AppConfig {
        api_keys: vec![
            "jindo_live_key_alpha".to_string(),
            "jindo_live_key_beta".to_string(),
        ],
        ..AppConfig::default()
    };
    let app = build_app(config).await.expect("failed to build auth app");

    // Public endpoints work without Authorization header
    let health_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method("GET")
                .uri("/health")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(health_resp.status(), StatusCode::OK);

    let openapi_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method("GET")
                .uri("/openapi.json")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(openapi_resp.status(), StatusCode::OK);

    let payload = json!({
        "source_lang": "en",
        "target_lang": "ko",
        "surface": "comment",
        "content": { "text": "Hello Jindo!" }
    });

    // Missing Authorization header -> 401 UNAUTHORIZED
    let missing_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/v1/translations")
                .header("content-type", "application/json")
                .body(Body::from(payload.to_string()))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(missing_resp.status(), StatusCode::UNAUTHORIZED);
    let missing_body = read_json(missing_resp.into_body()).await;
    assert_eq!(missing_body["success"], false);
    assert_eq!(missing_body["error"]["code"], "UNAUTHORIZED");
    assert_eq!(missing_body["error"]["fallback_available"], false);

    // Invalid Bearer token -> 401 UNAUTHORIZED
    let bad_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/v1/translations")
                .header("content-type", "application/json")
                .header(header::AUTHORIZATION, "Bearer wrong_key")
                .body(Body::from(payload.to_string()))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(bad_resp.status(), StatusCode::UNAUTHORIZED);
    let bad_body = read_json(bad_resp.into_body()).await;
    assert_eq!(bad_body["error"]["code"], "UNAUTHORIZED");

    // Valid Bearer token -> 200 OK
    let ok_resp = app
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/v1/translations")
                .header("content-type", "application/json")
                .header(header::AUTHORIZATION, "Bearer jindo_live_key_beta")
                .body(Body::from(payload.to_string()))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(ok_resp.status(), StatusCode::OK);
    let ok_body = read_json(ok_resp.into_body()).await;
    assert_eq!(ok_body["success"], true);
}

#[tokio::test]
async fn strict_infra_fails_fast_when_redis_or_postgres_missing_or_unreachable() {
    let missing_cfg = AppConfig {
        strict_infra: true,
        ..AppConfig::default()
    };
    let err = build_app_state(missing_cfg)
        .await
        .err()
        .expect("expected strict_infra startup failure when REDIS_URL is missing");
    assert!(
        err.to_string().contains("STRICT_INFRA=true"),
        "unexpected error: {err}"
    );

    let bad_redis_cfg = AppConfig {
        strict_infra: true,
        redis_url: Some("redis://127.0.0.1:1".to_string()),
        database_url: Some("postgres://invalid:invalid@127.0.0.1:1/jindo".to_string()),
        ..AppConfig::default()
    };
    let err = build_app_state(bad_redis_cfg)
        .await
        .err()
        .expect("expected strict_infra startup failure on unreachable Redis");
    assert!(
        err.to_string().contains("STRICT_INFRA=true"),
        "unexpected error: {err}"
    );
}

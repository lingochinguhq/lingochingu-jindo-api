use axum::body::Body;
use axum::http::{Request, StatusCode};
use http_body_util::BodyExt;
use serde_json::{Value, json};
use tower::ServiceExt;

use lingo_chingu_api::build_standalone_router;

async fn read_json(body: Body) -> Value {
    let bytes = body
        .collect()
        .await
        .expect("failed to collect response body")
        .to_bytes();
    serde_json::from_slice(&bytes).expect("response body was not valid JSON")
}

#[tokio::test]
async fn health_endpoint_reports_beta_language_matrix() {
    let app = build_standalone_router()
        .await
        .expect("failed to build standalone router");

    let response = app
        .oneshot(
            Request::builder()
                .method("GET")
                .uri("/health")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();

    assert_eq!(response.status(), StatusCode::OK);
    let body = read_json(response.into_body()).await;
    assert_eq!(body["status"], "ok");
    assert_eq!(body["service"], "jindo");
    assert_eq!(body["supported_pair_count"], 14);
    assert_eq!(body["beta_languages"].as_array().unwrap().len(), 8);
    assert_eq!(body["providers"]["llm_provider"], "gemini_mock");
    assert_eq!(body["providers"]["cache_backend"], "in_memory_mock");
    assert_eq!(body["providers"]["database_backend"], "in_memory_mock");
}

#[tokio::test]
async fn openapi_endpoint_exposes_schema() {
    let app = build_standalone_router()
        .await
        .expect("failed to build standalone router");

    let response = app
        .oneshot(
            Request::builder()
                .method("GET")
                .uri("/openapi.json")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();

    assert_eq!(response.status(), StatusCode::OK);
    let doc = read_json(response.into_body()).await;
    assert!(doc["paths"]["/health"].is_object());
    assert!(doc["paths"]["/v1/translations"].is_object());
    assert!(doc["components"]["schemas"]["TranslationRequest"].is_object());
    assert!(doc["components"]["schemas"]["TranslationSuccessResponse"].is_object());
}

#[tokio::test]
async fn all_14_valid_beta_language_combinations_succeed_over_http() {
    let app = build_standalone_router()
        .await
        .expect("failed to build standalone router");

    let cases = [
        ("en", "zh", "This street food drop is insane!"),
        ("zh", "en", "这波操作简直绝绝子"),
        ("en", "ko", "Morning run done, feeling energized!"),
        ("ko", "en", "오늘 갓생 루틴 완벽하게 끝냄"),
        ("en", "ja", "That edit went viral overnight"),
        ("ja", "en", "推しの新曲がバズって最高"),
        ("en", "es", "Weekend vibes in Madrid"),
        ("es", "en", "¡Qué buena vibra en el concierto!"),
        ("en", "fr", "Fresh autumn lookbook out now"),
        ("fr", "en", "Franchement cette tenue est incroyable"),
        ("en", "ar", "Sunset coffee by the sea"),
        ("ar", "en", "أجواء رائعة على البحر اليوم"),
        ("en", "de", "Behind the scenes from Berlin"),
        ("de", "en", "Richtig starkes Setup heute"),
    ];

    for (src, tgt, text) in cases {
        let payload = json!({
            "source_lang": src,
            "target_lang": tgt,
            "surface": "post_caption",
            "content": {
                "text": text
            }
        });

        let response = app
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

        assert_eq!(
            response.status(),
            StatusCode::OK,
            "expected 200 OK for {src} -> {tgt}"
        );
        let body = read_json(response.into_body()).await;
        assert_eq!(body["success"], true);
        assert_eq!(body["data"]["detected_source_lang"], src);
        assert_eq!(body["data"]["target_lang"], tgt);
        assert!(body["data"]["translated_text"].as_str().is_some());
    }
}

#[tokio::test]
async fn unsupported_pair_fr_to_ko_returns_400_with_exact_error_schema() {
    let app = build_standalone_router()
        .await
        .expect("failed to build standalone router");

    let payload = json!({
        "request_id": "req-unsupported-001",
        "source_lang": "fr",
        "target_lang": "ko",
        "surface": "comment",
        "content": {
            "text": "C'est trop bien!"
        }
    });

    let response = app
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

    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    let body = read_json(response.into_body()).await;

    assert_eq!(body["success"], false);
    assert_eq!(body["request_id"], "req-unsupported-001");
    assert_eq!(body["error"]["code"], "UNSUPPORTED_LANGUAGE_PAIR");
    assert!(body["error"]["message"].as_str().unwrap().contains("fr"));
    assert!(body["error"]["message"].as_str().unwrap().contains("ko"));
    assert_eq!(body["error"]["fallback_available"], false);
}

#[tokio::test]
async fn end_to_end_translation_returns_exact_schema_with_multimodal_search_and_cache() {
    let app = build_standalone_router()
        .await
        .expect("failed to build standalone router");

    let payload = json!({
        "target_lang": "en",
        "surface": "post_caption",
        "content": {
            "text": "오늘 갓생 루틴 성공! 이 카페 진짜 느좋이다",
            "media": [
                {
                    "type": "video",
                    "url": "https://cdn.example.com/reels/seoul-morning.mp4",
                    "thumbnail_url": "https://cdn.example.com/reels/seoul-morning.jpg",
                    "audio_transcript": "아침 6시에 일어나서 러닝하고 성수동 카페 왔어요"
                }
            ]
        },
        "creator": {
            "platform_user_id": "ig_987654",
            "handle": "@seoul_runner",
            "bio": "Seoul lifestyle & fitness vlogger",
            "niche_tags": ["fitness", "lifestyle", "seoul_cafes"]
        },
        "thread_context": {
            "parent_text": "Starting my 30-day morning routine challenge",
            "top_comments": ["Drop the cafe name!", "So inspiring"]
        },
        "options": {
            "enable_local_search": true,
            "include_cultural_notes": true,
            "fallback_mode": "literal"
        }
    });

    // First call: cache miss -> Step B visual grounding + Step C Naver slang search + Gemini mock synthesis
    let first_resp = app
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

    assert_eq!(first_resp.status(), StatusCode::OK);
    let first_body = read_json(first_resp.into_body()).await;

    // Exact top-level schema verification
    assert_eq!(first_body["success"], true);
    let generated_req_id = first_body["request_id"]
        .as_str()
        .expect("request_id must be generated UUID");
    assert!(uuid::Uuid::parse_str(generated_req_id).is_ok());

    // Exact data schema verification
    let data = &first_body["data"];
    assert_eq!(data["detected_source_lang"], "ko");
    assert_eq!(data["target_lang"], "en");
    assert!(!data["translated_text"].as_str().unwrap().is_empty());
    assert!(!data["literal_fallback"].as_str().unwrap().is_empty());
    let confidence = data["confidence_score"].as_f64().unwrap();
    assert!((0.0..=1.0).contains(&confidence));
    assert!(!data["tone"].as_str().unwrap().is_empty());

    // Exact intelligence schema verification
    let intel = &data["intelligence"];
    assert_eq!(intel["visual_grounding_used"], true);
    assert!(
        intel["visual_summary"]
            .as_str()
            .unwrap()
            .contains("audio transcript")
    );
    assert_eq!(intel["local_search_triggered"], true);
    assert_eq!(intel["search_engine_used"], "naver");

    let decoded_slang = intel["decoded_slang"].as_array().unwrap();
    assert!(
        decoded_slang.iter().any(|item| item["term"] == "갓생"),
        "expected '갓생' to be decoded"
    );
    assert!(
        decoded_slang.iter().any(|item| item["term"] == "느좋"),
        "expected '느좋' to be decoded"
    );
    for entry in decoded_slang {
        assert!(entry["term"].is_string());
        assert!(entry["meaning"].is_string());
        assert!(entry["source"].is_string());
    }
    assert!(intel["cultural_note"].is_string());

    // Exact meta schema verification
    let meta = &first_body["meta"];
    assert_eq!(meta["cache_hit"], false);
    assert!(meta["latency_ms"].is_u64());
    assert!(meta["tokens_billed"].as_u64().unwrap() > 0);

    // Second identical call (same text + creator_id + target_lang): Step A cache hit!
    let second_resp = app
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

    assert_eq!(second_resp.status(), StatusCode::OK);
    let second_body = read_json(second_resp.into_body()).await;
    assert_eq!(second_body["success"], true);
    assert_eq!(second_body["meta"]["cache_hit"], true);
    assert_eq!(second_body["meta"]["tokens_billed"], 0);
    assert_eq!(
        second_body["data"]["translated_text"],
        first_body["data"]["translated_text"]
    );
}

#[tokio::test]
async fn respects_disabled_local_search_and_cultural_notes_options() {
    let app = build_standalone_router()
        .await
        .expect("failed to build standalone router");

    let payload = json!({
        "request_id": "req-opts-001",
        "source_lang": "ko",
        "target_lang": "en",
        "surface": "dm",
        "content": {
            "text": "오늘 점메추 좀 해줘"
        },
        "options": {
            "enable_local_search": false,
            "include_cultural_notes": false,
            "fallback_mode": "literal"
        }
    });

    let response = app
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

    assert_eq!(response.status(), StatusCode::OK);
    let body = read_json(response.into_body()).await;
    assert_eq!(body["request_id"], "req-opts-001");
    assert_eq!(body["data"]["intelligence"]["local_search_triggered"], false);
    assert!(body["data"]["intelligence"]["search_engine_used"].is_null());
    assert!(body["data"]["intelligence"]["cultural_note"].is_null());
    assert_eq!(body["data"]["intelligence"]["visual_grounding_used"], false);
    assert!(body["data"]["intelligence"]["visual_summary"].is_null());
}

#[tokio::test]
async fn rejects_ssrf_media_urls_and_malformed_payloads_with_structured_errors() {
    let app = build_standalone_router()
        .await
        .expect("failed to build standalone router");

    // 1. SSRF loopback URL check
    let ssrf_payload = json!({
        "request_id": "req-ssrf-001",
        "source_lang": "en",
        "target_lang": "ko",
        "surface": "bio",
        "content": {
            "text": "Hello world",
            "media": [{
                "type": "image",
                "url": "http://127.0.0.1:8080/internal-metadata"
            }]
        }
    });

    let ssrf_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/v1/translations")
                .header("content-type", "application/json")
                .body(Body::from(ssrf_payload.to_string()))
                .unwrap(),
        )
        .await
        .unwrap();

    assert_eq!(ssrf_resp.status(), StatusCode::BAD_REQUEST);
    let ssrf_body = read_json(ssrf_resp.into_body()).await;
    assert_eq!(ssrf_body["success"], false);
    assert_eq!(ssrf_body["request_id"], "req-ssrf-001");
    assert_eq!(ssrf_body["error"]["code"], "INVALID_REQUEST");

    // 2. Malformed JSON check returns structured ApiErrorResponse
    let bad_json_resp = app
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/v1/translations")
                .header("content-type", "application/json")
                .body(Body::from("{invalid-json"))
                .unwrap(),
        )
        .await
        .unwrap();

    assert_eq!(bad_json_resp.status(), StatusCode::BAD_REQUEST);
    let bad_body = read_json(bad_json_resp.into_body()).await;
    assert_eq!(bad_body["success"], false);
    assert_eq!(bad_body["error"]["code"], "INVALID_REQUEST");
    assert!(uuid::Uuid::parse_str(bad_body["request_id"].as_str().unwrap()).is_ok());
}

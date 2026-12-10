# Jindo (`lingo_chingu_api`)

High-throughput, multimodal, creator-aware social media translation API built in Rust (`axum` 0.8 + `tokio` + `utoipa`). Designed to plug into social platforms (Instagram, TikTok, X) and power consumer middleware overlays with cultural slang decoding, persona preservation, and visual grounding.

## Architecture

```
src/
├── main.rs                    # Server bootstrap, tracing, and graceful SIGINT/SIGTERM shutdown
├── lib.rs                     # Shared AppState builder (live vs standalone mock provider wiring)
├── config.rs                  # Environment config with secret-redacting Debug output
├── error.rs                   # Unified ApiError (thiserror/anyhow) + Axum IntoResponse envelope
├── domain/
│   ├── models.rs              # Strict serde + utoipa::ToSchema API contract structs
│   └── languages.rs           # 7 English-pivoted bidirectional beta pairs (14 directions) + auto detection
├── storage/
│   ├── traits.rs              # Async TranslationCache & MetadataRepository trait boundaries
│   ├── memory.rs              # Standalone in-memory mock cache & repository
│   ├── redis_store.rs         # Live Redis implementation (redis::aio::ConnectionManager)
│   └── postgres_repo.rs       # Live PostgreSQL implementation (sqlx parameterized queries)
├── clients/
│   ├── gemini.rs              # LlmSynthesizer trait + live Gemini REST client + deterministic mock
│   └── search.rs              # RegionalSearchConnector trait + Naver (ko) + extensible zh/ja connectors
├── services/
│   └── pipeline.rs            # 3-tier execution flow using tokio::join!
└── api/
    ├── routes.rs              # Axum router + trace, timeout, CORS, gzip compression, body limits
    ├── handlers.rs            # /health, /v1/translations, /openapi.json + structured ApiJson extractor
    └── docs.rs                # utoipa OpenAPI 3.1 schema
```

### 3-Tier Translation Pipeline (`services/pipeline.rs`)

1. **Step A — Cache Lookup:** Computes SHA-256 hash of `(text + creator_id + target_lang)` and queries `TranslationCache` (Redis or in-memory mock) concurrently with Step B via `tokio::join!`. Cache hits return immediately with `cache_hit: true` and `tokens_billed: 0`.
2. **Step B — Multimodal & Persona Context:** Hydrates creator profiles (`handle`, `bio`, `niche_tags`), compresses `thread_context` (`parent_text`, `top_comments`), validates media URLs against SSRF targets, and builds visual/audio grounding summaries from `media` items.
3. **Step C — Confidence Gate & Local Search Router:** Checks slang caches (`Redis` + `PostgreSQL` concurrently), routes unrecognized regional internet slang through `LocalSearchRouter` (e.g., Naver Search API for `ko`, extensible connectors for `zh`/`ja`) when `options.enable_local_search` is `true`, caches newly learned terms, and synthesizes the final translation via Gemini (`gemini-4-hydrogen` / `gemini-4-neon` configurable).

## Beta Language Matrix (14 Bidirectional Combinations)

English (`en`) ↔:
- Chinese (`zh`)
- Korean (`ko`)
- Japanese (`ja`)
- Spanish (`es`)
- French (`fr`)
- Arabic (`ar`)
- German (`de`)

Unsupported pairs (such as `fr` → `ko`) are rejected with `400 Bad Request` and error code `UNSUPPORTED_LANGUAGE_PAIR`.

## Quickstart (Standalone / Mock Mode)

No live Redis, PostgreSQL, or API keys are required to run or test locally:

```bash
cp .env.example .env
cargo run
```

The server starts on `http://0.0.0.0:8080` with:
- `GET /health` — Service health, provider mode, and 14-pair beta language matrix
- `POST /v1/translations` — Creator-aware multimodal translation endpoint
- `GET /openapi.json` — Generated OpenAPI specification

### Example Request

```bash
curl -s http://localhost:8080/v1/translations \
  -H "Content-Type: application/json" \
  -d '{
    "source_lang": "auto",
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
      "niche_tags": ["fitness", "lifestyle"]
    },
    "options": {
      "enable_local_search": true,
      "include_cultural_notes": true,
      "fallback_mode": "literal"
    }
  }' | jq
```

## Verification

```bash
cargo check --all-targets
cargo test
```

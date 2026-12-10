# Jindo User Guide — Website Extension & API Key Setup

Jindo (`lingo_chingu_api`) is a creator-aware, multimodal social media translation system built in Rust. It consists of two parts:

1. **The Jindo API Server** — A high-throughput REST API (`POST /v1/translations`, `GET /health`, `GET /openapi.json`) powered by Google Gemini (text + Vision) and regional internet slang search connectors.
2. **The Jindo Browser Extension (`jindo-extension`)** — A Chrome Manifest V3 extension that adds a **"Translate with Jindo"** button and cultural breakdown overlay directly onto **Instagram** (`instagram.com`) and **X** (`x.com`).

This guide walks you through **which API keys to obtain and configure**, **how to run the API server**, **how to use Jindo on supported websites**, and **how to connect your own website or app to the API**.

---

## Table of Contents

1. [Supported Languages](#1-supported-languages)
2. [API Keys & Credentials You Need](#2-api-keys--credentials-you-need)
3. [Configuring Your `.env` File](#3-configuring-your-env-file)
4. [Running & Verifying the API Server](#4-running--verifying-the-api-server)
5. [Using Jindo on Websites (Chrome Extension)](#5-using-jindo-on-websites-chrome-extension)
6. [Integrating the API Into Your Own Website or App](#6-integrating-the-api-into-your-own-website-or-app)
7. [Troubleshooting](#7-troubleshooting)

---

## 1. Supported Languages

Jindo Beta supports **14 bidirectional translation directions** pivoted through **English (`en`)**:

| Code | Language | Supported Directions |
| :--- | :--- | :--- |
| `ko` | Korean (한국어) | `en ↔ ko` |
| `zh` | Chinese (中文) | `en ↔ zh` |
| `ja` | Japanese (日本語) | `en ↔ ja` |
| `es` | Spanish (Español) | `en ↔ es` |
| `fr` | French (Français) | `en ↔ fr` |
| `ar` | Arabic (العربية) | `en ↔ ar` |
| `de` | German (Deutsch) | `en ↔ de` |

You can also pass `"source_lang": "auto"` to let Jindo automatically detect the source language. Non-English pairs (such as `fr → ko`) are currently rejected with `400 UNSUPPORTED_LANGUAGE_PAIR`.

---

## 2. API Keys & Credentials You Need

You can run Jindo **immediately with zero API keys** in standalone mock mode to test the UI and API flow. To unlock **live AI translations, Vision image understanding, and real-time regional slang lookup**, configure the keys below.

### Quick Reference Table

| Environment Variable | Required? | Purpose | Where to Get It | Behavior If Left Blank |
| :--- | :--- | :--- | :--- | :--- |
| `GEMINI_API_KEY` | **Recommended** (for live AI) | Live translation, persona tone preservation, and image/thumbnail Vision grounding | [Google AI Studio](https://aistudio.google.com/apikey) | Runs deterministic offline mock mode (`gemini_mock`) |
| `SERP_SEARCH_API_KEY` | **Recommended** (for live slang) | Live regional slang & meme lookup across `ja`, `es`, `fr`, `ar`, `de` — plus live fallback for `ko` & `zh` | [Serper.dev](https://serper.dev/) (default) or [Brave Search API](https://api.search.brave.com/) | Uses built-in offline slang dictionary |
| `NAVER_CLIENT_ID` & `NAVER_CLIENT_SECRET` | Optional (`ko` boost) | Direct Korean slang lookups via Naver Encyclopedia, Knowledge iN, and Blogs | [Naver Developers](https://developers.naver.com/) | Falls back to `SERP_SEARCH_API_KEY` (`kin.naver.com`, `namu.wiki`), then offline dictionary |
| `BAIDU_API_KEY` | Optional (`zh` boost) | Direct Chinese internet slang lookups via Baidu Qianfan AI Search | [Baidu AI Cloud (Qianfan)](https://cloud.baidu.com/) | Falls back to `SERP_SEARCH_API_KEY` (`zhihu.com`, `baike.baidu.com`), then offline dictionary |
| `JINDO_API_KEYS` | Optional (Recommended for production) | Protects your `/v1/*` endpoints with Bearer token authentication | Generate your own secret token(s) | Open local dev mode (no auth header required) |
| `REDIS_URL` | Optional (Production) | Fast caching for repeated translations and decoded slang terms | Local Redis or hosted Redis (Upstash, Redis Cloud) | Uses in-memory cache (clears on restart) |
| `DATABASE_URL` | Optional (Production) | Persistent PostgreSQL storage for creator profiles & learned slang | Local PostgreSQL or hosted Postgres (Supabase, Neon, RDS) | Uses in-memory store (clears on restart) |

---

### Detailed Key Setup Instructions

#### A. Google Gemini API Key (`GEMINI_API_KEY`) — Core Translation & Vision
This is the primary key needed for live translations.
1. Go to [Google AI Studio](https://aistudio.google.com/apikey) and sign in with your Google account.
2. Click **Create API key** and copy the generated key.
3. Add it to `.env`:
   ```env
   GEMINI_API_KEY=your_gemini_api_key_here
   GEMINI_MODEL=gemini-3.8-flash
   GEMINI_FALLBACK_MODEL=gemini-3.5-flash-lite
   ```
   - `GEMINI_MODEL`: Primary model used for translation (`gemini-4-hydrogen`, `gemini-3.8-flash`, `gemini-3.6-flash`, or `gemini-3.5-flash-lite`).
   - `GEMINI_FALLBACK_MODEL`: Automatic failover model if the primary model returns HTTP `429` (rate limit) or `503` (high demand).

#### B. Regional Slang Search Key (`SERP_SEARCH_API_KEY`) — Best Single Key for All Languages
When a post contains unfamiliar internet slang or memes (below `SLANG_CONFIDENCE_THRESHOLD`, default `0.82`), Jindo searches regional cultural Q&A sites (Yahoo Chiebukuro & Pixiv for `ja`, AsíHablamos & RAE for `es`, Jeuxvideo & Dico2Rue for `fr`, Mo3jam for `ar`, Gutefrage for `de`, plus Naver/Namuwiki for `ko` and Zhihu/Baidu Baike for `zh`).

Choose **one** SERP provider:

- **Option 1: Serper (Default)**
  1. Sign up at [serper.dev](https://serper.dev/) and copy your API key from the dashboard.
  2. Set in `.env`:
     ```env
     SERP_SEARCH_PROVIDER=serper
     SERP_SEARCH_API_KEY=your_serper_api_key_here
     ```

- **Option 2: Brave Search API**
  1. Sign up at [Brave Search API](https://api.search.brave.com/) and create a subscription token.
  2. Set in `.env`:
     ```env
     SERP_SEARCH_PROVIDER=brave
     SERP_SEARCH_API_KEY=your_brave_subscription_token_here
     ```

#### C. Naver Open API (`NAVER_CLIENT_ID` & `NAVER_CLIENT_SECRET`) — Optional Direct Korean Lookup
For direct, low-latency Korean slang resolution via Naver Encyclopedia (`encyc.json`), Knowledge iN (`kin.json`), and Blogs (`blog.json`):
1. Log in to [Naver Developers](https://developers.naver.com/).
2. Register a new application (**Application → Register Application**) and enable the **Search (검색)** API.
3. Copy your **Client ID** and **Client Secret** into `.env`:
   ```env
   NAVER_CLIENT_ID=your_naver_client_id
   NAVER_CLIENT_SECRET=your_naver_client_secret
   ```

#### D. Baidu Qianfan API (`BAIDU_API_KEY`) — Optional Direct Chinese Lookup
For direct Chinese slang lookup via Baidu Search (`qianfan.baidubce.com/v2/ai_search/web_search`):
1. Sign in to [Baidu AI Cloud / Qianfan](https://cloud.baidu.com/) and create an API key with AI Search access.
2. Set in `.env`:
   ```env
   BAIDU_API_KEY=your_baidu_api_key
   ```

#### E. Jindo Bearer Auth Keys (`JINDO_API_KEYS`) — Securing Your API
To prevent unauthorized use of your Jindo server (especially when hosted online), generate one or more random secret keys:

```bash
# Generate a secure random key (Linux/macOS)
openssl rand -hex 32
```

Add one or multiple comma-separated keys to `.env`:
```env
JINDO_API_KEYS=your_generated_token_1,your_generated_token_2
```
> **Note:** Once `JINDO_API_KEYS` is set, every request to `POST /v1/translations` must include `Authorization: Bearer <token>`, and you must paste one of these tokens into the **Jindo Bearer API Key** field in the browser extension popup. `GET /health` and `GET /openapi.json` remain public.

#### F. Optional Storage Backends (`REDIS_URL` & `DATABASE_URL`)
- **Redis (`REDIS_URL`)**: Caches completed translations (`CACHE_TTL_SECS=3600`) and decoded slang (`SLANG_CACHE_TTL_SECS=86400`), reducing latency and LLM token billing (`tokens_billed: 0` on cache hits).
  ```env
  REDIS_URL=redis://127.0.0.1:6379
  ```
- **PostgreSQL (`DATABASE_URL`)**: Persists `creator_profiles` and `learned_slang` tables (tables are created automatically on startup).
  ```env
  DATABASE_URL=postgres://user:password@127.0.0.1:5432/jindo
  ```
- **`STRICT_INFRA=true`**: Set this in production if you want the server to fail fast on startup whenever Redis or PostgreSQL is unreachable (when `false`, it gracefully falls back to in-memory storage).

---

## 3. Configuring Your `.env` File

1. Copy the example configuration file in the project root:
   ```bash
   cp .env.example .env
   ```
2. Open `.env` in your editor and paste your keys. A typical live setup looks like:
   ```env
   HOST=0.0.0.0
   PORT=8080
   CORS_ALLOWED_ORIGINS=*

   # Optional: leave blank for open local dev, or set a secret token for auth
   JINDO_API_KEYS=my_secret_jindo_token

   # Core LLM & Vision
   GEMINI_API_KEY=AIza...your_key...
   GEMINI_MODEL=gemini-3.8-flash
   GEMINI_FALLBACK_MODEL=gemini-3.5-flash-lite

   # Live Regional Slang Search
   SERP_SEARCH_PROVIDER=serper
   SERP_SEARCH_API_KEY=your_serper_key

   # Optional Direct Regional Search
   NAVER_CLIENT_ID=
   NAVER_CLIENT_SECRET=
   BAIDU_API_KEY=

   # Optional Storage
   REDIS_URL=
   DATABASE_URL=
   ```
3. **Keep `.env` private** — never commit your `.env` file or real API keys to version control.

---

## 4. Running & Verifying the API Server

### Prerequisites
- [Rust toolchain](https://rustup.rs/) (`cargo` and `rustc`)

### Start the Server
From the repository root:

```bash
# Development mode
cargo run

# Or optimized release build
cargo run --release
```

The server starts on `http://0.0.0.0:8080` (configurable via `HOST` and `PORT`).

### Verify Active Providers
Check `/health` to confirm your API keys and backends were loaded correctly:

```bash
curl -s http://localhost:8080/health | jq
```

Look at the `providers` block in the response:
```json
{
  "status": "ok",
  "service": "jindo",
  "version": "0.1.0",
  "providers": {
    "llm_provider": "gemini_live",
    "llm_model": "gemini-3.8-flash",
    "search_naver": "live",
    "cache_backend": "in_memory",
    "database_backend": "in_memory"
  }
}
```
- `"llm_provider": "gemini_live"` confirms `GEMINI_API_KEY` is active (`"gemini_mock"` means mock mode).
- `"search_naver": "live"` confirms live Korean search is active via Naver keys or `SERP_SEARCH_API_KEY`.
- `"cache_backend"` / `"database_backend"` show `"redis"` / `"postgres"` when connected, or `"in_memory"` otherwise.

---

## 5. Using Jindo on Websites (Chrome Extension)

The Jindo browser extension injects contextual translation directly into **Instagram** (`https://www.instagram.com/*`) and **X** (`https://x.com/*`).

### Step 1: Build the Extension
Requires [Bun](https://bun.sh/) (prebuilt output is placed in `jindo-extension/dist/`):

```bash
cd jindo-extension
bun install
bun run build
```

### Step 2: Load the Extension in Chrome / Edge / Brave
1. Open your Chromium-based browser and navigate to `chrome://extensions` (or `edge://extensions` / `brave://extensions`).
2. Toggle **Developer mode** ON (top-right corner).
3. Click **Load unpacked**.
4. Select the `jindo-extension/dist` folder inside this repository.
5. Pin **Jindo — Contextual Social Translator** to your browser toolbar for quick access.

### Step 3: Configure the Extension Popup
Click the **Jindo** icon in your toolbar to open the settings popup:

1. **API Endpoint URL**:
   - Keep `http://localhost:8080` when running the server on your machine.
   - If you deployed Jindo to a remote server, enter your `https://...` URL. When you click **Save** or **Test Connection**, Chrome will ask permission to connect to that custom origin — click **Allow**.
2. **Jindo Bearer API Key**:
   - If you set `JINDO_API_KEYS` in your server's `.env`, paste one of those tokens here.
   - If you left `JINDO_API_KEYS` blank (local dev mode), leave this field empty.
   - Click the eye icon to verify what you typed.
3. **Target Language**:
   - Select the language you want social posts translated into (`English`, `Korean`, `Chinese`, `Japanese`, `Spanish`, `French`, `Arabic`, or `German`).
4. **Feature Toggles** (auto-saved immediately):
   - **Enable Local Slang Search**: Looks up unfamiliar regional memes and idioms via your configured search connectors.
   - **Show Cultural & Slang Breakdown**: Displays decoded slang pills, tone badges, and cultural context notes inside translation cards.
5. Click **Save**, then click **Test Connection**.
   - A green status badge (`Connected • gemini_live` or `Connected • gemini_mock`) along with latency and active provider chips confirms the extension can talk to your Jindo API server.

### Step 4: Translate Posts on Instagram & X
1. Open [Instagram](https://www.instagram.com/) or [X](https://x.com/) and browse your feed (refresh the tab if it was already open before installing the extension).
2. Beneath every post caption or tweet, you will see a **"Translate with Jindo"** pill button.
3. Click **"Translate with Jindo"**:
   - Jindo automatically captures the post text (preserving emojis), creator `@handle`, up to 2 attached images or video poster thumbnails (for Vision grounding), and visible top comments on Instagram.
   - The card matches the website's light or dark theme automatically.
4. **Reading & Using the Translation Card**:
   - **Header**: Displays the `JINDO` badge, detected language pair & tone (e.g., `KO → EN • expressive_casual`), latency / `Cached` status, and a collapse (`×`) button.
   - **Main Translation**: Natural, tone-preserving translation adapted to the creator's voice.
   - **Decoded Slang**: Pill badges breaking down internet slang terms, their meaning, and the source (`naver_live_lookup`, `baidu_serp_lookup`, etc.).
   - **Visual Grounding & Cultural Note**: Shows when attached images/thumbnails helped disambiguate the post, plus a highlighted cultural note explaining nuance.
   - **Footer Controls**:
     - **Original / Literal fallback**: Switch between the natural translation and the literal translation + original caption.
     - **Copy**: Copies the currently displayed translation to your clipboard.
     - **Re-translate**: Re-runs the translation request fresh.
   - Click **"Hide Jindo translation"** / **"Show Jindo translation"** on the pill button at any time to toggle the card.

---

## 6. Integrating the API Into Your Own Website or App

You can call Jindo directly from any web application, mobile app, or backend service.

### Endpoints

| Method | Path | Auth Required? | Description |
| :--- | :--- | :--- | :--- |
| `GET` | `/health` | No | Server status, supported beta language pairs, and active provider info |
| `GET` | `/openapi.json` | No | Full OpenAPI 3.1 JSON specification |
| `POST` | `/v1/translations` | Only if `JINDO_API_KEYS` is set | Contextual, multimodal social media translation (1 MiB max body) |

### Calling from a Website (CORS & Auth)
If your frontend website calls Jindo directly from a browser:
1. Restrict `CORS_ALLOWED_ORIGINS` in `.env` to your domain(s) in production:
   ```env
   CORS_ALLOWED_ORIGINS=https://yourwebsite.com,https://app.yourwebsite.com
   ```
2. **Security tip**: For public websites, proxy requests through your own backend server rather than exposing `JINDO_API_KEYS` in client-side browser code.

### `curl` Example

```bash
curl -s http://localhost:8080/v1/translations \
  -H "Content-Type: application/json" \
  -H "Authorization: Bearer my_secret_jindo_token" \
  -d '{
    "source_lang": "auto",
    "target_lang": "en",
    "surface": "post_caption",
    "content": {
      "text": "오늘 갓생 루틴 성공! 이 카페 진짜 느좋이다",
      "media": [
        {
          "type": "image",
          "url": "https://cdn.example.com/photos/seoul-cafe.jpg"
        }
      ]
    },
    "creator": {
      "platform_user_id": "ig_987654",
      "handle": "@seoul_runner",
      "bio": "Seoul lifestyle & fitness vlogger",
      "niche_tags": ["fitness", "lifestyle"]
    },
    "thread_context": {
      "parent_text": "Morning routine check-in!",
      "top_comments": ["성수동 어디 카페에요?"]
    },
    "options": {
      "enable_local_search": true,
      "include_cultural_notes": true,
      "fallback_mode": "literal"
    }
  }' | jq
```

*(Omit the `Authorization` header if `JINDO_API_KEYS` is left blank on your server.)*

### JavaScript / TypeScript (`fetch`) Example

```ts
const response = await fetch("http://localhost:8080/v1/translations", {
  method: "POST",
  headers: {
    "Content-Type": "application/json",
    // Include when JINDO_API_KEYS is configured on the server:
    Authorization: "Bearer my_secret_jindo_token",
  },
  body: JSON.stringify({
    source_lang: "auto",
    target_lang: "en",
    surface: "post_caption", // "post_caption" | "comment" | "dm" | "bio"
    content: {
      text: "오늘 갓생 루틴 성공! 이 카페 진짜 느좋이다",
    },
    options: {
      enable_local_search: true,
      include_cultural_notes: true,
      fallback_mode: "literal",
    },
  }),
});

const result = await response.json();
if (result.success) {
  console.log("Translation:", result.data.translated_text);
  console.log("Slang decoded:", result.data.intelligence.decoded_slang);
  console.log("Cultural note:", result.data.intelligence.cultural_note);
} else {
  console.error(result.error.code, result.error.message);
}
```

### Supported `surface` Values
- `post_caption` — Feed posts, Reels, tweets
- `comment` — Replies and comment threads
- `dm` — Direct messages
- `bio` — Creator profile bios

---

## 7. Troubleshooting

| Symptom / Error Code | Cause | Fix |
| :--- | :--- | :--- |
| `401 UNAUTHORIZED` | Server has `JINDO_API_KEYS` set, but the client/extension sent a missing or wrong Bearer token. | Copy an exact token from `JINDO_API_KEYS` in `.env` into the extension popup (**Jindo Bearer API Key**) or your `Authorization: Bearer <token>` header. |
| `400 UNSUPPORTED_LANGUAGE_PAIR` | Requested a pair that does not include English (e.g., `fr → ko`). | Set `target_lang` to `en` when translating non-English posts, or translate from `en` into `ko`, `zh`, `ja`, `es`, `fr`, `ar`, or `de`. |
| Extension shows **Offline** or `NETWORK_ERROR` | Jindo server is not running, URL is wrong, or Chrome blocked a custom host origin. | Confirm `cargo run` is active, check `http://localhost:8080/health`, and click **Test Connection** in the popup to approve host permissions for custom URLs. |
| Translations look generic / `/health` shows `gemini_mock` | `GEMINI_API_KEY` is missing or empty in `.env`, or the server wasn't restarted after editing `.env`. | Add your Google AI Studio key to `GEMINI_API_KEY` in `.env` and restart the Rust server. |
| `502 EXTERNAL_SERVICE_ERROR` | Gemini API rejected the key, model name is invalid, or rate limits were exceeded. | Verify `GEMINI_API_KEY` in Google AI Studio, confirm `GEMINI_MODEL` and `GEMINI_FALLBACK_MODEL` are valid, and check server logs (`RUST_LOG=lingo_chingu_api=debug`). |
| "Jindo was reloaded or updated. Refresh this tab to reconnect." | The Chrome extension was rebuilt or reloaded while an Instagram/X tab was open. | Refresh the Instagram or X browser tab. |
| "Translate with Jindo" button does not appear on Instagram/X | Tab was opened before loading the extension, or the post has no text caption (media-only). | Refresh the tab and ensure the extension is enabled on `chrome://extensions`. |

use std::fmt;
use std::net::SocketAddr;

use anyhow::{Context, Result};

/// Supported SERP search providers for region-targeted site-boosted slang lookup.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SerpSearchProvider {
    Serper,
    Brave,
}

impl SerpSearchProvider {
    pub fn parse(raw: &str) -> Result<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "serper" => Ok(Self::Serper),
            "brave" => Ok(Self::Brave),
            other => anyhow::bail!(
                "unsupported SERP_SEARCH_PROVIDER '{other}' (expected 'serper' or 'brave')"
            ),
        }
    }

    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Serper => "serper",
            Self::Brave => "brave",
        }
    }

    pub fn default_base_url(&self) -> &'static str {
        match self {
            Self::Serper => "https://google.serper.dev/search",
            Self::Brave => "https://api.search.brave.com/res/v1/web/search",
        }
    }
}

/// Runtime configuration loaded from environment variables (and optional `.env`).
///
/// Leaving external API keys or database URLs unset enables standalone/mock mode
/// so the server runs cleanly locally without external infrastructure unless
/// `STRICT_INFRA=true`.
#[derive(Clone)]
pub struct AppConfig {
    pub host: String,
    pub port: u16,
    pub request_timeout_secs: u64,
    pub cors_allowed_origins: String,

    // B2B Bearer API keys (empty disables auth for local standalone testing)
    pub api_keys: Vec<String>,
    // Fail fast on startup if Redis or PostgreSQL cannot connect
    pub strict_infra: bool,

    // Gemini LLM & Vision configuration
    pub gemini_api_key: Option<String>,
    pub gemini_model: String,
    pub gemini_fallback_model: Option<String>,
    pub gemini_api_base_url: String,

    // Regional search connectors
    pub naver_client_id: Option<String>,
    pub naver_client_secret: Option<String>,
    pub naver_search_base_url: String,
    pub baidu_api_key: Option<String>,
    pub baidu_search_base_url: String,
    pub serp_search_api_key: Option<String>,
    pub serp_search_provider: SerpSearchProvider,
    pub serp_search_base_url: String,

    // Pipeline tuning
    pub slang_confidence_threshold: f32,

    // Storage backends
    pub redis_url: Option<String>,
    pub cache_ttl_secs: u64,
    pub slang_cache_ttl_secs: u64,
    pub database_url: Option<String>,
}

impl Default for AppConfig {
    fn default() -> Self {
        let provider = SerpSearchProvider::Serper;
        Self {
            host: "0.0.0.0".to_string(),
            port: 8080,
            request_timeout_secs: 30,
            cors_allowed_origins: "*".to_string(),
            api_keys: Vec::new(),
            strict_infra: false,
            gemini_api_key: None,
            gemini_model: "gemini-4-hydrogen".to_string(),
            gemini_fallback_model: Some("gemini-3.8-flash".to_string()),
            gemini_api_base_url: "https://generativelanguage.googleapis.com/v1beta".to_string(),
            naver_client_id: None,
            naver_client_secret: None,
            naver_search_base_url: "https://openapi.naver.com/v1/search".to_string(),
            baidu_api_key: None,
            baidu_search_base_url: "https://qianfan.baidubce.com/v2/ai_search/web_search"
                .to_string(),
            serp_search_api_key: None,
            serp_search_provider: provider,
            serp_search_base_url: provider.default_base_url().to_string(),
            slang_confidence_threshold: 0.82,
            redis_url: None,
            cache_ttl_secs: 3600,
            slang_cache_ttl_secs: 86400,
            database_url: None,
        }
    }
}

impl AppConfig {
    /// Load configuration from environment variables, reading `.env` if present.
    pub fn from_env() -> Result<Self> {
        let _ = dotenvy::dotenv();

        let defaults = Self::default();

        let host = non_empty_env("HOST").unwrap_or(defaults.host);
        let port = match non_empty_env("PORT") {
            Some(raw) => raw
                .parse::<u16>()
                .with_context(|| format!("invalid PORT value: '{raw}'"))?,
            None => defaults.port,
        };
        let request_timeout_secs = match non_empty_env("REQUEST_TIMEOUT_SECS") {
            Some(raw) => raw
                .parse::<u64>()
                .with_context(|| format!("invalid REQUEST_TIMEOUT_SECS value: '{raw}'"))?,
            None => defaults.request_timeout_secs,
        };
        let cors_allowed_origins =
            non_empty_env("CORS_ALLOWED_ORIGINS").unwrap_or(defaults.cors_allowed_origins);

        let api_keys = non_empty_env("JINDO_API_KEYS")
            .map(|raw| {
                raw.split(',')
                    .map(str::trim)
                    .filter(|k| !k.is_empty())
                    .map(ToOwned::to_owned)
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default();

        let strict_infra = match non_empty_env("STRICT_INFRA") {
            Some(raw) => parse_env_bool(&raw)
                .with_context(|| format!("invalid STRICT_INFRA boolean value: '{raw}'"))?,
            None => defaults.strict_infra,
        };

        let gemini_api_key = non_empty_env("GEMINI_API_KEY");
        let gemini_model = non_empty_env("GEMINI_MODEL").unwrap_or(defaults.gemini_model);
        let gemini_fallback_model =
            non_empty_env("GEMINI_FALLBACK_MODEL").or(defaults.gemini_fallback_model);
        let gemini_api_base_url =
            non_empty_env("GEMINI_API_BASE_URL").unwrap_or(defaults.gemini_api_base_url);

        let naver_client_id = non_empty_env("NAVER_CLIENT_ID");
        let naver_client_secret = non_empty_env("NAVER_CLIENT_SECRET");
        let naver_search_base_url =
            non_empty_env("NAVER_SEARCH_BASE_URL").unwrap_or(defaults.naver_search_base_url);
        let baidu_api_key = non_empty_env("BAIDU_API_KEY");
        let baidu_search_base_url =
            non_empty_env("BAIDU_SEARCH_BASE_URL").unwrap_or(defaults.baidu_search_base_url);
        let serp_search_api_key = non_empty_env("SERP_SEARCH_API_KEY");
        let serp_search_provider = match non_empty_env("SERP_SEARCH_PROVIDER") {
            Some(raw) => SerpSearchProvider::parse(&raw)?,
            None => defaults.serp_search_provider,
        };
        let serp_search_base_url = non_empty_env("SERP_SEARCH_BASE_URL")
            .unwrap_or_else(|| serp_search_provider.default_base_url().to_string());

        let slang_confidence_threshold = match non_empty_env("SLANG_CONFIDENCE_THRESHOLD") {
            Some(raw) => raw
                .parse::<f32>()
                .with_context(|| format!("invalid SLANG_CONFIDENCE_THRESHOLD value: '{raw}'"))?
                .clamp(0.0, 1.0),
            None => defaults.slang_confidence_threshold,
        };

        let redis_url = non_empty_env("REDIS_URL");
        let cache_ttl_secs = match non_empty_env("CACHE_TTL_SECS") {
            Some(raw) => raw
                .parse::<u64>()
                .with_context(|| format!("invalid CACHE_TTL_SECS value: '{raw}'"))?,
            None => defaults.cache_ttl_secs,
        };
        let slang_cache_ttl_secs = match non_empty_env("SLANG_CACHE_TTL_SECS") {
            Some(raw) => raw
                .parse::<u64>()
                .with_context(|| format!("invalid SLANG_CACHE_TTL_SECS value: '{raw}'"))?,
            None => defaults.slang_cache_ttl_secs,
        };
        let database_url = non_empty_env("DATABASE_URL");

        Ok(Self {
            host,
            port,
            request_timeout_secs,
            cors_allowed_origins,
            api_keys,
            strict_infra,
            gemini_api_key,
            gemini_model,
            gemini_fallback_model,
            gemini_api_base_url,
            naver_client_id,
            naver_client_secret,
            naver_search_base_url,
            baidu_api_key,
            baidu_search_base_url,
            serp_search_api_key,
            serp_search_provider,
            serp_search_base_url,
            slang_confidence_threshold,
            redis_url,
            cache_ttl_secs,
            slang_cache_ttl_secs,
            database_url,
        })
    }

    pub fn socket_addr(&self) -> Result<SocketAddr> {
        let addr_str = format!("{}:{}", self.host, self.port);
        addr_str
            .parse::<SocketAddr>()
            .with_context(|| format!("invalid bind address: '{addr_str}'"))
    }

    pub fn has_live_gemini(&self) -> bool {
        self.gemini_api_key.is_some()
    }

    pub fn has_live_naver(&self) -> bool {
        self.naver_client_id.is_some() && self.naver_client_secret.is_some()
    }

    pub fn has_live_baidu(&self) -> bool {
        self.baidu_api_key.is_some()
    }

    pub fn has_live_serp(&self) -> bool {
        self.serp_search_api_key.is_some()
    }

    pub fn has_live_redis(&self) -> bool {
        self.redis_url.is_some()
    }

    pub fn has_live_postgres(&self) -> bool {
        self.database_url.is_some()
    }
}

/// Custom Debug implementation that redacts all sensitive credentials.
impl fmt::Debug for AppConfig {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("AppConfig")
            .field("host", &self.host)
            .field("port", &self.port)
            .field("request_timeout_secs", &self.request_timeout_secs)
            .field("cors_allowed_origins", &self.cors_allowed_origins)
            .field(
                "api_keys",
                &format!("[REDACTED; {} key(s)]", self.api_keys.len()),
            )
            .field("strict_infra", &self.strict_infra)
            .field(
                "gemini_api_key",
                &self.gemini_api_key.as_ref().map(|_| "[REDACTED]"),
            )
            .field("gemini_model", &self.gemini_model)
            .field("gemini_fallback_model", &self.gemini_fallback_model)
            .field("gemini_api_base_url", &self.gemini_api_base_url)
            .field(
                "naver_client_id",
                &self.naver_client_id.as_ref().map(|_| "[REDACTED]"),
            )
            .field(
                "naver_client_secret",
                &self.naver_client_secret.as_ref().map(|_| "[REDACTED]"),
            )
            .field("naver_search_base_url", &self.naver_search_base_url)
            .field(
                "baidu_api_key",
                &self.baidu_api_key.as_ref().map(|_| "[REDACTED]"),
            )
            .field("baidu_search_base_url", &self.baidu_search_base_url)
            .field(
                "serp_search_api_key",
                &self.serp_search_api_key.as_ref().map(|_| "[REDACTED]"),
            )
            .field("serp_search_provider", &self.serp_search_provider.as_str())
            .field("serp_search_base_url", &self.serp_search_base_url)
            .field(
                "slang_confidence_threshold",
                &self.slang_confidence_threshold,
            )
            .field("redis_url", &self.redis_url.as_ref().map(|_| "[REDACTED]"))
            .field("cache_ttl_secs", &self.cache_ttl_secs)
            .field("slang_cache_ttl_secs", &self.slang_cache_ttl_secs)
            .field(
                "database_url",
                &self.database_url.as_ref().map(|_| "[REDACTED]"),
            )
            .finish()
    }
}

fn non_empty_env(key: &str) -> Option<String> {
    std::env::var(key)
        .ok()
        .map(|val| val.trim().to_string())
        .filter(|val| !val.is_empty())
}

fn parse_env_bool(raw: &str) -> Result<bool> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "true" | "1" | "yes" | "on" => Ok(true),
        "false" | "0" | "no" | "off" => Ok(false),
        _ => anyhow::bail!("expected true/false or 1/0"),
    }
}

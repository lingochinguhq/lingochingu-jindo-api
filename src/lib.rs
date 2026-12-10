pub mod api;
pub mod clients;
pub mod config;
pub mod domain;
pub mod error;
pub mod services;
pub mod storage;

use std::sync::Arc;
use std::time::Duration;

use anyhow::{Context, Result, anyhow};
use axum::Router;
use reqwest::redirect;
use tracing::{info, warn};

use crate::api::routes::create_router;
use crate::clients::gemini::{GeminiClient, LlmSynthesizer, MockGeminiClient};
use crate::clients::search::LocalSearchRouter;
use crate::config::AppConfig;
use crate::services::pipeline::{TranslationPipeline, is_safe_public_url};
use crate::storage::memory::{InMemoryCache, InMemoryRepository};
use crate::storage::postgres_repo::PostgresMetadataRepository;
use crate::storage::redis_store::RedisTranslationCache;
use crate::storage::traits::{MetadataRepository, TranslationCache};

/// Shared application state injected into Axum handlers.
#[derive(Clone)]
pub struct AppState {
    pub config: Arc<AppConfig>,
    pub pipeline: Arc<TranslationPipeline>,
}

/// Initializes HTTP clients, storage backends, regional search connectors, and LLM synthesizer.
///
/// When `config.strict_infra` is `false` (default), missing or unreachable Redis/Postgres
/// backends fall back cleanly to in-memory mocks for local development. When `strict_infra`
/// is `true`, startup fails fast if Redis or PostgreSQL cannot connect.
pub async fn build_app_state(config: AppConfig) -> Result<AppState> {
    let config = Arc::new(config);

    let http_client = reqwest::Client::builder()
        .timeout(Duration::from_secs(config.request_timeout_secs))
        .pool_idle_timeout(Duration::from_secs(90))
        .user_agent(concat!("jindo-api/", env!("CARGO_PKG_VERSION")))
        .build()
        .context("failed to build reqwest HTTP client")?;

    // Dedicated SSRF-hardened HTTP client for Vision media downloads (blocks redirects to private IPs).
    let media_http = reqwest::Client::builder()
        .timeout(Duration::from_millis(1500))
        .redirect(redirect::Policy::custom(|attempt| {
            if attempt.previous().len() >= 3 {
                return attempt.error("too many redirects");
            }
            if !is_safe_public_url(attempt.url()) {
                return attempt.error("disallowed redirect target");
            }
            attempt.follow()
        }))
        .user_agent(concat!("jindo-vision/", env!("CARGO_PKG_VERSION")))
        .build()
        .context("failed to build reqwest Vision media client")?;

    let cache: Arc<dyn TranslationCache> = match &config.redis_url {
        Some(url) => match RedisTranslationCache::connect(url).await {
            Ok(redis_cache) => {
                info!("Connected to live Redis translation & slang cache");
                Arc::new(redis_cache)
            }
            Err(err) if config.strict_infra => {
                return Err(err.context("STRICT_INFRA=true: failed to connect to Redis"));
            }
            Err(err) => {
                warn!(
                    error = %err,
                    "Could not connect to Redis; falling back to standalone in-memory cache"
                );
                Arc::new(InMemoryCache::new())
            }
        },
        None if config.strict_infra => {
            return Err(anyhow!(
                "STRICT_INFRA=true: REDIS_URL must be configured for startup"
            ));
        }
        None => {
            info!("REDIS_URL not set; using standalone in-memory cache");
            Arc::new(InMemoryCache::new())
        }
    };

    let repository: Arc<dyn MetadataRepository> = match &config.database_url {
        Some(url) => match PostgresMetadataRepository::connect(url).await {
            Ok(pg_repo) => {
                info!("Connected to live PostgreSQL metadata repository");
                Arc::new(pg_repo)
            }
            Err(err) if config.strict_infra => {
                return Err(err.context("STRICT_INFRA=true: failed to connect to PostgreSQL"));
            }
            Err(err) => {
                warn!(
                    error = %err,
                    "Could not connect to PostgreSQL; falling back to standalone in-memory repository"
                );
                Arc::new(InMemoryRepository::new())
            }
        },
        None if config.strict_infra => {
            return Err(anyhow!(
                "STRICT_INFRA=true: DATABASE_URL must be configured for startup"
            ));
        }
        None => {
            info!("DATABASE_URL not set; using standalone in-memory repository");
            Arc::new(InMemoryRepository::new())
        }
    };

    let search_router = Arc::new(LocalSearchRouter::from_config(&config, http_client.clone()));

    let llm: Arc<dyn LlmSynthesizer> = match &config.gemini_api_key {
        Some(api_key) => {
            info!(
                model = %config.gemini_model,
                fallback_model = ?config.gemini_fallback_model,
                "Configured live Gemini synthesizer"
            );
            Arc::new(
                GeminiClient::new(
                    http_client,
                    api_key.clone(),
                    config.gemini_model.clone(),
                    config.gemini_api_base_url.clone(),
                )
                .with_fallback_model(config.gemini_fallback_model.clone()),
            )
        }
        None => {
            info!(
                model = %config.gemini_model,
                "GEMINI_API_KEY not set; using deterministic mock Gemini synthesizer"
            );
            Arc::new(MockGeminiClient::new(config.gemini_model.clone()))
        }
    };

    let pipeline = Arc::new(TranslationPipeline::new(
        Arc::clone(&config),
        cache,
        repository,
        search_router,
        llm,
        media_http,
    ));

    Ok(AppState { config, pipeline })
}

/// Builds the Axum router from an [`AppConfig`].
pub async fn build_app(config: AppConfig) -> Result<Router> {
    let state = build_app_state(config).await?;
    Ok(create_router(state))
}

/// Builds a deterministic standalone mock router (no external DB, Redis, or LLM keys required).
pub async fn build_standalone_router() -> Result<Router> {
    build_app(AppConfig::default()).await
}

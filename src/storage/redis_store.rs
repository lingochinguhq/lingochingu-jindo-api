use std::time::Duration;

use anyhow::{Context, Result};
use async_trait::async_trait;
use redis::AsyncCommands;
use redis::aio::ConnectionManager;

use crate::domain::models::{DecodedSlang, TranslationData};
use crate::storage::traits::TranslationCache;

/// Live Redis implementation of [`TranslationCache`] for low-latency translation & slang caching.
#[derive(Clone)]
pub struct RedisTranslationCache {
    conn: ConnectionManager,
}

impl RedisTranslationCache {
    pub async fn connect(redis_url: &str) -> Result<Self> {
        let client =
            redis::Client::open(redis_url).context("failed to parse REDIS_URL for Redis client")?;
        let conn = tokio::time::timeout(Duration::from_secs(3), ConnectionManager::new(client))
            .await
            .context("timed out establishing Redis ConnectionManager")?
            .context("failed to establish Redis ConnectionManager")?;
        Ok(Self { conn })
    }

    fn translation_key(cache_key: &str) -> String {
        format!("jindo:tx:{cache_key}")
    }

    fn slang_key(lang: &str, term: &str) -> String {
        format!("jindo:slang:{}:{}", lang.to_ascii_lowercase(), term.trim())
    }
}

#[async_trait]
impl TranslationCache for RedisTranslationCache {
    async fn get_translation(&self, cache_key: &str) -> Result<Option<TranslationData>> {
        let mut conn = self.conn.clone();
        let raw: Option<String> = conn
            .get(Self::translation_key(cache_key))
            .await
            .context("redis GET translation failed")?;

        match raw {
            Some(json) => {
                let parsed = serde_json::from_str(&json)
                    .context("failed to deserialize cached translation payload")?;
                Ok(Some(parsed))
            }
            None => Ok(None),
        }
    }

    async fn set_translation(
        &self,
        cache_key: &str,
        data: &TranslationData,
        ttl_secs: u64,
    ) -> Result<()> {
        let mut conn = self.conn.clone();
        let payload =
            serde_json::to_string(data).context("failed to serialize translation payload")?;
        let _: () = conn
            .set_ex(Self::translation_key(cache_key), payload, ttl_secs.max(1))
            .await
            .context("redis SETEX translation failed")?;
        Ok(())
    }

    async fn get_slang(&self, lang: &str, term: &str) -> Result<Option<DecodedSlang>> {
        let mut conn = self.conn.clone();
        let raw: Option<String> = conn
            .get(Self::slang_key(lang, term))
            .await
            .context("redis GET slang failed")?;

        match raw {
            Some(json) => {
                let parsed = serde_json::from_str(&json)
                    .context("failed to deserialize cached slang entry")?;
                Ok(Some(parsed))
            }
            None => Ok(None),
        }
    }

    async fn set_slang(&self, lang: &str, slang: &DecodedSlang, ttl_secs: u64) -> Result<()> {
        let mut conn = self.conn.clone();
        let payload = serde_json::to_string(slang).context("failed to serialize slang entry")?;
        let _: () = conn
            .set_ex(Self::slang_key(lang, &slang.term), payload, ttl_secs.max(1))
            .await
            .context("redis SETEX slang failed")?;
        Ok(())
    }

    fn backend_name(&self) -> &'static str {
        "redis"
    }
}

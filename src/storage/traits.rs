use anyhow::Result;
use async_trait::async_trait;

use crate::domain::models::{CreatorContext, DecodedSlang, TranslationData};

/// High-speed cache interface (backed by Redis in production or in-memory store locally).
#[async_trait]
pub trait TranslationCache: Send + Sync {
    async fn get_translation(&self, cache_key: &str) -> Result<Option<TranslationData>>;
    async fn set_translation(
        &self,
        cache_key: &str,
        data: &TranslationData,
        ttl_secs: u64,
    ) -> Result<()>;

    async fn get_slang(&self, lang: &str, term: &str) -> Result<Option<DecodedSlang>>;
    async fn set_slang(&self, lang: &str, slang: &DecodedSlang, ttl_secs: u64) -> Result<()>;

    fn backend_name(&self) -> &'static str;
}

/// Persistent relational store interface (backed by PostgreSQL via `sqlx` or in-memory locally).
#[async_trait]
pub trait MetadataRepository: Send + Sync {
    async fn upsert_creator_profile(&self, creator: &CreatorContext) -> Result<()>;
    async fn get_creator_profile(&self, platform_user_id: &str) -> Result<Option<CreatorContext>>;

    async fn get_slang_entry(&self, lang: &str, term: &str) -> Result<Option<DecodedSlang>>;
    async fn record_learned_slang(&self, lang: &str, slang: &DecodedSlang) -> Result<()>;

    fn backend_name(&self) -> &'static str;
}

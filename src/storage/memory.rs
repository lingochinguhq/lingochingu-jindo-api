use std::collections::HashMap;
use std::time::{Duration, Instant};

use anyhow::Result;
use async_trait::async_trait;
use tokio::sync::RwLock;

use crate::domain::models::{CreatorContext, DecodedSlang, TranslationData};
use crate::storage::traits::{MetadataRepository, TranslationCache};

#[derive(Debug, Clone)]
struct ExpiringEntry<T> {
    value: T,
    expires_at: Instant,
}

/// Standalone thread-safe in-memory cache implementing [`TranslationCache`].
#[derive(Debug, Default)]
pub struct InMemoryCache {
    translations: RwLock<HashMap<String, ExpiringEntry<TranslationData>>>,
    slang: RwLock<HashMap<String, ExpiringEntry<DecodedSlang>>>,
}

impl InMemoryCache {
    pub fn new() -> Self {
        Self::default()
    }

    fn slang_key(lang: &str, term: &str) -> String {
        format!("{}:{}", lang.to_ascii_lowercase(), term.trim())
    }
}

#[async_trait]
impl TranslationCache for InMemoryCache {
    async fn get_translation(&self, cache_key: &str) -> Result<Option<TranslationData>> {
        let now = Instant::now();
        let guard = self.translations.read().await;
        if let Some(entry) = guard.get(cache_key)
            && entry.expires_at > now
        {
            return Ok(Some(entry.value.clone()));
        }
        Ok(None)
    }

    async fn set_translation(
        &self,
        cache_key: &str,
        data: &TranslationData,
        ttl_secs: u64,
    ) -> Result<()> {
        let entry = ExpiringEntry {
            value: data.clone(),
            expires_at: Instant::now() + Duration::from_secs(ttl_secs.max(1)),
        };
        self.translations
            .write()
            .await
            .insert(cache_key.to_string(), entry);
        Ok(())
    }

    async fn get_slang(&self, lang: &str, term: &str) -> Result<Option<DecodedSlang>> {
        let key = Self::slang_key(lang, term);
        let now = Instant::now();
        let guard = self.slang.read().await;
        if let Some(entry) = guard.get(&key)
            && entry.expires_at > now
        {
            return Ok(Some(entry.value.clone()));
        }
        Ok(None)
    }

    async fn set_slang(&self, lang: &str, slang: &DecodedSlang, ttl_secs: u64) -> Result<()> {
        let key = Self::slang_key(lang, &slang.term);
        let entry = ExpiringEntry {
            value: slang.clone(),
            expires_at: Instant::now() + Duration::from_secs(ttl_secs.max(1)),
        };
        self.slang.write().await.insert(key, entry);
        Ok(())
    }

    fn backend_name(&self) -> &'static str {
        "in_memory_mock"
    }
}

/// Standalone thread-safe in-memory repository implementing [`MetadataRepository`].
#[derive(Debug, Default)]
pub struct InMemoryRepository {
    creators: RwLock<HashMap<String, CreatorContext>>,
    slang_glossary: RwLock<HashMap<String, DecodedSlang>>,
}

impl InMemoryRepository {
    pub fn new() -> Self {
        Self::default()
    }

    fn slang_key(lang: &str, term: &str) -> String {
        format!("{}:{}", lang.to_ascii_lowercase(), term.trim())
    }
}

#[async_trait]
impl MetadataRepository for InMemoryRepository {
    async fn upsert_creator_profile(&self, creator: &CreatorContext) -> Result<()> {
        self.creators
            .write()
            .await
            .insert(creator.platform_user_id.clone(), creator.clone());
        Ok(())
    }

    async fn get_creator_profile(&self, platform_user_id: &str) -> Result<Option<CreatorContext>> {
        Ok(self.creators.read().await.get(platform_user_id).cloned())
    }

    async fn get_slang_entry(&self, lang: &str, term: &str) -> Result<Option<DecodedSlang>> {
        let key = Self::slang_key(lang, term);
        Ok(self.slang_glossary.read().await.get(&key).cloned())
    }

    async fn record_learned_slang(&self, lang: &str, slang: &DecodedSlang) -> Result<()> {
        let key = Self::slang_key(lang, &slang.term);
        self.slang_glossary.write().await.insert(key, slang.clone());
        Ok(())
    }

    fn backend_name(&self) -> &'static str {
        "in_memory_mock"
    }
}

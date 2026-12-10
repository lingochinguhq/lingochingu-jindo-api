use std::time::Duration;

use anyhow::{Context, Result};
use async_trait::async_trait;
use sqlx::postgres::PgPoolOptions;
use sqlx::{PgPool, Row};

use crate::domain::models::{CreatorContext, DecodedSlang};
use crate::storage::traits::MetadataRepository;

/// Live PostgreSQL repository implementing [`MetadataRepository`] with parameterized `sqlx` queries.
#[derive(Clone)]
pub struct PostgresMetadataRepository {
    pool: PgPool,
}

impl PostgresMetadataRepository {
    pub async fn connect(database_url: &str) -> Result<Self> {
        let pool = PgPoolOptions::new()
            .max_connections(16)
            .acquire_timeout(Duration::from_secs(5))
            .connect(database_url)
            .await
            .context("failed to connect to PostgreSQL via DATABASE_URL")?;

        let repo = Self { pool };
        repo.bootstrap_schema().await?;
        Ok(repo)
    }

    /// Ensures foundational Jindo tables exist on startup.
    pub async fn bootstrap_schema(&self) -> Result<()> {
        sqlx::query(
            r#"
            CREATE TABLE IF NOT EXISTS creator_profiles (
                platform_user_id TEXT PRIMARY KEY,
                handle TEXT,
                bio TEXT,
                niche_tags JSONB,
                updated_at TIMESTAMPTZ NOT NULL DEFAULT NOW()
            )
            "#,
        )
        .execute(&self.pool)
        .await
        .context("failed to ensure creator_profiles table")?;

        sqlx::query(
            r#"
            CREATE TABLE IF NOT EXISTS learned_slang (
                lang TEXT NOT NULL,
                term TEXT NOT NULL,
                meaning TEXT NOT NULL,
                source TEXT NOT NULL,
                updated_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
                PRIMARY KEY (lang, term)
            )
            "#,
        )
        .execute(&self.pool)
        .await
        .context("failed to ensure learned_slang table")?;

        Ok(())
    }
}

#[async_trait]
impl MetadataRepository for PostgresMetadataRepository {
    async fn upsert_creator_profile(&self, creator: &CreatorContext) -> Result<()> {
        let tags_json = creator
            .niche_tags
            .as_ref()
            .map(serde_json::to_value)
            .transpose()
            .context("failed to encode creator niche_tags as JSON")?;

        sqlx::query(
            r#"
            INSERT INTO creator_profiles (platform_user_id, handle, bio, niche_tags, updated_at)
            VALUES ($1, $2, $3, $4, NOW())
            ON CONFLICT (platform_user_id) DO UPDATE SET
                handle = COALESCE(EXCLUDED.handle, creator_profiles.handle),
                bio = COALESCE(EXCLUDED.bio, creator_profiles.bio),
                niche_tags = COALESCE(EXCLUDED.niche_tags, creator_profiles.niche_tags),
                updated_at = NOW()
            "#,
        )
        .bind(&creator.platform_user_id)
        .bind(&creator.handle)
        .bind(&creator.bio)
        .bind(tags_json)
        .execute(&self.pool)
        .await
        .context("postgres upsert_creator_profile failed")?;

        Ok(())
    }

    async fn get_creator_profile(&self, platform_user_id: &str) -> Result<Option<CreatorContext>> {
        let row = sqlx::query(
            r#"
            SELECT platform_user_id, handle, bio, niche_tags
            FROM creator_profiles
            WHERE platform_user_id = $1
            "#,
        )
        .bind(platform_user_id)
        .fetch_optional(&self.pool)
        .await
        .context("postgres get_creator_profile failed")?;

        match row {
            Some(row) => {
                let tags_val: Option<serde_json::Value> = row.try_get("niche_tags")?;
                let niche_tags = match tags_val {
                    Some(v) => Some(
                        serde_json::from_value::<Vec<String>>(v)
                            .context("failed to decode creator niche_tags from JSON")?,
                    ),
                    None => None,
                };
                Ok(Some(CreatorContext {
                    platform_user_id: row.try_get("platform_user_id")?,
                    handle: row.try_get("handle")?,
                    bio: row.try_get("bio")?,
                    niche_tags,
                }))
            }
            None => Ok(None),
        }
    }

    async fn get_slang_entry(&self, lang: &str, term: &str) -> Result<Option<DecodedSlang>> {
        let row = sqlx::query(
            r#"
            SELECT term, meaning, source
            FROM learned_slang
            WHERE lang = $1 AND term = $2
            "#,
        )
        .bind(lang.to_ascii_lowercase())
        .bind(term.trim())
        .fetch_optional(&self.pool)
        .await
        .context("postgres get_slang_entry failed")?;

        match row {
            Some(row) => Ok(Some(DecodedSlang {
                term: row.try_get("term")?,
                meaning: row.try_get("meaning")?,
                source: row.try_get("source")?,
            })),
            None => Ok(None),
        }
    }

    async fn record_learned_slang(&self, lang: &str, slang: &DecodedSlang) -> Result<()> {
        sqlx::query(
            r#"
            INSERT INTO learned_slang (lang, term, meaning, source, updated_at)
            VALUES ($1, $2, $3, $4, NOW())
            ON CONFLICT (lang, term) DO UPDATE SET
                meaning = EXCLUDED.meaning,
                source = EXCLUDED.source,
                updated_at = NOW()
            "#,
        )
        .bind(lang.to_ascii_lowercase())
        .bind(slang.term.trim())
        .bind(&slang.meaning)
        .bind(&slang.source)
        .execute(&self.pool)
        .await
        .context("postgres record_learned_slang failed")?;

        Ok(())
    }

    fn backend_name(&self) -> &'static str {
        "postgres"
    }
}

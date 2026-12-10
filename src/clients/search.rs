use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

use anyhow::{Context, Result};
use async_trait::async_trait;
use serde::Deserialize;
use tracing::{debug, warn};

use crate::config::{AppConfig, SerpSearchProvider};
use crate::domain::languages::BetaLanguage;
use crate::domain::models::DecodedSlang;

/// Configuration bundle for region-targeted SERP search (`Serper` or `Brave`).
#[derive(Debug, Clone)]
pub struct SerpSearchConfig {
    pub api_key: Option<String>,
    pub provider: SerpSearchProvider,
    pub base_url: String,
}

impl Default for SerpSearchConfig {
    fn default() -> Self {
        let provider = SerpSearchProvider::Serper;
        Self {
            api_key: None,
            provider,
            base_url: provider.default_base_url().to_string(),
        }
    }
}

impl SerpSearchConfig {
    pub fn from_app_config(config: &AppConfig) -> Self {
        Self {
            api_key: config.serp_search_api_key.clone(),
            provider: config.serp_search_provider,
            base_url: config.serp_search_base_url.clone(),
        }
    }
}

/// Extensible trait for region-accurate internet slang & cultural search engines across all
/// 7 non-English beta languages (`ko`, `zh`, `ja`, `es`, `fr`, `ar`, `de`).
#[async_trait]
pub trait RegionalSearchConnector: Send + Sync {
    fn engine_name(&self) -> &'static str;
    fn supported_language(&self) -> BetaLanguage;
    fn is_live(&self) -> bool;
    async fn lookup_slang(
        &self,
        term: &str,
        context_hint: Option<&str>,
    ) -> Result<Option<DecodedSlang>>;
}

/// Routes slang lookup requests across all 7 non-English beta languages to their highest-signal
/// local engines and cultural Q&A slang hubs.
#[derive(Clone, Default)]
pub struct LocalSearchRouter {
    connectors: HashMap<BetaLanguage, Arc<dyn RegionalSearchConnector>>,
}

impl LocalSearchRouter {
    /// Registers region-accurate connectors for all 7 non-English beta languages:
    /// - `ko` -> [`NaverSearchConnector`] (`engine_name: "naver"`)
    /// - `zh` -> [`BaiduSearchConnector`] (`engine_name: "baidu"`)
    /// - `ja` -> [`RegionalWebSlangConnector`] (`engine_name: "yahoo_chiebukuro_jp"`, `gl=jp`, `hl=ja`)
    /// - `es` -> [`RegionalWebSlangConnector`] (`engine_name: "regional_web_es"`, `gl=mx`, `hl=es`)
    /// - `fr` -> [`RegionalWebSlangConnector`] (`engine_name: "regional_web_fr"`, `gl=fr`, `hl=fr`)
    /// - `ar` -> [`RegionalWebSlangConnector`] (`engine_name: "regional_web_ar"`, `gl=sa`, `hl=ar`)
    /// - `de` -> [`RegionalWebSlangConnector`] (`engine_name: "gutefrage_de"`, `gl=de`, `hl=de`)
    pub fn from_config(config: &AppConfig, http_client: reqwest::Client) -> Self {
        let mut router = Self::default();

        let serp_config = SerpSearchConfig::from_app_config(config);

        // 1. Korean (ko) — Naver Open API (encyc -> concurrent kin + blog) with SERP fallback
        router.register(Arc::new(NaverSearchConnector::new(
            http_client.clone(),
            config.naver_search_base_url.clone(),
            config.naver_client_id.clone(),
            config.naver_client_secret.clone(),
            serp_config,
        )));

        // 2. Chinese (zh) — Baidu Search API -> SERP Zhihu/Baike -> deterministic mock
        router.register(Arc::new(BaiduSearchConnector::new(
            http_client.clone(),
            config.baidu_api_key.clone(),
            config.baidu_search_base_url.clone(),
            config.serp_search_api_key.clone(),
            config.serp_search_provider,
            config.serp_search_base_url.clone(),
        )));

        // 3. Google-default markets (ja, es, fr, ar, de) — RegionalWebSlangConnector
        for lang in [
            BetaLanguage::Ja,
            BetaLanguage::Es,
            BetaLanguage::Fr,
            BetaLanguage::Ar,
            BetaLanguage::De,
        ] {
            router.register(Arc::new(RegionalWebSlangConnector::new(
                lang,
                http_client.clone(),
                config.serp_search_api_key.clone(),
                config.serp_search_provider,
                config.serp_search_base_url.clone(),
            )));
        }

        router
    }

    pub fn register(&mut self, connector: Arc<dyn RegionalSearchConnector>) {
        self.connectors
            .insert(connector.supported_language(), connector);
    }

    pub fn connector_for(&self, lang: BetaLanguage) -> Option<Arc<dyn RegionalSearchConnector>> {
        self.connectors.get(&lang).cloned()
    }

    pub fn supported_languages(&self) -> Vec<BetaLanguage> {
        self.connectors.keys().copied().collect()
    }

    pub fn naver_status(&self) -> &'static str {
        match self.connectors.get(&BetaLanguage::Ko) {
            Some(c) if c.is_live() => "live",
            Some(_) => "mock",
            None => "disabled",
        }
    }
}

/// Korean (`ko`) Naver Open API connector (`engine_name: "naver"`).
///
/// 1. When `NAVER_CLIENT_ID` and `NAVER_CLIENT_SECRET` are present, queries `encyc.json` first
///    (`display=3`, `sort=sim`) and cascades on 0 items via `tokio::join!` to `kin.json` +
///    `blog.json` with `"{term} 뜻"`, returning `source: "naver_live_lookup"`.
/// 2. Otherwise, when `SERP_SEARCH_API_KEY` is present, runs a region-targeted (`gl=kr`, `hl=ko`)
///    SERP query `(site:kin.naver.com OR site:blog.naver.com OR site:namu.wiki) "{term}" 뜻`,
///    returning `source: "naver_serp_lookup"`.
/// 3. Otherwise, falls back to the built-in offline Korean slang dictionary.
pub struct NaverSearchConnector {
    http: reqwest::Client,
    base_url: String,
    client_id: Option<String>,
    client_secret: Option<String>,
    serp: SerpSearchConfig,
}

impl NaverSearchConnector {
    pub fn new(
        http: reqwest::Client,
        base_url: String,
        client_id: Option<String>,
        client_secret: Option<String>,
        serp: SerpSearchConfig,
    ) -> Self {
        Self {
            http,
            base_url: base_url.trim_end_matches('/').to_string(),
            client_id,
            client_secret,
            serp: SerpSearchConfig {
                base_url: serp.base_url.trim_end_matches('/').to_string(),
                ..serp
            },
        }
    }

    pub fn serp_fallback_query(term: &str) -> String {
        format!(
            "(site:kin.naver.com OR site:blog.naver.com OR site:namu.wiki) \"{}\" 뜻",
            term.trim()
        )
    }

    async fn query_endpoint(
        &self,
        endpoint_suffix: &str,
        query: &str,
        client_id: &str,
        client_secret: &str,
    ) -> Result<Option<String>> {
        let endpoint = format!("{}/{}", self.base_url, endpoint_suffix);
        debug!(endpoint = %endpoint, query = %query, "Querying Naver Search endpoint");

        let resp = self
            .http
            .get(&endpoint)
            .timeout(Duration::from_secs(5))
            .header("X-Naver-Client-Id", client_id)
            .header("X-Naver-Client-Secret", client_secret)
            .query(&[("query", query), ("display", "3"), ("sort", "sim")])
            .send()
            .await
            .with_context(|| format!("Naver Search HTTP request failed for {endpoint_suffix}"))?;

        if !resp.status().is_success() {
            warn!(
                status = %resp.status(),
                endpoint = %endpoint_suffix,
                "Naver Search returned non-success status"
            );
            return Ok(None);
        }

        let parsed: NaverSearchResponse = resp
            .json()
            .await
            .with_context(|| format!("failed to parse Naver JSON from {endpoint_suffix}"))?;

        for item in parsed.items {
            let desc = strip_html_tags(&item.description);
            if !desc.is_empty() {
                return Ok(Some(desc));
            }
            let title = strip_html_tags(&item.title);
            if !title.is_empty() {
                return Ok(Some(title));
            }
        }

        Ok(None)
    }

    fn mock_korean_slang(term: &str) -> Option<&'static str> {
        match term.trim() {
            "갓생" => Some(
                "Living a highly productive, disciplined, and fulfilling daily life ('God-life')",
            ),
            "레전드" => Some("Legendary; an iconic, unforgettable moment or top-tier performance"),
            "억까" => Some("Unfairly nitpicking or criticizing someone without a valid reason"),
            "중꺾마" => {
                Some("What matters is an unbreakable heart (never giving up despite setbacks)")
            }
            "느좋" => Some("Great vibes / aesthetic feel (short for '느낌 좋다')"),
            "킹받네" => {
                Some("Super annoying or playfully infuriating (intensified slang from '열받네')")
            }
            "존맛탱" | "JMT" | "jmt" => Some("Insanely delicious food"),
            "꿀팁" => Some("Golden pro-tip; genuinely useful insider advice"),
            "알잘딱깔센" => {
                Some("Doing something smartly, neatly, and sensibly without needing to be told")
            }
            "스불재" => Some("A self-inflicted disaster caused by one's own choices"),
            "점메추" => Some("Asking for lunch menu recommendations ('점심 메뉴 추천')"),
            "오운완" => Some("Workout completed for the day ('오늘 운동 완료')"),
            "ㅋㅋㅋ" | "ㅋㅋ" => Some("Playful Korean laughter ('lol' / 'haha')"),
            "ㅠㅠ" | "ㅜㅜ" => {
                Some("Crying emoticon expressing sadness, empathy, or playfully overwhelmed emotion")
            }
            _ => None,
        }
    }
}

#[derive(Debug, Deserialize)]
struct NaverSearchResponse {
    #[serde(default)]
    items: Vec<NaverSearchItem>,
}

#[derive(Debug, Deserialize)]
struct NaverSearchItem {
    #[serde(default)]
    title: String,
    #[serde(default)]
    description: String,
}

#[async_trait]
impl RegionalSearchConnector for NaverSearchConnector {
    fn engine_name(&self) -> &'static str {
        "naver"
    }

    fn supported_language(&self) -> BetaLanguage {
        BetaLanguage::Ko
    }

    fn is_live(&self) -> bool {
        (self.client_id.is_some() && self.client_secret.is_some()) || self.serp.api_key.is_some()
    }

    async fn lookup_slang(
        &self,
        term: &str,
        context_hint: Option<&str>,
    ) -> Result<Option<DecodedSlang>> {
        let cleaned_term = term.trim();
        if cleaned_term.is_empty() {
            return Ok(None);
        }

        if let (Some(client_id), Some(client_secret)) = (&self.client_id, &self.client_secret) {
            let encyc_query = match context_hint {
                Some(hint) if !hint.trim().is_empty() => format!("{cleaned_term} 뜻 {hint}"),
                _ => format!("{cleaned_term} 뜻"),
            };

            // Tier 1: Naver Encyclopedia (`encyc.json`)
            match self
                .query_endpoint("encyc.json", &encyc_query, client_id, client_secret)
                .await
            {
                Ok(Some(meaning)) => {
                    return Ok(Some(DecodedSlang {
                        term: cleaned_term.to_string(),
                        meaning,
                        source: "naver_live_lookup".to_string(),
                    }));
                }
                Ok(None) => {
                    debug!(
                        term = %cleaned_term,
                        "Naver encyc.json returned 0 items; cascading concurrently to kin.json + blog.json"
                    );
                }
                Err(err) => {
                    warn!(
                        term = %cleaned_term,
                        error = %err,
                        "Naver encyc.json failed; cascading concurrently to kin.json + blog.json"
                    );
                }
            }

            // Tier 2: Concurrent cascade to Naver Knowledge iN (`kin.json`) + Blogs (`blog.json`)
            let cascade_query = format!("{cleaned_term} 뜻");
            let (kin_res, blog_res) = tokio::join!(
                self.query_endpoint("kin.json", &cascade_query, client_id, client_secret),
                self.query_endpoint("blog.json", &cascade_query, client_id, client_secret),
            );

            if let Ok(Some(meaning)) = kin_res {
                return Ok(Some(DecodedSlang {
                    term: cleaned_term.to_string(),
                    meaning,
                    source: "naver_live_lookup".to_string(),
                }));
            }
            if let Ok(Some(meaning)) = blog_res {
                return Ok(Some(DecodedSlang {
                    term: cleaned_term.to_string(),
                    meaning,
                    source: "naver_live_lookup".to_string(),
                }));
            }
        } else if let Some(serp_key) = &self.serp.api_key {
            // Region-targeted Korean SERP fallback when Naver Developer credentials are unset
            let query = Self::serp_fallback_query(cleaned_term);
            if let Some(meaning) = execute_serp_query(
                &self.http,
                self.serp.provider,
                &self.serp.base_url,
                serp_key,
                &query,
                "kr",
                "ko",
            )
            .await
            {
                return Ok(Some(DecodedSlang {
                    term: cleaned_term.to_string(),
                    meaning,
                    source: "naver_serp_lookup".to_string(),
                }));
            }
        }

        // Offline deterministic mock fallback
        if let Some(meaning) = Self::mock_korean_slang(cleaned_term) {
            return Ok(Some(DecodedSlang {
                term: cleaned_term.to_string(),
                meaning: meaning.to_string(),
                source: "naver_search_mock".to_string(),
            }));
        }

        Ok(Some(DecodedSlang {
            term: cleaned_term.to_string(),
            meaning: format!(
                "Trending Korean social slang expression '{cleaned_term}' used in casual creator communities"
            ),
            source: "naver_search_mock".to_string(),
        }))
    }
}

/// Chinese (`zh`) Baidu Search connector (`engine_name: "baidu"`).
///
/// 1. If `BAIDU_API_KEY` is configured, queries Baidu Search API with `"{term} 什么意思 网络用语"`.
/// 2. Otherwise, if `SERP_SEARCH_API_KEY` is configured, executes a site-boosted SERP query:
///    `(site:zhihu.com OR site:baike.baidu.com) "{term}" 什么意思`.
/// 3. Falls back to deterministic mock Chinese internet slang lookup when neither key is set.
pub struct BaiduSearchConnector {
    http: reqwest::Client,
    baidu_api_key: Option<String>,
    baidu_base_url: String,
    serp_api_key: Option<String>,
    serp_provider: SerpSearchProvider,
    serp_base_url: String,
}

impl BaiduSearchConnector {
    pub fn new(
        http: reqwest::Client,
        baidu_api_key: Option<String>,
        baidu_base_url: String,
        serp_api_key: Option<String>,
        serp_provider: SerpSearchProvider,
        serp_base_url: String,
    ) -> Self {
        Self {
            http,
            baidu_api_key,
            baidu_base_url: baidu_base_url.trim_end_matches('/').to_string(),
            serp_api_key,
            serp_provider,
            serp_base_url: serp_base_url.trim_end_matches('/').to_string(),
        }
    }

    pub fn direct_baidu_query(term: &str) -> String {
        format!("{} 什么意思 网络用语", term.trim())
    }

    pub fn serp_fallback_query(term: &str) -> String {
        format!(
            "(site:zhihu.com OR site:baike.baidu.com) \"{}\" 什么意思",
            term.trim()
        )
    }

    pub fn mock_chinese_slang(term: &str) -> Option<&'static str> {
        match term.trim() {
            "yyds" | "YYDS" => Some("GOAT / eternal legend ('永远的神')"),
            "绝绝子" => Some("Absolutely amazing / next-level awesome"),
            "破防" => Some("Emotionally hit hard / defenses broken (moved or triggered)"),
            "内卷" => Some("Hyper-competitive burnout / rat race ('involution')"),
            "躺平" => Some("Lying flat / opting out of hustle culture"),
            "显眼包" => Some("Playful attention-seeker / lovable scene-stealer"),
            _ => None,
        }
    }
}

#[derive(Debug, Deserialize)]
struct BaiduSearchResponse {
    #[serde(default)]
    references: Vec<BaiduReferenceItem>,
}

#[derive(Debug, Deserialize)]
struct BaiduReferenceItem {
    #[serde(default)]
    title: String,
    #[serde(default)]
    content: String,
}

#[async_trait]
impl RegionalSearchConnector for BaiduSearchConnector {
    fn engine_name(&self) -> &'static str {
        "baidu"
    }

    fn supported_language(&self) -> BetaLanguage {
        BetaLanguage::Zh
    }

    fn is_live(&self) -> bool {
        self.baidu_api_key.is_some() || self.serp_api_key.is_some()
    }

    async fn lookup_slang(
        &self,
        term: &str,
        _context_hint: Option<&str>,
    ) -> Result<Option<DecodedSlang>> {
        let cleaned = term.trim();
        if cleaned.is_empty() {
            return Ok(None);
        }

        // Tier 1: Direct Baidu Search API when BAIDU_API_KEY is configured
        if let Some(api_key) = &self.baidu_api_key {
            let query = Self::direct_baidu_query(cleaned);
            debug!(term = %cleaned, query = %query, "Querying direct Baidu Search API");

            let body = serde_json::json!({
                "messages": [{ "role": "user", "content": query }],
                "search_source": "baidu_search_v2"
            });

            match self
                .http
                .post(&self.baidu_base_url)
                .timeout(Duration::from_secs(5))
                .bearer_auth(api_key)
                .json(&body)
                .send()
                .await
            {
                Ok(r) if r.status().is_success() => {
                    if let Ok(parsed) = r.json::<BaiduSearchResponse>().await {
                        for item in parsed.references {
                            let content = strip_html_tags(&item.content);
                            let title = strip_html_tags(&item.title);
                            let meaning = if !content.is_empty() { content } else { title };
                            if !meaning.is_empty() {
                                return Ok(Some(DecodedSlang {
                                    term: cleaned.to_string(),
                                    meaning,
                                    source: "baidu_live_lookup".to_string(),
                                }));
                            }
                        }
                    }
                }
                Ok(r) => {
                    warn!(status = %r.status(), term = %cleaned, "Baidu Search API returned non-200");
                }
                Err(err) => {
                    warn!(error = %err, term = %cleaned, "Baidu Search API request failed");
                }
            }
        }

        // Tier 2: Site-boosted SERP fallback targeting Zhihu + Baidu Baike
        if let Some(serp_key) = &self.serp_api_key {
            let query = Self::serp_fallback_query(cleaned);
            if let Some(meaning) = execute_serp_query(
                &self.http,
                self.serp_provider,
                &self.serp_base_url,
                serp_key,
                &query,
                "cn",
                "zh-cn",
            )
            .await
            {
                return Ok(Some(DecodedSlang {
                    term: cleaned.to_string(),
                    meaning,
                    source: "baidu_serp_lookup".to_string(),
                }));
            }
        }

        // Tier 3: Deterministic mock Chinese internet slang fallback
        if let Some(meaning) = Self::mock_chinese_slang(cleaned) {
            return Ok(Some(DecodedSlang {
                term: cleaned.to_string(),
                meaning: meaning.to_string(),
                source: "baidu_mock".to_string(),
            }));
        }

        Ok(None)
    }
}

/// Region-accurate SERP connector for Google-default beta markets (`ja`, `es`, `fr`, `ar`, `de`).
///
/// Parameterizes each language with localized country/language codes (`gl`, `hl`) and site-boosted
/// cultural Q&A queries via `SERP_SEARCH_API_KEY` (`serper` or `brave`), falling back cleanly to
/// deterministic per-language mock slang entries when unconfigured.
pub struct RegionalWebSlangConnector {
    language: BetaLanguage,
    http: reqwest::Client,
    api_key: Option<String>,
    provider: SerpSearchProvider,
    base_url: String,
}

impl RegionalWebSlangConnector {
    pub fn new(
        language: BetaLanguage,
        http: reqwest::Client,
        api_key: Option<String>,
        provider: SerpSearchProvider,
        base_url: String,
    ) -> Self {
        Self {
            language,
            http,
            api_key,
            provider,
            base_url: base_url.trim_end_matches('/').to_string(),
        }
    }

    /// Returns `(gl, hl)` country and language codes for the target regional market, optionally
    /// adapting `gl` for Spanish (`mx`/`es`/`ar`/`co`/`cl`/`pe`) and Arabic (`sa`/`eg`/`ae`/`ma`)
    /// when a creator region hint is present.
    pub fn locale_params(&self, context_hint: Option<&str>) -> (&'static str, &'static str) {
        let hint_lower = context_hint
            .map(|h| h.trim().to_ascii_lowercase())
            .unwrap_or_default();

        match self.language {
            BetaLanguage::Ja => ("jp", "ja"),
            BetaLanguage::Es => {
                let gl = if hint_lower.contains("spain")
                    || hint_lower.contains("madrid")
                    || hint_lower == "es"
                {
                    "es"
                } else if hint_lower.contains("argentina")
                    || hint_lower.contains("buenos_aires")
                    || hint_lower == "ar"
                {
                    "ar"
                } else if hint_lower.contains("colombia") || hint_lower == "co" {
                    "co"
                } else if hint_lower.contains("chile") || hint_lower == "cl" {
                    "cl"
                } else {
                    "mx"
                };
                (gl, "es")
            }
            BetaLanguage::Fr => ("fr", "fr"),
            BetaLanguage::Ar => {
                let gl = if hint_lower.contains("egypt")
                    || hint_lower.contains("cairo")
                    || hint_lower == "eg"
                {
                    "eg"
                } else if hint_lower.contains("uae")
                    || hint_lower.contains("dubai")
                    || hint_lower == "ae"
                {
                    "ae"
                } else {
                    "sa"
                };
                (gl, "ar")
            }
            BetaLanguage::De => ("de", "de"),
            _ => ("us", "en"),
        }
    }

    /// Builds the exact site-boosted cultural Q&A query for this language market.
    pub fn localized_query(&self, term: &str) -> String {
        let cleaned = term.trim();
        match self.language {
            BetaLanguage::Ja => {
                format!("(site:chiebukuro.yahoo.co.jp OR site:dic.pixiv.net) \"{cleaned}\" 意味")
            }
            BetaLanguage::Es => {
                format!("(site:asihablamos.com OR site:rae.es) \"{cleaned}\" significado jerga")
            }
            BetaLanguage::Fr => {
                format!("(site:jeuxvideo.com OR site:dico2rue.com) \"{cleaned}\" signification argot")
            }
            BetaLanguage::Ar => {
                format!("(site:ar.mo3jam.com OR site:x.com) \"{cleaned}\" معنى بالعامية")
            }
            BetaLanguage::De => {
                format!(
                    "(site:gutefrage.net OR site:reddit.com/r/de) \"{cleaned}\" Bedeutung Jugendwort"
                )
            }
            _ => format!("\"{cleaned}\" slang meaning"),
        }
    }

    pub fn mock_slang(lang: BetaLanguage, term: &str) -> Option<&'static str> {
        let cleaned = term.trim();
        let lower = cleaned.to_ascii_lowercase();

        match lang {
            BetaLanguage::Ja => match cleaned {
                "草" | "www" => {
                    Some("LOL / hilarious (visually looks like grass from repeated 'w' for warau)")
                }
                "推し" => Some("Favorite idol, creator, or bias ('oshi')"),
                "バズる" => Some("To go viral on social media"),
                "エモい" => Some("Deeply nostalgic, aesthetic, or emotionally moving"),
                "それな" => Some("So true / relatable ('facts')"),
                "ぴえん" => Some("Playfully teary-eyed / cute crying reaction"),
                _ => None,
            },
            BetaLanguage::Es => match lower.as_str() {
                "chido" => Some("Cool, awesome, or great (Mexican Spanish colloquial slang)"),
                "neta" => Some("For real / the honest truth ('la neta')"),
                "pana" => Some("Close friend, buddy, or homie (Latin American slang)"),
                "chévere" | "chevere" => Some("Awesome, cool, or super pleasant"),
                "jaja" | "jajaja" => Some("Playful Spanish laughter ('haha' / 'lol')"),
                "wey" | "güey" => Some("Dude / bro (casual Mexican address among friends)"),
                "fome" => Some("Boring or lame (Chilean/Colombian slang)"),
                _ => None,
            },
            BetaLanguage::Fr => match lower.as_str() {
                "mdr" => Some("Dying of laughter ('mort de rire', equivalent to 'lmao')"),
                "chelou" => Some("Sketchy, weird, or suspicious (verlan slang for 'louche')"),
                "ouf" => Some("Crazy, wild, or incredible (verlan slang for 'fou')"),
                "seum" => Some("Salty, bitter, or frustrated ('avoir le seum')"),
                "kiffer" => Some("To really love or vibe with something"),
                "dinguerie" => Some("Absolute madness / mind-blowing thing"),
                "stylé" | "style" => Some("Stylish, slick, or super cool"),
                _ => None,
            },
            BetaLanguage::Ar => match cleaned {
                "فلة" => Some("Awesome, super fun, or great vibes (Gulf/Levantine youth slang)"),
                "كفو" => Some("Respect / capable / 'you crushed it!' (praise for stepping up)"),
                "رهيب" => Some("Amazing, epic, or jaw-dropping"),
                "حماس" => Some("Hype, excitement, or pumped energy"),
                "طنش" => Some("Ignore it / brush it off / don't sweat it"),
                "والله" => Some("I swear / honestly / for real (emphatic conversational marker)"),
                _ => None,
            },
            BetaLanguage::De => match lower.as_str() {
                "krass" => Some("Wild, intense, or sick (German youth slang for impressive/crazy)"),
                "digga" => Some("Bro / dude / mate (casual Hamburg-origin youth address)"),
                "ehrenmann" => Some("Absolute legend / honorable friend ('man of honor')"),
                "stabil" => Some("Solid, respectable, or strong ('staying steady')"),
                "lost" => Some("Clueless or completely out of it (German youth anglicism)"),
                "geil" => Some("Awesome, dope, or super cool"),
                _ => None,
            },
            _ => None,
        }
    }
}

#[async_trait]
impl RegionalSearchConnector for RegionalWebSlangConnector {
    fn engine_name(&self) -> &'static str {
        match self.language {
            BetaLanguage::Ja => "yahoo_chiebukuro_jp",
            BetaLanguage::Es => "regional_web_es",
            BetaLanguage::Fr => "regional_web_fr",
            BetaLanguage::Ar => "regional_web_ar",
            BetaLanguage::De => "gutefrage_de",
            _ => "regional_web",
        }
    }

    fn supported_language(&self) -> BetaLanguage {
        self.language
    }

    fn is_live(&self) -> bool {
        self.api_key.is_some()
    }

    async fn lookup_slang(
        &self,
        term: &str,
        context_hint: Option<&str>,
    ) -> Result<Option<DecodedSlang>> {
        let cleaned = term.trim();
        if cleaned.is_empty() {
            return Ok(None);
        }

        if let Some(api_key) = &self.api_key {
            let query = self.localized_query(cleaned);
            let (gl, hl) = self.locale_params(context_hint);

            if let Some(meaning) = execute_serp_query(
                &self.http,
                self.provider,
                &self.base_url,
                api_key,
                &query,
                gl,
                hl,
            )
            .await
            {
                return Ok(Some(DecodedSlang {
                    term: cleaned.to_string(),
                    meaning,
                    source: format!("{}_live", self.engine_name()),
                }));
            }
        }

        // Deterministic mock slang fallback per language
        if let Some(meaning) = Self::mock_slang(self.language, cleaned) {
            return Ok(Some(DecodedSlang {
                term: cleaned.to_string(),
                meaning: meaning.to_string(),
                source: format!("{}_mock", self.engine_name()),
            }));
        }

        Ok(None)
    }
}

#[derive(Debug, Deserialize)]
struct SerpUnifiedResponse {
    /// Serper (`google.serper.dev`) schema (`organic[]`)
    #[serde(default)]
    organic: Vec<GenericSearchResult>,
    /// Brave Search API schema (`web.results[]`)
    #[serde(default)]
    web: Option<BraveWebResults>,
    /// Generic SerpApi fallback (`organic_results[]` / `results[]`)
    #[serde(default)]
    organic_results: Vec<GenericSearchResult>,
    #[serde(default)]
    results: Vec<GenericSearchResult>,
}

#[derive(Debug, Deserialize)]
struct BraveWebResults {
    #[serde(default)]
    results: Vec<GenericSearchResult>,
}

#[derive(Debug, Deserialize)]
struct GenericSearchResult {
    #[serde(default)]
    title: String,
    #[serde(default)]
    description: String,
    #[serde(default)]
    snippet: String,
    #[serde(default)]
    content: String,
}

impl GenericSearchResult {
    fn best_text(&self) -> String {
        for candidate in [&self.snippet, &self.description, &self.content, &self.title] {
            let cleaned = strip_html_tags(candidate);
            if !cleaned.is_empty() {
                return cleaned;
            }
        }
        String::new()
    }
}

async fn execute_serp_query(
    http: &reqwest::Client,
    provider: SerpSearchProvider,
    base_url: &str,
    api_key: &str,
    query: &str,
    gl: &str,
    hl: &str,
) -> Option<String> {
    debug!(
        provider = provider.as_str(),
        gl = %gl,
        hl = %hl,
        query = %query,
        "Executing region-targeted SERP slang search"
    );

    let resp = match provider {
        SerpSearchProvider::Serper => {
            let payload = serde_json::json!({
                "q": query,
                "gl": gl,
                "hl": hl,
                "num": 3
            });
            http.post(base_url)
                .timeout(Duration::from_secs(5))
                .header("X-API-KEY", api_key)
                .json(&payload)
                .send()
                .await
        }
        SerpSearchProvider::Brave => {
            http.get(base_url)
                .timeout(Duration::from_secs(5))
                .header("Accept", "application/json")
                .header("X-Subscription-Token", api_key)
                .query(&[
                    ("q", query),
                    ("country", gl),
                    ("search_lang", hl),
                    ("count", "3"),
                ])
                .send()
                .await
        }
    };

    match resp {
        Ok(r) if r.status().is_success() => {
            if let Ok(parsed) = r.json::<SerpUnifiedResponse>().await {
                return parsed
                    .organic
                    .into_iter()
                    .chain(parsed.web.into_iter().flat_map(|w| w.results))
                    .chain(parsed.organic_results)
                    .chain(parsed.results)
                    .map(|item| item.best_text())
                    .find(|text| !text.is_empty());
            }
            None
        }
        Ok(r) => {
            warn!(
                provider = provider.as_str(),
                status = %r.status(),
                "SERP search returned non-200; falling back to local dictionary"
            );
            None
        }
        Err(err) => {
            warn!(
                provider = provider.as_str(),
                error = %err,
                "SERP search request failed; falling back to local dictionary"
            );
            None
        }
    }
}

/// Strips HTML tags (such as `<b>` / `</b>`) and decodes common HTML entities returned by search APIs.
pub fn strip_html_tags(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut in_tag = false;
    for ch in input.chars() {
        match ch {
            '<' => in_tag = true,
            '>' => in_tag = false,
            _ if !in_tag => out.push(ch),
            _ => {}
        }
    }
    out.replace("&quot;", "\"")
        .replace("&amp;", "&")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&#39;", "'")
        .trim()
        .to_string()
}

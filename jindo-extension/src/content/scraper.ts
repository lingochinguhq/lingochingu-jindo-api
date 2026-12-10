import type { MediaItem, ScrapedPostContext, SupportedPlatform } from "../shared/types";

export interface ExtractedPostResult {
  context: ScrapedPostContext;
  anchorElement: HTMLElement;
}

const MIN_MEDIA_DIMENSION_PX = 100;
const MAX_MEDIA_ITEMS = 2;
const MAX_TOP_COMMENTS = 2;

const IG_RESERVED_PATHS = new Set([
  "p",
  "reel",
  "reels",
  "stories",
  "explore",
  "direct",
  "accounts",
  "locations",
  "tags",
  "audio",
  "about",
]);

const IG_UI_NOISE_PATTERNS: RegExp[] = [
  /^\d[\d,.\s]*(k|m|b)?\s*(likes?|views?|comments?)$/i,
  /^view all \d[\d,]* comments?$/i,
  /^view \d[\d,]* replies?$/i,
  /^(see|hide) translation$/i,
  /^(follow|following|requested|verified|original audio|more|less|reply|like|likes)$/i,
  /^\d+\s*(s|m|h|d|w|wk|wks|mo|y)$/i,
  /^liked by\b/i,
  /^add a comment/i,
];

export function detectPlatform(hostname: string = window.location.hostname): SupportedPlatform | null {
  const host = hostname.toLowerCase();
  if (host === "instagram.com" || host.endsWith(".instagram.com")) {
    return "instagram";
  }
  if (host === "x.com" || host.endsWith(".x.com")) {
    return "x";
  }
  return null;
}

/**
 * Validates that a scraped media URL is a safe public `http://` or `https://` URL
 * (filtering out `blob:`, `data:`, `chrome-extension:`, and local/loopback hosts
 * so Jindo's SSRF-hardened Vision fetcher accepts it cleanly).
 */
export function isValidPublicMediaUrl(rawUrl: string | null | undefined): rawUrl is string {
  if (!rawUrl) {
    return false;
  }
  const trimmed = rawUrl.trim();
  if (!trimmed) {
    return false;
  }
  try {
    const parsed = new URL(trimmed);
    if (parsed.protocol !== "http:" && parsed.protocol !== "https:") {
      return false;
    }
    const host = parsed.hostname.toLowerCase();
    if (
      host === "localhost" ||
      host === "127.0.0.1" ||
      host === "::1" ||
      host.endsWith(".local") ||
      host.endsWith(".internal")
    ) {
      return false;
    }
    return true;
  } catch {
    return false;
  }
}

function normalizeWhitespace(text: string): string {
  return text
    .replace(/\u200b/g, "")
    .replace(/\r\n/g, "\n")
    .replace(/[ \t]+/g, " ")
    .replace(/\n{3,}/g, "\n\n")
    .trim();
}

/**
 * Extracts text while preserving emoji `<img alt="🔥">` elements (critical on X/Twitter
 * and Instagram where custom emoji sprites replace Unicode text nodes).
 */
function extractRichText(root: Element): string {
  const parts: string[] = [];

  const walk = (node: Node): void => {
    if (node.nodeType === Node.TEXT_NODE) {
      if (node.textContent) {
        parts.push(node.textContent);
      }
      return;
    }
    if (node.nodeType !== Node.ELEMENT_NODE) {
      return;
    }
    const el = node as HTMLElement;
    if (el.dataset.jindoWidget === "true" || el.closest('[data-jindo-widget="true"]')) {
      return;
    }

    const tag = el.tagName;
    if (tag === "SCRIPT" || tag === "STYLE" || tag === "SVG") {
      return;
    }
    if (tag === "BR") {
      parts.push("\n");
      return;
    }
    if (tag === "IMG") {
      const alt = (el as HTMLImageElement).alt?.trim();
      if (alt && alt.length <= 8) {
        parts.push(alt);
      }
      return;
    }
    if (tag === "BUTTON") {
      const btnText = el.textContent?.trim().toLowerCase() ?? "";
      if (btnText === "more" || btnText === "less" || btnText === "see translation") {
        return;
      }
    }

    for (const child of Array.from(el.childNodes)) {
      walk(child);
    }
  };

  walk(root);
  return normalizeWhitespace(parts.join(""));
}

function isLargeEnoughImage(img: HTMLImageElement): boolean {
  const alt = (img.alt || "").toLowerCase();
  if (alt.includes("profile picture") || alt.includes("avatar")) {
    return false;
  }

  const rect = img.getBoundingClientRect();
  if (rect.width > 0 && rect.height > 0) {
    if (rect.width < MIN_MEDIA_DIMENSION_PX || rect.height < MIN_MEDIA_DIMENSION_PX) {
      return false;
    }
  }

  if (img.naturalWidth > 0 && img.naturalHeight > 0) {
    if (img.naturalWidth < MIN_MEDIA_DIMENSION_PX || img.naturalHeight < MIN_MEDIA_DIMENSION_PX) {
      return false;
    }
  }

  const attrW = Number.parseInt(img.getAttribute("width") ?? "", 10);
  const attrH = Number.parseInt(img.getAttribute("height") ?? "", 10);
  if (
    (!Number.isNaN(attrW) && attrW > 0 && attrW < MIN_MEDIA_DIMENSION_PX) ||
    (!Number.isNaN(attrH) && attrH > 0 && attrH < MIN_MEDIA_DIMENSION_PX)
  ) {
    return false;
  }

  // If neither layout nor intrinsic dimensions are populated yet, fall back to rejecting
  // obvious tiny avatar/icon URLs.
  if (rect.width === 0 && img.naturalWidth === 0) {
    const src = (img.currentSrc || img.src || "").toLowerCase();
    if (src.includes("s150x150") || src.includes("profile_images") || src.includes("emoji")) {
      return false;
    }
  }

  return true;
}

function extractInstagramHandle(article: HTMLElement): string | undefined {
  const headerLinks = Array.from(
    article.querySelectorAll<HTMLAnchorElement>('header a[href^="/"], a[role="link"][href^="/"]'),
  );

  for (const link of headerLinks) {
    const href = link.getAttribute("href") ?? "";
    const match = href.match(/^\/([a-zA-Z0-9._]{1,30})\/?(?:\?.*)?$/);
    if (!match) {
      continue;
    }
    const slug = match[1];
    if (slug && !IG_RESERVED_PATHS.has(slug.toLowerCase())) {
      return slug;
    }
  }

  const headerText = article.querySelector("header")?.textContent?.trim();
  if (headerText) {
    const token = headerText.split(/\s+/)[0]?.replace(/^@/, "");
    if (token && /^[a-zA-Z0-9._]{1,30}$/.test(token)) {
      return token;
    }
  }

  return undefined;
}

function isInstagramNoiseText(text: string, creatorHandle?: string): boolean {
  const cleaned = text.trim();
  if (cleaned.length < 2) {
    return true;
  }
  if (creatorHandle && cleaned.toLowerCase() === creatorHandle.toLowerCase()) {
    return true;
  }
  if (creatorHandle && cleaned.toLowerCase() === `@${creatorHandle.toLowerCase()}`) {
    return true;
  }
  return IG_UI_NOISE_PATTERNS.some((pattern) => pattern.test(cleaned));
}

function stripLeadingHandle(text: string, handle?: string): string {
  if (!handle) {
    return text;
  }
  const escaped = handle.replace(/[.*+?^${}()|[\]\\]/g, "\\$&");
  return text.replace(new RegExp(`^@?${escaped}\\s+`, "i"), "").trim();
}

function extractInstagramMedia(article: HTMLElement): MediaItem[] {
  const media: MediaItem[] = [];
  const seen = new Set<string>();

  const images = Array.from(article.querySelectorAll<HTMLImageElement>("img"));
  for (const img of images) {
    if (media.length >= MAX_MEDIA_ITEMS) {
      break;
    }
    if (img.closest("header") || img.closest('[data-jindo-widget="true"]')) {
      continue;
    }
    if (!isLargeEnoughImage(img)) {
      continue;
    }
    const candidateUrl = img.currentSrc || img.src;
    if (!isValidPublicMediaUrl(candidateUrl) || seen.has(candidateUrl)) {
      continue;
    }
    seen.add(candidateUrl);
    media.push({ type: "image", url: candidateUrl });
  }

  if (media.length < MAX_MEDIA_ITEMS) {
    const videos = Array.from(article.querySelectorAll<HTMLVideoElement>("video[poster]"));
    for (const video of videos) {
      if (media.length >= MAX_MEDIA_ITEMS) {
        break;
      }
      const posterUrl = video.poster;
      if (!isValidPublicMediaUrl(posterUrl) || seen.has(posterUrl)) {
        continue;
      }
      seen.add(posterUrl);
      media.push({
        type: "video",
        url: posterUrl,
        thumbnail_url: posterUrl,
      });
    }
  }

  return media;
}

function extractInstagramCaptionAndComments(
  article: HTMLElement,
  creatorHandle?: string,
): { caption: string; anchorElement: HTMLElement; topComments: string[] } | null {
  let captionEl: HTMLElement | null = null;
  let captionText = "";

  // Strategy 1: Explicit Instagram caption elements (`h1` on post detail or `._a9zs`)
  const primarySelectors = [
    "h1",
    "div._a9zs span",
    "div._a9zs",
    'span[dir="auto"]',
  ];

  const candidateSpans: Array<{ el: HTMLElement; text: string }> = [];

  for (const selector of primarySelectors) {
    const nodes = Array.from(article.querySelectorAll<HTMLElement>(selector));
    for (const node of nodes) {
      if (
        node.closest("header") ||
        node.closest("form") ||
        node.closest("button") ||
        node.closest("time") ||
        node.closest('[data-jindo-widget="true"]')
      ) {
        continue;
      }
      // Avoid picking wrapper spans whose child span already holds the exact text
      if (selector === 'span[dir="auto"]' && node.querySelector('span[dir="auto"]')) {
        continue;
      }
      const raw = extractRichText(node);
      const cleaned = stripLeadingHandle(raw, creatorHandle).replace(/\s*…?\s*more$/i, "").trim();
      if (isInstagramNoiseText(cleaned, creatorHandle)) {
        continue;
      }

      if (!captionEl && (selector === "h1" || selector.startsWith("div._a9zs"))) {
        captionEl = node;
        captionText = cleaned;
        break;
      }

      candidateSpans.push({ el: node, text: cleaned });
    }
    if (captionEl) {
      break;
    }
  }

  // Strategy 2: Best caption candidate among `span[dir="auto"]` blocks in the post body
  if (!captionEl && candidateSpans.length > 0) {
    // Prefer a candidate adjacent to or containing the creator handle, otherwise the first substantial block
    const authoredCandidate = creatorHandle
      ? candidateSpans.find((c) => {
          const parentText = c.el.parentElement?.textContent ?? "";
          return parentText.toLowerCase().includes(creatorHandle.toLowerCase());
        })
      : undefined;

    const chosen = authoredCandidate ?? candidateSpans[0]!;
    captionEl = chosen.el;
    captionText = chosen.text;
  }

  if (!captionEl || !captionText) {
    return null;
  }

  // Extract up to 2 visible top comments distinct from the primary caption
  const topComments: string[] = [];
  const seenComments = new Set<string>([captionText.toLowerCase()]);

  const commentCandidates = Array.from(
    article.querySelectorAll<HTMLElement>('ul li span[dir="auto"], span[dir="auto"]'),
  );

  for (const node of commentCandidates) {
    if (topComments.length >= MAX_TOP_COMMENTS) {
      break;
    }
    if (
      node === captionEl ||
      captionEl.contains(node) ||
      node.contains(captionEl) ||
      node.closest("header") ||
      node.closest("form") ||
      node.closest("button") ||
      node.closest("time") ||
      node.closest('[data-jindo-widget="true"]')
    ) {
      continue;
    }
    if (node.querySelector('span[dir="auto"]')) {
      continue;
    }

    const raw = extractRichText(node);
    if (isInstagramNoiseText(raw, creatorHandle)) {
      continue;
    }
    const key = raw.toLowerCase();
    if (seenComments.has(key)) {
      continue;
    }
    seenComments.add(key);
    topComments.push(raw);
  }

  const anchorElement =
    captionEl.closest<HTMLElement>("div._a9zs") ??
    (captionEl.tagName === "SPAN" && captionEl.parentElement ? captionEl.parentElement : captionEl);

  return { caption: captionText, anchorElement, topComments };
}

export function scrapeInstagramPost(article: HTMLElement): ExtractedPostResult | null {
  const creatorHandle = extractInstagramHandle(article);
  const extracted = extractInstagramCaptionAndComments(article, creatorHandle);
  if (!extracted) {
    return null;
  }

  const media = extractInstagramMedia(article);

  return {
    context: {
      platform: "instagram",
      text: extracted.caption,
      creatorHandle,
      media,
      topComments: extracted.topComments,
    },
    anchorElement: extracted.anchorElement,
  };
}

function extractXHandle(article: HTMLElement): string | undefined {
  const userNameBlock = article.querySelector<HTMLElement>('[data-testid="User-Name"]');
  if (userNameBlock) {
    const spans = Array.from(userNameBlock.querySelectorAll<HTMLSpanElement>("span"));
    for (const span of spans) {
      const txt = span.textContent?.trim() ?? "";
      if (txt.startsWith("@") && txt.length > 1) {
        return txt.slice(1);
      }
    }

    const links = Array.from(userNameBlock.querySelectorAll<HTMLAnchorElement>('a[href^="/"]'));
    for (const link of links) {
      const href = link.getAttribute("href") ?? "";
      const match = href.match(/^\/([a-zA-Z0-9_]{1,20})\/?$/);
      if (match?.[1]) {
        return match[1];
      }
    }
  }
  return undefined;
}

function extractXMedia(article: HTMLElement): MediaItem[] {
  const media: MediaItem[] = [];
  const seen = new Set<string>();

  const photoImgs = Array.from(
    article.querySelectorAll<HTMLImageElement>(
      '[data-testid="tweetPhoto"] img, [data-testid="card.layoutLarge.media"] img',
    ),
  );
  for (const img of photoImgs) {
    if (media.length >= MAX_MEDIA_ITEMS) {
      break;
    }
    if (img.closest('[data-testid="Tweet-User-Avatar"]')) {
      continue;
    }
    const candidateUrl = img.currentSrc || img.src;
    if (!isValidPublicMediaUrl(candidateUrl) || seen.has(candidateUrl)) {
      continue;
    }
    seen.add(candidateUrl);
    media.push({ type: "image", url: candidateUrl });
  }

  if (media.length < MAX_MEDIA_ITEMS) {
    const videos = Array.from(article.querySelectorAll<HTMLVideoElement>("video[poster]"));
    for (const video of videos) {
      if (media.length >= MAX_MEDIA_ITEMS) {
        break;
      }
      const posterUrl = video.poster;
      if (!isValidPublicMediaUrl(posterUrl) || seen.has(posterUrl)) {
        continue;
      }
      seen.add(posterUrl);
      media.push({
        type: "video",
        url: posterUrl,
        thumbnail_url: posterUrl,
      });
    }
  }

  return media;
}

export function scrapeXPost(article: HTMLElement): ExtractedPostResult | null {
  const tweetTextEl = article.querySelector<HTMLElement>('[data-testid="tweetText"]');
  if (!tweetTextEl) {
    return null;
  }

  const text = extractRichText(tweetTextEl);
  if (!text) {
    return null;
  }

  const creatorHandle = extractXHandle(article);
  const media = extractXMedia(article);

  return {
    context: {
      platform: "x",
      text,
      creatorHandle,
      media,
      topComments: [],
    },
    anchorElement: tweetTextEl,
  };
}

export function scrapePost(
  platform: SupportedPlatform,
  article: HTMLElement,
): ExtractedPostResult | null {
  return platform === "instagram" ? scrapeInstagramPost(article) : scrapeXPost(article);
}

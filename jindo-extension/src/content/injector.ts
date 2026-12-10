import type {
  SupportedPlatform,
  TranslatePostMessage,
  TranslatePostResult,
} from "../shared/types";
import { detectPlatform, scrapePost } from "./scraper";
import { JindoTranslationWidget } from "./ui";

const ATTACHED_ATTR = "data-jindo-attached";
const OBSERVER_DEBOUNCE_MS = 180;

function getArticleSelector(platform: SupportedPlatform): string {
  return platform === "x" ? 'article[data-testid="tweet"]' : "article";
}

function attachWidgetToArticle(platform: SupportedPlatform, article: HTMLElement): void {
  if (article.getAttribute(ATTACHED_ATTR) === "true") {
    return;
  }

  const initialExtraction = scrapePost(platform, article);
  if (!initialExtraction) {
    // Post has no caption text yet (e.g. still hydrating or media-only tweet).
    // Leave unmarked so a later mutation can attach once text renders.
    return;
  }

  article.setAttribute(ATTACHED_ATTR, "true");

  const widget = new JindoTranslationWidget(async () => {
    widget.setLoading();

    // Re-scrape fresh on click in case lazy media or comments loaded after mount.
    const latest = scrapePost(platform, article) ?? initialExtraction;

    const message: TranslatePostMessage = {
      type: "TRANSLATE_POST",
      payload: latest.context,
    };

    try {
      const result = (await chrome.runtime.sendMessage(message)) as
        | TranslatePostResult
        | undefined;

      if (!result) {
        widget.renderError({
          success: false,
          request_id: "extension-no-response",
          error: {
            code: "WORKER_UNAVAILABLE",
            message: "Jindo background service worker did not respond. Try reloading the page.",
            fallback_available: false,
          },
        });
        return;
      }

      if (result.ok) {
        widget.renderSuccess(
          result.response,
          latest.context.text,
          result.settingsSnapshot.showCulturalBreakdown,
        );
      } else {
        widget.renderError(result.error, result.httpStatus);
      }
    } catch (err) {
      const messageText =
        err instanceof Error && err.message.includes("Extension context invalidated")
          ? "Jindo was reloaded or updated. Refresh this tab to reconnect."
          : err instanceof Error
            ? err.message
            : "Failed to communicate with Jindo extension worker.";

      widget.renderError({
        success: false,
        request_id: "extension-runtime-error",
        error: {
          code: "RUNTIME_ERROR",
          message: messageText,
          fallback_available: false,
        },
      });
    }
  });

  initialExtraction.anchorElement.insertAdjacentElement("afterend", widget.hostElement);
}

function scanFeed(platform: SupportedPlatform): void {
  const selector = getArticleSelector(platform);
  const articles = document.querySelectorAll<HTMLElement>(selector);
  for (const article of Array.from(articles)) {
    attachWidgetToArticle(platform, article);
  }
}

function bootstrap(): void {
  const platform = detectPlatform();
  if (!platform) {
    return;
  }

  let debounceTimer: number | undefined;

  const scheduleScan = (): void => {
    if (debounceTimer !== undefined) {
      window.clearTimeout(debounceTimer);
    }
    debounceTimer = window.setTimeout(() => {
      debounceTimer = undefined;
      scanFeed(platform);
    }, OBSERVER_DEBOUNCE_MS);
  };

  // Initial scan for already-rendered feed posts
  scanFeed(platform);

  // Debounced MutationObserver for infinite-scroll & SPA feed navigation
  const observer = new MutationObserver((mutations) => {
    for (const mutation of mutations) {
      if (mutation.addedNodes.length === 0) {
        continue;
      }
      // Ignore mutations caused solely by inserting our own Jindo widget host
      let hasExternalNode = false;
      for (const node of Array.from(mutation.addedNodes)) {
        if (node instanceof HTMLElement && node.dataset.jindoWidget === "true") {
          continue;
        }
        hasExternalNode = true;
        break;
      }
      if (hasExternalNode) {
        scheduleScan();
        break;
      }
    }
  });

  const target = document.body ?? document.documentElement;
  if (target) {
    observer.observe(target, { childList: true, subtree: true });
  }
}

if (document.readyState === "loading") {
  document.addEventListener("DOMContentLoaded", bootstrap, { once: true });
} else {
  bootstrap();
}

import { DEFAULT_SETTINGS, getSettings, normalizeApiUrl, saveSettings } from "../shared/storage";
import type {
  ApiErrorResponse,
  CheckHealthMessage,
  CheckHealthResult,
  HealthResponse,
  RuntimeRequestMessage,
  ScrapedPostContext,
  TranslatePostResult,
  TranslationRequest,
  TranslationResponse,
} from "../shared/types";

const TRANSLATION_TIMEOUT_MS = 25_000;
const HEALTH_TIMEOUT_MS = 8_000;

function generateRequestId(): string {
  if (typeof crypto !== "undefined" && typeof crypto.randomUUID === "function") {
    return crypto.randomUUID();
  }
  return `jindo-${Date.now()}-${Math.random().toString(36).slice(2, 10)}`;
}

function buildErrorEnvelope(
  requestId: string,
  code: string,
  message: string,
  fallbackAvailable = false,
): ApiErrorResponse {
  return {
    success: false,
    request_id: requestId,
    error: {
      code,
      message,
      fallback_available: fallbackAvailable,
    },
  };
}

function isApiErrorResponse(value: unknown): value is ApiErrorResponse {
  if (!value || typeof value !== "object") {
    return false;
  }
  const obj = value as Record<string, unknown>;
  const err = obj.error as Record<string, unknown> | undefined;
  return (
    obj.success === false &&
    typeof obj.request_id === "string" &&
    !!err &&
    typeof err.code === "string" &&
    typeof err.message === "string"
  );
}

function isTranslationResponse(value: unknown): value is TranslationResponse {
  if (!value || typeof value !== "object") {
    return false;
  }
  const obj = value as Record<string, unknown>;
  const data = obj.data as Record<string, unknown> | undefined;
  return (
    obj.success === true &&
    typeof obj.request_id === "string" &&
    !!data &&
    typeof data.translated_text === "string" &&
    typeof data.detected_source_lang === "string"
  );
}

function isHealthResponse(value: unknown): value is HealthResponse {
  if (!value || typeof value !== "object") {
    return false;
  }
  const obj = value as Record<string, unknown>;
  const providers = obj.providers as Record<string, unknown> | undefined;
  return (
    typeof obj.status === "string" &&
    typeof obj.service === "string" &&
    !!providers &&
    typeof providers.llm_provider === "string"
  );
}

function normalizeHandle(raw: string | undefined): string | null {
  if (!raw) {
    return null;
  }
  const cleaned = raw.trim().replace(/^@+/, "");
  return cleaned.length > 0 ? cleaned : null;
}

async function fetchWithTimeout(
  url: string,
  init: RequestInit,
  timeoutMs: number,
): Promise<Response> {
  const controller = new AbortController();
  const timer = setTimeout(() => controller.abort(), timeoutMs);
  try {
    return await fetch(url, { ...init, signal: controller.signal });
  } finally {
    clearTimeout(timer);
  }
}

async function handleTranslatePost(payload: ScrapedPostContext): Promise<TranslatePostResult> {
  const requestId = generateRequestId();
  const text = payload.text.trim();

  if (!text) {
    return {
      ok: false,
      error: buildErrorEnvelope(
        requestId,
        "EMPTY_CONTENT",
        "No caption or post text was found to translate.",
      ),
    };
  }

  const settings = await getSettings();
  const apiUrl = normalizeApiUrl(settings.apiUrl);
  if (!apiUrl) {
    return {
      ok: false,
      error: buildErrorEnvelope(
        requestId,
        "INVALID_API_URL",
        "Configured Jindo API URL is invalid. Open the Jindo popup to update it.",
      ),
    };
  }

  const cleanHandle = normalizeHandle(payload.creatorHandle);
  const topComments = payload.topComments
    .map((c) => c.trim())
    .filter((c) => c.length > 0)
    .slice(0, 2);

  const requestBody: TranslationRequest = {
    request_id: requestId,
    source_lang: "auto",
    target_lang: settings.targetLang,
    surface: "post_caption",
    content: {
      text,
      ...(payload.media.length > 0 ? { media: payload.media.slice(0, 4) } : {}),
    },
    ...(cleanHandle
      ? {
          creator: {
            platform_user_id: `${payload.platform}:${cleanHandle.toLowerCase()}`,
            handle: `@${cleanHandle}`,
          },
        }
      : {}),
    ...(topComments.length > 0 || payload.parentText
      ? {
          thread_context: {
            ...(payload.parentText ? { parent_text: payload.parentText } : {}),
            ...(topComments.length > 0 ? { top_comments: topComments } : {}),
          },
        }
      : {}),
    options: {
      enable_local_search: settings.enableLocalSearch,
      include_cultural_notes: settings.showCulturalBreakdown,
      fallback_mode: "literal",
    },
  };

  const headers: Record<string, string> = {
    "Content-Type": "application/json",
    Accept: "application/json",
  };
  if (settings.apiKey.trim().length > 0) {
    headers["Authorization"] = `Bearer ${settings.apiKey.trim()}`;
  }

  const endpoint = `${apiUrl}/v1/translations`;

  try {
    const response = await fetchWithTimeout(
      endpoint,
      {
        method: "POST",
        headers,
        body: JSON.stringify(requestBody),
      },
      TRANSLATION_TIMEOUT_MS,
    );

    const rawText = await response.text();
    let parsed: unknown = null;
    try {
      parsed = rawText ? (JSON.parse(rawText) as unknown) : null;
    } catch {
      parsed = null;
    }

    if (response.ok && isTranslationResponse(parsed)) {
      return {
        ok: true,
        response: parsed,
        settingsSnapshot: {
          showCulturalBreakdown: settings.showCulturalBreakdown,
          targetLang: settings.targetLang,
        },
      };
    }

    if (isApiErrorResponse(parsed)) {
      return {
        ok: false,
        error: parsed,
        httpStatus: response.status,
      };
    }

    if (response.status === 401 || response.status === 403) {
      return {
        ok: false,
        httpStatus: response.status,
        error: buildErrorEnvelope(
          requestId,
          "UNAUTHORIZED",
          "Missing or invalid Bearer API key. Add your JINDO_API_KEYS token in the Jindo popup.",
        ),
      };
    }

    return {
      ok: false,
      httpStatus: response.status,
      error: buildErrorEnvelope(
        requestId,
        response.ok ? "INVALID_RESPONSE" : `HTTP_${response.status}`,
        response.ok
          ? "Jindo API returned an unexpected payload format."
          : `Jindo API returned HTTP ${response.status} ${response.statusText || ""}`.trim(),
      ),
    };
  } catch (err) {
    const isTimeout = err instanceof DOMException && err.name === "AbortError";
    return {
      ok: false,
      error: buildErrorEnvelope(
        requestId,
        isTimeout ? "REQUEST_TIMEOUT" : "NETWORK_ERROR",
        isTimeout
          ? "Jindo API timed out before responding. Check server load or try again."
          : `Could not reach Jindo API at ${apiUrl}. Make sure the server is running and host permissions are granted.`,
        false,
      ),
    };
  }
}

async function handleCheckHealth(message: CheckHealthMessage): Promise<CheckHealthResult> {
  const settings = await getSettings();
  const candidateUrl = message.apiUrl ?? settings.apiUrl;
  const apiUrl = normalizeApiUrl(candidateUrl);

  if (!apiUrl) {
    return {
      ok: false,
      message: "Enter a valid http:// or https:// API URL.",
    };
  }

  const startedAt = performance.now();
  try {
    const response = await fetchWithTimeout(
      `${apiUrl}/health`,
      {
        method: "GET",
        headers: { Accept: "application/json" },
      },
      HEALTH_TIMEOUT_MS,
    );
    const latencyMs = Math.max(1, Math.round(performance.now() - startedAt));

    if (!response.ok) {
      return {
        ok: false,
        httpStatus: response.status,
        message: `Health check failed with HTTP ${response.status}`,
      };
    }

    const parsed = (await response.json()) as unknown;
    if (!isHealthResponse(parsed)) {
      return {
        ok: false,
        httpStatus: response.status,
        message: "Endpoint responded, but does not match Jindo /health schema.",
      };
    }

    return {
      ok: true,
      health: parsed,
      latencyMs,
    };
  } catch (err) {
    const isTimeout = err instanceof DOMException && err.name === "AbortError";
    return {
      ok: false,
      message: isTimeout
        ? `Timed out waiting for ${apiUrl}/health`
        : `Unreachable: could not connect to ${apiUrl}`,
    };
  }
}

chrome.runtime.onInstalled.addListener(() => {
  void getSettings()
    .then((existing) => saveSettings({ ...DEFAULT_SETTINGS, ...existing }))
    .catch(() => {
      // Non-fatal on install
    });
});

chrome.runtime.onMessage.addListener(
  (message: RuntimeRequestMessage, _sender, sendResponse) => {
    if (!message || typeof message !== "object" || !("type" in message)) {
      return false;
    }

    if (message.type === "TRANSLATE_POST") {
      void handleTranslatePost(message.payload)
        .then((result) => sendResponse(result))
        .catch((err: unknown) => {
          const fallbackMsg = err instanceof Error ? err.message : "Unexpected extension worker error.";
          sendResponse({
            ok: false,
            error: buildErrorEnvelope(generateRequestId(), "WORKER_ERROR", fallbackMsg),
          } satisfies TranslatePostResult);
        });
      return true;
    }

    if (message.type === "CHECK_HEALTH") {
      void handleCheckHealth(message)
        .then((result) => sendResponse(result))
        .catch((err: unknown) => {
          sendResponse({
            ok: false,
            message: err instanceof Error ? err.message : "Health check failed unexpectedly.",
          } satisfies CheckHealthResult);
        });
      return true;
    }

    return false;
  },
);

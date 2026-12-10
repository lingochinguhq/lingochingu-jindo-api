import type { ExtensionSettings, TargetLanguage } from "./types";

export const STORAGE_KEY = "jindo_extension_settings";

export const DEFAULT_API_URL = "http://localhost:8080";

export const SUPPORTED_TARGET_LANGUAGES: ReadonlyArray<{
  code: TargetLanguage;
  label: string;
  nativeName: string;
}> = [
  { code: "en", label: "English", nativeName: "English" },
  { code: "ko", label: "Korean", nativeName: "한국어" },
  { code: "zh", label: "Chinese", nativeName: "中文" },
  { code: "ja", label: "Japanese", nativeName: "日本語" },
  { code: "es", label: "Spanish", nativeName: "Español" },
  { code: "fr", label: "French", nativeName: "Français" },
  { code: "ar", label: "Arabic", nativeName: "العربية" },
  { code: "de", label: "German", nativeName: "Deutsch" },
];

export const DEFAULT_SETTINGS: ExtensionSettings = {
  apiUrl: DEFAULT_API_URL,
  apiKey: "",
  targetLang: "en",
  enableLocalSearch: true,
  showCulturalBreakdown: true,
};

const VALID_LANG_CODES = new Set<string>(SUPPORTED_TARGET_LANGUAGES.map((l) => l.code));

export function isValidTargetLanguage(value: unknown): value is TargetLanguage {
  return typeof value === "string" && VALID_LANG_CODES.has(value);
}

/**
 * Normalizes a user-supplied Jindo API base URL by trimming whitespace and
 * stripping trailing slashes. Returns `null` if not a valid `http:`/`https:` URL.
 */
export function normalizeApiUrl(raw: string): string | null {
  const trimmed = raw.trim();
  if (!trimmed) {
    return null;
  }

  try {
    const parsed = new URL(trimmed);
    if (parsed.protocol !== "http:" && parsed.protocol !== "https:") {
      return null;
    }
    const cleanPath = parsed.pathname.replace(/\/+$/, "");
    return `${parsed.origin}${cleanPath}`;
  } catch {
    return null;
  }
}

/**
 * Builds a Chrome MV3 host permission match pattern (`https://host/*`) for
 * requesting optional permissions when users configure a custom API origin.
 */
export function originPatternFromUrl(apiUrl: string): string | null {
  try {
    const parsed = new URL(apiUrl);
    if (parsed.protocol !== "http:" && parsed.protocol !== "https:") {
      return null;
    }
    return `${parsed.origin}/*`;
  } catch {
    return null;
  }
}

export function sanitizeSettings(raw: Partial<ExtensionSettings> | undefined): ExtensionSettings {
  const normalizedUrl =
    typeof raw?.apiUrl === "string" ? normalizeApiUrl(raw.apiUrl) : null;

  return {
    apiUrl: normalizedUrl ?? DEFAULT_SETTINGS.apiUrl,
    apiKey: typeof raw?.apiKey === "string" ? raw.apiKey.trim() : DEFAULT_SETTINGS.apiKey,
    targetLang: isValidTargetLanguage(raw?.targetLang)
      ? raw.targetLang
      : DEFAULT_SETTINGS.targetLang,
    enableLocalSearch:
      typeof raw?.enableLocalSearch === "boolean"
        ? raw.enableLocalSearch
        : DEFAULT_SETTINGS.enableLocalSearch,
    showCulturalBreakdown:
      typeof raw?.showCulturalBreakdown === "boolean"
        ? raw.showCulturalBreakdown
        : DEFAULT_SETTINGS.showCulturalBreakdown,
  };
}

export async function getSettings(): Promise<ExtensionSettings> {
  const result = await chrome.storage.local.get(STORAGE_KEY);
  const stored = result[STORAGE_KEY] as Partial<ExtensionSettings> | undefined;
  return sanitizeSettings(stored);
}

export async function saveSettings(
  partial: Partial<ExtensionSettings>,
): Promise<ExtensionSettings> {
  const current = await getSettings();
  const next = sanitizeSettings({ ...current, ...partial });
  await chrome.storage.local.set({ [STORAGE_KEY]: next });
  return next;
}

export function onSettingsChanged(
  callback: (nextSettings: ExtensionSettings) => void,
): () => void {
  const listener = (
    changes: Record<string, chrome.storage.StorageChange>,
    areaName: string,
  ): void => {
    if (areaName !== "local") {
      return;
    }
    const change = changes[STORAGE_KEY];
    if (!change) {
      return;
    }
    callback(sanitizeSettings(change.newValue as Partial<ExtensionSettings> | undefined));
  };

  chrome.storage.onChanged.addListener(listener);
  return () => chrome.storage.onChanged.removeListener(listener);
}

import {
  DEFAULT_API_URL,
  SUPPORTED_TARGET_LANGUAGES,
  getSettings,
  normalizeApiUrl,
  originPatternFromUrl,
  saveSettings,
} from "../shared/storage";
import type { CheckHealthMessage, CheckHealthResult, TargetLanguage } from "../shared/types";

const form = document.getElementById("settingsForm") as HTMLFormElement;
const apiUrlInput = document.getElementById("apiUrl") as HTMLInputElement;
const apiUrlHint = document.getElementById("apiUrlHint") as HTMLParagraphElement;
const apiKeyInput = document.getElementById("apiKey") as HTMLInputElement;
const toggleApiKeyBtn = document.getElementById("toggleApiKeyVisibility") as HTMLButtonElement;
const targetLangSelect = document.getElementById("targetLang") as HTMLSelectElement;
const enableLocalSearchInput = document.getElementById("enableLocalSearch") as HTMLInputElement;
const showCulturalBreakdownInput = document.getElementById(
  "showCulturalBreakdown",
) as HTMLInputElement;
const testConnectionBtn = document.getElementById("testConnectionBtn") as HTMLButtonElement;
const saveBtn = document.getElementById("saveBtn") as HTMLButtonElement;
const statusBadge = document.getElementById("statusBadge") as HTMLDivElement;
const statusBadgeText = document.getElementById("statusBadgeText") as HTMLSpanElement;
const healthPanel = document.getElementById("healthPanel") as HTMLElement;
const saveFeedback = document.getElementById("saveFeedback") as HTMLParagraphElement;

let feedbackTimer: number | undefined;

function populateLanguages(): void {
  targetLangSelect.replaceChildren();
  for (const lang of SUPPORTED_TARGET_LANGUAGES) {
    const option = document.createElement("option");
    option.value = lang.code;
    option.textContent =
      lang.label === lang.nativeName
        ? `${lang.label} (${lang.code.toUpperCase()})`
        : `${lang.label} — ${lang.nativeName} (${lang.code.toUpperCase()})`;
    targetLangSelect.appendChild(option);
  }
}

function setStatusBadge(
  state: "idle" | "loading" | "online" | "offline",
  label: string,
): void {
  statusBadge.className = `status-badge status-${state}`;
  statusBadgeText.textContent = label;
}

function showFeedback(message: string, kind: "neutral" | "success" | "error" = "neutral"): void {
  if (feedbackTimer !== undefined) {
    window.clearTimeout(feedbackTimer);
  }
  saveFeedback.textContent = message;
  saveFeedback.className = kind === "neutral" ? "save-feedback" : `save-feedback ${kind}`;
  if (message) {
    feedbackTimer = window.setTimeout(() => {
      saveFeedback.textContent = "";
      saveFeedback.className = "save-feedback";
    }, 3000);
  }
}

function renderHealthResult(result: CheckHealthResult): void {
  healthPanel.replaceChildren();
  healthPanel.classList.remove("hidden", "ok", "err");

  if (result.ok) {
    const { providers, version, status } = result.health;
    setStatusBadge("online", `Connected • ${providers.llm_provider}`);
    healthPanel.classList.add("ok");

    const headline = document.createElement("div");
    headline.className = "health-headline";

    const left = document.createElement("span");
    left.textContent = `Jindo v${version} (${status.toUpperCase()})`;
    const right = document.createElement("span");
    right.textContent = `${result.latencyMs}ms`;
    headline.append(left, right);

    const chips = document.createElement("div");
    chips.className = "provider-chips";

    const chipItems = [
      `LLM: ${providers.llm_provider} (${providers.llm_model})`,
      `Search: ${providers.search_naver}`,
      `Cache: ${providers.cache_backend}`,
      `DB: ${providers.database_backend}`,
    ];
    for (const label of chipItems) {
      const chip = document.createElement("span");
      chip.className = "provider-chip";
      chip.textContent = label;
      chips.appendChild(chip);
    }

    healthPanel.append(headline, chips);
  } else {
    setStatusBadge("offline", result.httpStatus ? `Error ${result.httpStatus}` : "Offline");
    healthPanel.classList.add("err");

    const headline = document.createElement("div");
    headline.className = "health-headline";
    headline.textContent = "Connection failed";

    const detail = document.createElement("p");
    detail.textContent = result.message;

    healthPanel.append(headline, detail);
  }
}

/**
 * Requests optional Chrome MV3 host permission if the user configured a custom
 * API origin outside the default `http://localhost:8080/*`. Must be called
 * inside a user-gesture handler (Save / Test Connection button click).
 */
async function ensureOriginPermission(apiUrl: string): Promise<boolean> {
  const pattern = originPatternFromUrl(apiUrl);
  if (!pattern) {
    return false;
  }

  if (pattern === `${DEFAULT_API_URL}/*`) {
    return true;
  }

  if (!chrome.permissions?.contains || !chrome.permissions?.request) {
    return true;
  }

  try {
    const alreadyGranted = await chrome.permissions.contains({ origins: [pattern] });
    if (alreadyGranted) {
      return true;
    }
    return await chrome.permissions.request({ origins: [pattern] });
  } catch {
    return false;
  }
}

function readAndValidateApiUrl(): string | null {
  const normalized = normalizeApiUrl(apiUrlInput.value);
  if (!normalized) {
    apiUrlHint.textContent = "Enter a valid URL starting with http:// or https://";
    apiUrlHint.classList.add("error");
    return null;
  }
  apiUrlHint.textContent = "Local Jindo server or custom HTTPS API origin.";
  apiUrlHint.classList.remove("error");
  apiUrlInput.value = normalized;
  return normalized;
}

async function persistFormSettings(requestHostPermission: boolean): Promise<string | null> {
  const normalizedUrl = readAndValidateApiUrl();
  if (!normalizedUrl) {
    return null;
  }

  if (requestHostPermission) {
    const granted = await ensureOriginPermission(normalizedUrl);
    if (!granted) {
      showFeedback("Host permission denied for custom API origin.", "error");
    }
  }

  await saveSettings({
    apiUrl: normalizedUrl,
    apiKey: apiKeyInput.value.trim(),
    targetLang: targetLangSelect.value as TargetLanguage,
    enableLocalSearch: enableLocalSearchInput.checked,
    showCulturalBreakdown: showCulturalBreakdownInput.checked,
  });

  return normalizedUrl;
}

async function runHealthCheck(apiUrl: string): Promise<void> {
  testConnectionBtn.disabled = true;
  setStatusBadge("loading", "Checking…");

  try {
    const message: CheckHealthMessage = { type: "CHECK_HEALTH", apiUrl };
    const result = (await chrome.runtime.sendMessage(message)) as CheckHealthResult | undefined;
    if (!result) {
      renderHealthResult({
        ok: false,
        message: "Extension background worker did not respond.",
      });
      return;
    }
    renderHealthResult(result);
  } catch (err) {
    renderHealthResult({
      ok: false,
      message: err instanceof Error ? err.message : "Failed to reach background worker.",
    });
  } finally {
    testConnectionBtn.disabled = false;
  }
}

async function initPopup(): Promise<void> {
  populateLanguages();

  const settings = await getSettings();
  apiUrlInput.value = settings.apiUrl;
  apiKeyInput.value = settings.apiKey;
  targetLangSelect.value = settings.targetLang;
  enableLocalSearchInput.checked = settings.enableLocalSearch;
  showCulturalBreakdownInput.checked = settings.showCulturalBreakdown;

  toggleApiKeyBtn.addEventListener("click", () => {
    const isPassword = apiKeyInput.type === "password";
    apiKeyInput.type = isPassword ? "text" : "password";
    toggleApiKeyBtn.setAttribute("aria-label", isPassword ? "Hide API key" : "Show API key");
  });

  // Auto-save instant preferences (language & feature toggles)
  const autoSaveInstantPref = async (): Promise<void> => {
    await saveSettings({
      targetLang: targetLangSelect.value as TargetLanguage,
      enableLocalSearch: enableLocalSearchInput.checked,
      showCulturalBreakdown: showCulturalBreakdownInput.checked,
    });
    showFeedback("Preferences updated", "success");
  };

  targetLangSelect.addEventListener("change", () => {
    void autoSaveInstantPref();
  });
  enableLocalSearchInput.addEventListener("change", () => {
    void autoSaveInstantPref();
  });
  showCulturalBreakdownInput.addEventListener("change", () => {
    void autoSaveInstantPref();
  });

  form.addEventListener("submit", (event) => {
    event.preventDefault();
    saveBtn.disabled = true;
    void persistFormSettings(true)
      .then((savedUrl) => {
        if (savedUrl) {
          showFeedback("Settings saved", "success");
        }
      })
      .finally(() => {
        saveBtn.disabled = false;
      });
  });

  testConnectionBtn.addEventListener("click", () => {
    void persistFormSettings(true).then((savedUrl) => {
      if (savedUrl) {
        void runHealthCheck(savedUrl);
      }
    });
  });

  // Perform a lightweight background health probe on popup open using saved URL
  const initialUrl = normalizeApiUrl(settings.apiUrl);
  if (initialUrl) {
    void runHealthCheck(initialUrl);
  }
}

void initPopup();

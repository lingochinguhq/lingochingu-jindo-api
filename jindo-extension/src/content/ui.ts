import type {
  ApiErrorResponse,
  DecodedSlang,
  TranslationResponse,
} from "../shared/types";

export type TranslateTriggerCallback = () => Promise<void>;

function detectPageDarkMode(): boolean {
  const parseRgb = (color: string): [number, number, number] | null => {
    const match = color.match(/rgba?\(\s*(\d+),\s*(\d+),\s*(\d+)(?:,\s*([\d.]+))?\s*\)/i);
    if (!match) {
      return null;
    }
    const alpha = match[4] !== undefined ? Number.parseFloat(match[4]) : 1;
    if (alpha === 0) {
      return null;
    }
    return [Number(match[1]), Number(match[2]), Number(match[3])];
  };

  for (const el of [document.body, document.documentElement]) {
    if (!el) {
      continue;
    }
    const bg = window.getComputedStyle(el).backgroundColor;
    const rgb = parseRgb(bg);
    if (rgb) {
      const luminance = (0.2126 * rgb[0] + 0.7152 * rgb[1] + 0.0722 * rgb[2]) / 255;
      return luminance < 0.45;
    }
  }

  return window.matchMedia?.("(prefers-color-scheme: dark)").matches ?? false;
}

function formatLangCode(code: string): string {
  return code.trim().toUpperCase();
}

function formatToneLabel(tone: string): string {
  return tone.trim().replace(/\s+/g, "_");
}

const SHADOW_STYLES = `
:host {
  display: block;
  margin-top: 6px;
  margin-bottom: 4px;
  font-family: -apple-system, BlinkMacSystemFont, "Inter", "Segoe UI", Roboto, Helvetica, Arial, sans-serif;
  line-height: 1.45;
  -webkit-font-smoothing: antialiased;
  text-align: left;
}

.jindo-wrap {
  --j-bg: #ffffff;
  --j-bg-elevated: #f8fafc;
  --j-border: rgba(15, 23, 42, 0.12);
  --j-text: #0f172a;
  --j-text-secondary: #475569;
  --j-text-muted: #64748b;
  --j-accent: #ea580c;
  --j-accent-soft: rgba(234, 88, 12, 0.1);
  --j-accent-border: rgba(234, 88, 12, 0.24);
  --j-pill-bg: rgba(15, 23, 42, 0.045);
  --j-pill-hover: rgba(15, 23, 42, 0.09);
  --j-teal-bg: rgba(13, 148, 136, 0.1);
  --j-teal-text: #0f766e;
  --j-note-bg: rgba(245, 158, 11, 0.09);
  --j-note-border: rgba(245, 158, 11, 0.25);
  --j-err-bg: rgba(239, 68, 68, 0.08);
  --j-err-border: rgba(239, 68, 68, 0.26);
  --j-err-text: #b91c1c;
  --j-shimmer-a: rgba(15, 23, 42, 0.06);
  --j-shimmer-b: rgba(15, 23, 42, 0.13);
  --j-shadow: 0 2px 10px rgba(15, 23, 42, 0.06);
  color: var(--j-text);
  font-size: 13px;
}

.jindo-wrap[data-theme="dark"] {
  --j-bg: #141920;
  --j-bg-elevated: #1b222c;
  --j-border: rgba(255, 255, 255, 0.11);
  --j-text: #f1f5f9;
  --j-text-secondary: #cbd5e1;
  --j-text-muted: #94a3b8;
  --j-accent: #fb923c;
  --j-accent-soft: rgba(251, 146, 60, 0.14);
  --j-accent-border: rgba(251, 146, 60, 0.28);
  --j-pill-bg: rgba(255, 255, 255, 0.06);
  --j-pill-hover: rgba(255, 255, 255, 0.11);
  --j-teal-bg: rgba(45, 212, 191, 0.14);
  --j-teal-text: #5eead4;
  --j-note-bg: rgba(251, 191, 36, 0.1);
  --j-note-border: rgba(251, 191, 36, 0.24);
  --j-err-bg: rgba(248, 113, 113, 0.12);
  --j-err-border: rgba(248, 113, 113, 0.3);
  --j-err-text: #fca5a5;
  --j-shimmer-a: rgba(255, 255, 255, 0.06);
  --j-shimmer-b: rgba(255, 255, 255, 0.14);
  --j-shadow: 0 4px 16px rgba(0, 0, 0, 0.32);
}

* {
  box-sizing: border-box;
}

.trigger-row {
  display: flex;
  align-items: center;
  gap: 8px;
}

.trigger-btn {
  appearance: none;
  border: 1px solid var(--j-border);
  background: var(--j-pill-bg);
  color: var(--j-text-secondary);
  font-family: inherit;
  font-size: 11.5px;
  font-weight: 600;
  line-height: 1;
  padding: 5px 10px;
  border-radius: 999px;
  display: inline-flex;
  align-items: center;
  gap: 6px;
  cursor: pointer;
  transition: background-color 140ms ease, border-color 140ms ease, color 140ms ease;
}

.trigger-btn:hover {
  background: var(--j-pill-hover);
  color: var(--j-text);
  border-color: var(--j-accent-border);
}

.trigger-btn:disabled {
  opacity: 0.7;
  cursor: wait;
}

.trigger-btn .glyph {
  display: inline-flex;
  align-items: center;
  color: var(--j-accent);
}

.card {
  margin-top: 7px;
  background: var(--j-bg);
  border: 1px solid var(--j-border);
  border-radius: 12px;
  padding: 11px 13px;
  box-shadow: var(--j-shadow);
  display: flex;
  flex-direction: column;
  gap: 9px;
}

.card.hidden {
  display: none;
}

/* Loading shimmer */
.shimmer-stack {
  display: flex;
  flex-direction: column;
  gap: 7px;
}

.shimmer-bar {
  height: 11px;
  border-radius: 6px;
  background: linear-gradient(
    90deg,
    var(--j-shimmer-a) 25%,
    var(--j-shimmer-b) 50%,
    var(--j-shimmer-a) 75%
  );
  background-size: 200% 100%;
  animation: jindo-shimmer 1.25s linear infinite;
}

.shimmer-bar.w-92 {
  width: 92%;
}
.shimmer-bar.w-74 {
  width: 74%;
}
.shimmer-bar.w-48 {
  width: 48%;
  height: 9px;
}

.shimmer-label {
  font-size: 11px;
  color: var(--j-text-muted);
  display: flex;
  align-items: center;
  gap: 6px;
}

@keyframes jindo-shimmer {
  0% {
    background-position: 200% 0;
  }
  100% {
    background-position: -200% 0;
  }
}

/* Card header */
.card-header {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 8px;
  flex-wrap: wrap;
}

.header-left {
  display: flex;
  align-items: center;
  gap: 6px;
  flex-wrap: wrap;
}

.brand-pill {
  font-size: 10.5px;
  font-weight: 700;
  letter-spacing: 0.02em;
  color: var(--j-accent);
  background: var(--j-accent-soft);
  border: 1px solid var(--j-accent-border);
  padding: 2px 7px;
  border-radius: 999px;
}

.lang-tone-badge {
  font-size: 11px;
  font-weight: 600;
  color: var(--j-text-secondary);
  background: var(--j-bg-elevated);
  border: 1px solid var(--j-border);
  padding: 2px 8px;
  border-radius: 999px;
}

.header-right {
  display: flex;
  align-items: center;
  gap: 6px;
}

.meta-tag {
  font-size: 10.5px;
  color: var(--j-text-muted);
}

.close-btn {
  appearance: none;
  border: none;
  background: transparent;
  color: var(--j-text-muted);
  width: 22px;
  height: 22px;
  border-radius: 6px;
  display: grid;
  place-items: center;
  cursor: pointer;
  font-size: 14px;
  line-height: 1;
}

.close-btn:hover {
  background: var(--j-pill-hover);
  color: var(--j-text);
}

/* Translation text */
.translation-body {
  font-size: 13.5px;
  line-height: 1.5;
  color: var(--j-text);
  white-space: pre-wrap;
  word-break: break-word;
}

.fallback-block {
  background: var(--j-bg-elevated);
  border: 1px solid var(--j-border);
  border-radius: 8px;
  padding: 8px 10px;
  display: flex;
  flex-direction: column;
  gap: 6px;
}

.fallback-label {
  font-size: 10px;
  font-weight: 700;
  text-transform: uppercase;
  letter-spacing: 0.05em;
  color: var(--j-text-muted);
}

.fallback-text {
  font-size: 12.5px;
  color: var(--j-text-secondary);
  white-space: pre-wrap;
  word-break: break-word;
}

/* Decoded slang pills */
.slang-section {
  display: flex;
  flex-direction: column;
  gap: 6px;
}

.section-label {
  font-size: 10.5px;
  font-weight: 700;
  text-transform: uppercase;
  letter-spacing: 0.05em;
  color: var(--j-text-muted);
}

.slang-list {
  display: flex;
  flex-wrap: wrap;
  gap: 6px;
}

.slang-pill {
  display: inline-flex;
  align-items: baseline;
  flex-wrap: wrap;
  gap: 5px;
  padding: 5px 9px;
  border-radius: 9px;
  background: var(--j-bg-elevated);
  border: 1px solid var(--j-border);
  font-size: 12px;
  max-width: 100%;
}

.slang-term {
  font-weight: 700;
  color: var(--j-accent);
}

.slang-meaning {
  color: var(--j-text);
}

.slang-source {
  font-family: ui-monospace, SFMono-Regular, Menlo, Monaco, Consolas, monospace;
  font-size: 10px;
  color: var(--j-teal-text);
  background: var(--j-teal-bg);
  padding: 1px 6px;
  border-radius: 999px;
}

/* Cultural note & visual grounding */
.intel-block {
  display: flex;
  flex-direction: column;
  gap: 6px;
}

.visual-badge {
  display: inline-flex;
  align-items: center;
  gap: 5px;
  width: fit-content;
  font-size: 11px;
  font-weight: 600;
  color: var(--j-teal-text);
  background: var(--j-teal-bg);
  padding: 3px 8px;
  border-radius: 999px;
}

.visual-summary {
  font-size: 11.5px;
  color: var(--j-text-muted);
}

.cultural-note {
  background: var(--j-note-bg);
  border: 1px solid var(--j-note-border);
  border-radius: 8px;
  padding: 7px 10px;
  font-size: 12px;
  color: var(--j-text-secondary);
}

.cultural-note strong {
  color: var(--j-text);
  font-weight: 600;
}

/* Footer actions */
.card-footer {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 10px;
  padding-top: 2px;
  border-top: 1px solid var(--j-border);
  flex-wrap: wrap;
}

.link-btn {
  appearance: none;
  border: none;
  background: transparent;
  color: var(--j-accent);
  font-family: inherit;
  font-size: 11.5px;
  font-weight: 600;
  padding: 2px 0;
  cursor: pointer;
}

.link-btn:hover {
  text-decoration: underline;
}

.footer-right {
  display: flex;
  align-items: center;
  gap: 10px;
}

.subtle-btn {
  appearance: none;
  border: none;
  background: transparent;
  color: var(--j-text-muted);
  font-family: inherit;
  font-size: 11px;
  font-weight: 500;
  padding: 2px 0;
  cursor: pointer;
}

.subtle-btn:hover {
  color: var(--j-text);
}

/* Error banner */
.error-banner {
  background: var(--j-err-bg);
  border: 1px solid var(--j-err-border);
  border-radius: 10px;
  padding: 9px 11px;
  color: var(--j-err-text);
  display: flex;
  flex-direction: column;
  gap: 5px;
}

.error-top {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 8px;
}

.error-code {
  font-family: ui-monospace, SFMono-Regular, Menlo, Monaco, Consolas, monospace;
  font-size: 10.5px;
  font-weight: 700;
  padding: 1px 6px;
  border-radius: 5px;
  background: rgba(239, 68, 68, 0.14);
}

.error-msg {
  font-size: 12px;
  line-height: 1.4;
}

.error-hint {
  font-size: 11px;
  opacity: 0.88;
}

.retry-btn {
  appearance: none;
  border: 1px solid var(--j-err-border);
  background: transparent;
  color: inherit;
  font-family: inherit;
  font-size: 11px;
  font-weight: 600;
  padding: 3px 9px;
  border-radius: 6px;
  cursor: pointer;
}

.retry-btn:hover {
  background: rgba(239, 68, 68, 0.14);
}
`;

export class JindoTranslationWidget {
  public readonly hostElement: HTMLDivElement;
  private readonly shadow: ShadowRoot;
  private readonly wrap: HTMLDivElement;
  private readonly triggerBtn: HTMLButtonElement;
  private readonly triggerLabel: HTMLSpanElement;
  private readonly card: HTMLDivElement;
  private readonly onTranslate: TranslateTriggerCallback;

  private isLoading = false;
  private isCardVisible = false;
  private showLiteralMode = false;
  private lastOriginalText = "";
  private lastResponse: TranslationResponse | null = null;
  private showCulturalBreakdown = true;

  constructor(onTranslate: TranslateTriggerCallback) {
    this.onTranslate = onTranslate;

    this.hostElement = document.createElement("div");
    this.hostElement.dataset.jindoWidget = "true";
    this.hostElement.className = "jindo-extension-host";

    // Prevent host-page click handlers (e.g. X tweet navigation click) from firing when
    // interacting with Jindo's trigger pill or translation card.
    this.hostElement.addEventListener("click", (event) => {
      event.stopPropagation();
    });

    this.shadow = this.hostElement.attachShadow({ mode: "open" });

    const styleEl = document.createElement("style");
    styleEl.textContent = SHADOW_STYLES;

    this.wrap = document.createElement("div");
    this.wrap.className = "jindo-wrap";
    this.syncTheme();

    const triggerRow = document.createElement("div");
    triggerRow.className = "trigger-row";

    this.triggerBtn = document.createElement("button");
    this.triggerBtn.type = "button";
    this.triggerBtn.className = "trigger-btn";

    const glyph = document.createElement("span");
    glyph.className = "glyph";
    glyph.setAttribute("aria-hidden", "true");
    glyph.innerHTML = `<svg viewBox="0 0 16 16" width="13" height="13" fill="none">
      <circle cx="4.6" cy="4.8" r="1.45" fill="currentColor" opacity="0.85"/>
      <path d="M7.4 4.2H11.6M9.8 4.2V9.8C9.8 11.4 8.6 12.6 7 12.6C6 12.6 5.2 12.1 4.8 11.4" stroke="currentColor" stroke-width="1.6" stroke-linecap="round" stroke-linejoin="round"/>
    </svg>`;

    this.triggerLabel = document.createElement("span");
    this.triggerLabel.textContent = "Translate with Jindo";

    this.triggerBtn.append(glyph, this.triggerLabel);
    this.triggerBtn.addEventListener("click", (event) => {
      event.preventDefault();
      event.stopPropagation();
      this.handleTriggerClick();
    });

    triggerRow.appendChild(this.triggerBtn);

    this.card = document.createElement("div");
    this.card.className = "card hidden";

    this.wrap.append(triggerRow, this.card);
    this.shadow.append(styleEl, this.wrap);
  }

  public syncTheme(): void {
    this.wrap.dataset.theme = detectPageDarkMode() ? "dark" : "light";
  }

  private handleTriggerClick(): void {
    if (this.isLoading) {
      return;
    }

    if (this.lastResponse) {
      this.isCardVisible = !this.isCardVisible;
      this.card.classList.toggle("hidden", !this.isCardVisible);
      this.triggerLabel.textContent = this.isCardVisible
        ? "Hide Jindo translation"
        : "Show Jindo translation";
      return;
    }

    void this.onTranslate();
  }

  public setLoading(): void {
    this.syncTheme();
    this.isLoading = true;
    this.isCardVisible = true;
    this.triggerBtn.disabled = true;
    this.triggerLabel.textContent = "Translating…";

    this.card.classList.remove("hidden");
    this.card.replaceChildren();

    const stack = document.createElement("div");
    stack.className = "shimmer-stack";

    const label = document.createElement("div");
    label.className = "shimmer-label";
    label.textContent = "Jindo is decoding context, tone & local slang…";

    const bar1 = document.createElement("div");
    bar1.className = "shimmer-bar w-92";
    const bar2 = document.createElement("div");
    bar2.className = "shimmer-bar w-74";
    const bar3 = document.createElement("div");
    bar3.className = "shimmer-bar w-48";

    stack.append(label, bar1, bar2, bar3);
    this.card.appendChild(stack);
  }

  public renderSuccess(
    response: TranslationResponse,
    originalText: string,
    showCulturalBreakdown: boolean,
  ): void {
    this.syncTheme();
    this.isLoading = false;
    this.isCardVisible = true;
    this.showLiteralMode = false;
    this.lastResponse = response;
    this.lastOriginalText = originalText;
    this.showCulturalBreakdown = showCulturalBreakdown;

    this.triggerBtn.disabled = false;
    this.triggerLabel.textContent = "Hide Jindo translation";
    this.renderTranslationCard();
  }

  public renderError(error: ApiErrorResponse, httpStatus?: number): void {
    this.syncTheme();
    this.isLoading = false;
    this.isCardVisible = true;
    this.triggerBtn.disabled = false;
    this.triggerLabel.textContent = "Translate with Jindo";

    this.card.classList.remove("hidden");
    this.card.replaceChildren();

    const banner = document.createElement("div");
    banner.className = "error-banner";

    const top = document.createElement("div");
    top.className = "error-top";

    const codeBadge = document.createElement("span");
    codeBadge.className = "error-code";
    codeBadge.textContent = httpStatus
      ? `${error.error.code} (${httpStatus})`
      : error.error.code;

    const retryBtn = document.createElement("button");
    retryBtn.type = "button";
    retryBtn.className = "retry-btn";
    retryBtn.textContent = "Retry";
    retryBtn.addEventListener("click", (event) => {
      event.preventDefault();
      event.stopPropagation();
      void this.onTranslate();
    });

    top.append(codeBadge, retryBtn);

    const msg = document.createElement("div");
    msg.className = "error-msg";
    msg.textContent = error.error.message;

    const hint = document.createElement("div");
    hint.className = "error-hint";
    if (error.error.code === "UNAUTHORIZED" || httpStatus === 401) {
      hint.textContent =
        "Open the Jindo extension popup to set your JINDO_API_KEYS Bearer token.";
    } else if (error.error.code === "NETWORK_ERROR") {
      hint.textContent =
        "Verify your Jindo API URL and run Test Connection in the extension popup.";
    } else {
      hint.textContent = `Request ID: ${error.request_id}`;
    }

    banner.append(top, msg, hint);
    this.card.appendChild(banner);
  }

  private renderTranslationCard(): void {
    if (!this.lastResponse) {
      return;
    }

    const { data, meta } = this.lastResponse;
    this.card.classList.remove("hidden");
    this.card.replaceChildren();

    // 1. Header: brand pill + detected language & tone badge + meta + collapse button
    const header = document.createElement("div");
    header.className = "card-header";

    const headerLeft = document.createElement("div");
    headerLeft.className = "header-left";

    const brandPill = document.createElement("span");
    brandPill.className = "brand-pill";
    brandPill.textContent = "JINDO";

    const langTone = document.createElement("span");
    langTone.className = "lang-tone-badge";
    const pairText = `${formatLangCode(data.detected_source_lang)} → ${formatLangCode(data.target_lang)}`;
    langTone.textContent = data.tone
      ? `${pairText} • ${formatToneLabel(data.tone)}`
      : pairText;

    headerLeft.append(brandPill, langTone);

    const headerRight = document.createElement("div");
    headerRight.className = "header-right";

    const metaTag = document.createElement("span");
    metaTag.className = "meta-tag";
    metaTag.textContent = meta.cache_hit
      ? `Cached • ${meta.latency_ms}ms`
      : `${meta.latency_ms}ms`;

    const closeBtn = document.createElement("button");
    closeBtn.type = "button";
    closeBtn.className = "close-btn";
    closeBtn.setAttribute("aria-label", "Collapse translation");
    closeBtn.textContent = "×";
    closeBtn.addEventListener("click", (event) => {
      event.preventDefault();
      event.stopPropagation();
      this.isCardVisible = false;
      this.card.classList.add("hidden");
      this.triggerLabel.textContent = "Show Jindo translation";
    });

    headerRight.append(metaTag, closeBtn);
    header.append(headerLeft, headerRight);
    this.card.appendChild(header);

    // 2. Natural Translation OR Original + Literal Fallback view
    if (!this.showLiteralMode) {
      const body = document.createElement("div");
      body.className = "translation-body";
      body.textContent = data.translated_text;
      this.card.appendChild(body);
    } else {
      const literalBlock = document.createElement("div");
      literalBlock.className = "fallback-block";

      const literalLabel = document.createElement("div");
      literalLabel.className = "fallback-label";
      literalLabel.textContent = "Literal fallback";

      const literalText = document.createElement("div");
      literalText.className = "fallback-text";
      literalText.textContent = data.literal_fallback || data.translated_text;

      literalBlock.append(literalLabel, literalText);

      if (this.lastOriginalText) {
        const origLabel = document.createElement("div");
        origLabel.className = "fallback-label";
        origLabel.style.marginTop = "4px";
        origLabel.textContent = "Original caption";

        const origText = document.createElement("div");
        origText.className = "fallback-text";
        origText.textContent = this.lastOriginalText;

        literalBlock.append(origLabel, origText);
      }

      this.card.appendChild(literalBlock);
    }

    // 3. Decoded Slang Pills
    const slangItems: DecodedSlang[] = data.intelligence.decoded_slang ?? [];
    if (this.showCulturalBreakdown && slangItems.length > 0) {
      const slangSection = document.createElement("div");
      slangSection.className = "slang-section";

      const slangLabel = document.createElement("div");
      slangLabel.className = "section-label";
      slangLabel.textContent = "Decoded Slang";

      const slangList = document.createElement("div");
      slangList.className = "slang-list";

      for (const item of slangItems) {
        const pill = document.createElement("div");
        pill.className = "slang-pill";

        const term = document.createElement("span");
        term.className = "slang-term";
        term.textContent = item.term;

        const meaning = document.createElement("span");
        meaning.className = "slang-meaning";
        meaning.textContent = item.meaning;

        const source = document.createElement("span");
        source.className = "slang-source";
        source.textContent = item.source;

        pill.append(term, meaning, source);
        slangList.appendChild(pill);
      }

      slangSection.append(slangLabel, slangList);
      this.card.appendChild(slangSection);
    }

    // 4. Visual Grounding indicator & Cultural Note
    const hasVisual = data.intelligence.visual_grounding_used;
    const culturalNote = this.showCulturalBreakdown ? data.intelligence.cultural_note?.trim() : "";

    if (hasVisual || culturalNote) {
      const intelBlock = document.createElement("div");
      intelBlock.className = "intel-block";

      if (hasVisual) {
        const visualBadge = document.createElement("div");
        visualBadge.className = "visual-badge";
        visualBadge.innerHTML = `<svg viewBox="0 0 16 16" width="12" height="12" fill="none" aria-hidden="true">
          <path d="M1.8 8C3.1 5.3 5.3 4 8 4C10.7 4 12.9 5.3 14.2 8C12.9 10.7 10.7 12 8 12C5.3 12 3.1 10.7 1.8 8Z" stroke="currentColor" stroke-width="1.4"/>
          <circle cx="8" cy="8" r="1.9" stroke="currentColor" stroke-width="1.4"/>
        </svg><span>Visual grounding used</span>`;
        intelBlock.appendChild(visualBadge);

        if (data.intelligence.visual_summary) {
          const summary = document.createElement("div");
          summary.className = "visual-summary";
          summary.textContent = data.intelligence.visual_summary;
          intelBlock.appendChild(summary);
        }
      }

      if (culturalNote) {
        const noteBox = document.createElement("div");
        noteBox.className = "cultural-note";
        const strong = document.createElement("strong");
        strong.textContent = "Cultural note: ";
        noteBox.append(strong, document.createTextNode(culturalNote));
        intelBlock.appendChild(noteBox);
      }

      this.card.appendChild(intelBlock);
    }

    // 5. Footer: Toggle Original / Literal Fallback + Copy + Refresh
    const footer = document.createElement("div");
    footer.className = "card-footer";

    const toggleLink = document.createElement("button");
    toggleLink.type = "button";
    toggleLink.className = "link-btn";
    toggleLink.textContent = this.showLiteralMode
      ? "Show natural translation"
      : "Original / Literal fallback";
    toggleLink.addEventListener("click", (event) => {
      event.preventDefault();
      event.stopPropagation();
      this.showLiteralMode = !this.showLiteralMode;
      this.renderTranslationCard();
    });

    const footerRight = document.createElement("div");
    footerRight.className = "footer-right";

    const copyBtn = document.createElement("button");
    copyBtn.type = "button";
    copyBtn.className = "subtle-btn";
    copyBtn.textContent = "Copy";
    copyBtn.addEventListener("click", (event) => {
      event.preventDefault();
      event.stopPropagation();
      const textToCopy = this.showLiteralMode
        ? data.literal_fallback || data.translated_text
        : data.translated_text;
      void navigator.clipboard?.writeText(textToCopy).then(() => {
        copyBtn.textContent = "Copied";
        window.setTimeout(() => {
          copyBtn.textContent = "Copy";
        }, 1500);
      });
    });

    const refreshBtn = document.createElement("button");
    refreshBtn.type = "button";
    refreshBtn.className = "subtle-btn";
    refreshBtn.textContent = "Re-translate";
    refreshBtn.addEventListener("click", (event) => {
      event.preventDefault();
      event.stopPropagation();
      this.lastResponse = null;
      void this.onTranslate();
    });

    footerRight.append(copyBtn, refreshBtn);
    footer.append(toggleLink, footerRight);
    this.card.appendChild(footer);
  }
}

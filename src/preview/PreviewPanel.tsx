import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import React, { useEffect, useMemo, useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import i18n, { syncLanguageFromSettings } from "@/i18n";
import { getLanguageDirection } from "@/lib/utils/rtl";
import "./PreviewPanel.css";

interface PreviewPayload {
  token: number;
  finalText: string;
  rawTranscript: string;
  modeLabel: string;
}

// Universal keyboard glyphs — not translatable prose, kept as constants so the
// i18next/no-literal-string lint rule doesn't treat them as untranslated text.
const KEY_ESC = "Esc";
const KEY_CMD_ENTER = "⌘↵";

function countStats(text: string) {
  const trimmed = text.trim();
  const words = trimmed ? trimmed.split(/\s+/).length : 0;
  const lines = text ? text.split(/\n/).length : 0;
  // Rough token estimate (~4 chars/token) — good enough to gauge paste size.
  const tokens = Math.ceil(text.length / 4);
  return { words, lines, tokens };
}

const PreviewPanel: React.FC = () => {
  const { t } = useTranslation();
  const [token, setToken] = useState(0);
  const [text, setText] = useState("");
  const [rawTranscript, setRawTranscript] = useState("");
  const [modeLabel, setModeLabel] = useState("");
  const [showRaw, setShowRaw] = useState(false);
  const [copied, setCopied] = useState(false);
  const [mounted, setMounted] = useState(false);
  const textareaRef = useRef<HTMLTextAreaElement>(null);
  const direction = getLanguageDirection(i18n.language);

  const stats = useMemo(() => countStats(text), [text]);

  useEffect(() => {
    const applyPayload = async (payload: PreviewPayload) => {
      await syncLanguageFromSettings();
      setToken(payload.token);
      setText(payload.finalText);
      setRawTranscript(payload.rawTranscript);
      setModeLabel(payload.modeLabel);
      setShowRaw(false);
      setCopied(false);
      // Replay the mount transition each time the panel is shown.
      setMounted(false);
      requestAnimationFrame(() => setMounted(true));
      // Focus the editor so edits/⌘↵ work immediately.
      requestAnimationFrame(() => {
        const el = textareaRef.current;
        if (el) {
          el.focus();
          el.setSelectionRange(el.value.length, el.value.length);
        }
      });
    };

    const setup = async () => {
      const unlisten = await listen<PreviewPayload>("show-preview", (event) =>
        applyPayload(event.payload),
      );
      // Ready handshake: a payload emitted before this listener existed (cold
      // start, recreated window) is still pending on the backend — pull it.
      try {
        const pending = await invoke<PreviewPayload | null>("preview_pending");
        if (pending) await applyPayload(pending);
      } catch {
        // Nothing pending or backend unavailable; the event path still works.
      }
      return unlisten;
    };

    const unlistenPromise = setup();
    return () => {
      unlistenPromise.then((unlisten) => unlisten());
    };
  }, []);

  const handlePaste = () => {
    invoke("preview_paste", { token, text });
  };

  const handleCopy = async () => {
    try {
      await invoke("preview_copy", { token, text });
      setCopied(true);
    } catch (error) {
      // The backend keeps the preview open when the clipboard write fails —
      // this panel is holding the only copy of the text, so leave it be.
      console.error("Failed to copy transcription:", error);
      setCopied(false);
    }
  };

  const handleCancel = () => {
    invoke("preview_cancel", { token });
  };

  const handleKeyDown = (e: React.KeyboardEvent) => {
    if (e.key === "Escape") {
      e.preventDefault();
      handleCancel();
    } else if (e.key === "Enter" && (e.metaKey || e.ctrlKey)) {
      e.preventDefault();
      handlePaste();
    }
  };

  return (
    <div
      dir={direction}
      className={`preview-panel${mounted ? " is-mounted" : ""}`}
      onKeyDown={handleKeyDown}
    >
      <header className="preview-header" data-tauri-drag-region>
        <div className="preview-brand" data-tauri-drag-region>
          <span className="preview-dot" aria-hidden="true" />
          <span className="preview-title">{t("preview.title")}</span>
        </div>
        {modeLabel && <span className="preview-mode">{modeLabel}</span>}
      </header>

      <div className="preview-editor">
        <textarea
          id="preview-text"
          ref={textareaRef}
          className="preview-textarea"
          value={text}
          onChange={(e) => setText(e.target.value)}
          spellCheck={false}
          aria-label={t("preview.finalLabel")}
        />
      </div>

      <div className="preview-meta">
        <div className="preview-stats">
          <span>{t("preview.words", { count: stats.words })}</span>
          <span className="preview-meta-sep" aria-hidden="true">
            ·
          </span>
          <span>{t("preview.lines", { count: stats.lines })}</span>
          <span className="preview-meta-sep" aria-hidden="true">
            ·
          </span>
          <span>{t("preview.tokens", { count: stats.tokens })}</span>
        </div>
        {rawTranscript && rawTranscript !== text && (
          <button
            type="button"
            className="preview-raw-toggle"
            onClick={() => setShowRaw((v) => !v)}
            aria-expanded={showRaw}
          >
            <span className={`preview-chevron${showRaw ? " is-open" : ""}`}>
              ›
            </span>
            {showRaw ? t("preview.hideRaw") : t("preview.showRaw")}
          </button>
        )}
      </div>

      {rawTranscript && rawTranscript !== text && showRaw && (
        <pre className="preview-raw-text">{rawTranscript}</pre>
      )}

      <footer className="preview-actions">
        <div className="preview-hints">
          <span className="preview-hint">
            <kbd className="preview-kbd">{KEY_ESC}</kbd>
            {t("preview.cancel")}
          </span>
          <span className="preview-hint">
            <kbd className="preview-kbd">{KEY_CMD_ENTER}</kbd>
            {t("preview.paste")}
          </span>
        </div>
        <div className="preview-buttons">
          <button
            type="button"
            className="preview-btn preview-btn-ghost"
            onClick={handleCancel}
          >
            {t("preview.cancel")}
          </button>
          <button
            type="button"
            className="preview-btn preview-btn-secondary"
            onClick={handleCopy}
          >
            {copied ? t("preview.copied") : t("preview.copy")}
          </button>
          <button
            type="button"
            className="preview-btn preview-btn-primary"
            onClick={handlePaste}
          >
            {t("preview.paste")}
          </button>
        </div>
      </footer>
    </div>
  );
};

export default PreviewPanel;

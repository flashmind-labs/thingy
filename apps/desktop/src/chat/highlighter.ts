// Lazy-loaded syntax highlighting via highlight.js/lib/common.
// Highlighted HTML is sanitized to span tags only before rendering.
import DOMPurify from "dompurify";
import { useEffect, useMemo, useState } from "react";
import type { HLJSApi } from "highlight.js";

let engine: HLJSApi | null = null;
let loading: Promise<HLJSApi | null> | null = null;
const listeners = new Set<() => void>();

const HLJS_MAP: Record<string, string> = {
  tsx: "typescript",
  jsx: "javascript",
  toml: "ini",
  html: "xml",
  jsonl: "json",
};

function loadEngine(): Promise<HLJSApi | null> {
  if (engine) return Promise.resolve(engine);
  loading ??= import("highlight.js/lib/common")
    .then(mod => {
      engine = mod.default;
      for (const listener of listeners) listener();
      listeners.clear();
      return engine;
    })
    .catch(error => {
      console.warn("syntax highlighter failed to load:", error);
      loading = null;
      return null;
    });
  return loading;
}

/// Largest code source highlighted; huge logs render as plain escaped text without blocking.
const MAX_HIGHLIGHT_CHARS = 160_000;

export function escapeHtml(text: string): string {
  return text
    .replaceAll("&", "&amp;")
    .replaceAll("<", "&lt;")
    .replaceAll(">", "&gt;")
    .replaceAll('"', "&quot;");
}

export function highlightSource(source: string, language: string): string {
  if (!engine || !source || source.length > MAX_HIGHLIGHT_CHARS) return escapeHtml(source);
  const mapped = HLJS_MAP[language] ?? language;

  try {
    const raw = mapped && engine.getLanguage(mapped)
      ? engine.highlight(source, { language: mapped, ignoreIllegals: true }).value
      : engine.highlightAuto(source).value;
    return DOMPurify.sanitize(raw, { ALLOWED_TAGS: ["span"], ALLOWED_ATTR: ["class"] });
  } catch {
    return escapeHtml(source);
  }
}

/// Returns syntax-highlighted HTML spans for `source`, re-rendering once the lazy chunk loads.
export function useHighlightedCode(source: string, language: string): string {
  const [ready, setReady] = useState(() => engine !== null);

  useEffect(() => {
    if (engine) {
      if (!ready) setReady(true);
      return;
    }
    const wake = () => setReady(true);
    listeners.add(wake);
    void loadEngine();
    return () => { listeners.delete(wake); };
  }, [ready]);

  return useMemo(() => highlightSource(source, language), [source, language, ready]);
}

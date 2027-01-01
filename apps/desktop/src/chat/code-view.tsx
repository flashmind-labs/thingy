// Inline syntax-highlighted code snippets (< 15 lines), right-panel code artifact
// cards (15+ lines), and the side panel's line-numbered CodeStage viewer.
import { memo, useEffect, useMemo, useState, type ReactNode } from "react";
import { useStore } from "zustand";
import { PANE } from "../bar/core.ts";
import { createDocumentScope } from "../ui/document-root.tsx";
import { Icon } from "../ui/icons.tsx";
import { writeClipboard } from "../ui/parts.ts";
import { MOBILE } from "../ui/platform.ts";
import {
  codeLanguageFromClass,
  countCodeLines,
  inferCodeTitle,
  isCodeArtifact,
  isSpecialFence,
  languageLabel,
  normalizeCodeSource,
} from "./code-state.ts";
import { useHighlightedCode } from "./highlighter.ts";
import { openCodeInPanel } from "./media.ts";
import { panelKind, showCode } from "./panel.ts";

// ---------- Side-panel & shared code viewer ----------

export const CodeStage = memo(function CodeStage({ source, language }: { source: string; language: string }) {
  const clean = useMemo(() => normalizeCodeSource(source), [source]);
  const lineCount = useMemo(() => Math.max(1, countCodeLines(clean)), [clean]);
  const gutter = useMemo(() => Array.from({ length: lineCount }, (_, index) => String(index + 1)).join("\n"), [lineCount]);
  const highlighted = useHighlightedCode(clean, language);

  return <div className="cc-code-stage" tabIndex={0}>
    <div className="cc-code-scroll">
      <div className="cc-code-gutter" aria-hidden="true">{gutter}</div>
      <pre className="cc-beside-text cc-code-pre"><code className="hljs" dangerouslySetInnerHTML={{ __html: highlighted }} /></pre>
    </div>
  </div>;
});

// ---------- Inline snippets (< 15 lines) ----------

function PanelIcon() {
  return <svg width="13" height="13" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true">
    <rect x="3" y="4" width="18" height="16" rx="2.5" />
    <path d="M15 4v16" />
  </svg>;
}

function CodeCardIcon() {
  return <svg width="18" height="18" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="1.9" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true">
    <rect x="3" y="4" width="18" height="16" rx="3" />
    <path d="M15.5 4v16" opacity=".45" />
    <path d="M8.5 9.5L6 12l2.5 2.5M11.5 9.5L14 12l-2.5 2.5" />
  </svg>;
}

const InlineCodeSnippet = memo(function InlineCodeSnippet({
  id,
  language,
  source,
}: {
  id: string;
  language: string;
  source: string;
}) {
  const clean = useMemo(() => normalizeCodeSource(source), [source]);
  const highlighted = useHighlightedCode(clean, language);
  const [copied, setCopied] = useState(false);
  const label = languageLabel(language);

  useEffect(() => {
    if (!copied) return;
    const timer = setTimeout(() => setCopied(false), 1400);
    return () => clearTimeout(timer);
  }, [copied]);

  const onCopy = () => {
    void writeClipboard(clean).then(() => setCopied(true)).catch(() => {});
  };
  const onOpenPanel = () => {
    openCodeInPanel({ id, title: inferCodeTitle(clean, language), language, source: clean });
  };

  return <div className="dcode-box">
    <div className="dcode-bar">
      <span className="dcode-lang">{label}</span>
      <span className="dcode-acts">
        <button type="button" className="dcode-btn" title="Open in side panel" aria-label="Open code in side panel" onClick={onOpenPanel}><PanelIcon /><span>Panel</span></button>
        <button type="button" className="dcode-btn" title="Copy code" aria-label="Copy code" onClick={onCopy}><Icon name={copied ? "check" : "copy"} size={12} /><span>{copied ? "Copied" : "Copy"}</span></button>
      </span>
    </div>
    <pre className="dcode-inline"><code className="hljs" dangerouslySetInnerHTML={{ __html: highlighted }} /></pre>
  </div>;
});

// ---------- Code artifact cards (15+ lines) ----------

const CodeArtifactCard = memo(function CodeArtifactCard({
  id,
  language,
  source,
}: {
  id: string;
  language: string;
  source: string;
}) {
  const clean = useMemo(() => normalizeCodeSource(source), [source]);
  const lines = useMemo(() => countCodeLines(clean), [clean]);
  const title = useMemo(() => inferCodeTitle(clean, language), [clean, language]);
  const langLabel = languageLabel(language);
  const active = useStore(panelKind, state => state.codeId === id);
  const lineText = `${lines} ${lines === 1 ? "line" : "lines"}`;
  const sub = active ? `Showing in side panel · ${lineText}` : `${langLabel} · ${lineText}`;

  const open = () => {
    openCodeInPanel({ id, title, language, source: clean });
  };

  return <button type="button" className={`dfile dpage dcode-card${active ? " active" : ""}`} aria-pressed={active} onClick={open}>
    <span className="ic"><CodeCardIcon /></span>
    <span className="dcol"><span className="nm">{title}</span><span className="sz">{sub}</span></span>
    <span className="go"><span className="dpill">{active ? "Open" : "View"}</span></span>
  </button>;
});

// ---------- Reply DOM hydration ----------

interface ReplyCodeState {
  id: number;
  hosts: HTMLElement[];
  autoOpened: Set<number>;
}

const drawn = new WeakMap<HTMLElement, ReplyCodeState>();
const scope = createDocumentScope<string>();
let nextReplyId = 0;

let pending: { slot: string; host: HTMLElement; content: ReactNode }[] = [];
let dropped: string[] = [];
let queued = false;

function flushSoon() {
  if (queued) return;
  queued = true;
  queueMicrotask(() => {
    queued = false;
    const draw = pending, drop = dropped;
    pending = [];
    dropped = [];
    if (drop.length) scope.remove(drop);
    if (draw.length) scope.set(draw);
  });
}

function rawFenceWord(className: string): string {
  return /(?:^|\s)language-([^\s]+)/i.exec(className)?.[1] ?? "";
}

/// Hydrates fenced `<pre><code>` blocks inside `reply`: blocks under 15 lines render inline with
/// syntax highlighting; blocks of 15+ lines render as right-panel code artifact cards (auto-opening
/// in the main window while a live reply streams).
export function drawCodeBlocks(reply: HTMLElement, options: { streaming: boolean; held: boolean }) {
  const candidates = [...reply.querySelectorAll<HTMLElement>("pre > code")].filter(code => {
    const pre = code.parentElement;
    if (!pre || pre.dataset.diagram || pre.closest(".dcode-host, .oui-host")) return false;
    return !isSpecialFence(rawFenceWord(code.className));
  });

  let state = drawn.get(reply) ?? null;
  if (!candidates.length && !state) return;

  if (!state) {
    state = { id: ++nextReplyId, hosts: [], autoOpened: new Set() };
    drawn.set(reply, state);
  }

  const { id, hosts, autoOpened } = state;

  candidates.forEach((code, index) => {
    const pre = code.parentElement;
    if (!pre) return;
    const host = hosts[index] ?? document.createElement("div");
    hosts[index] = host;
    host.className = "dcode-host";
    // Keep the underlying `<pre><code>` hidden in place so copying the message as Markdown preserves it.
    pre.hidden = true;
    if (host.nextSibling !== pre && !host.contains(pre)) pre.before(host);

    const language = codeLanguageFromClass(code.className);
    const rawSource = code.textContent ?? "";
    const cleanSource = normalizeCodeSource(rawSource);
    const blockId = `${id}:${index}`;
    const artifact = isCodeArtifact(cleanSource);

    if (artifact && PANE && !MOBILE && !options.held) {
      const title = inferCodeTitle(cleanSource, language);
      // Another chat's reply still streams here, detached from the page.
      if (options.streaming && reply.isConnected && !autoOpened.has(index)) {
        autoOpened.add(index);
        showCode({ id: blockId, title, language, source: cleanSource }, true);
      } else if (panelKind.getState().codeId === blockId) {
        showCode({ id: blockId, title, language, source: cleanSource }, true);
      }
    }

    pending.push({
      slot: blockId,
      host,
      content: artifact
        ? <CodeArtifactCard id={blockId} language={language} source={cleanSource} />
        : <InlineCodeSnippet id={blockId} language={language} source={cleanSource} />,
    });
  });

  for (let index = hosts.length - 1; index >= candidates.length; index--) {
    hosts.pop()?.remove();
    dropped.push(`${id}:${index}`);
  }

  flushSoon();
}

export function dropCodeBlocks(reply: HTMLElement) {
  const state = drawn.get(reply);
  if (!state) return;
  drawn.delete(reply);
  const gone = new Set(state.hosts.map((_, index) => `${state.id}:${index}`));
  pending = pending.filter(entry => !gone.has(entry.slot));
  dropped.push(...gone);
  flushSoon();
}

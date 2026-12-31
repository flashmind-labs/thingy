// The window's side panel: a file, pictures or an email beside the chat, or
// over it on a phone. The quick bar has none, so there they open as before.
import { createElement } from "react";
import { createStore } from "zustand";
import { createDocumentScope } from "../ui/document-root.tsx";
import { pushLayer } from "../ui/escape.ts";
import { MOBILE } from "../ui/platform.ts";
import type { SentFile } from "./media.ts";
import { giveRoomBack, makeRoom, roomDone } from "./panel-room.ts";
import { panelIdentity, type PanelContent } from "./panel-state.ts";
import { SidePanel } from "./panel-view.tsx";

/// How long the panel slides, as `--panel-ms` in `window.css`.
const SLIDE_MS = 200;

/// What kind of thing the panel shows, for the buttons that open it.
export const panelKind = createStore<{
  kind: PanelContent["kind"] | null;
  fileId: string | null;
  codeId: string | null;
  attachedUrl: string | null;
}>(() => ({ kind: null, fileId: null, codeId: null, attachedUrl: null }));

const overlays = createDocumentScope<"panel">();
/// What shows, until it has slid out.
let shown: PanelContent | null = null;
/// The closing under way, which opening the panel again calls off.
let leaving: { off: boolean } | null = null;
let leaveLayer: (() => void) | null = null;
let focusBack: HTMLElement | null = null;

const panelHost = () => document.getElementById("panel-host");

/// The open panel, for a note that belongs over it.
export const openPanelElement = () => shown !== null && leaving === null ? document.getElementById("side-panel") : null;

/// Shows `content` in the panel, in place of what it shows; false where there is no panel.
export function openPanel(content: PanelContent): boolean {
  const host = panelHost();
  if (!host) return false;

  const again = shown !== null && leaving === null;
  if (leaving !== null) leaving.off = true;
  leaving = null;
  if (!again) {
    const active = document.activeElement;
    focusBack = active instanceof HTMLElement && active !== document.body ? active : null;
    void makeRoom();
  }

  shown = content;
  const fileId = content.kind === "file" ? content.file.id : null;
  const codeId = content.kind === "code" ? content.id : null;
  const attachedUrl = content.kind === "pictures"
    ? (content.attachedUrl ?? (content.attachedAt !== undefined ? content.pictures[content.at]?.url ?? null : null))
    : null;
  panelKind.setState({ kind: content.kind, fileId, codeId, attachedUrl });
  leaveLayer ??= pushLayer(() => closePanel());
  draw(host);
  return true;
}

/// Shows the server's browser as the assistant uses it, leaving the focus alone.
/// It takes the place of a file or an email only when `must`.
export function showBrowser(must: boolean) {
  const showing = shown !== null && leaving === null;
  if (showing && (shown?.kind === "browser" || !must)) return;
  // The keyboard would stay up over a phone's page.
  if (MOBILE && document.activeElement instanceof HTMLElement) document.activeElement.blur();
  openPanel({ kind: "browser", quiet: true });
}

/// Shows a web page the assistant just made, leaving the focus alone.
export function showPage(file: SentFile) {
  openPanel({ kind: "file", file, preview: "page", quiet: true, held: false });
}

/// Shows a code block in the side panel, leaving focus alone when `quiet`.
export function showCode(code: { id: string; title: string; language: string; source: string }, quiet: boolean): boolean {
  return openPanel({ kind: "code", ...code, quiet });
}

/// Slides the panel out. Focus goes back to what opened it, unless the user moved on.
export function closePanel() {
  const host = panelHost();
  if (!host || shown === null || leaving !== null) return;
  const panel = document.getElementById("side-panel");
  const focused = panel?.contains(document.activeElement) ?? false;

  leaveLayer?.();
  leaveLayer = null;
  if (focused && focusBack?.isConnected) focusBack.focus({ preventScroll: true });
  focusBack = null;
  panelKind.setState({ kind: null, fileId: null, codeId: null, attachedUrl: null });

  const closing = leaving = { off: false };
  draw(host);
  void slideOut(closing);
}

/// The window shrinks over the panel, or the panel slides out where the window stays.
async function slideOut(closing: { off: boolean }) {
  const slide = () => new Promise<void>(resolve => { setTimeout(resolve, matchMedia("(prefers-reduced-motion: reduce)").matches ? 0 : SLIDE_MS); });
  if (!await giveRoomBack(slide)) await slide();
  if (closing.off) return;

  leaving = null;
  shown = null;
  overlays.remove(["panel"]);
  roomDone();
}

function draw(host: HTMLElement) {
  if (shown === null) return;
  overlays.set([{ slot: "panel", host, content: createElement(SidePanel, { content: shown, identity: panelIdentity(shown), leaving: leaving !== null, show: openPanel, close: closePanel }) }]);
}

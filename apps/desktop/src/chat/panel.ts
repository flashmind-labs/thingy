// The window's side panel: a file, pictures or an email beside the chat, or
// over it on a phone. The quick bar has none, so there they open as before.
import { createElement } from "react";
import { createStore } from "zustand";
import { createDocumentScope } from "../ui/document-root.tsx";
import { pushLayer } from "../ui/escape.ts";
import { MOBILE } from "../ui/platform.ts";
import { invoke } from "../ui/tauri.ts";
import type { SentFile } from "./media.ts";
import { panelIdentity, type PanelContent } from "./panel-state.ts";
import { SidePanel } from "./panel-view.tsx";

/// How long the panel slides, as `--panel-ms` in `window.css`.
const SLIDE_MS = 200;

/// The width that adds the panel to a window `width` wide, so the chat keeps
/// its own. The panel takes 42% of the window, from 380 to 680, as `--panel-w` in `window.css`.
const withPanel = (width: number) => Math.round(width + Math.min(680, Math.max(380, width * .42 / .58)));
/// Whether the window was asked to grow for the panel, until it shrinks back.
let grown = false;

/// What kind of thing the panel shows, for the buttons that open it.
export const panelKind = createStore<{ kind: PanelContent["kind"] | null }>(() => ({ kind: null }));

const overlays = createDocumentScope<"panel">();
/// What shows, until it has slid out.
let shown: PanelContent | null = null;
let leaving: ReturnType<typeof setTimeout> | null = null;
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
  if (leaving !== null) clearTimeout(leaving);
  leaving = null;
  if (!again) {
    const active = document.activeElement;
    focusBack = active instanceof HTMLElement && active !== document.body ? active : null;
    if (!MOBILE && !grown) {
      grown = true;
      invoke("center_make_room", { width: withPanel(innerWidth) }).catch(e => console.warn("widening the window:", e));
    }
  }

  shown = content;
  panelKind.setState({ kind: content.kind });
  leaveLayer ??= pushLayer(() => closePanel());
  draw(host);
  return true;
}

/// Shows the server's browser as the assistant uses it, leaving the focus alone.
/// It takes the place of a file or an email only when `must`.
export function showBrowser(must: boolean) {
  const showing = shown !== null && leaving === null;
  if (showing && (shown?.kind === "browser" || !must)) return;
  openPanel({ kind: "browser", quiet: true });
}

/// Shows a web page the assistant just made, leaving the focus alone.
export function showPage(file: SentFile) {
  openPanel({ kind: "file", file, preview: "page", quiet: true });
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
  panelKind.setState({ kind: null });

  leaving = setTimeout(() => {
    leaving = null;
    shown = null;
    overlays.remove(["panel"]);
    if (!grown) return;
    grown = false;
    invoke("center_give_back_room").catch(e => console.warn("narrowing the window:", e));
  }, matchMedia("(prefers-reduced-motion: reduce)").matches ? 0 : SLIDE_MS);
  draw(host);
}

function draw(host: HTMLElement) {
  if (shown === null) return;
  overlays.set([{ slot: "panel", host, content: createElement(SidePanel, { content: shown, identity: panelIdentity(shown), leaving: leaving !== null, show: openPanel, close: closePanel }) }]);
}

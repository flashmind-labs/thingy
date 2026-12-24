import { createElement, createRef, type MouseEvent as ReactMouseEvent } from "react";
import { placeWindowParts } from "./window-root.ts";
import { PaletteView } from "./palette-view.tsx";
import { commandKey } from "../ui/platform.ts";
import { pushLayer } from "../ui/escape.ts";
// The Cmd+K palette: one search over actions, settings, chats, memories and
// routines. The window holds the index, so a keystroke waits on nothing.
import { invoke, listen } from "../ui/tauri.ts";
import type { PaneTarget } from "../bar/pane.ts";
import { hitKey, rank, type Entry, type Hit, type HitKind, type PaletteIndex } from "./palette-rank.ts";
import { PaletteSearch } from "./palette-search.ts";
import { closeDrawer } from "./window-shell.tsx";
import { state } from "./state.ts";
import { IC } from "../ui/icons.tsx";

/// What the window lends the palette.
export interface PaletteDeps {
  go(target: PaneTarget): unknown;
  settings(section: string): void;
  /// A new chat that starts with this text (⌘↵).
  ask(text: string): void;
}

const GROUPS: Record<HitKind, string> = { action: "Actions", setting: "Settings", chat: "Chats", memory: "Memories", routine: "Routines" };
/// The icon each kind draws with.
const ICON_OF: Record<HitKind, keyof typeof IC> = { setting: "gear", action: "plus", chat: "chat", memory: "mem", routine: "loop" };
/// The pane view each action opens.
const ACTION_VIEWS: Record<string, PaneTarget> = { all_chats: "chats", profile: "profile", memories: "memories", routines: "routines", skills: "skills", apps: "apps", settings: "settings" };

let deps: PaletteDeps | null = null;
/// Whether the palette is open, and its search field once drawn.
let open = false;
const field = createRef<HTMLInputElement>();
let hits: Hit[] = [], sel = 0, drawnQuery = "";
let searching: PaletteSearch<Entry> | null = null, back: HTMLElement | null = null;
/// What the palette finds, as of the app's last word. Empty until the first
/// read answers.
let index: PaletteIndex = { actions: [], settings: [], chats: [], memories: [], routines: [] };
/// The app has a newer index than this window read.
let behind = false;

function readIndex() {
  behind = false;
  invoke<PaletteIndex>("center_palette_index")
    .then(read => { index = read; searching?.refresh(); })
    .catch(e => console.warn("reading the palette's index:", e));
}

export function initPalette(window_: PaletteDeps) {
  deps = window_;
  readIndex();
  // A window with the palette shut reads it the next time it opens.
  listen("palette-changed", () => { if (open) readIndex(); else behind = true; });
}

/// The palette's Escape layer while open.
let leave: (() => void) | null = null;

export function openPalette() {
  if (!deps) return;
  closeDrawer();
  if (open) return field.current?.focus();
  open = true;
  leave = pushLayer(() => close());
  back = document.activeElement as HTMLElement | null;
  hits = [];
  sel = 0;
  drawnQuery = "";
  searching = new PaletteSearch<Entry>(
    query => invoke<Entry[]>("center_find_text", { query }),
    (q, text) => {
      // A redraw of the same query keeps the row the user moved to; until
      // they move, it is the first, whatever comes in above.
      const on = q === drawnQuery && sel > 0 ? hits[sel] : undefined;
      hits = rank(q, index, text);
      sel = on ? Math.max(0, hits.findIndex(h => hitKey(h) === hitKey(on))) : 0;
      drawnQuery = q;
      draw(q.trim());
    },
  );
  searching.type("");
  // Hits come from what this window holds; anything newer draws when it comes.
  if (behind) readIndex();
  invoke("center_palette_refresh").catch(e => console.warn("refreshing the palette:", e));
}

function close() {
  if (!open) return;
  searching?.stop();
  searching = null;
  placeWindowParts({ palette: null });
  open = false;
  leave?.();
  leave = null;
  const to = back;
  back = null;
  // The sidebar is redrawn now and then, so its Search row may be a new element.
  (to?.isConnected ? to : document.querySelector<HTMLElement>(".cc-search"))?.focus();
}

function draw(q: string) {
  if (!open) return;
  placeWindowParts({ palette: createElement("div", { className: "cc-scrim",
    onMouseDown: (e: ReactMouseEvent) => { if (e.target === e.currentTarget) { e.preventDefault(); close(); } } }, createElement(PaletteView, {
    input: field, hits, selected: sel, query: q, subscribed: state.subscribed, searchIcon: IC.find,
    group: (hit: Hit, query: string) => hit.top ? "Top hit" : hit.kind === "chat" && !query ? "Recent chats" : GROUPS[hit.kind],
    icon: (hit: Hit) => IC[ICON_OF[hit.kind]],
    search: (value: string) => searching?.type(value), choose: pick,
    hover: (index: number) => { if (sel !== index) { sel = index; mark(); } }, ask: ask_,
  })) });
}

/// Highlights the selected row and keeps it in view.
function mark() { draw(drawnQuery.trim()); }

function ask_(q: string) {
  const text = q.trim();
  if (!text) return;
  close();
  deps!.ask(text);
}

function pick(hit: Hit) {
  close();
  const { go, settings } = deps!;

  switch (hit.kind) {
    case "action":
      if (hit.id === "new_chat") return go({ chat: { session: null } });
      if (ACTION_VIEWS[hit.id]) return go(ACTION_VIEWS[hit.id]);
      return;
    case "chat": return go({ chat: { session: hit.id } });
    case "memory": return go("memories");
    case "routine": return go("routines");
    case "setting": return settings(hit.id);
  }
}

/// Keys while the palette is open. Runs before the window's other handlers.
window.addEventListener("keydown", e => {
  if (!open) return;
  const stop = () => { e.preventDefault(); e.stopImmediatePropagation(); };
  if (e.key === "Escape") { stop(); return close(); }
  if (commandKey(e) && e.key.toLowerCase() === "k") { stop(); return close(); }
  if (commandKey(e) && e.key === "Enter") { stop(); return state.subscribed && field.current ? ask_(field.current.value) : undefined; }
  if (e.isComposing) return;
  if (e.key === "Enter") { stop(); if (hits[sel]) pick(hits[sel]); return; }
  if (e.key === "Tab") { stop(); return field.current?.focus(); }

  if (e.key === "ArrowDown" || e.key === "ArrowUp") {
    stop();
    if (!hits.length) return;
    sel = (sel + (e.key === "ArrowDown" ? 1 : hits.length - 1)) % hits.length;
    mark();
    return;
  }

  // Other window shortcuts do nothing under the overlay.
  if (commandKey(e) && !["a", "c", "v", "x", "z"].includes(e.key.toLowerCase())) stop();
}, true);

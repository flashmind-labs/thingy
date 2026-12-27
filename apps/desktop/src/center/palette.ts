import { createElement, createRef, type MouseEvent as ReactMouseEvent } from "react";
import { placeWindowParts } from "./window-root.ts";
import { PaletteView } from "./palette-view.tsx";
import { commandKey } from "../ui/platform.ts";
import { pushLayer } from "../ui/escape.ts";
// The Cmd+K palette: one search over commands, settings, chats and everything
// else the app lists. The window holds the index, so a keystroke waits on nothing.
import { invoke, listen } from "../ui/tauri.ts";
import { everything, openChat, readLists, type Found, type PaletteDeps } from "./palette-index.ts";
import { hitKey, rank, type Entry, type Hit, type HitKind, type PaletteIndex, type Searched } from "./palette-rank.ts";
import { PaletteSearch } from "./palette-search.ts";
import { closeDrawer } from "./window-shell.tsx";
import { state } from "./state.ts";
import { IC, type IconName } from "../ui/icons.tsx";

const GROUPS: Record<HitKind, string> = {
  action: "Actions", setting: "Settings", bot: "Bots", dashboard: "Dashboards", app: "Apps", chat: "Chats", memory: "Memories", routine: "Routines", skill: "Skills", webhook: "Webhooks", secret: "Secrets",
};
/// The icon each kind draws with.
const ICON_OF: Record<HitKind, IconName> = {
  action: "plus", setting: "gear", bot: "tabAgents", dashboard: "paneArtifacts", app: "app", chat: "chat", memory: "mem", routine: "loop", skill: "skill", webhook: "webhook", secret: "key",
};

let deps: PaletteDeps | null = null;
/// Whether the palette is open, and its search field once drawn.
let open = false;
const field = createRef<HTMLInputElement>();
let hits: Hit<Found>[] = [], sel = 0, drawnQuery = "";
let searching: PaletteSearch<Found> | null = null, back: HTMLElement | null = null;
/// The app's index, as of its last word. Empty until the first read answers.
let index: PaletteIndex = { chats: [], memories: [], routines: [] };
/// All it finds, made once for each change rather than on every key.
let all: Searched<Found> | null = null;
const changed = () => { all = null; searching?.refresh(); };
/// The app has a newer index than this window read.
let behind = false;

function readIndex() {
  behind = false;
  invoke<PaletteIndex>("center_palette_index")
    .then(read => { index = read; changed(); })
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
  all = null;
  searching = new PaletteSearch<Found>(
    async query => (await invoke<Entry[]>("center_find_text", { query })).map(entry => ({ ...entry, open: to => openChat(entry, to) })),
    (q, text) => {
      // A redraw of the same query keeps the row the user moved to; until
      // they move, it is the first, whatever comes in above.
      const on = q === drawnQuery && sel > 0 ? hits[sel] : undefined;
      hits = rank(q, all ??= everything(index), text);
      sel = on ? Math.max(0, hits.findIndex(h => hitKey(h) === hitKey(on))) : 0;
      drawnQuery = q;
      draw(q.trim());
    },
  );
  searching.type("");
  // Hits come from what this window holds; anything newer draws when it comes.
  if (behind) readIndex();
  readLists(changed);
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
    icon: (hit: Hit) => ICON_OF[hit.kind],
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

function pick(hit: Found) {
  close();
  hit.open(deps!);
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

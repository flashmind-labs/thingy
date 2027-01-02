// lists/: Memories, Routines and Skills, each a list with one row picked.
// Entry: this file, which holds the shared list parts.
import { flushSync } from "react-dom";
import { type BarPageSlot, openBarPage } from "../bar/bar-app.tsx";
import { $, $$, S } from "../bar/core.ts";
import { hintModel } from "../bar/hints.ts";
import { clock, dateValue } from "./routines.ts";
import { cap } from "../chat/tools.ts";
import { openRecent } from "../chat/chat.ts";
import { jumpOnOpen } from "../chat/history.ts";
import { memoryOrigin } from "./memory-origin-state.ts";
import { esc } from "../ui/format.ts";
import { ICON } from "../ui/icons.tsx";
import { invoke } from "../ui/tauri.ts";
import { latest, STALE } from "../ui/active.ts";
import { confirmSheet, openMenu } from "../ui/menu.ts";
import { NO_HISTORY, groupHistory, memoryKind, parseVersion, type MemoryHistory, type MemoryKind, type MemoryVersion } from "./memory-history-state.ts";
import { MEMORY_SORT_KEY, MONTHS, dayMonth, parseMemorySort, readDay, sortMemories, type MemorySort } from "./memory-sort-state.ts";
import { parseBackendSettings, supportsEdit, supportsGraph, type MemoryBackendSettings } from "./memory-backend-state.ts";
import { MOBILE } from "../ui/platform.ts";
export { memoryKind, type MemoryKind };
export { MONTHS, dayMonth, readDay } from "./memory-sort-state.ts";

// ---------- Lists ----------

// Memories, Routines, their grants and Skills are each a list with one row
// selected, a mode, and the error of the last thing that failed.

/// What the list helpers below need of a view's state.
export interface ListState<T> {
  list: T[];
  sel: number;
  error: string;
  loaded: boolean;
}

/// Keeps the selection on a row of the list, `by` rows on.
export function clampSel(s: { list: unknown[]; sel: number }, by = 0) {
  s.sel = Math.max(0, Math.min(s.list.length - 1, s.sel + by));
}

/// Moves the selection for ArrowDown or ArrowUp; false for any other key.
export function arrowKey(e: KeyboardEvent, s: { list: unknown[]; sel: number }) {
  const by = e.key === "ArrowDown" ? 1 : e.key === "ArrowUp" ? -1 : 0;
  if (!by) return false;
  e.preventDefault();
  clampSel(s, by);
  return true;
}

/// While a question is on screen, Return answers yes and other keys wait.
export function confirmKey(e: KeyboardEvent, yes: () => unknown) {
  if (e.key === "Enter") { e.preventDefault(); yes(); }
}

/// Fills `s.list` from `cmd`, or keeps why it could not.
export async function loadList<T>(s: ListState<T>, cmd: string) {
  try {
    s.list = await invoke<T[]>(cmd);
    s.loaded = true;
    s.error = "";
  } catch (e) {
    s.error = String(e);
  }
}

// ---------- Memories ----------

/// A memory as `list_memories` sends it.
export interface Memory {
  id: string;
  content: string;
  category: string;
  source: "user" | "learned" | "email" | "slack";
  /// `YYYY-MM-DD`, as are the dates it holds from and until.
  updated: string;
  valid_from: string | null;
  valid_until: string | null;
  quote: string | null;
  /// RFC 3339 of when it happened or was said; null from servers before it.
  at: string | null;
  /// A kind this app does not know reads as null.
  kind: MemoryKind | null;
  /// The chat it was learned in, while the chat is kept.
  chat: string | null;
  /// Learned in a chat since deleted.
  chat_deleted: boolean;
}

/// What a memory is about when it is not the user.
export type MemoryScope =
  | { kind: "machine"; id: string; name: string | null }
  | { kind: "project"; name: string }
  | { kind: "account"; app: string };

/// A read of mail or a calendar that added or confirmed memories.
export interface MemoryRead {
  id: string;
  source: string;
  /// RFC 3339.
  finished_at: string;
  memories: string[];
}

/// A chip or filter choice over the list. `ids` are the memories it shows; Everything has none.
export interface MemFilter {
  key: string;
  label: string;
  about?: string;
  ids?: Set<string>;
  read?: boolean;
  scopeKind?: MemoryScope["kind"];
}

type MemMode = "list" | "edit" | "clear" | "graph" | "improve";
export type MemAction = MemMode | "save" | "forget" | "clear-yes";

export const MEM_SOURCE: Record<string, string> = { user: "You told Thingy", learned: "Learned in a chat", email: "From your email", slack: "From Slack" };

interface MemState extends ListState<Memory> {
  all: Memory[];
  query: string;
  mode: MemMode;
  /// Each scoped memory's subject, by memory id.
  scopes: Map<string, MemoryScope>;
  reads: MemoryRead[];
  /// Earlier versions and forgotten memories.
  history: MemoryHistory;
  /// Active memory backend settings; null when the server predates runtime backends.
  backend: MemoryBackendSettings | null;
  /// all | you | forgotten | scope:<key> | read:<id>
  filter: string;
  /// Kept between launches.
  sort: MemorySort;
}
export const M: MemState = { all: [], list: [], sel: 0, query: "", mode: "list", error: "", loaded: false, scopes: new Map(), reads: [], history: NO_HISTORY, backend: null, filter: "all", sort: storedSort() };

function storedSort(): MemorySort {
  try { return parseMemorySort(localStorage.getItem(MEMORY_SORT_KEY)); } catch { return "topic"; }
}

function keepSort(sort: MemorySort) {
  try { localStorage.setItem(MEMORY_SORT_KEY, sort); } catch { /* Storage can be unavailable. */ }
}
/// The chip that lists forgotten memories rather than memories.
export const FORGOTTEN = "forgotten";
export const SCOPE_ICON: Record<string, string> = {
  machine: '<svg width="11" height="11" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.4" stroke-linecap="round"><rect x="3" y="4" width="18" height="7" rx="2"/><rect x="3" y="13" width="18" height="7" rx="2"/><path d="M7 7.5h.01M7 16.5h.01"/></svg>',
  project: '<svg width="11" height="11" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.4" stroke-linejoin="round"><path d="M3 6.5A1.5 1.5 0 014.5 5H9l2 2.5h8.5A1.5 1.5 0 0121 9v9.5a1.5 1.5 0 01-1.5 1.5h-15A1.5 1.5 0 013 18.5z"/></svg>',
  account: '<svg width="11" height="11" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.4" stroke-linecap="round"><circle cx="12" cy="12" r="9"/><circle cx="12" cy="10" r="3"/><path d="M6.5 18.5a6.5 6.5 0 0111 0"/></svg>',
};
/// A subject as the phone writes it: the machine's name, "Project atlas", "Github account".
export function scopeLabel(sc: MemoryScope) {
  if (sc.kind === "machine") return sc.name || "A machine";
  return sc.kind === "project" ? `Project ${sc.name}` : `${cap(sc.app)} account`;
}
export function scopeSubject(sc: MemoryScope) {
  if (sc.kind === "machine") return sc.name ? `the machine ${sc.name}` : "a machine";
  return sc.kind === "project" ? `the project ${sc.name}` : `your ${cap(sc.app)} account`;
}
export const graphScope = (sc: MemoryScope) => `${sc.kind}:${sc.kind === "machine" ? sc.id : sc.kind === "project" ? sc.name : sc.app}`;
export const scopeKey = (sc: MemoryScope) => `scope:${graphScope(sc)}`;
export const scopeTag = (sc: MemoryScope) => `<span class="dscope">${SCOPE_ICON[sc.kind] ?? ""}${esc(scopeLabel(sc))}</span>`;
/// The chips over the list: everything, the user, each subject by name, then
/// the latest reads that added or confirmed memories.
export function memFilters(): MemFilter[] {
  const subjects = new Map<string, MemFilter & { ids: Set<string> }>();

  for (const sc of M.scopes.values()) {
    const key = scopeKey(sc);
    subjects.set(key, subjects.get(key) ?? { key, label: scopeLabel(sc), about: `What Thingy knows about ${scopeSubject(sc)}.`, ids: new Set(), scopeKind: sc.kind });
  }

  for (const m of M.all) { const sc = M.scopes.get(m.id); if (sc) subjects.get(scopeKey(sc))!.ids.add(m.id); }
  const have = new Set(M.all.map(m => m.id));
  const reads = M.reads.filter(r => r.memories.some(id => have.has(id))).slice(0, 20).map(r => {
    const at = new Date(r.finished_at), day = readDay(at);
    const when = day === "today" || day === "yesterday" ? day : `on ${day}`;
    return { key: `read:${r.id}`, label: `${r.source}, ${day}`, read: true, ids: new Set(r.memories.filter(id => have.has(id))),
      about: `What Thingy learned or confirmed reading ${r.source} ${when} at ${clock(at.getHours(), at.getMinutes())}.` };
  });
  const scoped = [...subjects.values()]
    .filter(f => f.ids.size)
    .sort((a, b) => b.ids.size - a.ids.size || a.label.toLowerCase().localeCompare(b.label.toLowerCase()));
  const forgotten: MemFilter[] = M.history.forgotten.length
    ? [{ key: FORGOTTEN, label: "Forgotten", about: "What Thingy learned was no longer true, and why.", ids: new Set(M.history.forgotten.map(f => f.memory.id)) }]
    : [];
  if (!scoped.length && !reads.length && !forgotten.length) return [];
  const you = new Set(M.all.filter(m => !M.scopes.has(m.id)).map(m => m.id));
  return [{ key: "all", label: "Everything" }, { key: "you", label: "You", about: "What Thingy knows about you.", ids: you }, ...scoped, ...forgotten, ...reads];
}

/// "Action · 2 Sep, 15:00" from a memory's kind and time, in local time.
export function memoryWhen(m: Pick<Memory, "at" | "kind">): string {
  const kind = m.kind ? cap(m.kind) : "";
  const at = m.at ? new Date(m.at) : null;
  const when = at && !Number.isNaN(at.getTime()) ? `${dayMonth(at)}, ${clock(at.getHours(), 0)}` : "";
  return [kind, when].filter(Boolean).join(" · ");
}

/// "2 Sep" from `YYYY-MM-DD`.
export function shortDate(day: string | null | undefined) {
  const [, m, d] = String(day ?? "").split("-").map(Number);
  return m && d ? `${d} ${MONTHS[m - 1]}` : "";
}

let memoriesPage: BarPageSlot | null = null;
/// The memory to select once the list is read.
// Draft previews carry only text. Saved replies carry the memory ID.
type MemoryTarget = string | Pick<Memory, "content">;
let asked: MemoryTarget | null = null;
export function askMemory(target: MemoryTarget) { asked = target; }

export function renderMemories() {
  S.view = "memories";
  Object.assign(M, { sel: 0, query: "", mode: "list", error: "", filter: "all" });
  memoriesPage = openBarPage(() => { memoriesPage = null; });
  drawMemories();
  loadMemories();
}

export function resetMemoriesForBackend(next: MemoryBackendSettings | null) {
  if (next === null) return;
  const prevKind = M.backend?.backend ?? null;
  const nextKind = next.backend;
  M.backend = next;
  if ((!supportsGraph(nextKind) && (M.mode === "graph" || M.mode === "improve")) || (!supportsEdit(nextKind) && M.mode === "edit")) {
    M.mode = "list";
  }
  if ((prevKind !== null && prevKind !== nextKind) || (prevKind === null && nextKind !== "native" && M.loaded)) {
    M.all = [];
    M.list = [];
    M.sel = 0;
    M.scopes = new Map();
    M.reads = [];
    M.history = NO_HISTORY;
    M.loaded = false;
  }
}

const memoryLoad = latest();
export async function loadMemories() {
  // Subjects and reads only add the chips; backend settings resolve independently so a Honcho
  // outage or revoked key never hides backend capabilities.
  const result = await memoryLoad.run(Promise.all([
    invoke<(Omit<Memory, "kind" | "at" | "chat" | "chat_deleted"> & { kind?: string | null; at?: string | null; chat?: string | null; chat_deleted?: boolean })[]>("list_memories")
      .then(items => ({ ok: true as const, items }), err => ({ ok: false as const, error: String(err) })),
    invoke<{ id: string; scope: MemoryScope }[]>("list_memory_scopes").catch(() => []),
    invoke<MemoryRead[]>("list_memory_reads").catch(() => []),
    // A server before history does not answer it.
    invoke<unknown[]>("list_memory_history").catch(() => []),
    invoke<unknown>("get_memory_backend").catch(() => null),
  ]));
  if (result === STALE) return;
  const [listed, scopes, reads, history, rawBackend] = result;
  resetMemoriesForBackend(parseBackendSettings(rawBackend));
  if (listed.ok) {
    M.all = listed.items.map(m => ({ ...m, at: m.at ?? null, kind: memoryKind(m.kind ?? null), chat: m.chat ?? null, chat_deleted: m.chat_deleted ?? false }));
    M.scopes = new Map(scopes.map(x => [x.id, x.scope]));
    M.reads = reads;
    M.history = groupHistory((Array.isArray(history) ? history : []).map(parseVersion).filter((v): v is MemoryVersion => v !== null));
    M.loaded = true;
    M.error = "";
  } else {
    M.error = listed.error;
  }

  const target = asked;
  asked = null;
  if (S.view !== "memories") return;
  drawMemories();
  // The draw puts the list in its order.
  const found = target === null ? -1 : M.list.findIndex(m => typeof target === "string" ? m.id === target : m.content === target.content);
  if (found > 0) { M.sel = found; drawMemories(); }
}

// Before the server answers, the built-in store is assumed.
const activeBackend = () => M.backend?.backend ?? "native";

export function drawMemories() {
  const page = memoriesPage;
  if (!page || S.view !== "memories") return;
  const q = M.query.toLowerCase();
  // A search looks through everything, so the chips go while it is on.
  const filters = q ? [] : memFilters(), picked = filters.find(f => f.key === M.filter) ?? filters[0];
  if (!picked || picked.key === "all") M.filter = "all";
  const shown = M.all.filter(m => (!q || [m.content, m.category, m.quote, m.kind].some(t => t?.toLowerCase().includes(q))) && (!picked?.ids || picked.ids.has(m.id)));
  M.list = sortMemories(shown, M.sort);
  clampSel(M);
  const count = M.loaded ? (q || M.filter !== "all" ? `${M.list.length} of ${M.all.length}` : String(M.all.length)) : "";
  const canEdit = supportsEdit(activeBackend());
  const keys = M.mode === "edit"
    ? hintModel([[ICON.ret, "save"], [`⇧${ICON.ret}`, "new line"], ["esc", "cancel"]])
    : hintModel([["↑↓", "move"], ...(canEdit ? [[ICON.ret, "edit"] as [string, string]] : []), ["⌘⌫", "forget"], ...(filters.length ? [["tab", "filter"] as [string, string]] : []), ["esc", "back"]]);
  flushSync(() => page.show({ view: "memories", props: {
    all: M.all, filters, picked: M.filter, count, hints: keys, memories: M.list, selected: M.sel, mode: M.mode, scopes: M.scopes, history: M.history,
    backend: M.backend,
    query: M.query, today: dateValue(new Date()), loaded: M.loaded, total: M.all.length, error: M.error, sort: M.sort,
    resort: (sort: MemorySort) => { M.sort = sort; keepSort(sort); M.sel = 0; M.mode = "list"; drawMemories(); },
    search: (value: string) => { M.query = value.trim(); M.sel = 0; M.mode = "list"; drawMemories(); },
    filter: (key: string) => { M.filter = key; M.sel = 0; M.mode = "list"; drawMemories(); },
    act: (a: MemAction) => void memAction(a), pick: pickMemory, menu: memMenu, openChat: openMemoryChat,
  } }));

}

/// Opens the chat memory `m` was learned in, at the turn from its hour.
function openMemoryChat(m: Memory) {
  const origin = memoryOrigin(m);
  if (origin.kind !== "chat") return;
  if (origin.at !== null) jumpOnOpen(origin.chat, origin.at);
  void openRecent(origin.chat);
}

/// A memory row's right-click menu: Edit, and Forget, which asks first.
function memMenu(e: MouseEvent, index: number) {
  if (M.mode === "edit") return;
  M.sel = index;
  const m = M.list[M.sel];
  if (!m) return;
  M.mode = "list";
  drawMemories();
  openMenu(e, "Memory", [
    ...(supportsEdit(activeBackend()) ? [{ label: "Edit", on: () => void memAction("edit") }] : []),
    {
      label: "Forget…",
      warn: true,
      on: () => confirmSheet({
        title: "Forget this memory?",
        text: m.content,
        action: "Forget",
        run: () => memAction("forget"),
      }),
    },
  ]);
}

/// A click on a row selects it, unless a memory is being edited.
function pickMemory(index: number) {
  if (M.mode === "edit") return;
  M.sel = index;
  M.mode = "list";
  drawMemories();
}

export async function memAction(a: MemAction) {
  const m = M.list[M.sel];

  if (a === "list" || a === "graph" || a === "improve" || a === "clear" || a === "edit") {
    if (a === "edit" && (!m || !supportsEdit(activeBackend()))) return;
    if ((a === "graph" || a === "improve") && !supportsGraph(activeBackend())) return;
    M.mode = a;
    return drawMemories();
  }

  try {
    if (a === "save" && m) {
      const content = $$<HTMLTextAreaElement>("#medit").value.trim();
      // Shown at once, so a second Return cannot send it again.
      M.mode = "list";

      if (content && content !== m.content) {
        const old = m.content;
        m.content = content;
        drawMemories();

        try {
          await invoke("update_memory", { id: m.id, content });
        } catch (e) {
          m.content = old;
          throw e;
        }
      }
    } else if (a === "forget" && m) {
      await invoke("delete_memory", { id: m.id });
      M.all = M.all.filter(x => x.id !== m.id);
    } else if (a === "clear-yes") {
      await invoke("clear_memories");
      M.all = [];
    }

    M.error = "";
  } catch (e) {
    M.error = String(e);
  }

  M.mode = "list";
  if (S.view === "memories") drawMemories();
  if (!MOBILE) $("#mfind")?.focus();
}

export function memKeys(e: KeyboardEvent, cmd: boolean) {
  if (M.mode === "graph" || M.mode === "improve") return;
  if (M.mode === "edit") {
    if (e.key === "Enter" && !e.shiftKey && !e.isComposing) { e.preventDefault(); memAction("save"); }
    return;
  }

  if (M.mode === "clear") return confirmKey(e, () => memAction("clear-yes"));

  if (e.key === "Tab") {
    e.preventDefault();
    const filters = M.query ? [] : memFilters();
    if (!filters.length) return;
    const at = Math.max(0, filters.findIndex(f => f.key === M.filter));
    M.filter = filters[(at + (e.shiftKey ? filters.length - 1 : 1)) % filters.length].key;
    M.sel = 0;
    return drawMemories();
  }

  if (arrowKey(e, M)) return drawMemories();
  if (e.key === "Enter" && !e.isComposing && M.list.length && supportsEdit(activeBackend())) { e.preventDefault(); return memAction("edit"); }
  if (cmd && e.key === "Backspace" && M.list.length) { e.preventDefault(); return memAction("forget"); }
}

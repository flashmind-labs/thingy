import { flushSync } from "react-dom";
import { type BarPageSlot, openBarPage } from "../bar/bar-app.tsx";
import { $, $$, type ChatRow, type ChatsMode, live, S } from "../bar/core.ts";
import { hintModel, refreshHints } from "../bar/hints.ts";
import { byRecent, withPin } from "../bar/recent-state.ts";
import { openSession } from "./history.ts";
import { forgetDraft } from "./drafts-sync.ts";
import { esc } from "../ui/format.ts";
import { ICON } from "../ui/icons.tsx";
import { invoke } from "../ui/tauri.ts";
import { openShare } from "../share/share-view.tsx";
import { noteSenders } from "../share/shares.ts";
import { paneShown } from "../ui/active.ts";
import { MOBILE } from "../ui/platform.ts";

// ---------- Chats ----------

/// A chat as `list_sessions` lists it (Session). A search adds the words
/// around the match.
export interface SessionSummary {
  id: string;
  title: string;
  pinned: boolean;
  /// Its place among pinned chats, lowest first, when `pinned`.
  pin_order?: number | null;
  /// When its turns last changed, in milliseconds since the Unix epoch.
  updated_at: number;
  bot_id?: string | null;
  /// Closed: left out of the chat lists until restored.
  archived: boolean;
  /// Thingy replied since it was last read.
  unread: boolean;
  /// Who shared it with the user: a name they saved, or a code. Absent from older servers.
  shared_from?: string | null;
  /// It is long: the assistant started with only its newest part.
  newest_only?: boolean;
  snippet?: string;
}

/// A chat whose messages hold the searched words (SessionMatch).
interface SessionMatch {
  session: SessionSummary;
  snippet: string;
  from_user: boolean;
}

/// A chat action, as the row buttons name it.
export type ChatAction =
  | "rename" | "delete" | "cancel" | "rename-save" | "delete-yes" | "pin" | "archive" | "unread" | "share";

export function rows(sessions: SessionSummary[]) {
  noteSenders(sessions);
  const all: ChatRow[] = sessions.map(s => ({
    id: s.id,
    title: s.title || "New chat",
    pinned: s.pinned,
    pin_order: s.pinned ? (s.pin_order ?? null) : null,
    updated_at: s.updated_at,
    bot_id: s.bot_id ?? null,
    archived: Boolean(s.archived),
    unread: Boolean(s.unread),
    snippet: s.snippet,
  })).sort(byRecent);
  // Archived chats come last, with their own limit, so they never push others out.
  return [false, true].flatMap(archived => all.filter(c => c.archived === archived).slice(0, 50));
}

/// Updates chat `id` in the cached list now, so ⌘K shows an unpinned chat at
/// the top before the server's list comes back while pinned chats keep their
/// place. A new chat is titled by its first message.
export function touch(id: string, message?: string) {
  const old = S.cache.find(c => c.id === id);
  if (!old && !message) return;
  // A new array: the open list may be drawing the old one.
  const c: ChatRow = {
    ...(old ?? { id, title: message!.slice(0, 80), pinned: false, pin_order: null, bot_id: S.botId ?? null }),
    updated_at: Date.now(),
    archived: false,
    unread: false,
  };
  S.cache = (old ? S.cache.map(x => x.id === id ? c : x) : [c, ...S.cache]).sort(byRecent);
}

/// Marks the chat on screen read, once the window has the keys.
export function markSeen(list: ChatRow[]) {
  const open = list.find(c => c.id === S.session);
  if (!open?.unread || S.view !== "chat" || !paneShown() || !document.hasFocus()) return list;
  open.unread = false;
  invoke("read_session", { id: open.id }).catch(e => console.warn("marking a chat read:", e));
  return list;
}

let listRoot: BarPageSlot | null = null;
let listError = "", lastSelected = "", loadVersion = 0;
let searchTimer: ReturnType<typeof setTimeout> | null = null;
function disposeChats() {
  listRoot = null;
  if (searchTimer) { clearTimeout(searchTimer); searchTimer = null; }
}

export function renderChats() {
  listError = ""; lastSelected = ""; loadVersion++;
  S.view = "chats";
  S.chats = { list: S.cache, sel: 0, query: "", mode: "list" };
  listRoot = openBarPage(disposeChats);
  drawChats();
  loadChats("");
}

// Coalesce list invalidations while keeping user searches independent.
let listRead: Promise<void> | null = null;
let listAgain: number | null = null;
export function loadChats(query: string): Promise<void> {
  const version = ++loadVersion;
  if (query) return readChats(query, version);
  if (listRead) { listAgain = version; return listRead; }

  const read = (async () => {
    let current = version;
    do {
      listAgain = null;
      await readChats("", current);
      if (listAgain === null) break;
      current = listAgain;
    } while (true);
  })();
  listRead = read;
  void read.then(() => { if (listRead === read) listRead = null; }, () => { if (listRead === read) listRead = null; });
  return read;
}

async function readChats(query: string, version: number) {
  try {
    const sessions = query
      ? await invoke<SessionMatch[]>("search_sessions", { query }).then(ms => ms.map(m => ({ ...m.session, snippet: m.snippet })))
      : await invoke<SessionSummary[]>("list_sessions");
    if (version !== loadVersion) return;
    const list = markSeen(rows(sessions));
    if (!query) { S.cache = list; refreshHints(); }
    if (S.view !== "chats") return;
    // An older search can finish after a newer one: keep only the box's.
    if (($<HTMLInputElement>("#find")?.value.trim() ?? "") !== query) return;
    const same = query === S.chats.query;
    const previous = same ? S.chats.list[S.chats.sel] : null;
    const kept = previous ? list.findIndex(row => row.id === previous.id) : -1;
    const sel = same ? kept >= 0 ? kept : Math.min(S.chats.sel, Math.max(0, list.length - 1)) : 0;
    S.chats = { ...S.chats, list, query, sel, mode: same ? S.chats.mode : "list" };
    listError = ""; drawChats();
  } catch (e) {
    if (version === loadVersion && S.view === "chats" && ($<HTMLInputElement>("#find")?.value.trim() ?? "") === query) { listError = String(e); drawChats(); }
  }
}

/// `text` escaped, with the words of `query` marked.
export function mark(text: string, query: string | null | undefined) {
  const words = (query ?? "").replace(/[.*+?^${}()|[\]\\]/g, "\\$&").split(/\s+/).filter(Boolean);
  if (!words.length) return esc(text);
  // Split the raw text, so a match never lands inside an escaped entity.
  const re = new RegExp(`(${words.join("|")})`, "gi");
  return text.split(re).map((part, i) => i % 2 ? `<mark>${esc(part)}</mark>` : esc(part)).join("");
}

export function drawChats() {
  const current = listRoot;
  if (!current?.host.isConnected || S.view !== "chats") return;
  const { list, sel } = S.chats;
  const selected = list[sel], identity = selected ? selected.id : "";
  flushSync(() => current.show({ view: "chats", props: {
    state: S.chats, error: listError,
    hints: hintModel([[ICON.ret, "open"], ["tab", "actions"], ["⌘N", "new chat"], ["esc", "back"]]),
    search: (value: string) => { if (searchTimer) clearTimeout(searchTimer); searchTimer = setTimeout(() => { searchTimer = null; void loadChats(value.trim()); }, 180); },
    running: new Set([...live].flatMap(([id, value]) => id !== null && value.run ? [id] : [])),
    select: (index: number) => { S.chats.sel = index; }, open: openRow, action: (action: ChatAction) => void chatAction(action),
  } }));
  if (identity && identity !== lastSelected) current.host.querySelector<HTMLElement>(`[data-i="${sel}"]`)?.scrollIntoView({ block: "nearest" });
  lastSelected = identity;
}

export function openRow(c: ChatRow | undefined) {
  if (!c) return;
  return openSession(c.id);
}

export function chatMode(mode: ChatsMode) {
  S.chats.mode = mode;
  drawChats();
  if (!MOBILE && (mode === "list" || mode === "actions")) $("#find")?.focus();
}

/// Pins or unpins `c`. The list shows it before the server answers; a refusal puts it back.
async function pinRow(c: ChatRow) {
  const pinned = !c.pinned;
  // Without a search only: search results keep their own order.
  const list = S.chats.query
    ? S.chats.list.map(row => row.id === c.id ? { ...row, pinned } : row)
    : withPin(S.chats.list, c.id, pinned);
  S.chats = { ...S.chats, list, sel: list.findIndex(row => row.id === c.id), mode: "list" };
  S.cache = withPin(S.cache, c.id, pinned);
  drawChats();

  try {
    await invoke("pin_session", { id: c.id, pinned });
  } catch (e) {
    await loadChats(S.chats.query);
    throw e;
  }

  void loadChats(S.chats.query);
}

export async function chatAction(a: ChatAction) {
  const c = S.chats.list[S.chats.sel];
  if (!c) return;
  const reload = () => { S.chats.mode = "list"; loadChats(S.chats.query); };

  try {
    switch (a) {
      case "rename": case "delete": chatMode(a); break;
      case "cancel": chatMode("list"); break;
      case "rename-save": {
        const title = $$<HTMLInputElement>("#rename").value.trim();
        if (title && title !== c.title) await invoke("rename_session", { id: c.id, title });
        reload();
        break;
      }
      case "delete-yes":
        await invoke("delete_session", { id: c.id });
        forgetDraft(c.id);
        live.delete(c.id);
        if (S.session === c.id) S.session = null;
        reload();
        break;
      case "pin":
        await pinRow(c);
        break;
      case "share":
        openShare(c);
        break;
      case "unread":
        await invoke(c.unread ? "read_session" : "unread_session", { id: c.id });
        reload();
        break;
      case "archive":
        await invoke("archive_session", { id: c.id, archived: !c.archived });
        reload();
        break;
    }
  } catch (e) {
    if (S.view === "chats") { listError = String(e); drawChats(); }
  }
}


// The bar's page, and the pane the command center window shows it in.


import type { ChatQueue } from "../chat/queue-state.ts";
import type { Mention } from "../chat/mentions-state.ts";
import type { PanePage } from "./pane.ts";
import type { ChatBody } from "../ui/turn.ts";
import type { Turn } from "../chat/transcript.ts";


export const bar = document.getElementById("bar")!;
/// True when this page runs as a pane in the command center window rather
/// than as the bar. A few bar-only spots check it.
export const PANE = bar.dataset.mode === "window";

/// What the bar or the pane shows.
export type View =
  | "chat" | "chats" | "joincode" | "joining"
  | "link" | "revoked" | "invite-phone" | "starting" | "settings" | "apps" | "appperms" | "mcp" | "cloudflare" | "rayfish" | "tailscale"
  | "memories" | "profile" | "routines" | "rnew" | "grants" | "skills" | "bots" | "highlights" | "dashboard";

/// Whether this Mac is linked to an account.
export type LinkState = "unlinked" | "linked" | "revoked";

/// A row of the chat list.
export interface ChatRow {
  id: string;
  title: string;
  pinned: boolean;
  pin_order: number | null;
  updated_at: number;
  bot_id?: string | null;
  /// Closed: left out of the sidebar and recent lists.
  archived: boolean;
  /// Thingy replied since it was last read.
  unread: boolean;
  snippet?: string;
}

export type ChatsMode = "list" | "actions" | "rename" | "delete";

export interface ChatsState {
  list: ChatRow[];
  sel: number;
  query: string;
  mode?: ChatsMode;
}

export interface BarState {
  view: View;
  link: LinkState;
  /// Signed out of the server in Settings. `link` reads "unlinked" meanwhile, so the paths
  /// that work with no account work the same; this says why.
  signedOut: boolean;
  /// Whether the desktop talks to a server at all, as Rust says (`status`). Off, nothing of one
  /// shows: no account, sign in, subscription or error about a server.
  server: boolean;
  /// Whether live mode can start, as Rust says (`status`). Off, no hint mentions it or the orb.
  live: boolean;
  /// Show the assistant on screen (`status`, then `avatar-shown`).
  avatar: boolean;

  session: string | null;
  botId: string | null;
  dashboardId: string | null;
  chats: ChatsState;
  /// The last chat list, drawn at once while a fresh one loads.
  cache: ChatRow[];
  timer: ReturnType<typeof setInterval> | undefined;
}

/// What the pane shows, for the window's sidebar.
export interface PaneNow {
  view: View;
  session: string | null;
  botId: string | null;
  dashboardId: string | null;
}

export function current(): PaneNow {
  return { view: S.view, session: S.session, botId: S.botId, dashboardId: S.dashboardId };
}

/// Told when the view or the open chat changes, for the window's sidebar.
export const changeListeners: ((now: PaneNow) => void)[] = [];
let changeQueued = false;
export function changed() {
  if (changeQueued) return;
  changeQueued = true;
  queueMicrotask(() => {
    changeQueued = false;
    const now = current();

    for (const fn of changeListeners) { try { fn(now); } catch {} }
  });
}
export const S: BarState = new Proxy<BarState>({
  view: "chat",
  link: "unlinked",
  signedOut: false,
  server: false,
  live: false,
  avatar: true,
  session: null,
  botId: null,
  dashboardId: null,
  chats: { list: [], sel: 0, query: "" },
  cache: [],
  timer: undefined,
}, {
  set(t, k, v) {
    const key = k as keyof BarState;
    const old = t[key];
    (t as unknown as Record<string, unknown>)[key] = v;
    if ((key === "view" || key === "session" || key === "botId" || key === "dashboardId") && old !== v) changed();
    return true;
  },
});

export const $ = <T extends Element = HTMLElement>(sel: string) => bar.querySelector<T>(sel);
/// An element `$` is sure to find, as the view on screen draws it.
export const $$ = <T extends Element = HTMLElement>(sel: string) => bar.querySelector<T>(sel)!;

export interface LiveRun {
  id: string | null;
  turn: Turn;
}
export interface PendingApproval {
  queryId: string;
  turn: Turn;
  /// A routine's grant.
  grant?: boolean;
  /// Only Allow and Deny: a grant, or an install.
  once?: boolean;
  /// Its text has to show whole before anything allows it.
  whole: boolean;
  /// The server's copy of the chat listed it, so one without it says it was answered.
  listed: boolean;
}
export interface LiveEntry {
  run: LiveRun | null;
  approval: PendingApproval | null;
  body: ChatBody | null;
  /// `sessions-changed` arrived while this run streamed; refresh once it ends.
  refreshAfter?: boolean;
}

// Chats with a run streaming or an approval waiting, by session id. Each keeps
// its own body, so the bar can show other chats and come back to it.
export const live = new Map<string | null, LiveEntry>();
// Runs the bar let go of and is still telling the server to stop, by session id.
// The chat's next prompt waits for that, so the server has the stop first.
export const stopping = new Map<string | null, Promise<unknown>>();
export const here = () => live.get(S.session);
// Prompts typed while a chat's reply runs, by session id, oldest first. They
// go into the reply when the server takes them; the rest go out together as
// one message once it ends. A failed reply holds them until the user sends
// them with Cmd-Return.
export const queued = new Map<string | null, ChatQueue>();
export function entry(id: string | null): LiveEntry {
  let e = live.get(id);
  if (!e) live.set(id, e = { run: null, approval: null, body: null });
  return e;
}
// Made here so a new chat's run can be tracked before the server answers.
export function newId() {
  const b = crypto.getRandomValues(new Uint8Array(16));
  b[6] = b[6] & 0x0f | 0x40;
  b[8] = b[8] & 0x3f | 0x80;
  const x = [...b].map(n => n.toString(16).padStart(2, "0")).join("");
  return `${x.slice(0, 8)}-${x.slice(8, 12)}-${x.slice(12, 16)}-${x.slice(16, 20)}-${x.slice(20)}`;
}

/// What the command center window does for the pane. The bar has none.
export interface WindowHooks {
  /// Opens the window's Settings sheet.
  openSettings(): void;

  /// Settings' Report a problem row: the sheet closes and the report sheet opens.
  openReport(): void;
  /// Settings' Keyboard shortcuts row: the sheet closes and the shortcuts sheet opens.
  openShortcuts(): void;
  /// Settings' Set up Mac access row: the sheet closes and the Mac access setup opens.
  openMacAccess(): void;
  /// Settings' Change beside the assistant: the sheet closes and the connect screen shows.
  openConnect(): void;
  /// A page Settings leads to, such as Apps: the sheet closes and the pane
  /// shows it; null only closes.
  settingsAway(view: PanePage | null): void;
  /// ⌘1 to ⌘9 in the pane's chat: the window goes to chat `id`, as a click in its sidebar does.
  openChat(id: string): void;
  /// A click on a `@` reference in a sent message opens what it points at.
  openMention(mention: Mention): void;
  /// The chats in the window's sidebar, in its order: pinned first. Ctrl+Tab steps through them.
  sidebarChats(): readonly string[];
  /// Escape on the pane's first page: the window goes back a page, or closes
  /// when it has none.
  escapeAtRoot(): void;
}

/// Set by the window once it has loaded the pane.
export let windowHooks: WindowHooks | null = null;
export function connectWindow(hooks: WindowHooks) {
  windowHooks = hooks;
}

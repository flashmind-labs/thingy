import { WINDOWS } from "../ui/platform.ts";
// The sidebar: its links and its groups (pinned, chats and the app's own pages).
import { writeClipboard } from "../ui/parts.ts";
import { invoke } from "../ui/tauri.ts";
import { openPalette } from "./palette.ts";
import { pane } from "../bar/pane.ts";
import { live, S, type View } from "../bar/core.ts";
import { confirmSheet, openMenu, renameSheet } from "../ui/menu.ts";
import { openInWindow } from "../chat/chat.ts";
import { renderGroup, renderInvite } from "../chat/groups.ts";
import { type ChatItem, state, type GroupSlot, type SidebarGroup, groups } from "./state.ts";
import { currentLocation, go, goHome, drawTop } from "./views.ts";
import { thingyViews } from "../settings/subscription.ts";
import { assistantFooter, signedOutFooter } from "../settings/server-state.ts";
import { openSettings } from "../settings/sheet.ts";
import { IC } from "../ui/icons.tsx";
import { createElement, type ReactNode } from "react";
import { placeWindowParts } from "./window-root.ts";
import { windowHost } from "./window-shell.tsx";
import { SidebarShell, SidebarItem, SidebarGroup as SidebarGroupView, type SideFooter, type SideLink } from "./sidebar-shell.tsx";
import { SidebarChatRow } from "./sidebar-rows.tsx";

function registerSidebarGroup<T>(name: string, group: SidebarGroup<T>) {
  const slot: GroupSlot<T> = { ...group, items: null, loading: false, again: false };
  groups.set(name, slot);
  reloadGroup(name);
}

/// Loads a group's items again. Never two loads at once: one asked for
/// during a load runs once more after it. The sidebar redraws once the group
/// is in. A load asked for during another returns at once, so the one that
/// follows always draws.
export async function reloadGroup(name: string) {
  const g = groups.get(name);
  if (!g) return;
  if (g.loading) { g.again = true; return; }
  g.loading = true;

  try {
    g.items = await g.load();
  } catch (e) {
    console.warn(`loading the ${name} group:`, e);
  } finally {
    g.loading = false;
  }

  drawSide();
  if (g.again) { g.again = false; reloadGroup(name); }
}

/// What the pane shows, for the sidebar's highlight.
export function paneOn(): { view: View | null; session: string | null; group: string | null } {
  return currentLocation() ? pane.current() : { view: null, session: null, group: null };
}

export function drawSide() {
  const on = paneOn(), linked = S.link === "linked";
  const links: SideLink[] = [
    { svg: IC.find, label: "Search", current: false, className: "cc-search", open: openPalette, shortcut: WINDOWS ? "Ctrl+K" : "⌘K" },
    // The chat is the window's home.
    { svg: IC.chat, label: linked ? "New chat" : "Sign in", current: linked && on.view === "chat" && on.session === null, className: "", shortcut: "", open: goHome },
  ];
  const side: ReactNode[] = [];

  for (const [name, g] of [...groups].sort((a, b) => a[1].order - b[1].order)) {
    // Rows that fill in once the server answers, never an empty sidebar.
    if (name === "chats" && g.items == null && state.subscribed) {
      side.push(createElement("div", { className: "cc-grp", key: name }, createElement("h3", null, "Chats"), ...[70, 55, 62].map((width, index) => createElement("div", { className: "cc-skel", style: { width: `${width}%` }, key: index }))));
    }

    if (g.items != null) side.push(createElement(SidebarGroupView, { key: name, name, group: g }));
  }

  const signIn = () => { if (S.signedOut) openSettings("devices"); else goHome(); };
  placeWindowParts({ sidebar: createElement(SidebarShell, { host: windowHost("side"), links, groups: side, footer: footer(), signIn }) });
  if (currentLocation()) drawTop();
}

function footer(): SideFooter {
  const out = signedOutFooter(S.server, S.signedOut);
  return out ? { dot: "off", text: out.text, action: "signin" } : assistantFooter(S.link);
}

/// Pinned chats and groups, then the newest of the rest, the open one
/// highlighted.
const SIDE_CHATS = 5;
export let chatList: ChatItem[] = [];
let chatFetch: Promise<ChatItem[]> | null = null;
/// The chats the server last said have a run going on, from any device.
let serverRunning: string[] = [];
let runningReadVersion = 0;

/// One fetch feeds both groups, even when both ask at once.
function fetchChats() {
  if (chatFetch) return chatFetch;
  // The rows come from this Mac's copy; which run elsewhere is the
  // server's to say, so the rows never wait for it.
  const version = ++runningReadVersion;
  pane.activeRuns().then(runs => { if (version === runningReadVersion) { serverRunning = runs; drawSide(); } });
  const mine: Promise<ChatItem[]> = pane.chatRows().then(rows => {
    if (chatFetch === mine) chatList = rows;
    return rows;
  }).finally(() => { if (chatFetch === mine) chatFetch = null; });
  return chatFetch = mine;
}

/// The chats with a reply coming: those this window runs, and those the server
/// says run, started on any device.
function running() {
  return new Set([...pane.running(), ...serverRunning]);
}

export function reloadChats() {
  runningReadVersion++;
  // A fetch that started before this change may miss it: the next one is new.
  chatFetch = null;
  return Promise.all([reloadGroup("pinned"), reloadGroup("chats")]);
}

/// Gives the pin button of chat `id` the focus again, unless focus has gone
/// elsewhere meanwhile (a redraw leaves it on the page body).
function restorePinFocus(id: string) {
  const on = document.activeElement;
  if (on && on !== document.body) return;
  document.querySelector<HTMLElement>(`.cc-chat .pa[data-id="${CSS.escape(id)}"]`)?.focus();
}

/// Pins chat or group `c` to the top of the sidebar, or unpins it.
export async function setPinned(c: ChatItem, pinned: boolean) {
  const active = document.activeElement as HTMLElement | null;
  const hadFocus = active?.classList.contains("pa") && active.dataset.id === c.id;

  try {
    await invoke(c.kind === "group" ? "pin_group" : "pin_session", { id: c.id, pinned });
  } catch (e) {
    console.warn("pinning a chat:", e);
  }

  await reloadChats();
  if (hadFocus) restorePinFocus(c.id);
}

function chatMenu(e: MouseEvent, c: ChatItem) {
  openMenu(e, c.title, [
    { label: c.pinned ? "Unpin" : "Pin to top", on: () => setPinned(c, !c.pinned) },
    { label: "Open in window", on: () => void openInWindow(c.id) },
    { label: "Rename…", on: () => renameSheet({ title: "Rename chat", value: c.title, run: async title => { await invoke("rename_session", { id: c.id, title }); await reloadChats(); } }) },
    { label: "Copy share link", on: () => void invoke<{ url: string }>("share_session", { id: c.id }).then(link => writeClipboard(link.url), err => console.warn("sharing a chat:", err)) },
    { label: "Stop sharing", on: () => void invoke("unshare_session", { id: c.id }).catch(err => console.warn("unsharing a chat:", err)) },
    { label: "Delete…", warn: true, on: () => deleteChat(c) },
  ]);
}

function groupChatMenu(e: MouseEvent, c: ChatItem) {
  openMenu(e, c.title, [
    { label: c.pinned ? "Unpin" : "Pin to top", on: () => setPinned(c, !c.pinned) },
    { label: "Invite…", on: () => { go({ group: { id: c.id } }); void renderInvite(c.id, c.title); } },
    { label: "Leave group…", warn: true, on: () => { go({ group: { id: c.id } }); void renderGroup(c.id, "leave"); } },
  ]);
}

/// Asks, then deletes chat `c` as the All chats list does. The open chat
/// sends the pane to that list.
function deleteChat(c: ChatItem) {
  confirmSheet({
    title: `Delete ${c.title}?`,
    text: "Its messages are deleted for good.",
    action: "Delete",
    run: async () => {
      await invoke("delete_session", { id: c.id });
      live.delete(c.id);
      const wasOpen = paneOn().session === c.id;
      if (S.session === c.id) S.session = null;
      await reloadChats();
      if (wasOpen) go("chats");
    },
  });
}

function chatReact(c: ChatItem) {
  const on = paneOn(), current = c.kind === "group" ? on.group === c.id : on.view === "chat" && on.session === c.id;
  return createElement(SidebarChatRow, { chat: c, current, answering: c.kind === "chat" && running().has(c.id),
    open: () => { go(c.kind === "group" ? { group: { id: c.id } } : { chat: { session: c.id } }); }, pin: () => { void setPinned(c, !c.pinned); },
    menu: event => c.kind === "group" ? groupChatMenu(event, c) : chatMenu(event, c) });
}

registerSidebarGroup<ChatItem>("pinned", {
  order: 2,
  title: "Pinned",
  onTitle: null,
  action: null,
  empty: null,
  load: async () => state.subscribed ? (await fetchChats()).filter(c => c.pinned) : [],
  render: chatReact,
  key: c => `${c.kind}:${c.id}`,
});

registerSidebarGroup<ChatItem>("chats", {
  order: 3,
  title: "Chats",
  onTitle: () => { go("chats"); },
  empty: () => (chatList.length ? "" : "No chats yet"),
  action: { label: "New chat", run: () => { go({ chat: { session: null } }); } },
  // Pinned chats and groups show under Pinned; the newest of the rest stay here.
  load: async () => state.subscribed ? (await fetchChats()).filter(c => !c.pinned).slice(0, SIDE_CHATS) : null,
  render: chatReact,
  key: c => `${c.kind}:${c.id}`,
});

registerSidebarGroup("views", {
  order: 6,
  title: "Thingy",
  onTitle: null,
  action: null,
  empty: null,
  load: async () => thingyViews([
    { view: "memories" as const, label: "Memories", svg: IC.mem },
    { view: "routines" as const, label: "Routines", svg: IC.loop },
    { view: "skills" as const, label: "Skills", svg: IC.doc },
    { view: "apps" as const, label: "Apps", svg: IC.plus },
    { view: "settings" as const, label: "Settings", svg: IC.gear },
  ], state.subscribed),
  key: v => v.view,
  render: v => createElement(SidebarItem, { svg: v.svg, label: v.label, current: v.view !== "settings" && paneOn().view === v.view, shortcut: v.view === "settings" ? (WINDOWS ? "Ctrl+," : "⌘,") : "", open: () => { go(v.view); } }),
});

import { MOBILE, WINDOWS } from "../ui/platform.ts";
// The sidebar: its links and its groups (chats and the app's own pages).
import { invoke } from "../ui/tauri.ts";
import { openPalette } from "./palette.ts";
import { pane } from "../bar/pane.ts";
import { live, S, type View } from "../bar/core.ts";
import { nextChat, withPin, withPinnedOrder } from "../bar/recent-state.ts";
import { refreshHints } from "../bar/hints.ts";
import { openShareLink } from "../share/incoming-view.tsx";
import { openShare } from "../share/share-view.tsx";
import { forgetDraft } from "../chat/drafts-sync.ts";
import { confirmSheet, openMenu, renameSheet } from "../ui/menu.ts";
import { openNewWindow } from "./pane.ts";
import { type ChatItem, type GroupHead, type HeadAction, state, type GroupSlot, type SidebarGroup, groups } from "./state.ts";
import { type ChatListView, type PinDropTarget, chatSection, dropSide, leftArchived, listedChats, movePinnedChat, stepPinnedChat } from "./sidebar-chats-state.ts";
import { currentLocation, go, goHome, drawTop } from "./views.ts";
import { thingyViews } from "../settings/subscription.ts";
import { assistantFooter, signedOutFooter } from "../settings/server-state.ts";
import { onSettingsChange, openSettings, settingsIsOpen } from "../settings/sheet.ts";
import { IC, ICON } from "../ui/icons.tsx";
import { createElement, type ReactNode } from "react";
import { placeWindowParts } from "./window-root.ts";
import { closeDrawer, windowHost } from "./window-shell.tsx";
import { SidebarShell, SidebarItem, SidebarGroup as SidebarGroupView, type SideFooter, type SideLink } from "./sidebar-shell.tsx";
import { SyncSidebarRow } from "./sync-status.tsx";
import { SidebarBotGroup, SidebarChatRow, type SidebarRowDrag } from "./sidebar-rows.tsx";
import { splitChatsByBot, type Bot } from "../lists/bots-state.ts";
import { findCachedBot, loadBotsCache, onBotsChanged, openBotSheet } from "../lists/bots.ts";
import type { Dashboard } from "../lists/dashboards-state.ts";
import { deleteDashboardById, loadDashboardsCache, onDashboardsChanged } from "../lists/dashboards.ts";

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

/// The ids of the chats the sidebar lists, top to bottom: the pinned ones, the rest, then bot chats.
export function sidebarChats(): string[] {
  if (!state.subscribed) return [];
  const pinned = openChats().filter(c => c.pinned);
  const { general, byBot } = splitChatsByBot(openChats().filter(c => !c.pinned));
  const botChats = [...byBot.values()].flat();
  return [...pinned, ...general, ...botChats].map(c => c.id);
}

/// What the pane shows, for the sidebar's highlight.
export function paneOn(): { view: View | null; session: string | null; botId: string | null; dashboardId: string | null } {
  return currentLocation() ? pane.current() : { view: null, session: null, botId: null, dashboardId: null };
}

/// The page the sidebar highlights: none while Settings covers it.
const litPane = (): ReturnType<typeof paneOn> => settingsIsOpen() ? { view: null, session: null, botId: null, dashboardId: null } : paneOn();

export function drawSide() {
  const on = litPane(), linked = S.link === "linked";
  const links: SideLink[] = [
    // The chat is the window's home.
    { svg: linked ? IC.compose : IC.chat, label: linked ? "New chat" : "Sign in", current: linked && on.view === "chat" && on.session === null && on.botId === null, className: "", shortcut: "", open: () => goHome() },
    { svg: IC.find, label: "Search", current: false, className: "cc-search", open: openPalette, shortcut: WINDOWS ? "Ctrl+K" : "⌘K" },
  ];
  if (linked && S.server && !S.signedOut) {
    links.push({ svg: ICON.phone, label: "Link a device", current: on.view === "invite-phone", className: "", shortcut: "", open: () => go("invite") });
  }

  const side: ReactNode[] = [];
  let shortcuts: ReactNode = null;

  for (const [name, g] of [...groups].sort((a, b) => a[1].order - b[1].order)) {
    // Rows that fill in once the server answers, never an empty sidebar.
    if (name === "chats" && g.items == null && state.subscribed) {
      side.push(createElement("div", { className: "cc-grp chats", key: name }, createElement("h3", null, "Chats"), createElement(SyncSidebarRow), ...[70, 55, 62].map((width, index) => createElement("div", { className: "cc-skel", style: { width: `${width}%` }, key: index }))));
    }

    if (g.items != null) {
      const node = createElement(SidebarGroupView, { key: name, name, group: g });
      if (name === "views") shortcuts = node;
      else side.push(node);
    }
  }

  const signIn = () => { if (S.signedOut) openSettings("devices"); else goHome(); };
  placeWindowParts({ sidebar: createElement(SidebarShell, { host: windowHost("side"), links, groups: side, shortcuts, footer: footer(), signIn }) });
  if (currentLocation()) drawTop();
}

function footer(): SideFooter {
  const out = signedOutFooter(S.server, S.signedOut);
  return out ? { dot: "off", text: out.text, action: "signin" } : assistantFooter(S.link);
}

/// Pinned chats, then the newest of the rest, the open one
/// highlighted.
export let chatList: ChatItem[] = [];
/// The listed chats that are not archived; `chatList` keeps those too, for the
/// header of an open one.
const openChats = () => chatList.filter(c => !c.archived);
let chatFetch: Promise<ChatItem[]> | null = null;
/// The chats the server last said have a run going on, from any device.
let serverRunning: string[] = [];
let runningReadVersion = 0;

/// One fetch feeds every load that asks while it runs.
function fetchChats() {
  if (chatFetch) return chatFetch;
  // The rows come from this Mac's copy; which run elsewhere is the
  // server's to say, so the rows never wait for it.
  const version = ++runningReadVersion;
  pane.activeRuns().then(runs => { if (version === runningReadVersion) { serverRunning = runs; drawSide(); } });
  const mine: Promise<ChatItem[]> = pane.chatRows().then(rows => {
    if (chatFetch === mine) {
      chatList = rows;
      // The pane's ⌘1 to ⌘9 number chats from the same list the bar keeps.
      S.cache = rows;
      refreshHints();
    }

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
  return Promise.all([reloadGroup("chats"), reloadGroup("dashboards")]);
}

/// Gives the pin button of chat `id` the focus again, unless focus has gone
/// elsewhere meanwhile (a redraw leaves it on the page body).
function restorePinFocus(id: string) {
  const on = document.activeElement;
  if (on && on !== document.body) return;
  document.querySelector<HTMLElement>(`.cc-chat .pa[data-id="${CSS.escape(id)}"]`)?.focus();
}

function restoreOpenFocus(id: string) {
  const on = document.activeElement;
  if (on && on !== document.body) return;
  document.querySelector<HTMLElement>(`.cc-chat .open[data-chat-id="${CSS.escape(id)}"]`)?.focus();
}

/// Draws the sidebar with chat `id` pinned or not, before the server has said so.
function showPinned(id: string, pinned: boolean) {
  chatList = withPin(chatList, id, pinned);
  S.cache = chatList;
  refreshHints();

  const chats = groups.get("chats");
  if (chats?.items) chats.items = listedChats(chatList, chatListView);
  drawSide();
}

function showPinnedOrder(ids: readonly string[]) {
  chatList = withPinnedOrder(chatList, ids);
  S.cache = chatList;
  refreshHints();

  const chats = groups.get("chats");
  if (chats?.items) chats.items = listedChats(chatList, chatListView);
  drawSide();
}

/// Pins chat `c` to the top of the sidebar, or unpins it. The sidebar shows it
/// at once; a refusal puts it back.
export async function setPinned(c: ChatItem, pinned: boolean) {
  const active = document.activeElement as HTMLElement | null;
  const hadFocus = active?.classList.contains("pa") && active.dataset.id === c.id;

  showPinned(c.id, pinned);
  if (hadFocus) restorePinFocus(c.id);

  try {
    await invoke("pin_session", { id: c.id, pinned });
  } catch (e) {
    confirmSheet({ title: pinned ? "Could not pin the chat" : "Could not unpin the chat", text: String(e), action: "OK", run: async () => {} });
  }

  await reloadChats();
  if (hadFocus) restorePinFocus(c.id);
}

/// Saves a new order for the pinned chats. Shows at once; a refusal puts the old order back.
export async function setPinnedOrder(ids: string[], focusId?: string) {
  showPinnedOrder(ids);
  if (focusId) restoreOpenFocus(focusId);

  try {
    await invoke("reorder_pinned_sessions", { ids });
  } catch (e) {
    confirmSheet({ title: "Could not reorder pinned chats", text: String(e), action: "OK", run: async () => {} });
  }

  await reloadChats();
  if (focusId) restoreOpenFocus(focusId);
}

/// Archives chat `c`, or restores it. Archiving the open chat moves on to the
/// next one in the sidebar, or to a new chat when it was the only one.
export async function setArchived(c: ChatItem, archived: boolean) {
  const open = () => { const on = paneOn(); return on.view === "chat" && on.session === c.id; };
  const next = nextChat(sidebarChats(), c.id);
  const leave = archived && open();

  try {
    await invoke("archive_session", { id: c.id, archived });
  } catch (e) {
    confirmSheet({ title: archived ? "Could not archive the chat" : "Could not restore the chat", text: String(e), action: "OK", run: async () => {} });
    return;
  }

  // Unless the user went elsewhere while the server answered.
  if (leave && open()) go({ chat: next ? { session: next } : { session: null, botId: null } });
  await reloadChats();

  const view = archived ? chatListView : leftArchived(await fetchChats(), chatListView);
  if (view !== chatListView) showChats(view);
}

/// Marks chat `c` unread, or read. Marking the open chat unread leaves it, as
/// a chat on screen counts as read.
async function setUnread(c: ChatItem, unread: boolean) {
  const on = paneOn();
  if (unread && on.view === "chat" && on.session === c.id) go({ chat: { session: null, botId: null } });

  try {
    await invoke(unread ? "unread_session" : "read_session", { id: c.id });
  } catch (e) {
    confirmSheet({ title: unread ? "Could not mark the chat unread" : "Could not mark the chat read", text: String(e), action: "OK", run: async () => {} });
    return;
  }

  await reloadChats();
}

/// Archives the chat on screen (⇧⌘W). Nothing for a chat not yet listed.
export function archiveOpenChat() {
  const on = paneOn();
  const c = on.view === "chat" ? chatList.find(row => row.id === on.session) : null;
  if (c && !c.archived) void setArchived(c, true);
}

function chatMenu(e: MouseEvent, c: ChatItem) {
  openMenu(e, c.title, [
    ...(MOBILE ? [] : [{ label: "Open in new window", on: () => openNewWindow({ chat: { session: c.id } }) }]),
    { label: c.pinned ? "Unpin" : "Pin to top", on: () => setPinned(c, !c.pinned) },
    { label: c.unread ? "Mark as read" : "Mark as unread", on: () => setUnread(c, !c.unread) },
    { label: "Share…", on: () => { closeDrawer(); openShare(c); } },
    { label: c.archived ? "Restore" : "Archive", on: () => setArchived(c, !c.archived) },
    { label: "Rename…", on: () => renameSheet({ title: "Rename chat", value: c.title, run: async title => { await invoke("rename_session", { id: c.id, title }); await reloadChats(); } }) },
    { label: "Delete…", warn: true, on: () => deleteChat(c) },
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
      forgetDraft(c.id);
      live.delete(c.id);
      const wasOpen = paneOn().session === c.id;
      if (S.session === c.id) S.session = null;
      await reloadChats();
      if (wasOpen) go("chats");
    },
  });
}

let draggingPinnedId: string | null = null;
let pinDropTarget: PinDropTarget | null = null;

function setPinDropTarget(next: PinDropTarget | null) {
  if (pinDropTarget?.id === next?.id && pinDropTarget?.side === next?.side) return;
  pinDropTarget = next;
  drawSide();
}

function clearPinDrag() {
  if (draggingPinnedId === null && pinDropTarget === null) return;
  draggingPinnedId = null;
  pinDropTarget = null;
  drawSide();
}

function resolvePinDrop(
  pinnedIds: readonly string[],
  draggedId: string,
  targetId: string,
  element: HTMLElement,
  clientY: number,
): PinDropTarget | null {
  const fromIndex = pinnedIds.indexOf(draggedId);
  const targetIndex = pinnedIds.indexOf(targetId);
  if (fromIndex < 0 || targetIndex < 0 || fromIndex === targetIndex) return null;

  const box = element.getBoundingClientRect();
  const side = dropSide(fromIndex, targetIndex, clientY, box.top, box.height);
  const target: PinDropTarget = { id: targetId, side };
  return movePinnedChat(pinnedIds, draggedId, target) ? target : null;
}

function chatRowDrag(c: ChatItem): SidebarRowDrag | null {
  if (chatListView !== "open" || c.archived) return null;
  const pinnedIds = openChats().filter(row => row.pinned).map(row => row.id);
  if (pinnedIds.length < 2) return null;

  if (!c.pinned) {
    return {
      draggable: false,
      dragging: false,
      dropSide: null,
      onDragOver: event => {
        if (!draggingPinnedId) return;
        event.preventDefault();
        event.dataTransfer.dropEffect = "move";
        const lastId = pinnedIds[pinnedIds.length - 1];
        const target = lastId && movePinnedChat(pinnedIds, draggingPinnedId, { id: lastId, side: "after" })
          ? { id: lastId, side: "after" as const }
          : null;
        setPinDropTarget(target);
      },
      onDragLeave: event => {
        if (!draggingPinnedId) return;
        const related = event.relatedTarget;
        if (related instanceof Node && event.currentTarget.contains(related)) return;
        setPinDropTarget(null);
      },
      onDrop: event => {
        if (!draggingPinnedId) return;
        event.preventDefault();
        const dragged = draggingPinnedId;
        const lastId = pinnedIds[pinnedIds.length - 1];
        clearPinDrag();
        if (lastId) {
          const nextIds = movePinnedChat(pinnedIds, dragged, { id: lastId, side: "after" });
          if (nextIds) void setPinnedOrder(nextIds);
        }
      },
    };
  }

  return {
    draggable: true,
    dragging: draggingPinnedId === c.id,
    dropSide: pinDropTarget?.id === c.id ? pinDropTarget.side : null,
    onDragStart: event => {
      event.dataTransfer.effectAllowed = "move";
      event.dataTransfer.setData("text/plain", c.id);
      draggingPinnedId = c.id;
      pinDropTarget = null;
      requestAnimationFrame(() => {
        if (draggingPinnedId === c.id) drawSide();
      });
    },
    onDragEnd: () => clearPinDrag(),
    onDragOver: event => {
      if (!draggingPinnedId) return;
      event.preventDefault();
      event.dataTransfer.dropEffect = "move";
      setPinDropTarget(resolvePinDrop(pinnedIds, draggingPinnedId, c.id, event.currentTarget, event.clientY));
    },
    onDragLeave: event => {
      if (!draggingPinnedId) return;
      const related = event.relatedTarget;
      if (related instanceof Node && event.currentTarget.contains(related)) return;
      if (pinDropTarget?.id === c.id) setPinDropTarget(null);
    },
    onDrop: event => {
      if (!draggingPinnedId) return;
      event.preventDefault();
      const dragged = draggingPinnedId;
      const target = resolvePinDrop(pinnedIds, dragged, c.id, event.currentTarget, event.clientY);
      clearPinDrag();
      if (target) {
        const nextIds = movePinnedChat(pinnedIds, dragged, target);
        if (nextIds) void setPinnedOrder(nextIds);
      }
    },
    onKeyDown: event => {
      if (!event.altKey || event.metaKey || event.ctrlKey || event.shiftKey) return;
      const step = event.key === "ArrowUp" ? -1 : event.key === "ArrowDown" ? 1 : 0;
      if (!step) return;
      event.preventDefault();
      const nextIds = stepPinnedChat(pinnedIds, c.id, step);
      if (nextIds) void setPinnedOrder(nextIds, c.id);
    },
  };
}

function chatReact(c: ChatItem) {
  const on = litPane(), current = on.view === "chat" && on.session === c.id;
  return createElement(SidebarChatRow, { chat: c, bot: c.pinned ? findCachedBot(c.bot_id) : null, current, answering: running().has(c.id),
    drag: chatRowDrag(c),
    open: () => { go({ chat: { session: c.id } }); }, pin: () => { void setPinned(c, !c.pinned); },
    archive: () => { void setArchived(c, !c.archived); },
    menu: event => chatMenu(event, c) });
}

function dashboardMenu(e: MouseEvent, d: Dashboard) {
  const items = [
    { label: "Open", on: () => { go({ dashboard: { id: d.id } }); } },
    ...(MOBILE ? [] : [{ label: "Open in new window", on: () => openNewWindow({ dashboard: { id: d.id } }) }]),
    ...(d.chat_id ? [{ label: "Open linked chat", on: () => { go({ chat: { session: d.chat_id } }); } }] : []),
    {
      label: "Delete…",
      warn: true,
      on: () => confirmSheet({
        title: `Delete ${d.title}?`,
        text: "The linked chat stays in your history.",
        action: "Delete",
        run: async () => {
          const wasOpen = paneOn().view === "dashboard" && paneOn().dashboardId === d.id;
          await deleteDashboardById(d.id);
          await reloadGroup("dashboards");
          if (wasOpen) goHome();
        },
      }),
    },
  ];
  openMenu(e, d.title, items);
}

function dashboardReact(d: Dashboard): ReactNode {
  const on = litPane();
  const current = on.view === "dashboard" && on.dashboardId === d.id;
  return createElement("button", {
    type: "button",
    className: "cc-si cc-dash",
    "aria-label": d.title,
    "aria-current": current ? "true" : undefined,
    onClick: () => { go({ dashboard: { id: d.id } }); },
    onContextMenu: (e: React.MouseEvent) => { e.preventDefault(); dashboardMenu(e.nativeEvent, d); },
  },
    createElement("span", { className: "sidebar-icon", style: { display: "contents" }, dangerouslySetInnerHTML: { __html: IC.board } }),
    createElement("span", { className: "tt" }, d.title),
  );
}

registerSidebarGroup<Dashboard>("dashboards", {
  order: 2,
  head: () => ({ title: "Dashboards", onTitle: null, back: false, actions: [] }),
  section: () => null,
  // Hidden completely until the agent has created at least one dashboard.
  empty: null,
  load: async () => state.subscribed ? loadDashboardsCache() : [],
  render: dashboardReact,
  key: d => d.id,
});

onDashboardsChanged(() => { void reloadGroup("dashboards"); });

let chatListView: ChatListView = "open";

function showChats(view: ChatListView) {
  chatListView = view;
  void reloadGroup("chats");
}

function chatsHead(): GroupHead {
  const archived = chatListView === "archived";
  const archive: HeadAction = { label: "Archived chats", icon: "archive", pressed: archived, run: () => { showChats(archived ? "open" : "archived"); } };
  const newChat: HeadAction = { label: "New chat", icon: "new", pressed: false, run: () => { go({ chat: { session: null, botId: null } }); } };
  const shareLink: HeadAction = { label: "Open a share link", icon: "link", pressed: false, run: () => { closeDrawer(); openShareLink(); } };
  // The same buttons in both views, so the archive button stays under the pointer to go back.
  const actions = [shareLink, archive, newChat];
  if (archived) return { title: "Archived", onTitle: () => { showChats("open"); }, back: true, actions };
  return { title: "Chats", onTitle: () => { go("chats"); }, back: false, actions };
}

registerSidebarGroup<ChatItem>("chats", {
  order: 3,
  head: chatsHead,
  section: chatSection,
  empty: () => {
    if (chatListView === "archived") return "No archived chats";
    return openChats().some(c => !c.bot_id) ? "" : "No chats yet";
  },
  load: async () => state.subscribed ? listedChats(await fetchChats(), chatListView) : null,
  render: chatReact,
  key: c => c.id,
});

const EXPANDED_BOTS_KEY = "thingy.sidebar.expandedBots";
const expandedBots = new Set<string>(loadExpandedBots());

function loadExpandedBots(): string[] {
  try {
    const raw = localStorage.getItem(EXPANDED_BOTS_KEY);
    const parsed: unknown = raw ? JSON.parse(raw) : [];
    return Array.isArray(parsed) ? parsed.filter((x): x is string => typeof x === "string") : [];
  } catch {
    return [];
  }
}

function saveExpandedBots() {
  try {
    localStorage.setItem(EXPANDED_BOTS_KEY, JSON.stringify([...expandedBots]));
  } catch {
    // Storage may be unavailable.
  }
}

function toggleBotExpanded(botId: string) {
  if (expandedBots.has(botId)) expandedBots.delete(botId);
  else expandedBots.add(botId);
  saveExpandedBots();
  drawSide();
}

function botMenu(e: MouseEvent, bot: Bot) {
  openMenu(e, bot.name, [
    { label: "New chat", on: () => { expandedBots.add(bot.id); saveExpandedBots(); go({ chat: { session: null, botId: bot.id } }); } },
    ...(MOBILE ? [] : [{ label: "Open in new window", on: () => openNewWindow({ chat: { session: null, bot_id: bot.id } }) }]),
    { label: "Configure…", on: () => { openBotSheet(bot); } },
    {
      label: "Delete…",
      warn: true,
      on: () => confirmSheet({
        title: `Delete ${bot.name}?`,
        text: "Existing chats stay in your history as regular chats.",
        action: "Delete",
        run: async () => {
          await invoke("delete_bot", { id: bot.id });
          await Promise.all([reloadGroup("bots"), reloadChats()]);
        },
      }),
    },
  ]);
}

function botReact(bot: Bot) {
  const on = paneOn();
  const { byBot } = splitChatsByBot(openChats().filter(c => !c.pinned));
  const chats = byBot.get(bot.id) ?? [];
  const activeChat = on.view === "chat" && chats.some(c => c.id === on.session);
  const lit = litPane();
  const currentBot = lit.view === "chat" && lit.session === null && lit.botId === bot.id;
  const expanded = expandedBots.has(bot.id) || activeChat;

  return createElement(SidebarBotGroup, {
    bot,
    chats,
    expanded,
    currentBot,
    currentSession: lit.view === "chat" ? lit.session : null,
    running: running(),
    onToggleExpand: () => toggleBotExpanded(bot.id),
    onOpenBot: () => {
      expandedBots.add(bot.id);
      saveExpandedBots();
      const main = openChats().find(chat => chat.pinned && chat.bot_id === bot.id) ?? chats[0];
      if (main) go({ chat: { session: main.id } });
      else go({ chat: { session: null, botId: bot.id } });
    },
    onNewChat: () => {
      expandedBots.add(bot.id);
      saveExpandedBots();
      go({ chat: { session: null, botId: bot.id } });
    },
    onMenu: event => botMenu(event, bot),
    onOpenChat: c => { go({ chat: { session: c.id } }); },
    onPinChat: c => { void setPinned(c, !c.pinned); },
    onArchiveChat: c => { void setArchived(c, true); },
    onChatMenu: (event, c) => chatMenu(event, c),
  });
}

export const newBot: HeadAction = {
  label: "New bot",
  icon: "new",
  pressed: false,
  run: () => {
    openBotSheet(null, {
      onSaved: bot => {
        expandedBots.add(bot.id);
        saveExpandedBots();
        go({ chat: { session: null, botId: bot.id } });
      },
    });
  },
};

registerSidebarGroup<Bot>("bots", {
  order: 4,
  head: () => ({ title: "Bots", onTitle: () => { go("bots"); }, back: false, actions: [newBot] }),
  section: () => null,
  empty: () => (state.subscribed ? "No bots yet" : ""),
  load: async () => state.subscribed ? loadBotsCache() : null,
  render: botReact,
  key: b => b.id,
});

onBotsChanged(() => { void reloadGroup("bots"); });
onSettingsChange(drawSide);
setInterval(() => { if (!document.hidden && state.subscribed) drawSide(); }, 60_000);

registerSidebarGroup("views", {
  order: 6,
  head: () => ({ title: "Thingy", onTitle: null, back: false, actions: [] }),
  section: () => null,
  empty: null,
  load: async () => thingyViews([
    { view: "profile" as const, label: "Profile", svg: IC.user },
    { view: "memories" as const, label: "Memories", svg: IC.mem },
    { view: "routines" as const, label: "Routines", svg: IC.loop },
    { view: "skills" as const, label: "Skills", svg: IC.doc },
    { view: "settings" as const, label: "Settings", svg: IC.gear },
  ], state.subscribed),
  key: v => v.view,
  render: v => createElement(SidebarItem, { svg: v.svg, label: v.label, current: v.view === "settings" ? settingsIsOpen() : litPane().view === v.view, shortcut: v.view === "settings" ? (WINDOWS ? "Ctrl+," : "⌘,") : "", open: () => { go(v.view); } }),
});

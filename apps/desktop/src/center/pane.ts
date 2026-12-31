// The bar's page as the window's pane: its header, and handoffs from the bar
// and the tray.
import { createElement } from "react";
import { highlights } from "../chat/highlights.ts";
import { Icon } from "../ui/icons.tsx";
import { invoke, listen } from "../ui/tauri.ts";
import { type PaneTarget, pane } from "../bar/pane.ts";
import { bar, type PaneNow, type View } from "../bar/core.ts";
import { formatAgo } from "../ui/format.ts";
import { openReport } from "../report/report.ts";
import { askThingy } from "./center.ts";
import type { ChatItem, ViewHead } from "./state.ts";
import { currentLocation, go, goHome, drawTop } from "./views.ts";
import { MOBILE } from "../ui/platform.ts";
import { paneOn, chatList, drawSide, reloadGroup, setArchived, setPinned } from "./sidebar.ts";
import { findCachedBot, openBotSheet } from "../lists/bots.ts";
import { dashboardUpdatedMs } from "../lists/dashboards-state.ts";
import { deleteDashboardById, findCachedDashboard, reloadOpenDashboard } from "../lists/dashboards.ts";
import { openShare } from "../share/share-view.tsx";
import { openPanelFile } from "../chat/media.ts";
import { showCode } from "../chat/panel.ts";
import { confirmSheet } from "../ui/menu.ts";
import { showNotices } from "./notices.ts";

const ROUTINES_TITLE: [string, string] = ["Routines", "What Thingy does on its own"];
const APPS_TITLE: [string, string] = ["Apps", "What Thingy can use for you"];

/// Titles of the pane's views; a chat takes its own name.
const PANE_TITLES: Partial<Record<View, [string, string]>> = {
  chats: ["Chats", "Every chat, from the bar, this window and your phone"],
  profile: ["Profile", "Your timezone, preferences, places, and people"],
  memories: ["Memories", "What Thingy knows about you"],
  routines: ROUTINES_TITLE,
  rnew: ROUTINES_TITLE,
  grants: ROUTINES_TITLE,
  skills: ["Skills", "What Thingy knows how to do"],
  bots: ["Bots", "Custom agents with their own instructions and tools"],
  highlights: ["Highlights", "What you marked in your chats"],
  apps: APPS_TITLE,
  mcp: APPS_TITLE,
  appperms: APPS_TITLE,
  settings: ["Settings", ""],
};

export function paneTitle(): ViewHead {
  const on = paneOn();

  if (on.view === "chat") {
    const c = chatList.find(x => x.id === on.session);
    const bot = findCachedBot(c?.bot_id ?? on.botId);
    // A chat just started is not in the list until the server has it.
    const at = pane.startedAt();
    const started = at ? `Started ${formatAgo(at, "day").replace(/^Yesterday$/, "yesterday")}` : "";
    const sub = [bot?.name ?? "", started].filter(Boolean).join(" · ");
    const tools = [
      bot ? createElement("button", {
        type: "button",
        className: "dbtn quiet small",
        key: "bot-config",
        onClick: () => { openBotSheet(bot); },
      }, "Configure") : null,
      // On a phone the title needs the room; all are in the chat's menu in the list.
      c && !MOBILE ? highlightsButton(c) : null,
      c && !MOBILE ? pinButton(c) : null,
      c && !MOBILE ? shareButton(c) : null,
      c && !MOBILE ? archiveButton(c) : null,
    ].filter(Boolean);
    return {
      title: c?.title ?? (bot ? `New ${bot.name} chat` : "New chat"),
      sub,
      tools: tools.length ? tools : null,
      chat: c?.id ?? null,
    };
  }

  if (on.view === "dashboard") {
    const board = findCachedDashboard(on.dashboardId);
    const updatedMs = board ? dashboardUpdatedMs(board) : null;
    const updated = updatedMs ? `Updated ${formatAgo(updatedMs, "since")}` : "";
    const sub = [board?.description ?? "", updated].filter(Boolean).join(" · ");
    const linkedChat = board?.chat_id ?? null;
    const tools = board ? [
      linkedChat ? createElement("button", {
        type: "button",
        className: "dbtn quiet small",
        key: "dash-chat",
        onClick: () => { go({ chat: { session: linkedChat } }); },
      }, "Open chat") : null,
      createElement("button", {
        type: "button",
        className: "dbtn quiet small",
        key: "dash-refresh",
        onClick: () => { void reloadOpenDashboard(); },
      }, "Refresh"),
      createElement("button", {
        type: "button",
        className: "dbtn quiet small",
        key: "dash-delete",
        onClick: () => confirmSheet({
          title: `Delete ${board.title}?`,
          text: "The linked chat stays in your history.",
          action: "Delete",
          run: async () => {
            await deleteDashboardById(board.id);
            await reloadGroup("dashboards");
            goHome();
          },
        }),
      }, "Delete"),
    ].filter(Boolean) : null;
    return {
      title: board?.title ?? "Dashboard",
      sub,
      tools: tools && tools.length ? tools : null,
      chat: null,
    };
  }

  const [title, sub] = (on.view ? PANE_TITLES[on.view] : null) ?? ["Thingy", ""];
  return { title, sub, tools: null, chat: null };
}

/// Opens the highlights, with how many this chat has; nothing with a server that has none.
function highlightsButton(c: ChatItem) {
  const { list } = highlights.getState();
  if (list === null) return null;
  const count = list.filter(highlight => highlight.session_id === c.id).length;
  const label = count ? `Highlights, ${count} in this chat` : "Highlights";
  return createElement("button", { type: "button", className: "dbtn quiet pin-btn", key: "highlights", title: label, "aria-label": label, onClick: () => { go("highlights"); } }, createElement(Icon, { name: "highlight", size: 14 }), count ? ` ${count}` : null);
}

function pinButton(c: ChatItem) {
  const label = c.pinned ? "Unpin" : "Pin to top";
  return createElement("button", { type: "button", className: c.pinned ? "dbtn quiet pin-btn on" : "dbtn quiet pin-btn", key: "pin", title: label, "aria-label": label, "aria-pressed": c.pinned, onClick: () => { void setPinned(c, !c.pinned); } }, createElement(Icon, { name: "pin", size: 14 }));
}

function shareButton(c: ChatItem) {
  return createElement("button", { type: "button", className: "dbtn quiet pin-btn", key: "share", title: "Share", "aria-label": "Share", onClick: () => { openShare(c); } }, createElement(Icon, { name: "share", size: 14 }));
}

function archiveButton(c: ChatItem) {
  const label = c.archived ? "Restore" : "Archive";
  return createElement("button", { type: "button", className: "dbtn quiet pin-btn", key: "archive", title: label, "aria-label": label, onClick: () => { void setArchived(c, !c.archived); } }, createElement(Icon, { name: "archive", size: 14 }), c.archived ? " Restore" : null);
}

// ---------- Handoffs ----------

export interface CenterPanelFile {
  id: string;
  name: string;
  mime: string;
  size: number;
  opens?: boolean;
  held?: boolean;
}

export interface CenterPanelCode {
  id: string;
  title: string;
  language: string;
  source: string;
}

/// What the bar, the tray, another window or startup restore asks this window to show (`CenterTarget` in center.rs).
export type CenterTarget =
  | "chats" | "profile" | "memories" | "routines" | "skills" | "bots" | "highlights" | "apps" | "settings" | "report"
  | { chat: { session: string | null; bot_id?: string | null; panel?: CenterPanelFile | null; code?: CenterPanelCode | null } }
  | { dashboard: { id: string } }
  | { ask: { prompt: string } }
  | { notice: { session: string | null } };

/// Opens a new command center window on `target`, or a fresh chat when omitted.
export function openNewWindow(target: CenterTarget | null = null) {
  invoke("center_open_new_window", { target }).catch(e => console.warn("opening a new window:", e));
}

/// What the bar or tray asked the window to show, taken once.
export const readPending = () => invoke<CenterTarget | null>("center_pending").catch(() => null);

/// Shows `target`, read with `readPending`; the window's home when `home` and nothing was waiting.
export function showPending(target: CenterTarget | null, home: boolean) {
  if (target === null) return home && goHome();

  // The Report a problem sheet opens over the page on screen.
  if (target === "report") {
    if (!currentLocation()) goHome();
    return openReport(document.body);
  }

  if (typeof target === "object" && "ask" in target) return askThingy(target.ask.prompt);

  // A notification's click: the page behind stays, the pane opens over it.
  if (typeof target === "object" && "notice" in target) {
    if (!currentLocation()) goHome();
    return showNotices(target.notice.session);
  }

  if (typeof target === "object" && "chat" in target) {
    const shown = go({ chat: { session: target.chat.session, botId: target.chat.bot_id ?? null } });
    const panel = target.chat.panel;
    if (panel) openPanelFile({ id: panel.id, name: panel.name, mime: panel.mime, size: panel.size, opens: panel.opens === true }, panel.held === true);
    else if (target.chat.code) showCode(target.chat.code, false);
    return shown;
  }

  go(target satisfies PaneTarget);
}

listen("center-open", async () => showPending(await readPending(), false));

// The chat's title line has how many marks it holds.
highlights.subscribe((now, before) => { if (now.list !== before.list && currentLocation()) drawTop(); });

/// Maps the pane's current state to a restorable `CenterTarget` for workspace persistence.
function restorableTarget(now: PaneNow): CenterTarget | null {
  switch (now.view) {
    case "chat":
      return { chat: { session: now.session, ...(now.botId ? { bot_id: now.botId } : {}) } };
    case "dashboard":
      return now.dashboardId ? { dashboard: { id: now.dashboardId } } : null;
    case "chats":
    case "profile":
    case "memories":
    case "routines":
    case "skills":
    case "bots":
    case "highlights":
    case "apps":
      return now.view;
    case "rnew":
    case "grants":
      return "routines";
    case "mcp":
    case "appperms":
      return "apps";
    default:
      return null;
  }
}

/// The window stops showing a chat when the pane moves off it, so a focused
/// window no longer keeps its notices quiet.
let last: Pick<PaneNow, "session"> & { view: View | null } = { view: null, session: null };
let lastReportedTarget = "";
bar.dataset.view = pane.current().view;
pane.onChange(now => {
  if (currentLocation()) {
    if (last.view === "chat" && now.view !== "chat") invoke("new_chat").catch(() => {});

    const target = restorableTarget(now);
    const key = JSON.stringify(target);
    if (key !== lastReportedTarget) {
      lastReportedTarget = key;
      invoke("center_set_target", { target }).catch(() => {});
    }
  }

  last = now;
  bar.dataset.view = now.view;
  drawSide();
});

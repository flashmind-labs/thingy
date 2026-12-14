// The bar's page as the window's pane: its header, and handoffs from the bar
// and the tray.
import { createElement } from "react";
import { invoke, listen } from "../ui/tauri.ts";
import { type PaneTarget, pane } from "../bar/pane.ts";
import { bar, type PaneNow, type View } from "../bar/core.ts";
import { formatAgo } from "../ui/format.ts";
import { openReport } from "../report/report.ts";
import { askThingy } from "./center.ts";
import type { ChatItem, ViewHead } from "./state.ts";
import { currentLocation, go, goHome } from "./views.ts";
import { paneOn, chatList, drawSide, setPinned } from "./sidebar.ts";
import { showNotices } from "./notices.ts";

const ROUTINES_TITLE: [string, string] = ["Routines", "What Thingy does on its own"];
const APPS_TITLE: [string, string] = ["Apps", "What Thingy can use for you"];

/// Titles of the pane's views; a chat or group takes its own name.
const PANE_TITLES: Partial<Record<View, [string, string]>> = {
  chats: ["Chats", "Every chat, from the bar, this window and your phone"],
  memories: ["Memories", "What Thingy knows about you"],
  routines: ROUTINES_TITLE,
  rnew: ROUTINES_TITLE,
  grants: ROUTINES_TITLE,
  skills: ["Skills", "What Thingy knows how to do"],
  apps: APPS_TITLE,
  mcp: APPS_TITLE,
  appperms: APPS_TITLE,
  settings: ["Settings", ""],
};

export function paneTitle(): ViewHead {
  const on = paneOn();

  if (on.view === "chat") {
    const c = chatList.find(x => x.id === on.session);
    // A chat just started is not in the list until the server has it.
    const at = pane.startedAt();
    return { title: c?.title ?? "New chat", sub: at ? `Started ${formatAgo(at, "day").replace(/^Yesterday$/, "yesterday")}` : "", tools: c ? pinButton(c) : null };
  }

  if (on.group) {
    const g = chatList.find(x => x.id === on.group);
    return { title: g?.title ?? "Group", sub: "", tools: g ? pinButton(g) : null };
  }

  const [title, sub] = (on.view ? PANE_TITLES[on.view] : null) ?? ["Thingy", ""];
  return { title, sub, tools: null };
}

function pinButton(c: ChatItem) {
  return createElement("button", { type: "button", className: "dbtn", key: "pin", onClick: () => { void setPinned(c, !c.pinned); } }, c.pinned ? "Unpin" : "Pin");
}

// ---------- Handoffs ----------

/// What the bar or the tray asks the window to show (`CenterTarget` in center.rs).
export type CenterTarget = "chats" | "memories" | "routines" | "skills" | "apps" | "settings" | "report"
  | { chat: { session: string | null } } | { group: { id: string } } | { ask: { prompt: string } } | { notice: { session: string | null } };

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

  go(target satisfies PaneTarget);
}

listen("center-open", async () => showPending(await readPending(), false));

/// The window stops showing a chat or group when the pane moves off it, so
/// a focused window no longer keeps their notices quiet.
let last: Pick<PaneNow, "session" | "group"> & { view: View | null } = { view: null, session: null, group: null };
bar.dataset.view = pane.current().view;
pane.onChange(now => {
  if (currentLocation()) {
    if (last.view === "chat" && now.view !== "chat" && now.view !== "group") invoke("new_chat").catch(() => {});
    if (last.group && !now.group) invoke("close_group").catch(() => {});
  }

  last = now;
  bar.dataset.view = now.view;
  drawSide();
});

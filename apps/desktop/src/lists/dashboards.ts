// Persistent dashboards cache, pane renderer, and live refresh wiring.
import { flushSync } from "react-dom";
import { type BarPageSlot, openBarPage } from "../bar/bar-app.tsx";
import { S, windowHooks } from "../bar/core.ts";
import { modelToSend } from "../chat/model.ts";
import { thinkingToSend } from "../chat/thinking.ts";
import { Channel, invoke } from "../ui/tauri.ts";
import type { BarEvent } from "../chat/runs.ts";
import { senders } from "../share/shares.ts";
import { forgetYesOf } from "./dashboard-yes.ts";
import {
  dashboardUpdatePrompt,
  removeDashboard,
  savesDashboard,
  turnsFromHistory,
  upsertDashboard,
  type Dashboard,
  type DashboardChatTurn,
  type LinkedHistoryTurn,
} from "./dashboards-state.ts";

let cache: Dashboard[] = [];
const listeners: Array<() => void> = [];

export function cachedDashboards(): readonly Dashboard[] {
  return cache;
}

export function findCachedDashboard(id: string | null | undefined): Dashboard | null {
  if (!id) return null;
  return cache.find(item => item.id === id) ?? null;
}

export function onDashboardsChanged(fn: () => void) {
  listeners.push(fn);
}

function notifyChanged() {
  for (const fn of listeners) fn();
}

export async function loadDashboardsCache(): Promise<Dashboard[]> {
  try {
    const rows = await invoke<Dashboard[] | null>("list_dashboards");
    cache = Array.isArray(rows) ? rows : [];
  } catch (e) {
    console.warn("loading dashboards:", e);
  }
  if (S.view === "dashboard" && S.dashboardId) {
    const fresh = findCachedDashboard(S.dashboardId);
    if (fresh && fresh.updated_at !== openDashboard?.updated_at) {
      openDashboard = fresh;
      drawDashboard();
    }
  }
  return cache;
}

export async function refreshDashboards(): Promise<Dashboard[]> {
  const rows = await loadDashboardsCache();
  notifyChanged();
  return rows;
}

export async function deleteDashboardById(id: string): Promise<boolean> {
  await invoke("delete_dashboard", { id });
  forgetYesOf(id);
  cache = removeDashboard(cache, id);
  notifyChanged();
  return true;
}

let slot: BarPageSlot | null = null;
function dashboardPage() {
  return slot ??= openBarPage(() => {
    slot = null;
    openDashboard = null;
    openError = null;
    drawerBusy = false;
    drawerStatus = null;
    drawerTurns = [];
    activeRunId = null;
    loadedChatId = null;
  });
}

let openDashboard: Dashboard | null = null;
let openError: string | null = null;
let openLoading = false;
let reloads = 0;
let drawerOpen = false;
let drawerBusy = false;
let drawerStatus: string | null = null;
let drawerTurns: DashboardChatTurn[] = [];
let activeRunId: string | null = null;
let loadedChatId: string | null = null;
let turnCounter = 0;

/// Linked chats whose saved turns hold another person's text. A window can open on a dashboard
/// before the list of chats says so.
const sharedLinks = new Set<string>();
/// Whether another person shared chat `id`.
const isShared = (id: string) => sharedLinks.has(id) || id in senders.getState();

async function hydrateLinkedChat(dashboardId: string, chatId: string | null) {
  if (!chatId || loadedChatId === chatId) return;
  loadedChatId = chatId;
  try {
    const history = await invoke<LinkedHistoryTurn[]>("open_session", { id: chatId });
    if (S.view !== "dashboard" || S.dashboardId !== dashboardId) return;
    if (!Array.isArray(history)) return;
    if (history.some(turn => "copied" in turn && turn.copied === true)) sharedLinks.add(chatId);
    if (drawerBusy) return;
    drawerTurns = turnsFromHistory(history, isShared(chatId));
    drawDashboard();
  } catch {
    // A linked chat that was deleted or unavailable leaves the drawer empty.
  }
}

export async function renderDashboard(id: string) {
  S.view = "dashboard";
  S.dashboardId = id;
  openError = null;
  drawerBusy = false;
  drawerStatus = null;
  drawerTurns = [];
  activeRunId = null;
  loadedChatId = null;

  const cached = findCachedDashboard(id);
  openDashboard = cached;
  openLoading = cached === null;
  drawDashboard();
  if (cached?.chat_id) void hydrateLinkedChat(id, cached.chat_id);

  try {
    const fresh = await invoke<Dashboard>("get_dashboard", { id });
    if (S.view !== "dashboard" || S.dashboardId !== id) return;
    openDashboard = fresh;
    openLoading = false;
    cache = upsertDashboard(cache, fresh);
    notifyChanged();
    drawDashboard();
    if (fresh.chat_id) void hydrateLinkedChat(id, fresh.chat_id);
  } catch (e) {
    if (S.view !== "dashboard" || S.dashboardId !== id) return;
    openLoading = false;
    if (!openDashboard) openError = String(e);
    drawDashboard();
  }
}

/// Reads the open dashboard again and loads its page anew, for the Refresh button.
export function reloadOpenDashboard() {
  reloads++;
  return refreshOpenDashboard();
}

async function refreshOpenDashboard() {
  const id = S.dashboardId;
  if (S.view !== "dashboard" || !id) return;
  try {
    const fresh = await invoke<Dashboard>("get_dashboard", { id });
    if (S.view !== "dashboard" || S.dashboardId !== id) return;
    openDashboard = fresh;
    openError = null;
    cache = upsertDashboard(cache, fresh);
    notifyChanged();
    drawDashboard();
  } catch (e) {
    if (S.view !== "dashboard" || S.dashboardId !== id) return;
    openError = String(e);
    drawDashboard();
  }
}

function stopDashboardRun() {
  const runId = activeRunId;
  if (!runId) return;
  activeRunId = null;
  drawerBusy = false;
  drawerStatus = null;
  drawDashboard();
  void invoke("cancel_run", { runId }).catch(() => {});
}

async function sendFromDashboard(text: string) {
  const board = openDashboard;
  if (!board || drawerBusy) return;
  const trimmed = text.trim();
  if (!trimmed) return;

  drawerOpen = true;
  drawerBusy = true;
  drawerStatus = "Thinking…";
  activeRunId = null;
  const userTurnId = `u-${++turnCounter}`;
  const replyTurnId = `a-${++turnCounter}`;
  drawerTurns = [...drawerTurns, { id: userTurnId, role: "user", text: trimmed }];
  drawDashboard();

  const prompt = dashboardUpdatePrompt(board, trimmed);
  const channel = new Channel<BarEvent>();
  const segments = new Map<number, string>();
  let held = board.chat_id !== null && isShared(board.chat_id);
  const drawReply = () => {
    const html = [...segments.entries()].sort((a, b) => a[0] - b[0]).map(([, s]) => s).filter(Boolean).join("");
    const withoutReply = drawerTurns.filter(t => t.id !== replyTurnId);
    drawerTurns = html ? [...withoutReply, { id: replyTurnId, role: "assistant", html, origin: held ? "beside_shared" : "own" }] : withoutReply;
    drawDashboard();
  };

  channel.onmessage = ev => {
    if (S.view !== "dashboard" || S.dashboardId !== board.id) return;
    switch (ev.kind) {
      case "started":
        activeRunId = ev.run_id;
        break;
      case "tool_started":
        drawerStatus = ev.description || `Running ${ev.name}…`;
        drawDashboard();
        break;
      case "tool_result":
        if (savesDashboard(ev.name, ev.success)) {
          void refreshOpenDashboard();
        }
        break;
      case "read_shared":
        held = true;
        drawReply();
        break;
      case "text":
        segments.set(ev.segment, ev.html);
        drawReply();
        break;
      case "error":
        drawerStatus = ev.message;
        drawDashboard();
        break;
      default:
        break;
    }
  };

  try {
    await invoke("send_prompt", {
      session: board.chat_id ?? null,
      message: prompt,
      images: [],
      files: [],
      mentions: [],
      thinking: thinkingToSend(board.chat_id ?? null, false),
      model: modelToSend(board.chat_id ?? null, false),
      botId: null,
      onEvent: channel,
    });
  } catch (e) {
    drawerStatus = String(e);
  } finally {
    activeRunId = null;
    drawerBusy = false;
    if (S.view === "dashboard" && S.dashboardId === board.id) {
      drawerStatus = null;
      await refreshOpenDashboard();
      await loadDashboardsCache();
      notifyChanged();
      drawDashboard();
    }
  }
}

function drawDashboard() {
  const page = dashboardPage();
  flushSync(() => {
    page.show({
      view: "dashboard",
      props: {
        dashboard: openDashboard,
        reloads,
        loading: openLoading,
        error: openError,
        drawerOpen,
        drawerBusy,
        drawerStatus,
        drawerTurns,
        onToggleDrawer: () => {
          drawerOpen = !drawerOpen;
          drawDashboard();
        },
        onAction: text => { void sendFromDashboard(text); },
        onSend: text => { void sendFromDashboard(text); },
        onStop: stopDashboardRun,
        onOpenChat: chatId => { windowHooks?.openChat(chatId); },
      },
    });
  });
}

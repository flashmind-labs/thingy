// The pane: the bar's views drawn inside the command center window, which
// drives them through `pane`.
import "./events.ts";

import { renderApps } from "../settings/apps.ts";
import { body, focusAsk, newChat, renderChat } from "../chat/chat.ts";
import { grow } from "../chat/ask-height.ts";
import { send, watchRun } from "../chat/runs.ts";
import { renderChats, markSeen, rows, type SessionSummary } from "../chat/chats.ts";
import { changeListeners, type ChatRow, connectWindow, current, live, type PaneNow, S } from "./core.ts";
import { refreshHints } from "./hints.ts";
import { openSession } from "../chat/history.ts";
import { mountPane } from "./keys.ts";
import { renderInvitePhone, renderLink, renderRevoked } from "./link.ts";

import { renderMemories } from "../lists/memories.ts";
import { renderProfile } from "../lists/profile.ts";

import { renderRoutineEdit, renderRoutines, routineWhen, type Cron } from "../lists/routines.ts";
import { renderSettings, settingsBack } from "../settings/settings.ts";
import type { SettingsPlace } from "../settings/settings-nav.ts";
import { renderSkills } from "../lists/skills.ts";
import { renderBots } from "../lists/bots.ts";
import { renderHighlights } from "../lists/highlights.ts";
import { renderDashboard } from "../lists/dashboards.ts";
import type { Status } from "./views.ts";
import { invoke } from "../ui/tauri.ts";
import { setPaneShown } from "../ui/active.ts";
import { chatAsk } from "../chat/chat-shell.tsx";

/// What the window can open in the pane: a CenterTarget in its JSON form.
export type PanePage = "chats" | "profile" | "memories" | "routines" | "skills" | "bots" | "highlights"
  | "apps" | "settings" | "link" | "invite" | "revoked";

export type PaneTarget =
  | PanePage
  | null
  | { chat: { session: string | null; botId?: string | null } }
  | { dashboard: { id: string } };

/// Pages the window opens in the pane by name.
const VIEWS: Record<PanePage, () => unknown> = {
  chats: renderChats,
  profile: renderProfile,
  memories: renderMemories,
  routines: renderRoutines,
  skills: renderSkills,
  bots: renderBots,
  highlights: renderHighlights,
  apps: renderApps,
  settings: renderSettings,
  link: renderLink,
  invite: renderInvitePhone,
  // The command center leads here when the server says this Mac was removed.
  revoked: renderRevoked,
};

let started: Promise<void> | null = null;
/// Once per page: what the bar loads each time it shows, less live mode.
const start = () => started ??= refreshPaneStatus().catch(() => {});
async function refreshPaneStatus() {
  const st = await invoke<Status>("status");
  S.link = st.link;
  S.signedOut = st.signed_out;
  S.server = st.server;
}

/// Back on the chat the pane still shows, made current again after `leave`.
function backOn() {
  if (S.session) invoke("open_session", { id: S.session }).catch(() => {});
  focusAsk();
}

export const pane = {
  /// A routine's schedule in words, as Routines shows it.
  when: routineWhen,
  /// Opens the routine editor for `routine`, calling `onDone` when saved or cancelled.
  editRoutine(routine: Cron, onDone?: () => void) {
    renderRoutineEdit(routine, onDone ?? null);
  },
  /// Hands the pane what the window does for it.
  connect: connectWindow,
  /// Draws Settings into `el`, the window's sheet, leaving the pane as it
  /// is. It opens on `page` when given, else on the page picked last.
  async settings(el: HTMLElement, page?: string | SettingsPlace) {
    await start();
    return renderSettings(el, page);
  },
  /// Esc in the sheet: back from a subpage to its page. False when the
  /// sheet shows a page, so Esc closes it.
  settingsBack,
  /// Shows `target`.
  async open(target: PaneTarget) {
    await start();

    if (target && typeof target === "object") {
      if ("chat" in target) {
        const id = target.chat?.session ?? null;
        if (!id) return newChat(target.chat?.botId ?? null);
        if (id === S.session && S.view === "chat" && chatAsk.current) return backOn();
        return openSession(id);
      }
      if ("dashboard" in target) {
        return renderDashboard(target.dashboard.id);
      }
    }

    if (typeof target === "string") return VIEWS[target]();
    if (S.view === "chat" && chatAsk.current) return backOn();
    return S.session ? openSession(S.session) : renderChat();
  },
  /// The pane goes off screen: the window stops showing its chat, so its
  /// notices show again.
  leave() {
    if (S.view === "chat") invoke("new_chat").catch(() => {});
  },
  /// Starts a new chat with `text` and streams it here.
  async compose(text: string) {
    await start();
    // The chat needs an account: the page that signs in shows instead.
    if (S.link !== "linked") return renderLink();
    await newChat();
    return send(text);
  },
  /// Opens chat `session` with its history and sends `text` in it,
  /// streaming the reply here.
  async ask(session: string, text: string) {
    await start();
    await openSession(session);
    if (S.session !== session || S.view !== "chat") return;
    return send(text);
  },
  /// Starts a new chat with `text` in the composer, not sent, for the
  /// user to send or change.
  async draft(text: string) {
    await start();
    if (S.link !== "linked") return renderLink();
    await newChat();
    const ask = chatAsk.current;
    if (!ask) return;
    ask.value = text;
    grow(ask);
    refreshHints();
    focusAsk();
  },
  /// Chats, newest first, pinned ones as the bar lists them.
  async chatRows(): Promise<ChatRow[]> {
    await start();
    return markSeen(rows(await invoke<SessionSummary[]>("list_sessions")));
  },
  /// The chats a reply streams into here.
  running(): string[] {
    return [...live].filter(([id, e]) => id && e.run).map(([id]) => id!);
  },
  /// Follows the open chat's active run if one is running.
  watchRun(session: string, scheduled?: string | null) {
    return watchRun(session, scheduled ?? null);
  },
  /// The chats with a run going on, started from any device; empty from a
  /// server too old to say.
  activeRuns(): Promise<string[]> {
    return invoke<string[] | null>("active_runs").then(runs => runs ?? [], (): string[] => []);
  },

  /// When the open chat's first message was sent, in milliseconds, or
  /// null before its history has loaded.
  startedAt(): number | null {
    if (S.view !== "chat") return null;
    const at = Number(body()?.querySelector<HTMLElement>("[data-at]")?.dataset.at);
    return at > 0 ? at : null;
  },
  current,
  onChange(fn: (now: PaneNow) => void) { changeListeners.push(fn); },
  /// Whether the pane is on screen and takes the keys.
  mounted(on: boolean) {
    mountPane(on);
    setPaneShown(on);
    if (on && S.view === "chat") focusAsk();
  },
};


import { loadApps, renderApps } from "../settings/apps.ts";
import { focusAsk, newChat, renderChat } from "../chat/chat.ts";
import { loadChats, renderChats } from "../chat/chats.ts";
import { $, bar, GROUP_VIEWS, here, type LinkState, PANE, S } from "./core.ts";
import { waitingQuestion } from "./work.ts";
import { loadGroup } from "../chat/groups.ts";
import { openSession } from "../chat/history.ts";
import { renderLink, renderRevoked } from "./link.ts";
import { drawDock, LIVE_CHATS, loadLiveChats, LV, openLive, renderLive } from "./live.ts";
import { renderMemories } from "../lists/memories.ts";

import { renderRoutines } from "../lists/routines.ts";
import { renderSettings } from "../settings/settings.ts";
import { renderSkills } from "../lists/skills.ts";

import { invoke } from "../ui/tauri.ts";
import { chatAsk } from "../chat/chat-shell.tsx";

// ---------- State ----------

/// Whether this Mac is linked, and the chat Rust has current (Status).
export interface Status {
  link: LinkState;
  session: string | null;
  signed_out: boolean;
  server: boolean;
  live: boolean;
  /// The app has no server address yet: the window shows the connect screen.
  needs_address: boolean;
  /// Show the assistant on screen: the avatar stays up.
  avatar: boolean;
}

export async function refreshStatus() {
  const st = await invoke<Status>("status");
  S.link = st.link;
  S.signedOut = st.signed_out;
  S.server = st.server;
  S.live = st.live;
  S.avatar = st.avatar;
  // The bar's chat is not the window's, nor the one live mode last talked in: Rust's current chat opens only when
  // asked for by name (`open`).
  return st;
}

/// Views the bar shows by name when Rust names one, once linked.
const NAMED: Record<string, () => unknown> = {
  new: newChat,
  chats: renderChats,
  memories: renderMemories,
  routines: renderRoutines,
  skills: renderSkills,

  apps: renderApps,
};

/// Shows the bar on `view`, as Rust names it, or on what it showed last.
export async function show(view: string | null) {
  const st = await refreshStatus();
  // Nothing works before the app has its assistant: the window asks for it.
  if (st.needs_address === true && !PANE) return invoke("open_center").catch(e => console.warn(e));
  loadLiveChats();
  if (S.link === "revoked") return renderRevoked();
  if (view === "settings") return renderSettings();
  if (view === "link") return S.link === "linked" ? renderChat() : renderLink();
  // The chat needs an account: an app with none signs in.
  if (S.link === "unlinked") return renderLink();
  // The recent chats under a new chat's prompt, fresh for this showing.
  if (!PANE) void loadChats("");
  if (view && Object.hasOwn(NAMED, view)) return NAMED[view]();
  // Back from the browser: look again at what is connected.
  if (S.view === "apps") return loadApps();

  // A chat picked from the tray's Recent menu, or the orb's approval card,
  // already made current in Rust. In live mode it opens under the dock.
  if (view === "open" && st.session) {
    if (!LV.on) return openSession(st.session);
    if (S.view !== "chat" || !$("#ldock") || LV.chat !== st.session) openLive(st.session);
    return drawDock(LV.view);
  }

  // A group stays up between showings, fetched again for what came in.
  if (GROUP_VIEWS.has(S.view)) {
    if (S.view === "group") { loadGroup(); $("#gask")?.focus(); }
    else if (S.view === "ginfo") loadGroup();
    else bar.querySelector("input")?.focus();

    return;
  }

  // Live mode runs in the bar until it ends.
  if (LV.on) return renderLive();

  // The bar's chat stays while words are left unsent in it, or a reply or a question typed there is under way;
  // otherwise a prompt typed now starts a new chat. An earlier chat goes on only when the user picks it (⌘K, the
  // tray's Recent, a card). A chat live mode talked in never stays for being busy: a prompt would queue behind live
  // mode's reply, out of sight.
  const spoken = S.session !== null && LIVE_CHATS.has(S.session);
  const busy = !spoken && (!!here()?.run || !!here()?.approval || !!waitingQuestion(S.session));
  if (S.view === "chat" && chatAsk.current && (chatAsk.current.value.trim() || busy || S.session === null)) return focusAsk();
  return newChat();
}

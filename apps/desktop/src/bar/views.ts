
import { loadApps, renderApps } from "../settings/apps.ts";
import { focusAsk, newChat, renderChat } from "../chat/chat.ts";
import { loadChats, renderChats } from "../chat/chats.ts";
import { $, bar, type LinkState, PANE, S, type View } from "./core.ts";
import { openSession } from "../chat/history.ts";
import { renderLink, renderRevoked } from "./link.ts";
import { drawDock, loadLiveChats, LV, openLive, renderLive } from "./live.ts";
import { renderMemories } from "../lists/memories.ts";
import { renderProfile } from "../lists/profile.ts";

import { renderRoutines } from "../lists/routines.ts";
import { renderSettings } from "../settings/settings.ts";
import { renderSkills } from "../lists/skills.ts";

import { fit } from "./size.ts";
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
  profile: renderProfile,
  memories: renderMemories,
  routines: renderRoutines,
  skills: renderSkills,

  apps: renderApps,
};

/// Views that only sign the app in; once linked, reopening the bar leaves them for a new chat.
const SIGN_IN_VIEWS = new Set<View>(["link", "revoked", "starting", "joincode", "joining", "invite-phone"]);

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

  // A chat picked from the tray's Recent menu, or the orb's approval card,
  // already made current in Rust. In live mode it opens under the dock.
  if (view === "open" && st.session) {
    if (!LV.on) return openSession(st.session);
    if (S.view !== "chat" || !$("#ldock") || LV.chat !== st.session) openLive(st.session);
    return drawDock(LV.view);
  }

  // Live mode runs in the bar until it ends.
  if (LV.on) return renderLive();

  // Back from the browser: look again at what is connected.
  if (S.view === "apps") return loadApps();

  // Reopening the bar keeps the last view that was open, whether a chat,
  // the new-chat view, or another page.
  if (S.view === "chat" && chatAsk.current) {
    focusAsk();
    fit();
    return;
  }

  if (bar.childElementCount > 0 && S.view !== "chat" && !SIGN_IN_VIEWS.has(S.view)) {
    bar.querySelector<HTMLElement>('input:not([type="checkbox"]):not([type="radio"]), textarea')?.focus();
    fit();
    return;
  }

  return newChat();
}

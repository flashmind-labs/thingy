// What a Mac with no subscription shows. Machines, projects, terminals and coding agents work
// over the mesh; the assistant needs the subscription, so what is for it is left out.

import type { LinkState } from "../bar/core.ts";
import type { PanePage } from "../bar/pane.ts";
import type { ViewName } from "../center/state.ts";

/// Why to subscribe, as Settings says it.
export const SUBSCRIPTION_NOTE = "Adds chats, memories, routines, skills, apps, research, the project agent and phones.";

/// Sidebar groups that are the assistant's.
const ASSISTANT_GROUPS = ["chats", "research"];

/// Whether sidebar group `name` shows.
export function groupShown(name: string, subscribed: boolean) {
  return subscribed || !ASSISTANT_GROUPS.includes(name);
}

/// The window's own pages the Beep group lists: all of them with a subscription, else Settings.
export function beepViews<T extends { view: string }>(views: readonly T[], subscribed: boolean) {
  return subscribed ? [...views] : views.filter(v => v.view === "settings");
}

/// How signing in goes: in the browser on a hosted server, else the account starts on this Mac.
export function signInWay(hosted: boolean) {
  return hosted ? "browser" : "here";
}

/// ⌘ and a letter that open the assistant's pages: memories, routines, skills, research, groups
/// and the chat list.
const ASSISTANT_KEYS = ["m", "j", "l", "r", "g", "k"];

/// Whether ⌘ and `key` does nothing without a subscription.
export function keyHidden(key: string, subscribed: boolean) {
  return !subscribed && ASSISTANT_KEYS.includes(key);
}

/// Pane pages that are the assistant's.
const ASSISTANT_PAGES = ["chats", "memories", "routines", "rnew", "grants", "skills", "apps", "mcp", "appperms", "research", "model", "group", "ginfo", "gnew", "invite"];

/// Pane pages that are the server's own: linking, signing in and the removed Mac's page.
const SERVER_PAGES = ["link", "invite", "revoked"];

/// Whether going to window view `name` with `arg` opens something only a subscription has, such as
/// a deep link from the tray, another window or a notification, or with no `server` at all one of
/// its own pages. The window shows Home instead.
export function viewHidden(name: ViewName, arg: unknown, subscribed: boolean, server: boolean) {
  if (!server && name === "pane" && typeof arg === "string" && SERVER_PAGES.includes(arg)) return true;
  if (subscribed) return false;
  if (name === "research" || name === "researchopen") return true;
  if (name !== "pane") return false;
  if (typeof arg === "string") return ASSISTANT_PAGES.includes(arg);
  return typeof arg === "object" && arg !== null && ("chat" in arg || "group" in arg);
}

/// Whether the first-run window shows: only with no subscription and before it was answered. A
/// Mac signed out has an account, so it never asks.
export function firstRunDue(subscribed: boolean, kept: string | null, signedOut = false) {
  return !subscribed && !signedOut && kept === null;
}

/// Window views that are the coding environment's: projects, agents, machines, terminals,
/// review and research.
const CODING_VIEWS: readonly ViewName[] = ["projects", "providers", "research", "researchopen", "sync", "instructions", "terminals"];

/// Pane pages and targets that are the coding environment's.
const CODING_PAGES = ["agents", "machines", "research"];
const CODING_TARGETS = ["agent", "draft", "agentnew"];

/// Whether window view `name` with `arg` is a coding page, which the assistant alone leaves out.
export function codingView(name: ViewName, arg: unknown) {
  if (CODING_VIEWS.includes(name)) return true;
  if (name !== "pane") return false;
  if (typeof arg === "string") return CODING_PAGES.includes(arg);
  return typeof arg === "object" && arg !== null && CODING_TARGETS.some(key => key in arg);
}

/// The home of the assistant alone: a new chat once signed in, else the page that signs in.
export function assistantHome(link: LinkState): PanePage | { chat: { session: null } } {
  switch (link) {
    case "linked": return { chat: { session: null } };
    case "revoked": return "revoked";
    case "unlinked": return "link";
  }
}

/// Sidebar groups that are the coding environment's.
const CODING_GROUPS = ["projects", "machines", "research"];

/// Whether sidebar group `name` shows in the assistant alone.
export function assistantGroup(name: string) {
  return !CODING_GROUPS.includes(name);
}

/// Settings sections that are the coding environment's.
const CODING_SETTINGS = ["machines", "agents", "creds", "instr"];

/// Whether Settings section `page` shows in the assistant alone.
export function assistantSetting(page: string) {
  return !CODING_SETTINGS.includes(page);
}

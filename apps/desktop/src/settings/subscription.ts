// What an app with no account shows. The assistant needs the account, so its pages, keys and
// sidebar rows are left out until the app is signed in.

import type { LinkState } from "../bar/core.ts";
import type { PanePage, PaneTarget } from "../bar/pane.ts";

/// Why to sign in, as Settings says it.
export const SUBSCRIPTION_NOTE = "Adds chats, memories, routines, skills and apps.";

/// The window's own pages the Thingy group lists: all of them with an account, else Settings.
export function thingyViews<T extends { view: string }>(views: readonly T[], subscribed: boolean) {
  return subscribed ? [...views] : views.filter(v => v.view === "settings");
}

/// ⌘ and a letter that open the assistant's pages: memories, routines, skills, grants and the
/// chat list.
const ASSISTANT_KEYS = ["m", "j", "l", "g", "k"];

/// Whether ⌘ and `key` does nothing without an account.
export function keyHidden(key: string, subscribed: boolean) {
  return !subscribed && ASSISTANT_KEYS.includes(key);
}

/// Pane pages that need an account.
const ASSISTANT_PAGES: readonly PanePage[] = ["chats", "profile", "memories", "routines", "skills", "bots", "highlights", "apps"];

/// Whether pane target `target` opens something only an account has, such as a deep link from
/// the tray or a notification. The window shows its home instead.
export function pageHidden(target: PaneTarget, subscribed: boolean) {
  if (subscribed) return false;
  if (typeof target === "string") return ASSISTANT_PAGES.includes(target);
  return target !== null;
}

/// The window's home: a new chat once signed in, else the page that signs in.
export function assistantHome(link: LinkState): PanePage | { chat: { session: null } } {
  switch (link) {
    case "linked": return { chat: { session: null } };
    case "revoked": return "revoked";
    case "unlinked": return "link";
  }
}

import { attachedCount } from "../chat/attach.ts";
import { attachmentsWait, goesIn } from "../chat/queue-state.ts";
import { barRecent, drawQueue, switchChats } from "../chat/chat.ts";
import { onlyOnce } from "../chat/approval-cards.ts";
import { $, bar, here, PANE, queued, S } from "./core.ts";
import { linkChip } from "../settings/server-state.ts";
import { liveParts, LV } from "./live.ts";
import { renderSettings } from "../settings/settings.ts";
import { renderLink, renderRevoked } from "./link.ts";
import { waitingQuestion } from "./work.ts";
import { ICON } from "../ui/icons.tsx";
import { MOBILE } from "../ui/platform.ts";
import { invoke } from "../ui/tauri.ts";
import type { HintViewModel } from "./hints-view.tsx";
import { chatAsk } from "../chat/chat-shell.tsx";
import { canSteer } from "../chat/queue.ts";

// ---------- Hints ----------

/// A key and what it does, as the hint row and the shortcuts sheet show it.
export type Hint = readonly string[];

export function hintModel(items: readonly Hint[]): HintViewModel {
  return { items: forPane(items), link: linkChip(S.server, S.link, S.signedOut), avatar: avatarToggle(), live: liveToggle() };
}

/// Whether the avatar is on screen, for the bar's Show avatar / Hide avatar button; null where there is none: the
/// window, and bar views other than the chat.
function avatarToggle(): boolean | null {
  return !PANE && S.view === "chat" ? S.avatar : null;
}

/// Whether live mode is on, for the bar's Live button; null where there is none: the window, bar views other
/// than the chat, and a desktop where live mode cannot start.
function liveToggle(): boolean | null {
  return !PANE && S.view === "chat" && S.live ? LV.on : null;
}

/// The window does not hide and has no live mode, and ⌘K searches there. A
/// phone has none of these keys.
export function forPane(items: readonly Hint[]) {
  if (MOBILE) return [];
  if (!PANE) return items;
  return items
    .filter(([, t]) => t !== "to hide" && t !== "live" && t !== "talk")
    .map(([k, t]) => k === "⌘K" ? [k, "search"] : [k, t]);
}
export function chatHints() {
  const e = here();
  const make = (items: readonly Hint[]): HintViewModel => hintModel(items);
  const approval = e?.approval, question = !approval && !e?.run && waitingQuestion(S.session);
  const escHint: Hint[] = PANE ? [] : [S.session !== null || S.botId !== null ? ["esc", "back"] : ["esc", "to hide"]];

  if (approval || question) {
    const once = question ? onlyOnce(question.action) : approval?.once;
    return make([[`⌘${ICON.ret}`, "allow"], ...(once ? [] : [[`⇧⌘${ICON.ret}`, "this session"], [`⌥⌘${ICON.ret}`, "always"]]), ["⌘D", "deny"], ...escHint]);
  }

  const editQueued: Hint[] = queued.get(S.session)?.list.length ? [["↑", "edit queued"]] : [];
  if (e?.run) return make([[ICON.ret, goesIn(canSteer(), attachedCount() > 0 || attachmentsWait(queued.get(S.session), canSteer())) ? "send to the reply" : "queue"], ...(editQueued.length ? [[`⌘${ICON.ret}`, "send now"] as Hint] : []), ...editQueued, ["⌘.", "stop"], ["⌘K", "chats"], ...escHint]);
  if (queued.get(S.session)?.held) return make([[`⌘${ICON.ret}`, "send queued"], ...editQueued, newHint(), ["⌘K", "chats"], ...escHint]);
  if (attachedCount()) return make([[ICON.ret, "send"], ["⌘V", "paste"], ["⌫", "remove last"], ...escHint]);
  const typed = chatAsk.current?.value;
  if (typed?.includes("\n")) return make([[ICON.ret, "send"], [`⇧${ICON.ret}`, "new line"], ["⌘K", "chats"], ...escHint]);
  if (typed?.trim()) return make([[ICON.ret, "ask"], ...escHint]);
  // Under a new chat's prompt the bar lists them; in a chat, holding ⌘ shows them.
  const recent: Hint[] = barRecent().length ? [["⌘1-9", "recent"]] : switchChats().length > 1 ? [["⌘1-9", "switch"]] : [];
  if (PANE) return make([["⌘K", "search"], newHint(), ...recent, [`⇧${ICON.ret}`, "new line"], ["⌥ ⌥", "quick chat"]]);
  if (!knowsHotkey()) return make([["⌥ ⌥", "open from anywhere"], newHint(), ["⌘K", "chats"], ...recent, ...escHint]);
  // Holding Option records a voice note, which needs what live mode needs: the server.
  const note: Hint[] = S.live ? [["hold ⌥ 3s", "voice note"]] : [];
  return make([newHint(), ...note, ["⌘K", "chats"], ...recent, ["⌘/", "shortcuts"], ...escHint]);
}
// Shown from first launch until the bar is first opened with a double tap of Option.
export const KNOWS_HOTKEY = "thingy.knowsHotkey";
export function knowsHotkey() { try { return localStorage.getItem(KNOWS_HOTKEY) === "1"; } catch { return false; } }
export function learnedHotkey() { try { localStorage.setItem(KNOWS_HOTKEY, "1"); } catch {} }
/// What a button in the hint row does.
export type HintAction = "link" | "avatar" | "live";

export function runHint(action: HintAction) {
  switch (action) {
    case "link": return S.link === "revoked" ? renderRevoked() : S.signedOut ? renderSettings() : renderLink();
    // Rust answers with `avatar-shown`, which every window follows.
    case "avatar": return void invoke("set_show_avatar", { enabled: !S.avatar }).catch(() => {});
    // Like two taps of Option in the bar; live mode's views redraw the bar.
    case "live": return void invoke("toggle_live").catch(() => {});
  }
}

const newHint = (): Hint => ["⌘N", "new chat"];

export function refreshHints() {
  if (S.view === "chat" && bar.querySelector(".dhints")) drawQueue();
}

export function currentChatHints(): HintViewModel {
  if (LV.on && LV.view && $("#ldock")) return { items: forPane(liveParts(LV.view).keys), link: linkChip(S.server, S.link, S.signedOut), avatar: avatarToggle(), live: liveToggle() };
  return chatHints();
}

// ---------- Live mode keys ----------

/// What can be said in live mode, and its keys, in the
/// sheet ⌘/ opens over live mode.
export const LIVE_SAY: Hint[] = [["“send”", "Send now"], ["“stop”", "Send now, or stop Thingy speaking"]];
export const LIVE_TALK: Hint[] = [["tap ⌥", "Leave, or stop Thingy"], ["hold ⌥", "Talk, or interrupt Thingy"], ["esc", "Cancel the reply, or leave"], ["any key", "Leave and type instead"], ["⌥ ⌥", "Over the orb: bring Thingy back. In Thingy: leave"], ["⌥⌥⌥", "Leave, from anywhere"]];

// chat/: chats in the bar: the open chat, the list, the composer,
// attachments and the cards under a reply. Entry: this file, the open chat's shell.
import { chatAsk } from "./chat-shell.tsx";
import { flushSync } from "react-dom";
import { type BarPageSlot, openBarPage } from "../bar/bar-app.tsx";
import { updateChatNavigation } from "./navigation-view.tsx";
import { createChatBody, disposeChatBody } from "./transcript.ts";

import { attach, attached, drawAttached, unattach } from "./attach.ts";
import { composeField } from "./compose.ts";
import { fieldDraftOf, noteDraft } from "./drafts-sync.ts";
import { mentionSpans } from "./mentions.tsx";
import { $, bar, here, live, PANE, queued, S, windowHooks } from "../bar/core.ts";
import { recentChats } from "../bar/recent-state.ts";
import { renderLink } from "../bar/link.ts";
import { currentChatHints, refreshHints } from "../bar/hints.ts";
import { LV, takeDraft, type LiveView } from "../bar/live.ts";
import { isReading } from "./read-mode.ts";
import { followsAfterScroll, returnScroll } from "./logscroll.ts";
import { MOBILE } from "../ui/platform.ts";
import { followDown, followEnd, moveLog, releaseClick, unfollowEnd } from "../ui/followend.ts";
import { paneShown } from "../ui/active.ts";
import { tickClocks } from "./turn-heading-view.tsx";
import { reducedMotion } from "../ui/dom.ts";
import { invoke } from "../ui/tauri.ts";
import type { ChatBody } from "../ui/turn.ts";
import { grow } from "./ask-height.ts";
import { canSteer, sendNow, takeBackQueued, takeBackSending } from "./queue.ts";
import { openSession } from "./history.ts";
import { findCachedBot } from "../lists/bots.ts";

const retiringBodies = new WeakSet<ChatBody>();

function evictBody(body: ChatBody) {
  retiringBodies.delete(body);
  unfollowEnd(body);
  disposeChatBody(body);
}

/// A body let go of while its run streamed goes once the run finishes,
/// unless it shows or a chat keeps it again.
export function retireFinished(body: ChatBody | null) {
  if (!body || !retiringBodies.has(body)) return;
  retiringBodies.delete(body);
  if (!body.isConnected && ![...live.values()].some(entry => entry.body === body)) evictBody(body);
}

/// A cached live body may be detached; release it only when the entry goes.
export function forgetChat(id: string | null) {
  const entry = live.get(id), cached = entry?.body;
  live.delete(id);
  if (!cached) return;
  // A removed entry can still have an in-flight stream using its turn.
  if (entry?.run) retiringBodies.add(cached);
  else if (!cached.isConnected && ![...live.values()].some(entry => entry.body === cached)) evictBody(cached);
}

let chatShell: { page: BarPageSlot; body: ChatBody; dock: LiveView | null } | null = null;

export function renderChat() {
  // The chat needs an account: without one every way here lands on signing in.
  if (S.link !== "linked") return renderLink();
  S.view = "chat";
  const kept = here()?.body;
  const chatBody = kept ?? createChatBody();
  let host: HTMLElement | null = null;
  const page = openBarPage(() => {
    chatShell = null;
    if (!retiringBodies.has(chatBody) && ![...live.values()].some(entry => entry.body === chatBody)) evictBody(chatBody);
    if (host?.parentElement !== bar) return;
    for (const child of [...bar.children]) if (child !== host) child.remove();
  });
  host = page.host;
  chatShell = { page, body: chatBody, dock: null };
  drawQueue();
  const b = body()!;
  // A chat put back goes where the reader left it if they had scrolled up, else to its end.
  moveLog(b, kept ? returnScroll(b, b.top ?? 0) : b.scrollTop);
  b.onscroll = () => { b.stuck = !isReading(b) && followsAfterScroll(b.stuck !== false, b.top ?? 0, b); b.top = b.scrollTop; drawLatest(); };
  followEnd(b, { streaming: () => !!here()?.run, leftEnd: drawLatest, glides: () => paneShown() && !reducedMotion() });
  drawLatest();
  drawQueue();
  drawAttached();
  // A kept log comes back without a draw, and its clocks stopped while it was away.
  tickClocks();
  const ask = chatAsk.current;
  if (!ask) return;
  composeField(ask, { images: attach, mentions: mentionSpans });
  const initial = fieldDraftOf(S.session);
  if (initial) ask.value = initial;
  let multi = ask.value.includes("\n"), typed = !!ask.value.trim();
  const syncAsk = () => {
    grow(ask);
    const nowMulti = ask.value.includes("\n"), nowTyped = !!ask.value.trim();
    if (multi !== nowMulti || typed !== nowTyped) {
      multi = nowMulti;
      typed = nowTyped;
      refreshHints();
    }
  };
  ask.addEventListener("input", event => {
    syncAsk();
    noteDraft(ask.value, event instanceof InputEvent && event.isComposing ? "local" : "debounced");
  });
  ask.addEventListener("compositionend", () => noteDraft(ask.value, "debounced"));
  ask.addEventListener("draft-replaced", syncAsk);
  grow(ask);
  if (multi || typed) refreshHints();
  takeDraft(ask);
  focusAsk();
}

/// A phone shows its keyboard only for a tap on the prompt, so nothing focuses it there.
export function focusAsk() { if (!MOBILE) chatAsk.current?.focus(); }
export function body() { return $<ChatBody>("#body"); }
/// Goes to the newest turn, unless Read mode shows an older reply.
export function scrollDown() { const b = body(); if (b && !isReading(b)) { releaseClick(b); b.stuck = true; moveLog(b, b.scrollHeight); } }
/// Follows a streaming reply down, unless the user scrolled up to read.
export function keepDown() { const b = body(); if (b && b.stuck !== false) followDown(b); }

/// While the user reads back, a button that jumps to the newest text.
export function drawLatest() { const b = body(); if (b) updateChatNavigation(b); }


export function setChatDock(view: LiveView | null) {
  if (!chatShell) return;
  chatShell.dock = view;
  drawQueue();
}

/// The open chat's queued prompts, between the reply and the hints, and the
/// ones sent into the reply that it has not read yet. Edit puts one back in
/// the field; x takes it back.
export function drawQueue() {
  const shell = chatShell;
  if (!shell || shell.page.host.parentElement !== bar || S.view !== "chat") return;
  const q = queued.get(S.session);
  const update = (index: number, edit: boolean) => { takeBackQueued(index, edit); focusAsk(); };
  flushSync(() => shell.page.show({ view: "chat", props: {
    body: shell.body, session: S.session, hints: currentChatHints(), running: !!here()?.run, approval: !!here()?.approval, steerable: canSteer(), followUp: S.session != null, bot: findCachedBot(S.botId), dock: shell.dock, queue: q ?? null, attachments: attached,
    recent: barRecent(), switcher: switcherShown ? { rows: switchChats(), current: S.session } : null, openRecent: (id: string) => void openRecent(id),

    unattach: (index: number) => { unattach(index); focusAsk(); },
    edit: (index: number) => update(index, true), remove: (index: number) => update(index, false), send: (index: number) => sendNow(index),
    takeBack: (index: number, edit: boolean) => { void takeBackSending(index, edit); focusAsk(); },
  } }));
}

/// The recent chats under a new chat's prompt in the bar, which ⌘1 to ⌘9 open; empty elsewhere.
export function barRecent() {
  return !PANE && S.view === "chat" && S.session === null && !here()?.run && !chatShell?.dock ? recentChats(S.cache) : [];
}

/// The chats ⌘1 to ⌘9 go to from any chat, in the bar or the window, numbered as the bar lists
/// them. The open chat keeps its number. Empty while live mode has the chat.
export function switchChats() {
  return S.view === "chat" && !LV.on && !chatShell?.dock ? recentChats(S.cache) : [];
}

/// Whether the strip of numbered chats shows, while the command key is held in a chat.
let switcherShown = false;
export function showSwitcher(shown: boolean) {
  if (switcherShown === shown) return;
  switcherShown = shown;
  drawQueue();
}

/// Goes on with chat `id`: in the bar here, in the window through its own navigation. Each chat
/// keeps its own draft.
export async function openRecent(id: string) {
  showSwitcher(false);
  if (id === S.session && S.view === "chat") return focusAsk();
  if (PANE && windowHooks) return windowHooks.openChat(id);

  const opening = openSession(id);
  focusAsk();
  await opening;
}

export async function newChat(botId: string | null = null) {
  S.session = null;
  S.botId = botId;
  renderChat();
  await invoke("new_chat");
}

/// Hands a view to the command center window, which hides the bar.
export function toWindow(target: unknown) {
  return invoke("center_open", { target }).catch(() => {});
}


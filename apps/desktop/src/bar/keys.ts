import { closeReadMode, readMode } from "../chat/read-mode.ts";
import { closeChatFind, openChatFind, stepChatFind } from "../chat/find.ts";
import { drawThrough } from "../chat/history.ts";

import type { ChatBody } from "../ui/turn.ts";
import { commandKey, RETURN_SENDS, WINDOWS } from "../ui/platform.ts";
import { onShownChange } from "../ui/active.ts";

import { keyHidden } from "../settings/subscription.ts";

import { A, addServer, cancelServerAdd, renderApps } from "../settings/apps.ts";
import { attachedCount, unattach } from "../chat/attach.ts";
import { answer } from "../chat/approval-cards.ts";
import { pressNumber, sendTicked } from "../chat/choice-cards.ts";
import { barRecent, focusAsk, newChat, openRecent, renderChat, showSwitcher, switchChats, toWindow } from "../chat/chat.ts";
import { HOLD_MS, type HoldInput, type HoldState, chatStepKey, nextChat, nextHold, recentIndex } from "./recent-state.ts";
import { popQueued, sendAllNow, sendQueued } from "../chat/queue.ts";
import { send, stop } from "../chat/runs.ts";
import { chatAction, chatMode, drawChats, openRow, renderChats } from "../chat/chats.ts";
import { $, $$, bar, here, PANE, queued, S, windowHooks } from "./core.ts";
import { composeMessage } from "../chat/compose.ts";
import { highlightSelection, quoteSelection, typingIn } from "../chat/quote.tsx";
import { isLetter } from "../chat/quote-state.ts";
import { toggleShortcuts } from "../ui/shortcutsheet.tsx";
import { openSession } from "../chat/history.ts";
import { LV } from "./live.ts";

import { viewerKeys } from "../chat/media.ts";

import { arrowKey, drawMemories, M, memKeys, renderMemories } from "../lists/memories.ts";
import { discardNote, stopDictation } from "../chat/dictation.ts";
import { endTalk } from "../chat/talk.ts";

import { cancelRoutineForm, createRoutine, drawGrants, GR, grantKeys, R, renderGrants, renderRoutineNew, renderRoutines, routineAction, routineKeys } from "../lists/routines.ts";
import { renderSettings } from "../settings/settings.ts";
import { K, renderSkills, skillAction, skillKeys } from "../lists/skills.ts";
import { answerWork, waitingQuestion } from "./work.ts";

import { windowTakes } from "../ui/windowkeys.ts";
import { invoke } from "../ui/tauri.ts";

import { dialogOpen } from "../ui/parts.ts";

// ---------- Keys ----------

/// Normalize events dispatched on the document to its body.
const target = (event: KeyboardEvent): Element => event.target instanceof Element ? event.target : document.body;
const decision = (e: KeyboardEvent) => e.altKey ? "always" : e.shiftKey ? "session" : "allow";
/// Back on the open chat, or a new one.
const backToChat = () => S.session ? openSession(S.session) : renderChat();

/// One step back in the bar or the pane; false when there is none, as on
/// the bar's new-chat view or the pane's chat.
export function back(): boolean {
  const step = backStep();
  if (!step) return false;
  void step();
  return true;
}

function backStep(): (() => unknown) | null {
  if (S.view === "chats") return S.chats.mode !== "list" ? () => chatMode("list") : backToChat;

  if (S.view === "memories" && M.mode !== "list") return () => { M.mode = "list"; drawMemories(); $("#mfind")?.focus(); };
  if (S.view === "routines" && R.mode !== "list") return () => routineAction("list");
  if (S.view === "grants" && GR.mode !== "list") return () => { GR.mode = "list"; drawGrants(); };
  if (S.view === "grants") return renderRoutines;

  if (S.view === "skills" && K.mode !== "list") return () => skillAction(K.mode === "edit" || K.mode === "vdelete" ? "view" : "list");
  if (S.view === "rnew") return cancelRoutineForm;
  if (S.view === "appperms" || S.view === "mcp" || S.view === "rayfish" || S.view === "tailscale" || S.view === "cloudflare") return renderApps;
  if (S.view === "apps" && A.adding) return cancelServerAdd;
  if (S.view === "apps") return () => renderSettings();
  if ((S.view === "memories" || S.view === "routines" || S.view === "skills" || S.view === "bots" || S.view === "highlights" || S.view === "settings") && S.link === "linked") return backToChat;
  if (S.view === "chat" && readMode.getState().open) return () => { closeReadMode(); focusAsk(); };
  if (!PANE && S.view === "chat" && (S.session !== null || S.botId !== null)) return newChat;
  return null;
}

/// Escape with nothing left to go back from: the bar hides, and the window
/// goes back a page or closes.
function escapeAtRoot() {
  if (!PANE) return void invoke("hide_bar");
  windowHooks?.escapeAtRoot();
}

/// Opens the main Thingy window from the quick bar, landing on the open chat if one is showing.
function openThingy() {
  if (S.link === "linked" && S.view === "chat" && S.session) {
    return toWindow({ chat: { session: S.session } });
  }

  return invoke("open_center").catch(() => {});
}

export function chatsKeys(e: KeyboardEvent, cmd: boolean) {
  const { list, mode } = S.chats, c = list[S.chats.sel];
  const key = e.key.toLowerCase();

  if (mode === "rename") {
    if (e.key === "Enter" && !e.isComposing) { e.preventDefault(); chatAction("rename-save"); }
    return;
  }

  if (mode === "delete" && e.key === "Enter") { e.preventDefault(); return chatAction("delete-yes"); }
  if (arrowKey(e, S.chats)) { S.chats.mode = "list"; return drawChats(); }
  if (e.key === "Tab" && c) { e.preventDefault(); return chatMode(mode === "actions" ? "list" : "actions"); }
  if (cmd && key === "p" && c) { e.preventDefault(); return chatAction("pin"); }
  if (cmd && key === "u" && c) { e.preventDefault(); return chatAction("unread"); }
  if (cmd && key === "e" && c) { e.preventDefault(); return chatAction("archive"); }
  if (cmd && key === "r" && c) { e.preventDefault(); return chatAction("rename"); }
  if (cmd && e.key === "Backspace" && c) { e.preventDefault(); return chatAction("delete"); }
  if (e.key === "Enter" && c && mode === "list") { e.preventDefault(); return openRow(c); }
}

/// Keys while the bar shows live mode.
export function liveKeys(e: KeyboardEvent, cmd: boolean) {
  if (cmd && e.key === "/") { e.preventDefault(); invoke("live_sheet", { open: null }).catch(() => {}); return true; }
  if (e.key === "Escape") { e.preventDefault(); invoke("cancel_live").catch(() => {}); return true; }
  if (cmd && e.key.toLowerCase() === "q") return false;
  // The approval card in the chat answers to its usual keys, and text read
  // in the chat can be copied.
  const key = e.key.toLowerCase();
  if (cmd && (e.key === "Enter" || key === "d") && (here()?.approval || waitingQuestion(S.session))) return false;
  if (cmd && ["a", "c", "v", "x", "z"].includes(key)) return false;
  if (cmd || e.ctrlKey) { e.preventDefault(); return true; }

  // Typing goes to the panel's field from anywhere in it.
  // What is typed in another field, such as a card's secret, stays there.
  if (e.key.length === 1 && !e.altKey && !LV.view?.title && !typingIn(target(e))) $<HTMLInputElement>("#liveAsk")?.focus();

  return false;
}

/// In the window, whether the pane is on screen and takes the keys.
let paneMounted = false;
export function mountPane(on: boolean) { paneMounted = on; if (!on) holdStep({ kind: "away" }); }

// ---------- Holding the command key in a chat ----------

const COMMAND_NAME = WINDOWS ? "Control" : "Meta";
let hold: HoldState = "idle";
let holdTimer: ReturnType<typeof setTimeout> | null = null;

/// Whether the strip of numbered chats can show: a chat on screen with chats to go to, and none
/// listed under a new chat's prompt already.
function canHold() {
  return (!PANE || paneMounted) && !$("#viewer") && !dialogOpen() && !barRecent().length && switchChats().length > 0;
}

function holdStep(input: HoldInput) {
  let next = nextHold(hold, input, COMMAND_NAME);
  if (next === "waiting" && hold === "idle" && !canHold()) next = "idle";
  if (next === hold) return;
  hold = next;
  if (holdTimer) { clearTimeout(holdTimer); holdTimer = null; }
  if (next === "waiting") holdTimer = setTimeout(() => holdStep({ kind: "elapsed" }), HOLD_MS);
  showSwitcher(next === "shown" && canHold());
}

// Capturing, so keys other handlers stop still end the hold.
document.addEventListener("keydown", e => holdStep({ kind: "down", key: e.key, command: commandKey(e) }), true);
document.addEventListener("keyup", e => holdStep({ kind: "up", key: e.key, command: commandKey(e) }), true);
document.addEventListener("pointerdown", e => holdStep({ kind: "pointer", command: commandKey(e) }), true);
document.addEventListener("pointermove", e => holdStep({ kind: "pointer", command: commandKey(e) }), true);
window.addEventListener("blur", () => holdStep({ kind: "away" }));
document.addEventListener("visibilitychange", () => { if (document.hidden) holdStep({ kind: "away" }); });
onShownChange(shown => { if (!shown) holdStep({ kind: "away" }); }, PANE);
// Ctrl+Tab in the window's chat goes to the next chat in the sidebar, Ctrl+Shift+Tab to the one
// before, as with a browser's tabs. Capturing, so it comes before the prompt's own keys and focus
// stays put. Tab and Shift+Tab move focus as always.
window.addEventListener("keydown", e => {
  const step = chatStepKey(e);
  if (!PANE || !paneMounted || !windowHooks || step === null) return;
  if (S.view !== "chat" || $("#viewer") || dialogOpen()) return;
  const next = nextChat(windowHooks.sidebarChats(), S.session, step);
  e.preventDefault();
  if (next) windowHooks.openChat(next);
}, true);

document.addEventListener("keydown", e => {
  const cmd = commandKey(e);
  if (PANE && !paneMounted) return;
  // A key meant for the sidebar (Enter on a row) is not the pane's.
  const t = target(e);
  if (PANE && !cmd && t !== document.body && !bar.contains(t)) return;
  // The window's palette and pages are the window's.
  if (PANE && cmd && windowTakes(e.key)) return;
  if (!e.isComposing && e.key === "Escape" && (discardNote() || stopDictation())) { e.preventDefault(); return; }
  if (!e.isComposing && e.key === "Escape" && closeChatFind()) { e.preventDefault(); return; }
  if (cmd && !e.altKey && !e.isComposing && e.key.toLowerCase() === "g" && stepChatFind(e.shiftKey ? -1 : 1)) { e.preventDefault(); return; }

  if (cmd && !e.altKey && !e.shiftKey && !e.isComposing && e.key.toLowerCase() === "f" && S.view === "chat" && !dialogOpen()) {
    const body = $<ChatBody>("#body");

    if (body) {
      e.preventDefault();
      openChatFind({
        body,
        prepare: () => { drawThrough(body, -1); },
      });
      return;
    }
  }
  if ($("#viewer")) return viewerKeys(e, cmd);
  if (LV.on && liveKeys(e, cmd)) return;
  if (cmd && e.key === "/") { e.preventDefault(); return toggleShortcuts(); }
  if (!PANE && cmd && !e.altKey && !e.shiftKey && !e.isComposing && e.key.toLowerCase() === "o") {
    e.preventDefault();
    return openThingy();
  }
  if (e.key === "Escape" && LV.on) { e.preventDefault(); return invoke("cancel_live").catch(() => {}); }
  if (e.key === "Escape" && !e.isComposing && !dialogOpen() && endTalk()) { e.preventDefault(); return; }
  if (e.key === "Escape" && !e.isComposing) { e.preventDefault(); if (!back()) escapeAtRoot(); return; }
  if (S.view === "link" || S.view === "revoked") return;
  const key = e.key.toLowerCase();
  // These views live in the window now; before linking the bar keeps them.
  const linked = S.link === "linked";
  // Without a subscription the assistant's pages are not there, so their keys do nothing.
  if (cmd && keyHidden(key, linked)) { e.preventDefault(); return; }
  if (cmd && e.key === ",") { e.preventDefault(); return linked ? toWindow("settings") : renderSettings(); }
  if (cmd && key === "q") { e.preventDefault(); return invoke("quit"); }
  if (cmd && !e.shiftKey && key === "m") { e.preventDefault(); return linked ? toWindow("memories") : renderMemories(); }
  if (cmd && key === "j") { e.preventDefault(); return linked ? toWindow("routines") : renderRoutines(); }
  if (cmd && key === "l") { e.preventDefault(); return linked ? toWindow("skills") : renderSkills(); }

  if (cmd && e.key === "Enter" && S.view === "rnew") { e.preventDefault(); return createRoutine(); }
  if (cmd && !e.shiftKey && key === "n" && S.view === "routines") { e.preventDefault(); return renderRoutineNew(); }
  if (cmd && !e.shiftKey && key === "n") {
    e.preventDefault();
    if (linked) void newChat(S.view === "chat" ? S.botId : null);
    return;
  }
  if (cmd && key === "e" && S.view === "routines" && R.list.length) { e.preventDefault(); return routineAction("edit"); }
  if (cmd && key === "g" && S.view === "routines") { e.preventDefault(); return renderGrants(); }
  if (cmd && key === "k") { e.preventDefault(); return S.view === "chats" ? null : renderChats(); }
  if (cmd && e.key === ".") { e.preventDefault(); return stop(); }

  if (S.view === "chat") {
    // A key held down since before a card came was not meant for it.
    if (cmd && e.repeat && (e.key === "Enter" || key === "d") && (here()?.approval || waitingQuestion(S.session))) return e.preventDefault();
    if (cmd && e.key === "Enter" && here()?.approval) { e.preventDefault(); return answer(decision(e), "shortcut"); }
    if (cmd && key === "d" && here()?.approval) { e.preventDefault(); return answer("deny"); }
    const asked = !here()?.approval && waitingQuestion(S.session);
    if (cmd && e.key === "Enter" && asked) { e.preventDefault(); return answerWork(S.session, asked, decision(e), "shortcut"); }
    if (cmd && key === "d" && asked) { e.preventDefault(); return answerWork(S.session, asked, "deny"); }
    if (cmd && e.key === "Enter" && queued.get(S.session)?.held && !here()) { e.preventDefault(); return sendQueued(S.session); }
    const typing = t instanceof HTMLTextAreaElement && t.id === "ask" && !!t.value.trim();
    if (cmd && e.key === "Enter" && here()?.run && queued.get(S.session)?.list.length && !typing) { e.preventDefault(); return sendAllNow(); }
    const pick = cmd && !e.isComposing && !dialogOpen() ? recentIndex(e) : null;
    const recent = pick === null ? undefined : switchChats()[pick];
    if (recent) { e.preventDefault(); return void openRecent(recent.id); }
    if (isLetter(e, "q") && !typingIn(t) && !dialogOpen() && quoteSelection()) { e.preventDefault(); return; }
    if (isLetter(e, "h") && !typingIn(t) && !dialogOpen() && highlightSelection()) { e.preventDefault(); return; }
    const ask = t instanceof HTMLTextAreaElement && t.id === "ask" ? t.value : null;
    // A waiting question takes its option numbers, and Enter sends the ones
    // ticked, while nothing is typed.
    const idle = (ask === "" || !typingIn(t)) && !cmd && !e.altKey && !e.ctrlKey && !e.shiftKey && !e.isComposing && !dialogOpen();
    if (idle && pressNumber(e.key)) { e.preventDefault(); return; }
    const returned = e.key === "Enter" && (RETURN_SENDS || cmd || ask === null);
    if (idle && returned && sendTicked()) { e.preventDefault(); return; }

    if (returned && !e.shiftKey && !e.isComposing && ask != null) { e.preventDefault(); return send(composeMessage(ask)); }
    if (e.key === "ArrowUp" && ask === "" && popQueued()) { e.preventDefault(); return; }
    if (!PANE && e.key === "ArrowUp" && ask === "") { e.preventDefault(); return renderChats(); }
    if (e.key === "Backspace" && !cmd && ask === "" && attachedCount()) { e.preventDefault(); return unattach(attachedCount() - 1); }
  }

  if (S.view === "chats") return chatsKeys(e, cmd);
  if (S.view === "memories") return memKeys(e, cmd);
  if (S.view === "routines") return routineKeys(e, cmd);
  if (S.view === "grants") return grantKeys(e, cmd);

  if (S.view === "skills") return skillKeys(e, cmd);

  if (S.view === "apps" && e.key === "Enter" && !e.isComposing && (t.id === "mname" || t.id === "murl" || t.id === "mtoken")) {
    e.preventDefault();
    const url = $$<HTMLInputElement>("#murl"), name = $$<HTMLInputElement>("#mname");
    if (t.id === "murl" && !name.value.trim()) return name.focus();
    return t.id === "mname" && !url.value.trim() ? url.focus() : addServer();
  }
});


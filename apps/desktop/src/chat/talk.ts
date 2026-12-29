// Talk in the open chat: the microphone stays on, a pause sends what was
// said, and the answers come in writing. The native side listens as it does
// for dictation, through as many transcriptions as Talk takes.
import { createStore } from "zustand";
import { S, here } from "../bar/core.ts";
import { waitingQuestion } from "../bar/work.ts";
import { Channel, invoke } from "../ui/tauri.ts";
import { body } from "./chat.ts";
import { chatAsk } from "./chat-shell.tsx";
import { cancelDictation } from "./dictation.ts";
import { parseEvent } from "./dictation-state.ts";
import { setAsk } from "./queue.ts";
import { stepReply } from "./reply-sections.tsx";
import { send } from "./runs.ts";
import { CARD_WAITS, MIC_SILENT, OFF, QUIET_TOO_LONG, SILENCE, hear, pageStep, saidText, settled, type Talk } from "./talk-state.ts";

export const talk = createStore<Talk>(() => OFF);

/// Quiet after the last settled word before it sends. The server waits for a
/// pause of its own before it settles them, so the user gets both.
const PAUSE_MS = 1000;
/// The microphone level that counts as somebody speaking, and how lately they did for the pause to
/// wait on: some providers write a sentence's words late, or as it goes.
const LOUD = 0.08, LATELY_MS = 700;
/// How long after its last words a message waits at most, so noise around the user does not hold it.
const WAIT_MS = 5000;
/// How long a microphone may give no sound at all before Talk says so.
const SILENT_MS = 6000;
/// How long nobody may speak before Talk turns the microphone off, as live mode does.
const QUIET_MS = 30 * 60_000;

/// Counts microphones opened, so a late event from an earlier one is dropped.
let current = 0;
let pause: ReturnType<typeof setTimeout> | undefined;
let silent: ReturnType<typeof setTimeout> | undefined;
let quiet: ReturnType<typeof setTimeout> | undefined;
/// When somebody last spoke, and when the last words came.
let loudAt = 0, wordsAt = 0;

export function talking(state: Talk): boolean {
  return state.phase !== "off";
}

export function startTalk() {
  if (talking(talk.getState())) return;
  cancelDictation();
  listen();
}

/// Ends Talk; what was said and not sent stays in the prompt. False when it was off.
export function endTalk(error: string | null = null): boolean {
  if (!talking(talk.getState())) return false;
  keepUnsent();
  letGo();
  talk.setState({ phase: "off", error }, true);
  return true;
}

/// Turns the microphone off, or on again, with Talk still on.
export function muteTalk() {
  const state = talk.getState();
  if (state.phase === "muted") return listen();
  if (state.phase === "off") return;
  keepUnsent();
  letGo();
  talk.setState({ phase: "muted", note: null }, true);
}

/// Says over the prompt why something from its Live button did not start.
export function failTalk(error: string) {
  if (!talking(talk.getState())) talk.setState({ phase: "off", error }, true);
}

/// Puts away why Talk ended.
export function clearTalkError() {
  const state = talk.getState();
  if (state.phase === "off" && state.error) talk.setState(OFF, true);
}

function listen() {
  const run = ++current;
  const channel = new Channel<unknown>();
  let sound = false;
  channel.onmessage = raw => {
    const event = parseEvent(raw);
    if (!event || run !== current) return;
    if (event.kind === "done" || event.kind === "failed") return void endTalk(event.kind === "failed" ? event.message : null);

    talk.setState(hear(talk.getState(), event), true);
    switch (event.kind) {
      case "listening":
        silent = setTimeout(() => note(MIC_SILENT), SILENT_MS);
        stayQuiet();
        return;
      case "level":
        if (event.level >= LOUD) loudAt = Date.now();
        if (sound || event.level <= 0) return;
        sound = true;
        clearTimeout(silent);
        return note(null);
      case "words":
      case "partial":
        stayQuiet();
        wordsAt = Date.now();
        clearTimeout(pause);
        if (settled(talk.getState())) pause = setTimeout(say, PAUSE_MS);
    }
  };
  talk.setState({ phase: "starting", note: null }, true);
  invoke("dictation_start", { onEvent: channel, talk: true }).catch((e: unknown) => {
    if (run === current) endTalk(typeof e === "string" ? e : "Talk did not start. Try again in a moment.");
  });
}

/// The user paused: what they said turns the page or goes as a message.
function say() {
  const state = talk.getState();
  if (state.phase !== "listening" || !settled(state)) return;
  const now = Date.now();
  if (now - loudAt < LATELY_MS && now - wordsAt < WAIT_MS) { pause = setTimeout(say, LATELY_MS); return; }

  // Talking is no answer to an approval, and a message would deny it. A question with options takes
  // spoken words as it takes typed ones.
  if (here()?.approval || waitingQuestion(S.session)) {
    keepUnsent();
    return talk.setState({ ...state, heard: SILENCE, note: CARD_WAITS }, true);
  }

  const said = saidText(state), step = pageStep(said), shown = body();
  talk.setState({ ...state, heard: SILENCE, note: null }, true);
  if (step === null || !shown || !stepReply(shown, step)) void send(said, true);
}

/// Adds what was said and not sent to the prompt.
function keepUnsent() {
  const said = saidText(talk.getState());
  if (said) setAsk([chatAsk.current?.value.trim() ?? "", said].filter(Boolean).join(" "));
}

function stayQuiet() {
  clearTimeout(quiet);
  quiet = setTimeout(() => endTalk(QUIET_TOO_LONG), QUIET_MS);
}

function note(text: string | null) {
  const state = talk.getState();
  if (state.phase === "listening") talk.setState({ ...state, note: text }, true);
}

/// Lets go of the microphone.
function letGo() {
  current++;
  for (const timer of [pause, silent, quiet]) clearTimeout(timer);
  invoke("dictation_cancel").catch(() => {});
}

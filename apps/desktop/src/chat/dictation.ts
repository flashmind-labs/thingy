// Dictation into the chat prompt: the mic button starts and stops it, and
// the words it hears go into the prompt as they come, for the user to edit
// and send.
import { createStore } from "zustand";
import { Channel, invoke } from "../ui/tauri.ts";
import { chatAsk } from "./chat-shell.tsx";
import { IDLE, active, parseEvent, promptText, started, step, stopping, type Dictation } from "./dictation-state.ts";

export const dictation = createStore<Dictation>(() => IDLE);

/// Counts dictations, so a late event from an earlier one is dropped.
let current = 0;

/// The mic button: starts dictating, or stops listening.
export function toggleDictation() {
  const state = dictation.getState();
  if (state.phase === "idle") start();
  else stopDictation();
}

/// Stops listening, keeping the words; `false` when nothing was listening.
export function stopDictation(): boolean {
  const state = dictation.getState();
  if (!active(state)) return false;
  if (state.phase !== "stopping") {
    dictation.setState(stopping(state), true);
    invoke("dictation_stop").catch(() => {});
  }
  return true;
}

/// Typing puts away the message of a dictation that failed.
export function clearDictationError() {
  const state = dictation.getState();
  if (state.phase === "idle" && state.error) dictation.setState(IDLE, true);
}

/// Ends a dictation now, as the prompt goes away.
export function cancelDictation() {
  if (!active(dictation.getState())) return;
  current++;
  dictation.setState(IDLE, true);
  invoke("dictation_cancel").catch(() => {});
}

function start() {
  const ask = chatAsk.current;
  if (!ask) return;
  const run = ++current;
  const channel = new Channel<unknown>();
  channel.onmessage = raw => {
    const event = parseEvent(raw);
    if (event && run === current) show(step(dictation.getState(), event));
  };
  dictation.setState(started(ask.value), true);
  invoke("dictation_start", { onEvent: channel }).catch((e: unknown) => {
    if (run === current) show({ phase: "idle", error: typeof e === "string" ? e : "Dictation did not start. Try again in a moment." });
  });
}

/// Moves to `next`, putting what it heard in the prompt. An ended dictation
/// leaves the prompt as it was, words and all.
function show(next: Dictation) {
  dictation.setState(next, true);
  if (next.phase === "idle") return;
  const ask = chatAsk.current;
  const text = promptText(next.heard);
  if (!ask || ask.value === text) return;
  ask.value = text;
  ask.setSelectionRange(text.length, text.length);
  // The prompt grows and keeps its draft as it does for typing.
  ask.dispatchEvent(new Event("input", { bubbles: true }));
}

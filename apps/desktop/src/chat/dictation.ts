// Dictation into the chat prompt: the mic button starts and stops it, and
// the words it hears go into the prompt as they come, for the user to edit
// and send. In the bar the mic button, and Option held, record a voice note
// instead: the same words, sent as soon as it ends.
import { createStore } from "zustand";
import { Channel, invoke, logError, type TauriChannel } from "../ui/tauri.ts";
import { chatAsk } from "./chat-shell.tsx";
import { composeMessage } from "./compose.ts";
import { micProblem, openPhoneMic, PAGE_RECORDS, type PhoneMic } from "./phone-mic.ts";
import { send } from "./runs.ts";
import { IDLE, HEARD_NOTHING, active, noteMessage, parseEvent, promptText, recordingNote, started, step, stopping, type Dictation, type NoteStep, type Purpose } from "./dictation-state.ts";

export const dictation = createStore<Dictation>(() => IDLE);

/// How long "Heard nothing" stays up.
const HEARD_NOTHING_MS = 2500;

/// Counts dictations, so a late event from an earlier one is dropped.
let current = 0;

/// The phone's microphone while this page records with it.
let phoneMic: PhoneMic | null = null;

/// The mic button: starts dictating or recording a voice note, or stops
/// listening.
export function toggleDictation(purpose: Purpose) {
  const state = dictation.getState();
  if (state.phase === "idle") start(purpose);
  else stopDictation();
}

/// What Option held in the bar asks of a voice note, from the `live` event.
export function noteKey(step: NoteStep) {
  switch (step) {
    case "start": if (dictation.getState().phase === "idle") start("note"); return;
    case "finish": if (recordingNote(dictation.getState())) stopDictation(); return;
    // A note already sent from the mic button keeps going: the click counts
    // as a key that went with Option.
    case "cancel": if (dictation.getState().phase !== "stopping") discardNote(); return;
  }
}

/// Stops listening, keeping the words; `false` when nothing was listening.
export function stopDictation(): boolean {
  const state = dictation.getState();
  if (!active(state)) return false;
  if (state.phase !== "stopping") {
    dictation.setState(stopping(state), true);
    void endSpeech();
  }
  return true;
}

/// Tells the native side the speech ended, after all of its sound.
async function endSpeech() {
  await phoneMic?.finish();
  invoke("dictation_stop").catch(() => {});
}

/// Throws away the voice note being recorded, putting the prompt back as it
/// was; `false` when none was.
export function discardNote(): boolean {
  const state = dictation.getState();
  if (!recordingNote(state)) return false;
  cancelDictation();
  setPrompt(state.heard.before);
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
  closePhoneMic();
  dictation.setState(IDLE, true);
  invoke("dictation_cancel").catch(() => {});
}

function start(purpose: Purpose) {
  const ask = chatAsk.current;
  if (!ask) return;
  const run = ++current;
  const channel = new Channel<unknown>();
  channel.onmessage = raw => {
    const event = parseEvent(raw);
    if (!event || run !== current) return;
    const before = dictation.getState();
    show(step(before, event));
    const message = noteMessage(before, event);
    // Sent as Return sends what is typed: into the reply, queued, or a new turn.
    if (message !== null) void send(composeMessage(message));
    else if (recordingNote(before) && event.kind === "done") forgetLater(HEARD_NOTHING);
  };
  dictation.setState(started(ask.value, purpose), true);
  const failed = (e: unknown) => {
    if (run === current) show({ phase: "idle", error: typeof e === "string" ? e : "Dictation did not start. Try again in a moment." });
  };
  if (PAGE_RECORDS) void startOnPhone(run, channel).catch(failed);
  else invoke("dictation_start", { onEvent: channel }).catch(failed);
}

/// Opens the phone's microphone, then the dictation it sends its sound to.
async function startOnPhone(run: number, onEvent: TauriChannel<unknown>) {
  const mic = await openPhoneMic(() => { stopDictation(); }).catch((e: unknown) => {
    logError(`the microphone did not open: ${e}`);
    throw micProblem(e);
  });

  if (run !== current) return mic.close();
  // Stopped while the phone asked for the microphone: nothing was heard.
  if (dictation.getState().phase !== "starting") {
    mic.close();
    dictation.setState(IDLE, true);
    return;
  }

  phoneMic = mic;
  const begun = invoke("dictation_start", { onEvent });
  mic.sendAfter(begun);
  await begun;
}

function closePhoneMic() {
  phoneMic?.close();
  phoneMic = null;
}

/// Moves to `next`, putting what it heard in the prompt. An ended dictation
/// leaves the prompt as it was, words and all.
function show(next: Dictation) {
  dictation.setState(next, true);
  if (next.phase === "idle") closePhoneMic();
  else setPrompt(promptText(next.heard));
}

function setPrompt(text: string) {
  const ask = chatAsk.current;
  if (!ask || ask.value === text) return;
  ask.value = text;
  ask.setSelectionRange(text.length, text.length);
  // The prompt grows and keeps its draft as it does for typing.
  ask.dispatchEvent(new Event("input", { bubbles: true }));
  // Code moving the caret does not scroll to it, as typing does.
  ask.scrollTop = ask.scrollHeight;
}

/// Puts away `message` after a moment, unless something replaced it.
function forgetLater(message: string) {
  setTimeout(() => {
    const state = dictation.getState();
    if (state.phase === "idle" && state.error === message) dictation.setState(IDLE, true);
  }, HEARD_NOTHING_MS);
}

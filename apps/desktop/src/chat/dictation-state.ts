// Dictation in the chat prompt: what the mic button shows and what the
// prompt holds while words come in. The native side streams the microphone
// to the assistant and sends back `DictationEvent`s. A voice note is a
// dictation that sends its words once it ends.

/// What the native side says about a dictation.
export type DictationEvent =
  | { kind: "listening" }
  | { kind: "level"; level: number }
  /** Settled words to add; the words that may still change go. */
  | { kind: "words"; text: string }
  /** The words after the settled ones that may still change. */
  | { kind: "partial"; text: string }
  | { kind: "done" }
  | { kind: "failed"; message: string };

/// The words of one dictation: the prompt as it was when it started, the
/// settled words since, and the words that may still change.
export interface Heard { before: string; words: string; partial: string }

/// What the words are for: the prompt, to edit and send, or a voice note,
/// sent as soon as it ends.
export type Purpose = "dictate" | "note";

export type Dictation =
  | { phase: "idle"; error: string | null }
  | { phase: "starting"; purpose: Purpose; heard: Heard }
  | { phase: "listening"; purpose: Purpose; heard: Heard; level: number }
  | { phase: "stopping"; purpose: Purpose; heard: Heard };

export const IDLE: Dictation = { phase: "idle", error: null };

/// What Option held in the bar asks of a voice note (`NoteKey` in Rust).
export type NoteStep = "start" | "finish" | "cancel";

/// What a voice note that heard no words says.
export const HEARD_NOTHING = "Heard nothing.";

/// The plain message for a server with no voice set up.
export const NOT_SET_UP = "Voice is not set up on your assistant yet.";

/// A dictation into a prompt that holds `before`.
export function started(before: string, purpose: Purpose): Dictation {
  return { phase: "starting", purpose, heard: { before, words: "", partial: "" } };
}

/// Whether a voice note is being recorded or its last words are coming.
export function recordingNote(state: Dictation): state is Exclude<Dictation, { phase: "idle" }> & { purpose: "note" } {
  return state.phase !== "idle" && state.purpose === "note";
}

/// Whether the mic is on or its last words are still coming.
export function active(state: Dictation): boolean {
  return state.phase !== "idle";
}

/// The user pressed stop: the last words still come.
export function stopping(state: Dictation): Dictation {
  switch (state.phase) {
    case "starting":
    case "listening":
      return { phase: "stopping", purpose: state.purpose, heard: state.heard };
    case "stopping":
    case "idle":
      return state;
  }
}

/// `state` after `event`.
export function step(state: Dictation, event: DictationEvent): Dictation {
  if (state.phase === "idle") return state;
  const heard = state.heard;

  switch (event.kind) {
    case "listening":
      return state.phase === "starting" ? { phase: "listening", purpose: state.purpose, heard, level: 0 } : state;
    case "level":
      return state.phase === "listening" ? { ...state, level: clamp(event.level) } : state;
    case "words":
      return { ...state, heard: { ...heard, words: heard.words + event.text, partial: "" } };
    case "partial":
      return { ...state, heard: { ...heard, partial: event.text } };
    case "done":
      return state.purpose === "note" && !said(heard) ? { phase: "idle", error: HEARD_NOTHING } : IDLE;
    case "failed":
      return { phase: "idle", error: event.message };
  }
}

/// What the prompt holds for `heard`: what was there, then the words, with a
/// space between when both have text.
export function promptText(heard: Heard): string {
  const { before } = heard;
  if (!said(heard)) return before;
  const gap = before && !/\s$/.test(before) ? " " : "";
  return before + gap + (heard.words + heard.partial).replace(/^\s+/, "");
}

/// What a voice note sends once `event` comes: the prompt with its words
/// when it ends having heard some, else nothing.
export function noteMessage(state: Dictation, event: DictationEvent): string | null {
  if (!recordingNote(state) || event.kind !== "done" || !said(state.heard)) return null;
  return promptText(state.heard);
}

function said({ words, partial }: Heard): boolean {
  return !!(words + partial).trim();
}

/// A native event, or `null` for anything else.
export function parseEvent(raw: unknown): DictationEvent | null {
  if (typeof raw !== "object" || raw === null || !("kind" in raw)) return null;
  const text = "text" in raw && typeof raw.text === "string" ? raw.text : null;

  switch (raw.kind) {
    case "listening": return { kind: "listening" };
    case "done": return { kind: "done" };
    case "level": return "level" in raw && typeof raw.level === "number" ? { kind: "level", level: raw.level } : null;
    case "words": return text === null ? null : { kind: "words", text };
    case "partial": return text === null ? null : { kind: "partial", text };
    case "failed": return "message" in raw && typeof raw.message === "string" ? { kind: "failed", message: raw.message } : null;
    default: return null;
  }
}

/// What the mic button is called, for its label and tooltip; `purpose` is
/// what a press starts.
export function micLabel(state: Dictation, purpose: Purpose): string {
  switch (state.phase) {
    case "idle": return purpose === "note" ? "Record a voice note" : "Dictate";
    case "starting": return "Starting the microphone";
    case "listening": return state.purpose === "note" ? "Send the voice note" : "Stop dictating";
    case "stopping": return state.purpose === "note" ? "Sending the voice note" : "Finishing the last words";
  }
}

/// How long a voice note has been recording, as the bar shows it: `0:07`.
export function noteClock(ms: number): string {
  const secs = Math.max(0, Math.floor(ms / 1000));
  return `${Math.floor(secs / 60)}:${String(secs % 60).padStart(2, "0")}`;
}

function clamp(level: number) {
  return Number.isFinite(level) ? Math.min(1, Math.max(0, level)) : 0;
}

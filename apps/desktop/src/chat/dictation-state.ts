// Dictation in the chat prompt: what the mic button shows and what the
// prompt holds while words come in. The native side streams the microphone
// to the assistant and sends back `DictationEvent`s.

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

export type Dictation =
  | { phase: "idle"; error: string | null }
  | { phase: "starting"; heard: Heard }
  | { phase: "listening"; heard: Heard; level: number }
  | { phase: "stopping"; heard: Heard };

export const IDLE: Dictation = { phase: "idle", error: null };

/// The plain message for a server with no voice set up.
export const NOT_SET_UP = "Voice is not set up on your assistant yet.";

/// A dictation into a prompt that holds `before`.
export function started(before: string): Dictation {
  return { phase: "starting", heard: { before, words: "", partial: "" } };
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
      return { phase: "stopping", heard: state.heard };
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
      return state.phase === "starting" ? { phase: "listening", heard, level: 0 } : state;
    case "level":
      return state.phase === "listening" ? { ...state, level: clamp(event.level) } : state;
    case "words":
      return { ...state, heard: { ...heard, words: heard.words + event.text, partial: "" } };
    case "partial":
      return { ...state, heard: { ...heard, partial: event.text } };
    case "done":
      return IDLE;
    case "failed":
      return { phase: "idle", error: event.message };
  }
}

/// What the prompt holds for `heard`: what was there, then the words, with a
/// space between when both have text.
export function promptText({ before, words, partial }: Heard): string {
  const said = words + partial;
  if (!said.trim()) return before;
  const gap = before && !/\s$/.test(before) ? " " : "";
  return before + gap + said.replace(/^\s+/, before ? "" : "");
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

/// What the mic button is called, for its label and tooltip.
export function micLabel(state: Dictation): string {
  switch (state.phase) {
    case "idle": return "Dictate";
    case "starting": return "Starting the microphone";
    case "listening": return "Stop dictating";
    case "stopping": return "Finishing the last words";
  }
}

function clamp(level: number) {
  return Number.isFinite(level) ? Math.min(1, Math.max(0, level)) : 0;
}

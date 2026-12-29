// Talk: the microphone stays on in a chat, and a pause sends what was said
// as the chat's next message. What it holds and what a phrase asks for; the
// microphone, the timers and the sending are in talk.ts.
import type { DictationEvent } from "./dictation-state.ts";

export type Talk =
  | { phase: "off"; error: string | null }
  | { phase: "starting"; note: string | null }
  | { phase: "listening"; heard: Said; level: number; note: string | null }
  | { phase: "muted"; note: string | null };

/// What was said since the last message: the settled words, and those after
/// them that may still change.
export interface Said { words: string; partial: string }

export const OFF: Talk = { phase: "off", error: null };
export const SILENCE: Said = { words: "", partial: "" };

/// Said while an approval waits: a message would deny it.
export const CARD_WAITS = "Not sent, as a card waits for your answer. Your words are in the prompt.";
export const MIC_SILENT = "Your microphone is silent. Check which one your Mac uses.";
export const QUIET_TOO_LONG = "Talk ended after half an hour of quiet.";

/// `talk` after `event` of its microphone.
export function hear(talk: Talk, event: DictationEvent): Talk {
  if (talk.phase === "off" || talk.phase === "muted") return talk;
  const now = talk.phase === "listening" ? talk : { phase: "listening", heard: SILENCE, level: 0, note: talk.note } as const;

  switch (event.kind) {
    case "listening": return now;
    case "level": return { ...now, level: Math.min(1, Math.max(0, event.level || 0)) };
    case "words": return { ...now, heard: { words: now.heard.words + event.text, partial: "" }, note: null };
    case "partial": return { ...now, heard: { ...now.heard, partial: event.text }, note: event.text.trim() ? null : now.note };
    case "done": return OFF;
    case "failed": return { phase: "off", error: event.message };
  }
}

/// All that was said since the last message, unsettled words included.
export function saidText(talk: Talk): string {
  return talk.phase === "listening" ? (talk.heard.words + talk.heard.partial).trim() : "";
}

/// Whether a pause may send: words were said and none may still change.
export function settled(talk: Talk): boolean {
  return talk.phase === "listening" && !!talk.heard.words.trim() && !talk.heard.partial.trim();
}

const NEXT = ["next", "next page", "siguiente", "página siguiente", "següent", "pàgina següent", "suivant", "page suivante", "weiter", "nächste seite", "avanti", "pagina successiva", "próxima", "próxima página"];
const BACK = ["back", "go back", "previous", "previous page", "atrás", "anterior", "página anterior", "enrere", "pàgina anterior", "précédent", "page précédente", "zurück", "vorherige seite", "indietro", "pagina precedente", "voltar"];

/// The way a phrase that is only "next page" or "previous page" turns the
/// reply, in the languages live mode has commands in; null for a message.
export function pageStep(said: string): 1 | -1 | null {
  const phrase = said.toLowerCase().replace(/[.,!?¡¿…]/g, "").trim();
  return NEXT.includes(phrase) ? 1 : BACK.includes(phrase) ? -1 : null;
}

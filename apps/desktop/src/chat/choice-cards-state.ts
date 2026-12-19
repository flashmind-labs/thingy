// Choice cards: the assistant asks a question with a few answers to click,
// and the turn waits. The user clicks one (or several, then sends), presses
// its number, or types an answer of their own.

/// One answer on a choice card (`ChoiceOption`); `description` is empty when
/// there is none.
export interface ChoiceOption {
  label: string;
  description: string;
}

/// A question the run waits on (`BarEvent::Choice`).
export interface ChoiceAsk {
  run_id: string;
  query_id: string;
  question: string;
  options: ChoiceOption[];
  multi_select: boolean;
}

/// A card and its answer, as an `ask_user` result keeps them (`AnsweredChoice`).
export interface AnsweredChoice {
  question: string;
  options: ChoiceOption[];
  multi_select: boolean;
  /// The labels picked; empty when the user typed an answer.
  picked: string[];
  /// What the user typed instead, `null` when they picked.
  typed: string | null;
}

/// What the user answered: options by their place on the card, or words.
export type ChoiceReply =
  | { kind: "picked"; options: readonly number[] }
  | { kind: "typed"; text: string };

/// Where a card is: asking, with the options ticked so far on a card that
/// takes several and the error of the last try; sending an answer; answered;
/// or no longer waited on.
export type ChoicePhase =
  | { kind: "asking"; selected: readonly number[]; error: string | null }
  | { kind: "sending"; reply: ChoiceReply }
  | { kind: "answered"; reply: ChoiceReply }
  | { kind: "gone" };

/// The arguments of `answer_choice`: `picked` is `null` for typed words.
export interface AnswerChoiceArgs {
  runId: string;
  queryId: string;
  picked: number[] | null;
  typed: string | null;
}

/// The most options a card shows, so number keys 1 to 6 reach them all.
export const MAX_OPTIONS = 6;

export const ASKING: ChoicePhase = { kind: "asking", selected: [], error: null };

export function answerArgs(ask: ChoiceAsk, reply: ChoiceReply): AnswerChoiceArgs {
  return reply.kind === "picked"
    ? { runId: ask.run_id, queryId: ask.query_id, picked: [...reply.options], typed: null }
    : { runId: ask.run_id, queryId: ask.query_id, picked: null, typed: reply.text };
}

/// The option number key `key` picks on `ask`, or `null` for any other key.
export function numberKey(key: string, ask: ChoiceAsk): number | null {
  if (!/^[1-6]$/.test(key)) return null;
  const index = Number(key) - 1;
  return index < ask.options.length ? index : null;
}

/// What pressing option `index` does: a card that takes one sends it; one
/// that takes several ticks or unticks it.
export function press(ask: ChoiceAsk, phase: ChoicePhase, index: number): { phase: ChoicePhase; send: ChoiceReply | null } {
  if (phase.kind !== "asking" || index < 0 || index >= ask.options.length) return { phase, send: null };
  if (!ask.multi_select) return { phase, send: { kind: "picked", options: [index] } };

  const selected = phase.selected.includes(index)
    ? phase.selected.filter(at => at !== index)
    : [...phase.selected, index].sort((a, b) => a - b);
  return { phase: { kind: "asking", selected, error: null }, send: null };
}

/// The ticked options of a card that takes several, to send; `null` while none is ticked.
export function ticked(phase: ChoicePhase): ChoiceReply | null {
  return phase.kind === "asking" && phase.selected.length ? { kind: "picked", options: phase.selected } : null;
}

/// Words the user typed, as an answer; `null` when there are none.
export function typed(text: string): ChoiceReply | null {
  const trimmed = text.trim();
  return trimmed ? { kind: "typed", text: trimmed } : null;
}

/// The card once `answer_choice` returned `waiting`.
export function answered(reply: ChoiceReply, waiting: boolean): ChoicePhase {
  return waiting ? { kind: "answered", reply } : { kind: "gone" };
}

/// The card once `answer_choice` failed with `error`: usable again.
export function failed(error: unknown): ChoicePhase {
  return { kind: "asking", selected: [], error: `It did not go through: ${String(error)}` };
}

/// `ask` answered `reply`, as the answered card shows it.
export function answeredChoice(ask: ChoiceAsk, reply: ChoiceReply): AnsweredChoice {
  const base = { question: ask.question, options: ask.options, multi_select: ask.multi_select };
  return reply.kind === "picked"
    ? { ...base, picked: reply.options.flatMap(at => ask.options[at]?.label ?? []), typed: null }
    : { ...base, picked: [], typed: reply.text };
}

/// What the user answered, in a line.
export function answerLine(choice: AnsweredChoice): string {
  return choice.typed !== null ? `You answered: ${choice.typed}` : `You picked: ${choice.picked.join(", ")}`;
}

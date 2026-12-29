// Choice cards in a chat's turns, and answering them by click, number key or
// typed words. Once the call's result comes, its answered card shows among
// the turn's steps in this card's place.
import { setView, turnsOf, viewOf, type Turn } from "./transcript.ts";
import { body } from "./chat.ts";
import { invoke } from "../ui/tauri.ts";
import { answerArgs, answered, ASKING, failed, numberKey, press, ticked, typed, type ChoiceAsk, type ChoicePhase, type ChoiceReply } from "./choice-cards-state.ts";

/// Shows `ask` in `turn`, in place of a card it showed before.
export function choiceCard(turn: Turn, ask: ChoiceAsk) {
  showPhase(turn, ask, ASKING);
}

/// Takes away `turn`'s card: its call returned, so its answered card shows
/// among the steps, or its run ended.
export function dropChoiceCard(turn: Turn) {
  if (viewOf(turn).choice) setView(turn, { choice: null });
}

/// Answers the open chat's waiting card with `text` the user sent, rather
/// than sending it into the reply. False when no card waits.
export function answerWithText(text: string): boolean {
  const waiting = waitingChoice(), reply = typed(text);
  if (!waiting || !reply) return false;
  void answer(waiting.turn, waiting.ask, reply);
  return true;
}

/// Presses option `key` ("1" to "6") of the open chat's waiting card. False
/// when no card waits or it has no such option.
export function pressNumber(key: string): boolean {
  const waiting = waitingChoice();
  const index = waiting ? numberKey(key, waiting.ask) : null;
  if (!waiting || index === null) return false;
  pressOption(waiting.turn, waiting.ask, waiting.phase, index);
  return true;
}

/// Sends the options ticked on the open chat's waiting card. False when none are.
export function sendTicked(): boolean {
  const waiting = waitingChoice();
  const reply = waiting ? ticked(waiting.phase) : null;
  if (!waiting || !reply) return false;
  void answer(waiting.turn, waiting.ask, reply);
  return true;
}

/// The open chat's latest card that still asks.
function waitingChoice(): { turn: Turn; ask: ChoiceAsk; phase: ChoicePhase } | null {
  const owner = body();
  if (!owner) return null;
  const turns = turnsOf(owner);
  for (let i = turns.length - 1; i >= 0; i--) {
    const shown = viewOf(turns[i]).choice;
    if (shown?.phase.kind === "asking") return { turn: turns[i], ask: shown.ask, phase: shown.phase };
  }
  return null;
}

function pressOption(turn: Turn, ask: ChoiceAsk, phase: ChoicePhase, index: number) {
  const pressed = press(ask, phase, index);
  if (pressed.send) void answer(turn, ask, pressed.send);
  else showPhase(turn, ask, pressed.phase);
}

async function answer(turn: Turn, ask: ChoiceAsk, reply: ChoiceReply) {
  showPhase(turn, ask, { kind: "sending", reply });
  let phase: ChoicePhase;

  try {
    phase = answered(reply, await invoke<boolean>("answer_choice", { ...answerArgs(ask, reply) }));
  } catch (err) {
    phase = failed(err);
  }

  // The call's result, or a newer card, took this one's place meanwhile.
  if (viewOf(turn).choice?.ask.query_id !== ask.query_id) return;
  showPhase(turn, ask, phase);
}

function showPhase(turn: Turn, ask: ChoiceAsk, phase: ChoicePhase) {
  setView(turn, {
    choice: {
      ask,
      phase,
      press: index => {
        const shown = viewOf(turn).choice;
        if (shown?.ask.query_id === ask.query_id) pressOption(turn, ask, shown.phase, index);
      },
      answer: reply => void answer(turn, ask, reply),
    },
  });
}

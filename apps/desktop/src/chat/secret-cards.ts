// Secret cards in a chat's turns, and answering them. The secret goes from
// the card's field straight to `answer_secret` and is kept nowhere.
import { setView, viewOf, type Turn } from "./transcript.ts";
import { invoke } from "../ui/tauri.ts";
import { answerArgs, answered, failed, type SecretAnswer, type SecretAsk, type SecretPhase } from "./secret-cards-state.ts";

/// Shows `ask` in `turn`, in place of a card it showed before.
export function secretCard(turn: Turn, ask: SecretAsk) {
  showPhase(turn, ask, { kind: "asking", error: null });
}

/// Takes away `turn`'s card if it still asks, as its run ended.
export function dropSecretCard(turn: Turn) {
  const shown = viewOf(turn).secret;
  if (shown && shown.phase.kind === "asking") setView(turn, { secret: null });
}

async function answer(turn: Turn, ask: SecretAsk, given: SecretAnswer) {
  showPhase(turn, ask, { kind: "sending" });
  let phase: SecretPhase;

  try {
    phase = answered(given, await invoke<boolean>("answer_secret", { ...answerArgs(ask, given) }));
  } catch (err) {
    phase = failed(err);
  }

  // A newer card took this one's place meanwhile.
  if (viewOf(turn).secret?.ask.query_id !== ask.query_id) return;
  showPhase(turn, ask, phase);
}

function showPhase(turn: Turn, ask: SecretAsk, phase: SecretPhase) {
  setView(turn, { secret: { ask, phase, answer: given => void answer(turn, ask, given) } });
}

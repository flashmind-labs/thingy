import { noHoldups, type Holdups, type TurnStep } from "./turn-steps-state.ts";
import type { Turn } from "./transcript.ts";

// Runtime state follows the conversation turn rather than the mounted view.
export interface TurnState {
  messageAt: number | null;
  question: string | null;
  /// What the turn did, in order.
  steps: TurnStep[];
  /// Whether its boxes start folded: a turn cut short starts with them open.
  folded: boolean;
  /// The boxes the reader opened or folded since, by key, which keep that as the turn goes on.
  toggled: Set<string>;
  done: boolean;
  user: boolean | null;
  failed: boolean;
  stopped: boolean;
  started: ((runId: string | null) => void) | null;
  agent: string | null;
  status: string | null;
  begun: number | null;
  ended: number | null;
  /// What holds the running turn up besides the model.
  holdups: Holdups;
}

const states = new WeakMap<Turn, TurnState>();
export function turnState(turn: Turn): TurnState {
  let current = states.get(turn);
  if (!current) {
    current = { messageAt: null, question: null, steps: [], folded: true, toggled: new Set(), done: false, user: null, failed: false, stopped: false, started: null, agent: null, status: null, begun: null, ended: null, holdups: noHoldups() };
    states.set(turn, current);
  }
  return current;
}

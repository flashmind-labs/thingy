import { noHoldups, type Holdups, type TurnStep } from "./turn-steps-state.ts";
import type { Turn } from "./transcript.ts";
import type { VideoSeen } from "./video-state.ts";

// Runtime state follows the conversation turn rather than the mounted view.
export interface TurnState {
  messageAt: number | null;
  question: string | null;
  /// What the turn did, in order.
  steps: TurnStep[];
  /// Whether it ended before its reply did: its last call then stays in view.
  cutShort: boolean;
  /// The boxes the reader opened, by key, which stay open as the turn goes on.
  openBoxes: Set<string>;
  /// How the approvals of the turn were answered, by the call each was for.
  approvals: Map<string, string>;
  /// What was seen of the turn's video calls, by call.
  videos: Map<string, VideoSeen>;
  /// A prompt sent from here that the server has not taken yet.
  unsent: boolean;
  done: boolean;
  user: boolean | null;
  failed: boolean;
  stopped: boolean;
  started: ((runId: string | null) => void) | null;
  agent: string | null;
  status: string | null;
  begun: number | null;
  ended: number | null;
  /// Its run said that its reply can repeat a chat another person shared. History does not
  /// take that back.
  readShared: boolean;
  /// What holds the running turn up besides the model.
  holdups: Holdups;
}

const states = new WeakMap<Turn, TurnState>();
export function turnState(turn: Turn): TurnState {
  let current = states.get(turn);
  if (!current) {
    current = { messageAt: null, question: null, steps: [], cutShort: false, openBoxes: new Set(), approvals: new Map(), videos: new Map(), unsent: false, done: false, user: null, failed: false, stopped: false, started: null, agent: null, status: null, begun: null, ended: null, readShared: false, holdups: noHoldups() };
    states.set(turn, current);
  }
  return current;
}

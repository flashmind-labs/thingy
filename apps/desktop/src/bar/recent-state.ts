// The bar's recent chats: the rows under a new chat's prompt that ⌘1 to ⌘9 open.
import type { ChatRow } from "./core.ts";

/// How many recent chats the bar lists, one per digit key.
export const RECENT_LIMIT = 9;

/// The latest chats first, by when they last changed. Pins do not count here,
/// and live mode's chats are chats like the others.
export function recentChats(rows: readonly ChatRow[], limit = RECENT_LIMIT): ChatRow[] {
  return rows
    .filter(row => row.kind === "chat")
    .sort((a, b) => b.updated_at - a.updated_at)
    .slice(0, limit);
}

type DigitKey = Pick<KeyboardEvent, "key" | "altKey" | "shiftKey">;

/// The row ⌘1 to ⌘9 picks, counted from 0, or null for any other key. The
/// caller checks the command key.
export function recentIndex(e: DigitKey): number | null {
  if (e.altKey || e.shiftKey || !/^[1-9]$/.test(e.key)) return null;
  return Number(e.key) - 1;
}

/// Holding the command key in a chat: nothing yet, a short wait so ⌘C and the
/// like do not flash the strip, then the strip of numbered chats.
export type HoldState = "idle" | "waiting" | "shown";

/// What the hold hears. `command` says whether the command key is still down,
/// so a release missed while the window was away cannot leave the strip up.
export type HoldInput =
  | { kind: "down"; key: string; command: boolean }
  | { kind: "up"; key: string; command: boolean }
  | { kind: "pointer"; command: boolean }
  | { kind: "elapsed" }
  | { kind: "away" };

/// How long the command key is held alone before the strip shows, in milliseconds.
export const HOLD_MS = 250;

/// The next hold state. `commandName` is the key's name: "Meta", or "Control" on Windows.
export function nextHold(state: HoldState, input: HoldInput, commandName: string): HoldState {
  switch (input.kind) {
    case "down":
      if (input.key !== commandName) return "idle";
      return state === "idle" ? "waiting" : state;
    case "up":
      return input.key === commandName || !input.command ? "idle" : state;
    case "pointer":
      return input.command ? state : "idle";
    case "elapsed":
      return state === "waiting" ? "shown" : state;
    case "away":
      return "idle";
  }
}

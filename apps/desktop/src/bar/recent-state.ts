// The bar's recent chats: the rows under a new chat's prompt that ⌘1 to ⌘9 open.
import type { ChatRow } from "./core.ts";

/// How many recent chats the bar lists, one per digit key.
export const RECENT_LIMIT = 9;

/// The latest chats first, by when they last changed. Pins do not count here,
/// and live mode's chats are chats like the others.
export function recentChats(rows: readonly ChatRow[], limit = RECENT_LIMIT): ChatRow[] {
  return rows
    .filter(row => !row.archived)
    .sort((a, b) => b.updated_at - a.updated_at)
    .slice(0, limit);
}

/// Pinned first in their fixed order, then unpinned chats newest first.
export function byRecent(a: ChatRow, b: ChatRow): number {
  if (a.pinned !== b.pinned) return Number(b.pinned) - Number(a.pinned);

  if (a.pinned) {
    if (a.pin_order !== b.pin_order) {
      if (a.pin_order === null) return 1;
      if (b.pin_order === null) return -1;
      return a.pin_order - b.pin_order;
    }

    return 0;
  }

  return b.updated_at - a.updated_at;
}

/// `rows` with chat `id` pinned or not, in the order they then show: archived chats last.
export function withPin(rows: readonly ChatRow[], id: string, pinned: boolean): ChatRow[] {
  const orderedPinnedIds = rows
    .filter(row => row.pinned && row.id !== id)
    .map(row => row.id);

  if (pinned) {
    const alreadyAt = rows.findIndex(row => row.id === id && row.pinned);

    if (alreadyAt >= 0) {
      const keptIds = rows.filter(row => row.pinned).map(row => row.id);
      orderedPinnedIds.splice(0, orderedPinnedIds.length, ...keptIds);
    } else {
      orderedPinnedIds.push(id);
    }
  }

  const order = new Map<string, number>(orderedPinnedIds.map((pinnedId, index) => [pinnedId, index + 1]));

  return rows
    .map(row => {
      if (row.id === id) {
        return { ...row, pinned, pin_order: pinned ? (order.get(id) ?? 1) : null };
      }

      if (row.pinned) {
        return { ...row, pin_order: order.get(row.id) ?? row.pin_order };
      }

      return row;
    })
    .sort((a, b) => (Number(a.archived) - Number(b.archived)) || byRecent(a, b));
}

/// `rows` with its pinned chats reordered so `ids` come first in that order,
/// followed by any other pinned chats in their current order.
export function withPinnedOrder(rows: readonly ChatRow[], ids: readonly string[]): ChatRow[] {
  const pinnedIds = rows.filter(row => row.pinned).map(row => row.id);
  const pinnedSet = new Set(pinnedIds);
  const order = new Map<string, number>();

  for (const id of ids) {
    if (pinnedSet.has(id) && !order.has(id)) {
      order.set(id, order.size + 1);
    }
  }

  for (const id of pinnedIds) {
    if (!order.has(id)) {
      order.set(id, order.size + 1);
    }
  }

  return rows
    .map(row => row.pinned ? { ...row, pin_order: order.get(row.id) ?? null } : row)
    .sort((a, b) => (Number(a.archived) - Number(b.archived)) || byRecent(a, b));
}

type DigitKey = Pick<KeyboardEvent, "key" | "altKey" | "shiftKey">;

/// The row ⌘1 to ⌘9 picks, counted from 0, or null for any other key. The
/// caller checks the command key.
export function recentIndex(e: DigitKey): number | null {
  if (e.altKey || e.shiftKey || !/^[1-9]$/.test(e.key)) return null;
  return Number(e.key) - 1;
}

type NextChatKey = Pick<KeyboardEvent, "key" | "shiftKey" | "altKey" | "ctrlKey" | "metaKey" | "isComposing">;

/// The step Ctrl+Tab (next chat, 1) or Ctrl+Shift+Tab (previous chat, -1) takes, as in a
/// browser's tabs; null for any other key, or while an IME composes.
export function chatStepKey(e: NextChatKey): 1 | -1 | null {
  if (e.key !== "Tab" || !e.ctrlKey || e.altKey || e.metaKey || e.isComposing) return null;
  return e.shiftKey ? -1 : 1;
}

/// The chat `step` places from `current` in the sidebar's order (pinned first), wrapping at
/// either end. A chat not listed, or none, goes to the first (or, going back, the last). Null
/// when there is nowhere else to go.
export function nextChat(order: readonly string[], current: string | null, step: 1 | -1 = 1): string | null {
  if (order.length === 0) return null;
  const at = current === null ? -1 : order.indexOf(current);
  const from = at === -1 ? (step === 1 ? -1 : 0) : at;
  const next = order[(from + step + order.length) % order.length] ?? null;
  return next === current ? null : next;
}

/// Holding the command key in a chat: nothing yet, a wait so ⌘C and the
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
export const HOLD_MS = 3000;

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

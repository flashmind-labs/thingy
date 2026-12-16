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

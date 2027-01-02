import type { ChatItem } from "./state.ts";
import { dayDiff } from "../ui/format.ts";

/// Which chats the sidebar's chat group lists.
export type ChatListView = "open" | "archived";

export function listedChats(chats: ChatItem[], view: ChatListView): ChatItem[] {
  switch (view) {
    // Pinned chats come first, a bot's too; its other chats nest under Bots.
    case "open": {
      const open = chats.filter(c => !c.archived);
      return [...open.filter(c => c.pinned), ...open.filter(c => !c.pinned && !c.bot_id)];
    }
    // Pins do not apply to archived chats, so they list by date alone.
    case "archived": return chats.filter(c => c.archived).sort((a, b) => b.updated_at - a.updated_at);
  }
}

export type ChatSection = "Pinned" | "Today" | "Yesterday" | "Previous 7 days" | "Older";

/// The heading a chat sits under: by its pin, else by the calendar day it was last active.
export function chatSection(chat: ChatItem, now = Date.now()): ChatSection {
  if (chat.pinned && !chat.archived) return "Pinned";

  const days = dayDiff(new Date(chat.updated_at), new Date(now));
  if (days <= 0) return "Today";
  if (days === 1) return "Yesterday";
  return days <= 7 ? "Previous 7 days" : "Older";
}

/// The view after a restore: back to the open chats when none are left archived.
export function leftArchived(chats: ChatItem[], view: ChatListView): ChatListView {
  return chats.some(c => c.archived) ? view : "open";
}

export type DropSide = "before" | "after";

export interface PinDropTarget {
  id: string;
  side: DropSide;
}

/// Which half of a target row at `[top, top + height)` a pointer at `clientY`
/// drops onto. At the exact midpoint, moving down lands after and moving up
/// lands before.
export function dropSide(
  fromIndex: number,
  targetIndex: number,
  clientY: number,
  top: number,
  height: number,
): DropSide {
  const offset = clientY - (top + height / 2);
  if (Math.abs(offset) <= 1) return fromIndex < targetIndex ? "after" : "before";
  return offset < 0 ? "before" : "after";
}

/// The pinned chat ids after dropping `draggedId` before or after `target.id`,
/// or `null` when that leaves the order unchanged.
export function movePinnedChat(
  pinnedIds: readonly string[],
  draggedId: string,
  target: PinDropTarget,
): string[] | null {
  const from = pinnedIds.indexOf(draggedId);
  if (from < 0 || !pinnedIds.includes(target.id) || draggedId === target.id) return null;

  const rest = pinnedIds.filter(id => id !== draggedId);
  const at = rest.indexOf(target.id);
  if (at < 0) return null;

  rest.splice(target.side === "after" ? at + 1 : at, 0, draggedId);
  return rest.every((id, index) => id === pinnedIds[index]) ? null : rest;
}

/// The pinned chat ids after stepping `id` by `-1` (up) or `1` (down), or
/// `null` at either end.
export function stepPinnedChat(
  pinnedIds: readonly string[],
  id: string,
  step: -1 | 1,
): string[] | null {
  const from = pinnedIds.indexOf(id);
  const to = from + step;
  if (from < 0 || to < 0 || to >= pinnedIds.length) return null;

  const next = [...pinnedIds];
  next.splice(from, 1);
  next.splice(to, 0, id);
  return next;
}

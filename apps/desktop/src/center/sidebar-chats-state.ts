import type { ChatItem } from "./state.ts";

/// Which chats the sidebar's chat group lists.
export type ChatListView = "open" | "archived";

/// The chats under Pinned.
export function pinnedChats(chats: ChatItem[]): ChatItem[] {
  return chats.filter(c => c.pinned && !c.archived);
}

export function listedChats(chats: ChatItem[], view: ChatListView): ChatItem[] {
  switch (view) {
    // Pinned chats show under Pinned; bot chats nest under Bots.
    case "open": return chats.filter(c => !c.pinned && !c.archived && !c.bot_id);
    case "archived": return chats.filter(c => c.archived);
  }
}

/// The view after a restore: back to the open chats when none are left archived.
export function leftArchived(chats: ChatItem[], view: ChatListView): ChatListView {
  return chats.some(c => c.archived) ? view : "open";
}

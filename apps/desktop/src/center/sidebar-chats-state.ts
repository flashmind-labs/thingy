import type { ChatItem } from "./state.ts";

/// Which chats the sidebar's chat group lists.
export type ChatListView = "open" | "archived";

export function listedChats(chats: ChatItem[], view: ChatListView): ChatItem[] {
  switch (view) {
    // Pinned chats come first, a bot's too; its other chats nest under Bots.
    case "open": {
      const open = chats.filter(c => !c.archived);
      return [...open.filter(c => c.pinned), ...open.filter(c => !c.pinned && !c.bot_id)];
    }
    case "archived": return chats.filter(c => c.archived);
  }
}

/// The view after a restore: back to the open chats when none are left archived.
export function leftArchived(chats: ChatItem[], view: ChatListView): ChatListView {
  return chats.some(c => c.archived) ? view : "open";
}

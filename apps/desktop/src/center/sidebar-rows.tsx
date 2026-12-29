import { Icon } from "../ui/icons.tsx";
import type { ChatItem } from "./state.ts";
import { Spinner } from "../ui/kit.tsx";
import { formatSidebarAge } from "./sidebar-scroll-state.ts";
import { BotAvatar } from "../lists/bots-view.tsx";
import { normalizeBotColor, type Bot } from "../lists/bots-state.ts";

function Pin({ id, pinned, toggle }: { id: string; pinned: boolean; toggle(): void }) {
  return <button type="button" className="pa" data-id={id} aria-label={pinned ? "Unpin" : "Pin to top"} onClick={event => { event.stopPropagation(); toggle(); }}><Icon name="pin" /></button>;
}

function Archive({ archived, archive }: { archived: boolean; archive(): void }) {
  const label = archived ? "Restore" : "Archive";
  return <button type="button" className="arc" aria-label={label} title={label} onClick={event => { event.stopPropagation(); archive(); }}><Icon name="archive" size={13} /></button>;
}

/// One chat. A pinned one shows a pin for its icon and, when it has one, its `bot`.
export function SidebarChatRow({
  chat,
  bot = null,
  current,
  answering,
  nested = false,
  now,
  open,
  pin,
  archive,
  menu,
}: {
  chat: ChatItem;
  bot?: Bot | null;
  current: boolean;
  answering: boolean;
  nested?: boolean;
  now?: number;
  open(): void;
  pin(): void;
  archive(): void;
  menu(event: MouseEvent): void;
}) {
  const age = formatSidebarAge(chat.updated_at, now);
  // The open chat is being read.
  const unread = chat.unread && !current;
  // An archived chat keeps its pin for when it is restored.
  const pinned = chat.pinned && !chat.archived;
  return (
    <div
      className={`cc-si cc-chat${nested ? " cc-bot-chat" : ""}${unread ? " unread" : ""}${pinned ? " pinned" : ""}`}
      onClick={open}
      onContextMenu={event => menu(event.nativeEvent)}
    >
      <button type="button" className="open" aria-label={unread ? `${chat.title}, unread` : chat.title} aria-current={current ? "true" : undefined}>
        <span className="sidebar-icon" style={{ display: "contents" }}><Icon name={pinned ? "pin" : "chat"} /></span>
        <span className="cc-initial" aria-hidden="true">{[...chat.title.trim()][0]?.toUpperCase()}</span>
        <span className="tt">{chat.title}</span>
        {bot && <span className="cc-chat-bot" title={bot.name}><BotAvatar color={bot.avatar_color} size={16} /></span>}
        {!answering && age && <span className="n cc-age">{age}</span>}
      </button>
      <Archive archived={chat.archived} archive={archive} />
      {answering ? <Spinner dot className="cc-run" label="Answering" title="Answering" /> : !chat.archived && <Pin id={chat.id} pinned={chat.pinned} toggle={pin} />}
    </div>
  );
}

export function SidebarBotGroup({
  bot,
  chats,
  expanded,
  currentBot,
  currentSession,
  running,
  now,
  onToggleExpand,
  onOpenBot,
  onNewChat,
  onMenu,
  onOpenChat,
  onPinChat,
  onArchiveChat,
  onChatMenu,
}: {
  bot: Bot;
  chats: ChatItem[];
  expanded: boolean;
  currentBot: boolean;
  currentSession: string | null;
  running: Set<string>;
  now?: number;
  onToggleExpand(): void;
  onOpenBot(): void;
  onNewChat(): void;
  onMenu(event: MouseEvent): void;
  onOpenChat(chat: ChatItem): void;
  onPinChat(chat: ChatItem): void;
  onArchiveChat(chat: ChatItem): void;
  onChatMenu(event: MouseEvent, chat: ChatItem): void;
}) {
  return (
    <div className="cc-bot-block" data-bot-color={normalizeBotColor(bot.avatar_color)}>
      <div
        className={`cc-si cc-bot-row${bot.enabled ? "" : " off"}`}
        aria-current={currentBot ? "true" : undefined}
        onContextMenu={event => onMenu(event.nativeEvent)}
      >
        <button
          type="button"
          className={`cc-bot-twist${expanded ? " open" : ""}`}
          aria-label={expanded ? `Collapse ${bot.name} chats` : `Expand ${bot.name} chats`}
          aria-expanded={expanded}
          onClick={event => { event.stopPropagation(); onToggleExpand(); }}
        >
          <svg width="10" height="10" viewBox="0 0 10 10" fill="currentColor" aria-hidden="true">
            <path d="M3 2l4 3-4 3z" />
          </svg>
        </button>
        <button type="button" className="cc-bot-open" data-tip={bot.description || undefined} onClick={onOpenBot}>
          <BotAvatar color={bot.avatar_color} size={20} />
          <span className="tt">{bot.name}</span>
          {chats.length > 0 && <span className="n">{chats.length}</span>}
        </button>
        <button
          type="button"
          className="cc-bot-add"
          aria-label={`New chat with ${bot.name}`}
          title={`New chat with ${bot.name}`}
          onClick={event => { event.stopPropagation(); onNewChat(); }}
        >
          <Icon name="add" size={12} />
        </button>
      </div>
      {expanded && chats.length > 0 && (
        <div className="cc-bot-chats">
          {chats.map(chat => (
            <SidebarChatRow
              key={chat.id}
              chat={chat}
              current={currentSession === chat.id}
              answering={running.has(chat.id)}
              nested
              now={now}
              open={() => onOpenChat(chat)}
              pin={() => onPinChat(chat)}
              archive={() => onArchiveChat(chat)}
              menu={event => onChatMenu(event, chat)}
            />
          ))}
        </div>
      )}
    </div>
  );
}

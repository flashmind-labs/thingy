import { Icon } from "../ui/icons.tsx";
import type { ChatItem } from "./state.ts";
import { Spinner } from "../ui/kit.tsx";

function Pin({ id, pinned, toggle }: { id: string; pinned: boolean; toggle(): void }) {
  return <button type="button" className="pa" data-id={id} aria-label={pinned ? "Unpin" : "Pin to top"} onClick={event => { event.stopPropagation(); toggle(); }}><Icon name="pin" /></button>;
}
export function SidebarChatRow({ chat, current, answering, open, pin, menu }: { chat: ChatItem; current: boolean; answering: boolean; open(): void; pin(): void; menu(event: MouseEvent): void }) {
  return <div className="cc-si cc-chat" onClick={open} onContextMenu={event => menu(event.nativeEvent)}><button type="button" className="open" title={chat.title} aria-label={chat.title} aria-current={current ? "true" : undefined}><span className="sidebar-icon" style={{ display: "contents" }}>{chat.kind === "group" ? <Icon name="group" /> : <Icon name="chat" />}</span><span className="tt">{chat.title}</span></button>{answering ? <Spinner dot className="cc-run" label="Answering" title="Answering" /> : <Pin id={chat.id} pinned={chat.pinned} toggle={pin} />}</div>;
}

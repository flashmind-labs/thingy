import { useLayoutEffect, useRef, type KeyboardEvent } from "react";
import { SharesInBell } from "../share/requests-view.tsx";
import { waitingShares, type IncomingShare, type ShareRequest } from "../share/share-state.ts";
import { formatAgo } from "../ui/format.ts";
import { IC } from "../ui/icons.tsx";
import { badge, bellLabel, subLine, unreadCount, type Item } from "./notices-state.ts";

interface Props {
  items: Item[]; open: boolean; shown: Item | null;
  requests: readonly ShareRequest[]; incoming: readonly IncomingShare[]; openShare(id: string): void;
  toggle(): void; back(): void; dismiss(ids: string[]): void; openItem(item: Item): void; reply(item: Item, text: string): void;
}
const BELL = '<svg width="15" height="15" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M6 16V11a6 6 0 0 1 12 0v5l2 2H4zM10 21h4"/></svg>';
export function NoticesView(p: Props) {
  const waiting = waitingShares(p.requests, p.incoming), count = badge(p.items, waiting), shown = p.shown;
  return <><button type="button" className="nt-bell" title="Notifications (⌘B)" aria-label={bellLabel(p.items, waiting)} aria-expanded={p.open} onClick={p.toggle}><span style={{ display: "contents" }} dangerouslySetInnerHTML={{ __html: BELL }} />{count && <span className="nt-n">{count}</span>}</button>{p.open && (shown ? <Opened key={shown.id} item={shown} p={p} /> : <List p={p} />)}</>;
}
function List({ p }: { p: Props }) {
  const unread = unreadCount(p.items), list = useRef<HTMLDivElement>(null);
  // ↑ and ↓ move between the rows, round the ends.
  const move = (e: KeyboardEvent<HTMLDivElement>) => {
    if (e.defaultPrevented || e.metaKey || e.ctrlKey || e.altKey || (e.key !== "ArrowDown" && e.key !== "ArrowUp")) return;
    const rows = [...list.current?.children ?? []].filter(row => row instanceof HTMLElement && row.classList.contains("nt-row"));
    if (!rows.length || !(e.target instanceof Element) || e.target.matches("input")) return;
    e.preventDefault();
    e.stopPropagation();
    const at = e.target.closest(".nt-row"), index = at ? rows.indexOf(at) : -1;
    const next = index < 0 ? (e.key === "ArrowDown" ? 0 : rows.length - 1) : (index + (e.key === "ArrowDown" ? 1 : -1) + rows.length) % rows.length;
    const row = rows[next];
    if (row instanceof HTMLElement) row.focus();
  };
  return <div className="nt-pop" tabIndex={-1} onKeyDown={move}><div className="nt-h"><b>Notifications</b>{!!unread && <span>{unread} unread</span>}{!!p.items.length && <button type="button" className="dbtn small quiet" onClick={() => p.dismiss(p.items.map(i => i.id))}>Clear</button>}</div><div className="nt-list" ref={list}><SharesInBell requests={p.requests} incoming={p.incoming} open={p.openShare} />{p.items.length || p.requests.length || p.incoming.length ? p.items.map(i => <Row key={i.id} item={i} p={p} />) : <div className="nt-empty">No notifications</div>}</div></div>;
}
function Row({ item: i, p }: { item: Item; p: Props }) {
  return <div className={`nt-row${i.read ? "" : " unread"}`} tabIndex={0} data-id={i.id} role="button" onClick={() => p.openItem(i)} onKeyDown={e => { if (e.target === e.currentTarget && (e.key === "Enter" || e.key === " ")) { e.preventDefault(); p.openItem(i); } }}><span className="nt-dot" /><span className="nt-t"><b>{i.title}</b><span>{subLine(i, formatAgo(i.at, "short"))}</span></span><button type="button" className="dbtn quiet" aria-label="Dismiss" title="Dismiss" onClick={e => { e.stopPropagation(); p.dismiss([i.id]); }} dangerouslySetInnerHTML={{ __html: IC.x }} /></div>;
}
function Head({ item, p }: { item: Item; p: Props }) { return <div className="nt-h"><button type="button" className="dbtn small quiet" onClick={p.back}>Notifications</button><span>{subLine(item, formatAgo(item.at, "short"))}</span><button type="button" className="dbtn small" onClick={() => p.dismiss([item.id])}>Dismiss</button></div>; }
function Opened({ item, p }: { item: Item; p: Props }) {
  const input = useRef<HTMLInputElement>(null);
  useLayoutEffect(() => { input.current?.focus(); }, []);
  return <div className="nt-pop"><Head item={item} p={p} /><div className="nt-list nt-note"><b>{item.title}</b><p>{item.text}</p></div><div className="nt-rep"><input ref={input} className="nt-ask" type="text" placeholder="Reply to turn this into a chat" aria-label="Reply" autoComplete="off" spellCheck={false} onKeyDown={e => { if (e.key === "Enter" && !e.nativeEvent.isComposing) { e.preventDefault(); p.reply(item, e.currentTarget.value); } }} /><button type="button" className="dbtn pri small" onClick={() => p.reply(item, input.current?.value ?? "")}>Send</button></div></div>;
}

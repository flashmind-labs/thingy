import { HintView, type HintViewModel } from "../bar/hints-view.tsx";
import { useLayoutEffect, useRef } from "react";
import { PANE, type ChatRow, type ChatsState } from "../bar/core.ts";
import { ICON, Icon } from "../ui/icons.tsx";
import { LIVE_CHATS, VOICE_ICON } from "../bar/live.ts";
import { mark, type ChatAction } from "./chats.ts";
import { formatAgo } from "../ui/format.ts";
import { MOBILE } from "../ui/platform.ts";

interface Props {
  state: ChatsState; error: string; running: ReadonlySet<string>;
  select(index: number): void; open(row: ChatRow): void; action(action: ChatAction): void;
}
function Rename({ title }: { title: string }) {
  const input = useRef<HTMLInputElement>(null);
  useLayoutEffect(() => { input.current?.focus(); input.current?.select(); }, []);
  return <div className="dchat" aria-selected="true"><input ref={input} id="rename" defaultValue={title} maxLength={200} spellCheck={false} /></div>;
}
function Action({ name, children, run, warn = false, label }: { name: ChatAction; children: React.ReactNode; run: (action: ChatAction) => void; warn?: boolean; label?: string }) {
  return <button type="button" className={`dbtn${warn ? " warn" : ""}`} data-a={name} aria-label={label} title={label} onClick={e => { e.stopPropagation(); run(name); }}>{children}</button>;
}
function Row({ row, index, p }: { row: ChatRow; index: number; p: Props }) {
  const { state } = p, on = index === state.sel, mode = state.mode, actions = on && mode === "actions";
  const run = (action: ChatAction) => { p.select(index); p.action(action); };
  if (on && mode === "rename") return <Rename title={row.title} />;
  if (on && mode === "delete") return <div className="dchat" aria-selected="true"><span className="t"><span>Delete <b>{row.title}</b>?</span></span><span className="acts"><Action name="delete-yes" run={run} warn>Delete<kbd dangerouslySetInnerHTML={{ __html: ICON.ret }} /></Action><Action name="cancel" run={run}>Cancel</Action></span></div>;
  const tail = actions ? <span className="acts"><Action name="rename" run={run}>Rename<kbd>⌘R</kbd></Action><Action name="pin" run={run}>{row.pinned ? "Unpin" : "Pin"}<kbd>⌘P</kbd></Action><Action name="unread" run={run}>{row.unread ? "Mark read" : "Mark unread"}<kbd>⌘U</kbd></Action>{PANE && <Action name="share" run={run} label="Share"><Icon name="share" size={13} /></Action>}<Action name="archive" run={run}>{row.archived ? "Restore" : "Archive"}<kbd>⌘E</kbd></Action><Action name="delete" run={run} warn>Delete<kbd>⌘⌫</kbd></Action></span> : p.running.has(row.id) ? <span className="run"><span className="dspin" />Answering</span> : <span className="w">{row.archived && "Archived · "}{formatAgo(row.updated_at, "chat")}</span>;
  const content = <>{row.pinned && <span className="pin" aria-label="Pinned" dangerouslySetInnerHTML={{ __html: ICON.pin }} />}{LIVE_CHATS.has(row.id) && <span className="grp vmic" aria-label="Spoken" dangerouslySetInnerHTML={{ __html: VOICE_ICON.mic }} />}<span className="t"><span dangerouslySetInnerHTML={{ __html: mark(row.title, state.query) }} />{row.snippet && <small dangerouslySetInnerHTML={{ __html: mark(row.snippet, state.query) }} />}</span>{tail}</>;
  const open = () => { p.select(index); p.open(row); };
  const cls = row.unread ? "dchat unread" : "dchat";
  return actions ? <div className={cls} role="option" aria-selected={on} data-i={index} onClick={open}>{content}</div> : <button type="button" className={cls} role="option" aria-selected={on} data-i={index} onClick={open}>{content}</button>;
}
export function ChatsView(p: Props) {
  return <>{p.error && <div className="derr dpad">{p.error}</div>}{p.state.list.length ? p.state.list.map((row, index) => <div key={row.id} style={{ display: "contents" }}><Row row={row} index={index} p={p} /></div>) : <div className="dmuted dpad">No chats</div>}</>;
}

export function ChatsShell(p: Props & { hints: HintViewModel; search(value: string): void }) {
  const input = useRef<HTMLInputElement>(null);
  useLayoutEffect(() => { if (!MOBILE) input.current?.focus(); }, []);
  const { list, query } = p.state;
  return <><div className="dinput"><input ref={input} id="find" placeholder="Search chats" autoComplete="off" spellCheck={false} onChange={event => p.search(event.currentTarget.value)} /><kbd>⌘K</kbd></div>
    <div className="dsec" id="sec">{query ? `${list.length} result${list.length === 1 ? "" : "s"}` : "Recent"}</div><div className="dlist" id="list" role="listbox" aria-label="Chats"><ChatsView {...p} /></div>
    <HintView value={p.hints} />
  </>;
}

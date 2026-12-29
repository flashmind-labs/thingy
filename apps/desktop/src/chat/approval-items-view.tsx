import { Fragment, useMemo, useState, type KeyboardEvent } from "react";
import type { ApprovalField, Decision } from "./approvals.ts";
import { pressed } from "../share/steady.ts";
import { Icon } from "../ui/icons.tsx";
import { itemPage, layoutFields, pageStep, rangeLabel, turnPage, type ApprovalItem } from "./approval-items-state.ts";
import type { EmailRef } from "./reader-state.ts";

type OpenReader = (email: EmailRef, title: string) => void;

/// The answers of an approval card. With `icons`, all but Allow are icons.
export function ApprovalActions({ once, answer, shortcuts, seen, icons = false }: {
  once: boolean;
  answer: (decision: Decision) => void;
  shortcuts: boolean;
  /// Whether a card that has to show all of its text did; `null` for any other card.
  seen: boolean | null;
  icons?: boolean;
}) {
  const allow = () => answer("allow");
  return <div className="acts">
    <button className="dbtn pri" data-d="allow" disabled={seen === false} title={seen === false ? "Show all of the text first" : undefined} onClick={seen === null ? allow : pressed(allow)}>Allow{shortcuts && <kbd>⌘<Icon name="ret" /></kbd>}</button>
    {!once && icons && <>
      <button className="dbtn dico" data-d="session" aria-label="Allow in this chat" title="Allow in this chat, without asking until it ends" onClick={() => answer("session")}><Icon name="allowChat" /></button>
      <button className="dbtn dico" data-d="always" aria-label="Always allow this tool" title="Always allow this tool. Change it under Apps in Settings." onClick={() => answer("always")}><Icon name="allowAlways" /></button>
    </>}
    {!once && !icons && <>
      <button className="dbtn" data-d="session" title="Allow this action without asking until this chat ends" onClick={() => answer("session")}>Allow in this chat{shortcuts && <kbd>⇧⌘<Icon name="ret" /></kbd>}</button>
      <button className="dbtn" data-d="always" title="Let this tool run without asking from now on. Change it under Apps in Settings." onClick={() => answer("always")}>Always allow this tool{shortcuts && <kbd>⌥⌘<Icon name="ret" /></kbd>}</button>
    </>}
    {icons
      ? <button className="dbtn dico warn" data-d="deny" aria-label="Deny" title="Deny" onClick={() => answer("deny")}><Icon name="cross" size={14} /></button>
      : <button className="dbtn warn" data-d="deny" onClick={() => answer("deny")}>Deny{shortcuts && <kbd>⌘D</kbd>}</button>}
  </div>;
}

/// An approval card's fields: its own as label and value, and the items the
/// action is on as rows, three at a time with a pager when there are more.
export function ApprovalFields({ fields, openReader }: { openReader: OpenReader; fields: readonly ApprovalField[] }) {
  const layout = useMemo(() => layoutFields(fields), [fields]);
  const [page, setPage] = useState(0);
  const shown = itemPage(layout.items, page);
  const total = layout.items.length;
  const turn = (by: number) => setPage(at => turnPage(at, by, total));
  const onKeyDown = (event: KeyboardEvent<HTMLDivElement>) => {
    const by = pageStep(event.key);
    if (shown.kind !== "paged" || by === 0 || event.metaKey || event.ctrlKey || event.altKey || event.shiftKey) return;
    event.preventDefault();
    turn(by);
  };

  return <>
    {layout.head.length > 0 && <FieldList fields={layout.head} />}
    {total > 0 && <div className="ditems" role="group" aria-label={total === 1 ? "1 item" : `${total} items`} tabIndex={shown.kind === "paged" ? 0 : undefined} onKeyDown={onKeyDown}>
      <ol>{shown.shown.map(item => <ItemRow openReader={openReader} key={item.key} item={item} />)}</ol>
      {shown.kind === "paged" && <div className="dpager">
        <span aria-live="polite">{rangeLabel(shown)}</span>
        <span className="pg">
          <button type="button" className="dbtn quiet" aria-label="Previous items" disabled={shown.page === 0} onClick={() => turn(-1)}><span className="back"><Icon name="chev" /></span></button>
          <button type="button" className="dbtn quiet" aria-label="Next items" disabled={shown.page === shown.pages - 1} onClick={() => turn(1)}><Icon name="chev" /></button>
        </span>
      </div>}
    </div>}
    {layout.tail.length > 0 && <FieldList fields={layout.tail} />}
  </>;
}

function FieldList({ fields }: { fields: readonly ApprovalField[] }) {
  return <div className="kv">{fields.map((field, index) => <Fragment key={index}><span>{field.label}</span><span>{field.value}</span></Fragment>)}</div>;
}

/// One item as a row; an email opens in the reader on a click or Enter.
function ItemRow({ item, openReader }: { item: ApprovalItem; openReader: OpenReader }) {
  const line = (field: ApprovalField, className: string) => <span className={className} title={`${field.label}: ${field.value}`}>{field.value}</span>;
  const lines = <>
    {line(item.main, "mn")}
    {item.secondary && line(item.secondary, "sc")}
    {item.details.length > 0 && <span className="dt" title={item.details.map(field => `${field.label}: ${field.value}`).join("\n")}>{item.details.map(field => field.value).join(", ")}</span>}
  </>;
  const email = item.email;
  if (!email) return <li>{lines}</li>;
  return <li className="opens">
    <button type="button" className="dopen" aria-label={`Open ${item.main.value}`} onClick={() => openReader(email, item.main.value)}>{lines}</button>
  </li>;
}

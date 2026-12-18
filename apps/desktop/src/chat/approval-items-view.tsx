import { Fragment, useMemo, useState, type KeyboardEvent } from "react";
import type { ApprovalField } from "./approval-cards.ts";
import { Icon } from "../ui/icons.tsx";
import { itemPage, layoutFields, pageStep, rangeLabel, turnPage, type ApprovalItem } from "./approval-items-state.ts";
import { openReader } from "./reader.ts";

/// An approval card's fields: its own as label and value, and the items the
/// action is on as rows, three at a time with a pager when there are more.
export function ApprovalFields({ fields }: { fields: readonly ApprovalField[] }) {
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
      <ol>{shown.shown.map(item => <ItemRow key={item.key} item={item} />)}</ol>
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
function ItemRow({ item }: { item: ApprovalItem }) {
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

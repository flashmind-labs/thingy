import { Fragment, useLayoutEffect, useMemo, useRef, useState, type KeyboardEvent } from "react";
import type { ApprovalField } from "./approval-cards.ts";
import { Icon } from "../ui/icons.tsx";
import { itemPage, layoutFields, pageStep, rangeLabel, turnPage, type ApprovalItem } from "./approval-items-state.ts";

/// An approval card's fields: its own as label and value, and the items the
/// action is on as rows, three at a time with a pager when there are more.
export function ApprovalFields({ fields }: { fields: readonly ApprovalField[] }) {
  const layout = useMemo(() => layoutFields(fields), [fields]);
  const [page, setPage] = useState(0);
  const shown = itemPage(layout.items, page);
  const total = layout.items.length;
  const box = useRef<HTMLDivElement>(null);
  // Where the pager sat on screen before a turn, so the chat can be scrolled
  // back by however much the rows above it grew or shrank.
  const anchor = useRef<number | null>(null);
  const [minHeight, setMinHeight] = useState(0);
  const turn = (by: number) => {
    anchor.current = box.current?.querySelector(".dpager")?.getBoundingClientRect().top ?? null;
    const list = box.current?.querySelector("ol");
    if (list) setMinHeight(height => Math.max(height, list.getBoundingClientRect().height));
    setPage(at => turnPage(at, by, total));
  };

  useLayoutEffect(() => {
    const before = anchor.current;
    anchor.current = null;
    const pager = box.current?.querySelector(".dpager");
    if (before === null || !pager) return;

    const moved = pager.getBoundingClientRect().top - before;
    const scroller = scrollParent(box.current);
    if (scroller && moved !== 0) scroller.scrollTop += moved;
  }, [page]);
  const onKeyDown = (event: KeyboardEvent<HTMLDivElement>) => {
    const by = pageStep(event.key);
    if (shown.kind !== "paged" || by === 0 || event.metaKey || event.ctrlKey || event.altKey || event.shiftKey) return;
    event.preventDefault();
    turn(by);
  };

  return <>
    {layout.head.length > 0 && <FieldList fields={layout.head} />}
    {total > 0 && <div ref={box} className="ditems" role="group" aria-label={total === 1 ? "1 item" : `${total} items`} tabIndex={shown.kind === "paged" ? 0 : undefined} onKeyDown={onKeyDown}>
      <ol style={minHeight > 0 ? { minHeight } : undefined}>{shown.shown.map(item => <ItemRow key={item.key} item={item} />)}</ol>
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

/// The nearest ancestor of `element` that scrolls, the chat's message list.
function scrollParent(element: HTMLElement | null): HTMLElement | null {
  for (let at = element?.parentElement ?? null; at; at = at.parentElement) {
    const { overflowY } = getComputedStyle(at);
    if ((overflowY === "auto" || overflowY === "scroll") && at.scrollHeight > at.clientHeight) return at;
  }

  return null;
}

function FieldList({ fields }: { fields: readonly ApprovalField[] }) {
  return <div className="kv">{fields.map((field, index) => <Fragment key={index}><span>{field.label}</span><span>{field.value}</span></Fragment>)}</div>;
}

function ItemRow({ item }: { item: ApprovalItem }) {
  const line = (field: ApprovalField, className: string) => <span className={className} title={`${field.label}: ${field.value}`}>{field.value}</span>;
  return <li>
    {line(item.main, "mn")}
    {item.secondary && line(item.secondary, "sc")}
    {item.details.length > 0 && <span className="dt" title={item.details.map(field => `${field.label}: ${field.value}`).join("\n")}>{item.details.map(field => field.value).join(", ")}</span>}
  </li>;
}

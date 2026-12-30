import { useEffect, useLayoutEffect, useRef, useState, type RefObject } from "react";
import { createPortal } from "react-dom";
import { Icon } from "../ui/icons.tsx";
import { useLayer } from "../ui/parts.ts";
import { itemHeadings, itemTitlesOf, SHOW_ITEM, showItem, STEP } from "./reply-dom.ts";
import { ALL_ITEMS, clampItemPick, FIRST_ITEM, itemPlaceLabel, sameItemTitles, stepItemPick, type ItemPick, type ReplyItemTitle } from "./reply-items-state.ts";

// Inline dropdown switcher for a reply's `###` items (`### Name · tag`),
// mounted above the first `<h3>` while keeping the Markdown blocks in place.

export interface ReplyItems {
  items: readonly ReplyItemTitle[];
  pick: ItemPick;
  host: HTMLDivElement;
  select(pick: ItemPick): void;
  step(delta: 1 | -1): void;
}

/// Tracks the `###` items in `box`, null when the reply has fewer than two (or has `#`/`##` sections).
export function useReplyItems(box: RefObject<HTMLDivElement | null>): ReplyItems | null {
  const [items, setItems] = useState<readonly ReplyItemTitle[]>([]);
  const [pick, setPick] = useState<ItemPick>(FIRST_ITEM);
  const pickRef = useRef<ItemPick>(FIRST_ITEM);
  const hostRef = useRef<HTMLDivElement | null>(null);

  if (!hostRef.current) {
    const host = document.createElement("div");
    host.className = "ditems";
    hostRef.current = host;
  }
  const host = hostRef.current;

  const applyPick = (nextPick: ItemPick, count: number) => {
    const clamped = clampItemPick(nextPick, count);
    pickRef.current = clamped;
    if (box.current) showItem(box.current, clamped);
    setPick(now => now.kind === clamped.kind && (now.kind === "all" || (clamped.kind === "one" && now.index === clamped.index)) ? now : clamped);
  };

  useLayoutEffect(() => {
    const text = box.current;
    if (!text) return;

    const sync = () => {
      const starts = itemHeadings(text);
      const next = starts.length ? itemTitlesOf(text) : [];

      if (starts.length) {
        const first = starts[0];
        if (first && host.nextSibling !== first) first.before(host);
      } else if (host.parentNode === text) {
        host.remove();
      }

      const clamped = clampItemPick(pickRef.current, next.length);
      pickRef.current = clamped;
      showItem(text, clamped);
      setItems(now => sameItemTitles(now, next) ? now : next);
      setPick(now => now.kind === clamped.kind && (now.kind === "all" || (clamped.kind === "one" && now.index === clamped.index)) ? now : clamped);
    };

    const changes = new MutationObserver(records => {
      if (records.length > 0 && records.every(record => host.contains(record.target))) return;
      sync();
    });
    changes.observe(text, { childList: true, characterData: true, subtree: true });
    sync();
    return () => {
      changes.disconnect();
      if (host.isConnected) host.remove();
    };
  }, [host]);

  useEffect(() => {
    const text = box.current;
    if (!text || !items.length) return;

    const onShow = (event: Event) => {
      if (!(event instanceof CustomEvent) || typeof event.detail !== "number") return;
      applyPick({ kind: "one", index: event.detail }, items.length);
    };

    const onStep = (event: Event) => {
      if (!(event instanceof CustomEvent) || typeof event.detail !== "number") return;
      const delta = event.detail > 0 ? 1 : event.detail < 0 ? -1 : null;
      const next = delta ? stepItemPick(pickRef.current, items.length, delta) : null;
      if (!next) return;
      event.preventDefault();
      applyPick(next, items.length);
    };

    text.addEventListener(SHOW_ITEM, onShow);
    text.addEventListener(STEP, onStep);
    return () => {
      text.removeEventListener(SHOW_ITEM, onShow);
      text.removeEventListener(STEP, onStep);
    };
  }, [items.length]);

  if (!items.length) return null;

  return {
    items,
    pick: clampItemPick(pick, items.length),
    host,
    select: next => applyPick(next, items.length),
    step: delta => {
      const next = stepItemPick(pickRef.current, items.length, delta);
      if (next) applyPick(next, items.length);
    },
  };
}

/// The dropdown bar rendered inside `parts.host`, above the first `<h3>`.
export function ItemPicker({ parts, running }: { parts: ReplyItems; running: boolean }) {
  const nav = useRef<HTMLElement>(null);
  const [open, setOpen] = useState(false);
  const { items, pick } = parts;
  const current = pick.kind === "one" ? items[pick.index] ?? items[0] ?? null : null;

  useLayer(open, () => setOpen(false));

  useEffect(() => {
    if (!open) return;
    const away = (event: PointerEvent) => {
      if (event.target instanceof Node && !nav.current?.contains(event.target)) setOpen(false);
    };
    document.addEventListener("pointerdown", away);
    return () => document.removeEventListener("pointerdown", away);
  }, [open]);

  return createPortal(
    <nav className={`ditems-bar${open ? " open" : ""}`} aria-label="Items in this reply" ref={nav}>
      <div className="ditems-pick">
        <button type="button" className="ditems-now" aria-expanded={open} onClick={() => setOpen(shown => !shown)}>
          <b>{current ? current.title : `All ${items.length} items`}</b>
          {current?.tag && <span className="ditems-tag">{current.tag}</span>}
          <Icon name="chev" />
        </button>

        <div className="ditems-list">
          {items.map((item, index) => (
            <button
              type="button"
              key={index}
              aria-current={pick.kind === "one" && pick.index === index ? "true" : undefined}
              onClick={() => { setOpen(false); parts.select({ kind: "one", index }); }}
            >
              <span>{item.title}</span>
              {item.tag && <small>{item.tag}</small>}
            </button>
          ))}
          <div className="ditems-sep" role="separator" />
          <button
            type="button"
            aria-current={pick.kind === "all" ? "true" : undefined}
            onClick={() => { setOpen(false); parts.select(ALL_ITEMS); }}
          >
            <span>Show all</span>
            <small>{items.length}</small>
          </button>
        </div>
      </div>

      <div className="ditems-right">
        <span className="ditems-place">{itemPlaceLabel(pick, items.length, running)}</span>
        {pick.kind === "one" && (
          <>
            <button type="button" className="ditems-step prev" aria-label="Previous item" title="Previous item" disabled={pick.index === 0} onClick={() => parts.step(-1)}><Icon name="chev" /></button>
            <button type="button" className="ditems-step next" aria-label="Next item" title="Next item" disabled={pick.index >= items.length - 1} onClick={() => parts.step(1)}><Icon name="chev" /></button>
          </>
        )}
      </div>
    </nav>,
    parts.host,
  );
}

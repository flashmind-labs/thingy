// The fields of a card that asks to keep something from a shared chat. They show whole, or
// folded under a button that says how much more there is, and until all of it showed nothing
// allows the card: not its buttons, and not the keys.
import { useLayoutEffect, useRef, useState } from "react";
import { createStore } from "zustand";
import { settle, settling } from "../share/steady.ts";
import type { ApprovalField } from "./approvals.ts";

/// The cards of this kind whose text showed whole, by query id.
export const shownWhole = createStore<ReadonlySet<string>>(() => new Set<string>());

function note(id: string, whole: boolean) {
  const cards = shownWhole.getState();
  if (cards.has(id) === whole) return;
  const next = new Set(cards);
  if (whole) next.add(id); else next.delete(id);
  shownWhole.setState(next, true);
}

/// Puts the focus on what opens the text of card `id`, in place of allowing it unseen.
export function focusUnseen(id: string) {
  document.querySelector<HTMLElement>(`[data-show-all="${CSS.escape(id)}"]`)?.focus();
}

/// Whether card `id` came or changed just now, or is not on screen, so a shortcut was not meant for it.
export function cardSettles(id: string): boolean {
  const card = document.querySelector(`[data-whole="${CSS.escape(id)}"]`);
  return !card || settling(card);
}

export function WholeFields({ id, fields }: { id: string; fields: readonly ApprovalField[] }) {
  const box = useRef<HTMLDivElement>(null);
  const [open, setOpen] = useState(false), [hidden, setHidden] = useState(0);

  // The card came, or its buttons moved up to where the one that opened it was.
  useLayoutEffect(() => { const card = box.current?.closest<HTMLElement>(".dcard"); if (card) settle(card); }, [id, open]);

  useLayoutEffect(() => {
    const el = box.current;
    if (!el) return;
    if (open) { note(id, true); return () => note(id, false); }

    // By what is drawn, so a long line counts the lines it takes at this width.
    const measure = () => {
      const more = el.scrollHeight - el.clientHeight, lines = more > 1 ? Math.max(1, Math.ceil(more / parseFloat(getComputedStyle(el).lineHeight))) : 0;
      setHidden(lines);
      // One not on screen has no size to go by.
      note(id, el.clientHeight > 0 && lines === 0);
    };
    measure();
    const resized = new ResizeObserver(measure);
    resized.observe(el);
    return () => { resized.disconnect(); note(id, false); };
  }, [id, open, fields]);

  return <>
    <div className={`kv whole${open ? "" : " folded"}`} ref={box} tabIndex={-1} data-whole={id}>{fields.map((field, index) => <div key={index}><b>{field.label}</b><p>{field.value}</p></div>)}</div>
    {!open && hidden > 0 && <button type="button" className="dbtn dshow-all" data-show-all={id} onClick={() => { setOpen(true); box.current?.focus({ preventScroll: true }); }}>{`Show all (${hidden} more ${hidden === 1 ? "line" : "lines"})`}</button>}
  </>;
}

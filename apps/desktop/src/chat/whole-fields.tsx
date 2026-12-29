// The fields of a card that asks to keep something with text of someone else (`showsAll`). They show whole, or
// folded under a button that says how much more there is, and until all of it showed nothing
// allows the card: not its buttons, and not the keys.
import { useCallback } from "react";
import { createStore } from "zustand";
import { Folded } from "../share/folded.tsx";
import { settling } from "../share/steady.ts";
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
  const whole = useCallback((all: boolean) => note(id, all), [id]);
  return <Folded id={id} className="kv whole" holder=".dcard" content={fields} whole={whole}>{fields.map((field, index) => <div key={index}><b>{field.label}</b><p>{field.value}</p></div>)}</Folded>;
}

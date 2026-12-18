// An approval card's fields laid out for reading: the card's own fields
// first, then each item the action is on (such as the emails it moves) as
// one row, a page at a time, then what the card says after them.

import type { ApprovalField } from "./approval-cards.ts";
import type { EmailRef } from "./reader-state.ts";

/// Items a card shows at once; a card with more pages through them.
export const PAGE_SIZE = 3;

/// One item the action is on: its first field is the main line, the second
/// the line under it, and any others small details. `email` is the email
/// it is, which opens in the reader, or `null` for anything else.
export interface ApprovalItem {
  key: number;
  main: ApprovalField;
  secondary: ApprovalField | null;
  details: readonly ApprovalField[];
  email: EmailRef | null;
}

/// A card's fields: `head` before the items, `tail` after them, such as how
/// many more there are.
export interface ApprovalLayout {
  head: readonly ApprovalField[];
  items: readonly ApprovalItem[];
  tail: readonly ApprovalField[];
}

/// The items a card shows now: all of them, or one page of several.
export type ItemPage =
  | { kind: "all"; shown: readonly ApprovalItem[] }
  | { kind: "paged"; shown: readonly ApprovalItem[]; page: number; pages: number; first: number; last: number; total: number };

/// Groups `fields` by the item each describes. A card from a server before
/// items has none, so it reads as one list of fields as before.
export function layoutFields(fields: readonly ApprovalField[]): ApprovalLayout {
  const head: ApprovalField[] = [], tail: ApprovalField[] = [];
  const grouped = new Map<number, ApprovalField[]>();

  for (const field of fields) {
    // A field from before items has none, so it counts as the card's.
    if (typeof field.item !== "number") {
      (grouped.size === 0 ? head : tail).push(field);
      continue;
    }

    const group = grouped.get(field.item);
    if (group) group.push(field);
    else grouped.set(field.item, [field]);
  }

  const items: ApprovalItem[] = [];
  for (const [key, group] of grouped) {
    const [main, secondary, ...details] = group;
    if (main) items.push({ key, main, secondary: secondary ?? null, details, email: itemEmail(group) });
  }
  return { head, items, tail };
}

/// The email an item's fields name, from any of them. A field from a server
/// before emails has none, so the item does not open.
export function itemEmail(fields: readonly ApprovalField[]): EmailRef | null {
  for (const field of fields) {
    const email = field.email;
    if (email && email.app !== "unknown" && email.id.trim()) return email;
  }
  return null;
}

/// The page of `items` that `page` asks for, kept within the pages there are.
export function itemPage(items: readonly ApprovalItem[], page: number): ItemPage {
  if (items.length <= PAGE_SIZE) return { kind: "all", shown: items };

  const pages = Math.ceil(items.length / PAGE_SIZE);
  const at = clampPage(page, items.length);
  const first = at * PAGE_SIZE;
  const shown = items.slice(first, first + PAGE_SIZE);
  return { kind: "paged", shown, page: at, pages, first: first + 1, last: first + shown.length, total: items.length };
}

/// `page` moved by `by` pages, kept within the pages `total` items fill.
export function turnPage(page: number, by: number, total: number): number {
  return clampPage(page + by, total);
}

/// "1-3 of 8".
export function rangeLabel(page: Extract<ItemPage, { kind: "paged" }>): string {
  return page.first === page.last ? `${page.first} of ${page.total}` : `${page.first}-${page.last} of ${page.total}`;
}

/// How many pages a key moves: back for the left arrow, on for the right.
export function pageStep(key: string): -1 | 0 | 1 {
  if (key === "ArrowLeft") return -1;
  if (key === "ArrowRight") return 1;
  return 0;
}

function clampPage(page: number, total: number): number {
  const last = Math.max(0, Math.ceil(total / PAGE_SIZE) - 1);
  return Math.min(Math.max(0, Math.trunc(page)), last);
}

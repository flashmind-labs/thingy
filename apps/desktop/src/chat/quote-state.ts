// Quoting chat text into the prompt: Q, or the "Quote" chip, puts the text
// selected in a message into the prompt as a Markdown quote. A quote goes
// after what is typed, on a paragraph of its own, so several stack in order.

/// What the prompt holds after a quote, and where the caret goes.
export interface Quoted { value: string; caret: number }

/// `text` as a Markdown quote, each line prefixed "> ", or null when there is
/// nothing to quote. Blank lines at the ends are dropped; blank lines inside
/// stay as ">" so the quote is one block.
export function quoteBlock(text: string): string | null {
  const lines = text.replace(/\r\n?/g, "\n").split("\n").map(line => line.trimEnd());
  while (lines.length && !lines[0]!.trim()) lines.shift();
  while (lines.length && !lines.at(-1)!.trim()) lines.pop();
  if (!lines.length) return null;
  return lines.map(line => line ? `> ${line}` : ">").join("\n");
}

/// `draft` with `quote` added after it on a new paragraph, then a blank line;
/// the caret goes after the quote, where the reply to it is typed.
export function withQuote(draft: string, quote: string): Quoted {
  const before = draft.trimEnd();
  const value = `${before ? `${before}\n\n` : ""}${quote}\n\n`;
  return { value, caret: value.length };
}

/// The parts of a key press that decide whether it is a plain letter.
export interface LetterKey {
  key: string;
  altKey: boolean;
  ctrlKey: boolean;
  metaKey: boolean;
  shiftKey: boolean;
  isComposing: boolean;
}

/// Whether a key press is `letter` alone, outside IME composition: Q quotes a selection, H marks it.
export function isLetter(e: LetterKey, letter: "q" | "h"): boolean {
  return e.key.toLowerCase() === letter && !e.altKey && !e.ctrlKey && !e.metaKey && !e.shiftKey && !e.isComposing;
}

export interface Box { left: number; top: number; right: number; bottom: number }
export interface Size { width: number; height: number }
export interface Point { left: number; top: number }

/// The gap between the selection and the chip, and the chip and the edges.
const GAP = 6;

/// Where the chip goes for a selection ending in `end`: just under the end,
/// or above it when there is no room under. It stays inside `bounds`, the
/// chat's messages, so it never covers the window's title bar or a notch.
export function chipPlace(end: Box, chip: Size, bounds: Box): Point {
  const maxLeft = bounds.right - chip.width - GAP, maxTop = bounds.bottom - chip.height - GAP;
  const left = Math.max(bounds.left + GAP, Math.min(end.right - chip.width / 2, maxLeft));
  const under = end.bottom + GAP, over = end.top - chip.height - GAP;
  const top = under <= maxTop ? under : over >= bounds.top + GAP ? over : maxTop;
  return { left: Math.round(left), top: Math.round(Math.max(bounds.top + GAP, top)) };
}

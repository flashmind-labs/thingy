// Finding marked words again in a turn's text.

/// A part of a text, from `start` up to `end`.
export interface Span { start: number; end: number }

/// Where `marked` is in `text`, the place nearest to `near` when it is there more than once.
/// Blanks do not count: the desktop, the web and an older app lay the same reply out with others.
export function findWords(text: string, marked: string, near: number): Span | null {
  const wanted = marked.replace(/\s+/g, "");
  if (!wanted) return null;

  // Each letter that counts, and where it is in `text`.
  let letters = "";
  const places: number[] = [];
  for (let at = 0; at < text.length; at++) if (!/\s/.test(text[at])) { letters += text[at]; places.push(at); }

  let best: Span | null = null;
  for (let at = letters.indexOf(wanted); at >= 0; at = letters.indexOf(wanted, at + 1)) {
    const found = { start: places[at], end: places[at + wanted.length - 1] + 1 };
    if (!best || Math.abs(found.start - near) < Math.abs(best.start - near)) best = found;
  }

  return best;
}

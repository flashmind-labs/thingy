// Where a session's log scrolls when it is drawn again: a reader at the
// bottom follows what arrives; a click that opens or folds a row keeps
// that row where it was on screen, wherever the reader is.

/// How near the bottom, in pixels, still counts as at the bottom.
const BOTTOM_SLACK = 40;

/// How a scrolled box stands.
interface ScrollBox {
  scrollTop: number;
  scrollHeight: number;
  clientHeight: number;
}

/// Whether `b` is scrolled to its end, or near enough.
export function atBottom(b: ScrollBox) {
  return b.scrollHeight - b.scrollTop - b.clientHeight < BOTTOM_SLACK;
}

/// Whether a log that `stuck` to its end still does after the reader moved
/// it from `was`: any move up lets go, even inside the slack, and reaching
/// the bottom takes it back. A move up from past the end (a bounce
/// settling) is not the reader's.
export function followsAfterScroll(stuck: boolean, was: number, b: ScrollBox) {
  if (b.scrollTop < Math.min(was, b.scrollHeight - b.clientHeight)) return false;
  return stuck || atBottom(b);
}

/// Where a log put back in the page scrolls: to its end when it followed
/// it, else to `top`, where the reader left it.
export function returnScroll(b: ScrollBox & { stuck?: boolean }, top: number) {
  return b.stuck !== false ? b.scrollHeight : top;
}

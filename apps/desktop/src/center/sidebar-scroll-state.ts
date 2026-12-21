// The sidebar list's wheel: a mouse wheel's tick steps cleanly by rows (accelerating
// when spun quickly or given large deltas); a trackpad's stream scrolls freely and CSS
// snaps it gently to a row.

/// How a wheel event moves the list: row-stepped tick, or left to the browser.
export type WheelKind = "tick" | "free";

/// What the handler needs from a `WheelEvent`.
export interface Wheel { deltaY: number; deltaX: number; deltaMode: number; ctrlKey: boolean; at: number }

/// What the handler remembers between events.
export interface TickScroll {
  /// The last event's kind and time: a stream keeps the kind it started with.
  last: { kind: WheelKind; at: number } | null;
  /// Where the ticks so far are taking the list, when the last one came, its direction,
  /// and how many consecutive rapid ticks have landed in that direction.
  target: { top: number; at: number; direction: -1 | 1; streak: number } | null;
}

export const IDLE: TickScroll = { last: null, target: null };

/// Events closer than this belong to one stream, so a trackpad's fling never turns into ticks.
const STREAM_GAP_MS = 120;
/// A pixel delta this large opening a vertical stream is a mouse wheel's tick; a trackpad starts small.
const TICK_PX = 40;
/// Duration of one tick's ease-out scroll animation in milliseconds.
export const TICK_ANIMATION_MS = 110;
/// Consecutive same-direction ticks within this window build momentum (2 then 3 rows per tick).
const STREAK_GAP_MS = 260;
/// Maximum rows a rapid-tick streak adds before delta magnitude takes over.
const MAX_STREAK_ROWS = 3;
/// Pixel delta corresponding to one normal mouse wheel notch.
const PIXELS_PER_NOTCH = 100;
/// Line delta corresponding to one normal mouse wheel notch.
const LINES_PER_NOTCH = 3;
/// Rows moved per page-mode wheel event.
const ROWS_PER_PAGE = 5;

/// The kind of `wheel`, given the state before it. Pinch zoom, sideways scrolls, and 2D
/// pixel streams (trackpad / Magic Mouse) are free.
export function wheelKind(state: TickScroll, wheel: Wheel): WheelKind {
  if (wheel.ctrlKey || wheel.deltaY === 0 || Math.abs(wheel.deltaX) > Math.abs(wheel.deltaY)) return "free";
  if (wheel.deltaMode !== 0) return "tick";
  if (wheel.deltaX !== 0) return "free";

  if (state.last && wheel.at - state.last.at < STREAM_GAP_MS) return state.last.kind;

  return Math.abs(wheel.deltaY) >= TICK_PX ? "tick" : "free";
}

/// The list's scroll box and its rows' tops in the scrolled content, top to bottom.
export interface ListBox { scrollTop: number; maxTop: number; rows: number[] }

/// How many rows a single tick event should advance from its delta magnitude alone.
function deltaRows(wheel: Wheel): number {
  const abs = Math.abs(wheel.deltaY);
  if (wheel.deltaMode === 1) return Math.max(1, Math.round(abs / LINES_PER_NOTCH));
  if (wheel.deltaMode === 2) return Math.max(1, Math.round(abs * ROWS_PER_PAGE));
  return Math.max(1, Math.round(abs / PIXELS_PER_NOTCH));
}

/// Takes in `wheel`: the next state, and where to scroll for a tick (null leaves it to the browser).
export function onWheel(state: TickScroll, wheel: Wheel, box: ListBox): { state: TickScroll; scrollTo: number | null } {
  const kind = wheelKind(state, wheel), last = { kind, at: wheel.at };
  if (kind === "free") return { state: { last, target: null }, scrollTo: null };

  const direction: -1 | 1 = wheel.deltaY > 0 ? 1 : -1;
  const prev = state.target;
  const streak = prev !== null && prev.direction === direction && wheel.at - prev.at < STREAK_GAP_MS ? prev.streak + 1 : 1;
  const steps = Math.max(deltaRows(wheel), Math.min(streak, MAX_STREAK_ROWS));
  const from = prev !== null && wheel.at - prev.at < TICK_ANIMATION_MS ? prev.top : box.scrollTop;
  const top = stepRow(box, from, direction, steps);
  return { state: { last, target: { top, at: wheel.at, direction, streak } }, scrollTo: top };
}

/// The scroll position `steps` rows down (`direction` 1) or up (-1) from `from`, kept in the list.
export function stepRow(box: ListBox, from: number, direction: number, steps = 1): number {
  const rows = box.rows.filter(top => top <= box.maxTop + 1);
  const count = Math.max(1, steps);
  let current = from;

  for (let i = 0; i < count; i++) {
    const next = direction > 0
      ? rows.find(top => top > current + 1) ?? box.maxTop
      : rows.findLast(top => top < current - 1) ?? 0;
    const clamped = Math.min(Math.max(next, 0), box.maxTop);
    if (Math.abs(clamped - current) < 0.5) return clamped;
    current = clamped;
  }

  return current;
}

/// Whether a scrollable list is scrolled away from its top and whether more rows sit below.
export interface ScrollEdges {
  awayFromTop: boolean;
  moreBelow: boolean;
}

const EDGE_EPSILON_PX = 2;

export function scrollEdges(box: { scrollTop: number; clientHeight: number; scrollHeight: number }): ScrollEdges {
  const awayFromTop = box.scrollTop > EDGE_EPSILON_PX;
  const moreBelow = box.scrollTop + box.clientHeight < box.scrollHeight - EDGE_EPSILON_PX;
  return { awayFromTop, moreBelow };
}

/// Compact relative age for sidebar chat rows: "now", "5m ago", "2h ago", "3d ago", else short date.
export function formatSidebarAge(ms: number, now = Date.now()): string {
  if (ms <= 0) return "";
  const secs = Math.max(0, Math.round((now - ms) / 1000));
  if (secs < 60) return "now";
  const mins = Math.round(secs / 60);
  if (mins < 60) return `${mins}m ago`;
  const hours = Math.round(secs / 3600);
  if (hours < 24) return `${hours}h ago`;
  const days = Math.round(secs / 86400);
  if (days < 7) return `${days}d ago`;
  return new Date(ms).toLocaleDateString(undefined, { day: "numeric", month: "short" });
}

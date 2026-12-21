// The sidebar list's wheel: a mouse wheel's tick moves one row, as a picker does;
// a trackpad's stream of small deltas scrolls freely and CSS snaps it to a row.

/// How a wheel event moves the list: one row per tick, or left to the browser.
export type WheelKind = "tick" | "free";

/// What the handler needs from a `WheelEvent`.
export interface Wheel { deltaY: number; deltaX: number; deltaMode: number; ctrlKey: boolean; at: number }

/// What the handler remembers between events.
export interface TickScroll {
  /// The last event's kind and time: a stream keeps the kind it started with.
  last: { kind: WheelKind; at: number } | null;
  /// Where the ticks so far are taking the list, and when the last one came.
  target: { top: number; at: number } | null;
}

export const IDLE: TickScroll = { last: null, target: null };

/// Events closer than this belong to one stream, so a trackpad's fling never turns into ticks.
const STREAM_GAP_MS = 80;
/// A pixel delta this large opening a stream is a mouse wheel's tick; a trackpad starts small.
const TICK_PX = 40;
/// How long a tick's smooth scroll runs: a tick within it adds to its target.
const ANIMATION_MS = 450;

/// The kind of `wheel`, given the state before it. Pinch zoom and sideways scrolls are free.
export function wheelKind(state: TickScroll, wheel: Wheel): WheelKind {
  if (wheel.ctrlKey || wheel.deltaY === 0 || Math.abs(wheel.deltaX) > Math.abs(wheel.deltaY)) return "free";
  if (wheel.deltaMode !== 0) return "tick";

  if (state.last && wheel.at - state.last.at < STREAM_GAP_MS) return state.last.kind;

  return Math.abs(wheel.deltaY) >= TICK_PX ? "tick" : "free";
}

/// The list's scroll box and its rows' tops in the scrolled content, top to bottom.
export interface ListBox { scrollTop: number; maxTop: number; rows: number[] }

/// Takes in `wheel`: the next state, and where to scroll for a tick (null leaves it to the browser).
export function onWheel(state: TickScroll, wheel: Wheel, box: ListBox): { state: TickScroll; scrollTo: number | null } {
  const kind = wheelKind(state, wheel), last = { kind, at: wheel.at };
  if (kind === "free") return { state: { last, target: null }, scrollTo: null };

  const from = state.target && wheel.at - state.target.at < ANIMATION_MS ? state.target.top : box.scrollTop;
  const top = stepRow(box, from, Math.sign(wheel.deltaY));
  return { state: { last, target: { top, at: wheel.at } }, scrollTo: top };
}

/// The scroll position one row down (`direction` 1) or up (-1) from `from`, kept in the list.
export function stepRow(box: ListBox, from: number, direction: number): number {
  const rows = box.rows.filter(top => top <= box.maxTop + 1);
  const next = direction > 0 ? rows.find(top => top > from + 1) ?? box.maxTop : rows.findLast(top => top < from - 1) ?? 0;
  return Math.min(Math.max(next, 0), box.maxTop);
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

import { useEffect, useRef } from "react";
import { WINDOWS } from "./platform.ts";

// List scrolling: a mouse wheel's tick steps cleanly by rows (accelerating when spun
// quickly or given large deltas); a trackpad's stream scrolls freely.

/// How a wheel event moves the list: row-stepped tick, or left to the browser.
export type WheelKind = "tick" | "free";

/// What the handler needs from a `WheelEvent`.
export interface Wheel { deltaY: number; deltaX: number; deltaMode: number; ctrlKey: boolean; at: number; mac: boolean }

/// What the handler remembers between events.
export interface TickScroll {
  /// The last event's kind and time: a stream keeps the kind it started with.
  last: { kind: WheelKind; at: number } | null;
  /// When the last tick came, its direction, and how many consecutive rapid ticks have
  /// landed in that direction.
  spin: { at: number; direction: -1 | 1; streak: number } | null;
}

export const IDLE: TickScroll = { last: null, spin: null };

/// Events closer than this belong to one stream, so a trackpad's fling never turns into ticks.
const STREAM_GAP_MS = 120;
/// A pixel delta this large opening a vertical stream is a mouse wheel's tick; a trackpad starts small.
const TICK_PX = 40;
/// macOS reports a slow mouse notch as a tenth of a 40 px line, and faster ones as more tenths.
const MAC_NOTCH_PX = 4;
/// How far, in pixels, a notch may be from a whole number of tenths: macOS rounds them to fixed point.
const MAC_NOTCH_SLACK_PX = 0.05;
/// How quickly the list closes in on its target: 1 / the spring's time constant, per millisecond.
const SPRING_RATE = 1 / 32;
/// How near its target, in pixels, the list counts as there.
const SPRING_REST_PX = 0.4;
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

/// Whether a small delta is a mouse notch on macOS. A trackpad can send one such delta, but not a stream of them.
function macNotch(wheel: Wheel): boolean {
  const abs = Math.abs(wheel.deltaY), tenths = Math.round(abs / MAC_NOTCH_PX);
  return wheel.mac && tenths > 0 && Math.abs(abs - tenths * MAC_NOTCH_PX) < MAC_NOTCH_SLACK_PX;
}

/// The kind of `wheel`, given the state before it. Pinch zoom, sideways scrolls, and 2D
/// pixel streams (trackpad / Magic Mouse) are free.
export function wheelKind(state: TickScroll, wheel: Wheel): WheelKind {
  if (wheel.ctrlKey || wheel.deltaY === 0 || Math.abs(wheel.deltaX) > Math.abs(wheel.deltaY)) return "free";
  if (wheel.deltaMode !== 0) return "tick";
  if (wheel.deltaX !== 0) return "free";

  const large = Math.abs(wheel.deltaY) >= TICK_PX, notch = macNotch(wheel);
  if (state.last && wheel.at - state.last.at < STREAM_GAP_MS) {
    // A trackpad's stream that opened like a mouse notch gives itself away at its next odd delta.
    return wheel.mac && !large && !notch ? "free" : state.last.kind;
  }

  return large || notch ? "tick" : "free";
}

/// The list's scroll box and its rows' tops in the scrolled content, top to bottom.
/// `scrollTop` is where the list is, or where a glide under way is taking it.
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
  if (kind === "free") return { state: { last, spin: null }, scrollTo: null };

  const direction: -1 | 1 = wheel.deltaY > 0 ? 1 : -1;
  const prev = state.spin;
  // macOS grows the delta itself as the wheel spins faster, so its small notches are a row each.
  const slow = wheel.deltaMode === 0 && Math.abs(wheel.deltaY) < TICK_PX;
  const streak = slow ? 0 : prev !== null && prev.direction === direction && wheel.at - prev.at < STREAK_GAP_MS ? prev.streak + 1 : 1;
  const steps = Math.max(deltaRows(wheel), Math.min(streak, MAX_STREAK_ROWS));
  return { state: { last, spin: { at: wheel.at, direction, streak } }, scrollTo: stepRow(box, box.scrollTop, direction, steps) };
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

/// Where a scroll is and how fast it moves, in pixels and pixels per millisecond.
export interface Motion { top: number; velocity: number }

/// `motion` after `ms` of a critically damped spring to `target`: it keeps its speed when the
/// target moves, so quick ticks join into one glide. It settles without swinging back.
export function glide(motion: Motion, target: number, ms: number): Motion {
  const gap = motion.top - target;
  const push = motion.velocity + SPRING_RATE * gap;
  const decay = Math.exp(-SPRING_RATE * ms);
  return { top: target + (gap + push * ms) * decay, velocity: (motion.velocity - SPRING_RATE * push * ms) * decay };
}

/// Glides `el.scrollTop` to a target that may move on the way.
/// Clears scroll snap meanwhile so WebKit does not fight the frames in between.
function createScrollAnimator(el: HTMLElement, reduceMotion: MediaQueryList) {
  let frame: number | null = null;
  let motion: Motion = { top: 0, velocity: 0 };
  let target = 0;
  let last: number | null = null;

  const stop = () => {
    if (frame === null) return;
    cancelAnimationFrame(frame);
    frame = null;
    el.style.scrollSnapType = "";
  };

  const step = (now: number) => {
    // The first frame has no time before it, so it counts as one at 60 Hz.
    motion = glide(motion, target, last === null ? 1000 / 60 : Math.max(0, now - last));
    last = now;

    if (Math.abs(motion.top - target) < SPRING_REST_PX && Math.abs(motion.velocity) < SPRING_REST_PX * SPRING_RATE) {
      el.scrollTop = target;
      stop();
      return;
    }

    el.scrollTop = motion.top;
    frame = requestAnimationFrame(step);
  };

  const scrollTo = (top: number) => {
    target = top;
    if (reduceMotion.matches) {
      stop();
      el.scrollTop = top;
      return;
    }

    // A glide under way takes the new target at its next frame, at the speed it has.
    if (frame !== null) return;

    motion = { top: el.scrollTop, velocity: 0 };
    last = null;
    el.style.scrollSnapType = "none";
    frame = requestAnimationFrame(step);
  };

  /// Where the list is going, or where it is when still.
  const heading = () => frame === null ? el.scrollTop : target;

  return { scrollTo, stop, heading };
}

/// Moves the list cleanly by rows per mouse wheel tick, accelerating when spun quickly.
/// A trackpad scrolls freely without DOM measurement.
export function useTickScroll(list: { current: HTMLElement | null }, selector: string, nested: boolean) {
  const scrollRef = useRef<(top: number) => void>(() => {});

  useEffect(() => {
    const el = list.current;
    if (!el) return;
    const reduceMotion = matchMedia("(prefers-reduced-motion: reduce)");
    let state: TickScroll = IDLE;
    const animator = createScrollAnimator(el, reduceMotion);
    scrollRef.current = (top: number) => {
      state = IDLE;
      animator.scrollTo(top);
    };

    const wheel = (e: WheelEvent) => {
      const maxTop = el.scrollHeight - el.clientHeight;
      // The collapsed rail does not scroll.
      if (maxTop <= 0) return;

      if (nested) e.stopPropagation();

      const ev = { deltaY: e.deltaY, deltaX: e.deltaX, deltaMode: e.deltaMode, ctrlKey: e.ctrlKey, at: e.timeStamp, mac: !WINDOWS };
      const kind = wheelKind(state, ev);
      if (kind === "free") {
        animator.stop();
        state = { last: { kind, at: ev.at }, spin: null };
        return;
      }

      if (getComputedStyle(el).overflowY === "visible") return;

      const top = el.getBoundingClientRect().top - el.scrollTop;
      const rows = [...el.querySelectorAll(selector)].map(row => row.getBoundingClientRect().top - top);
      const out = onWheel(state, ev, { scrollTop: animator.heading(), maxTop, rows });
      state = out.state;
      if (out.scrollTo === null) return;

      e.preventDefault();
      animator.scrollTo(out.scrollTo);
    };

    el.addEventListener("wheel", wheel, { passive: false });
    return () => {
      scrollRef.current = () => {};
      animator.stop();
      el.removeEventListener("wheel", wheel);
    };
  }, [list, selector, nested]);

  return (top: number) => scrollRef.current(top);
}

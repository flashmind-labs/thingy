import { frameResize } from "./dom.ts";
import type { ChatBody } from "./turn.ts";

/// How long, in milliseconds, the layout a click changes takes to settle;
/// a fold opens in .22s.
const SETTLE_MS = 600;
/// How near the end, in pixels, a held view still follows it.
const END_SLACK = 2;
/// The share of the way to the end a reveal scrolls each frame.
const REVEAL_STEP = 0.2;

/// What the reader last clicked in a log, held where it was on screen.
/// `scrollTop` is where the hold last left the log; null until its first
/// frame, since the click's own changes can move it before then: WebKit
/// pulls a log at its end up as soon as React takes out rows it is about
/// to put back, and keeps it there once they are back.
interface Hold { element: Element; top: number; until: number; frame: number; scrollTop: number | null }
/// A fold opened at the end, which the log follows down to its new end.
/// `scrollTop` is where the reveal last left the log.
interface Reveal { until: number; frame: number; scrollTop: number }
interface Follow { resize: ResizeObserver; changes: MutationObserver; hold: Hold | null; reveal: Reveal | null; off: () => void }
const followed = new WeakMap<ChatBody, Follow>();

/// Scrolls a log to `to` and notes where that left it, so the scroll it fires
/// is not read as the reader's, even when the log grew again before then.
export function moveLog(box: ChatBody, to: number) {
  box.scrollTop = to;
  box.top = box.scrollTop;
}

// Display-contents hosts have no size of their own, so observe their boxes.
function boxes(parent: Element): HTMLElement[] {
  return [...parent.children].flatMap(child => child instanceof HTMLElement
    ? window.getComputedStyle(child).display === "contents" ? boxes(child) : [child]
    : []);
}

/// How a log hears that a click took it off its end.
export interface EndHooks {
  /// Whether a reply is still arriving: its growth is not the click's, so the log keeps following.
  streaming: () => boolean;
  /// The log let go of its end.
  leftEnd: () => void;
}

/// Pins a following log when its content grows or it shrinks; a reader above the end stays
/// put. What the reader clicks stays where it was on screen while the layout
/// the click changed settles, whatever grew or shrank around it; when that
/// leaves the view above the end, the log lets go of it. A fold marked
/// `data-reveal` and opened at the end keeps the log at its end instead, so
/// the log follows it open.
export function followEnd(box: ChatBody, hooks: EndHooks) {
  if (followed.has(box)) return;
  const resize = frameResize(() => {
    const follow = followed.get(box);
    if (box.isConnected && box.stuck !== false && !follow?.hold && !follow?.reveal) moveLog(box, box.scrollHeight);
  });
  let observed = new Set<HTMLElement>();
  const update = () => {
    const next = new Set(boxes(box));
    for (const element of observed) if (!next.has(element)) resize.unobserve(element);
    for (const element of next) if (!observed.has(element)) resize.observe(element);
    observed = next;
  };
  // WebKit pulls a log at its end up to a shorter end as soon as rows go,
  // even ones put back in the same render, and fires the scroll only once
  // they are back, when it reads as the reader's. A following log goes
  // back to its end before that, unless a click holds it.
  const changes = new MutationObserver(() => {
    update();

    const follow = followed.get(box);
    if (!box.isConnected || box.stuck === false || follow?.hold?.element.isConnected) return;

    // A reveal only undoes the pull, and goes on scrolling from there.
    if (follow?.reveal) { if (box.scrollTop < follow.reveal.scrollTop) moveLog(box, follow.reveal.scrollTop); return; }
    moveLog(box, box.scrollHeight);
  });
  changes.observe(box, { childList: true, subtree: true });
  const follow: Follow = { resize, changes, hold: null, reveal: null, off: holdClicks(box, hooks) };
  followed.set(box, follow);
  // A phone's keyboard takes room from the log itself.
  resize.observe(box);
  update();
}

export function unfollowEnd(box: ChatBody) {
  const current = followed.get(box);
  if (!current) return;
  releaseClick(box);
  current.off();
  current.changes.disconnect(); current.resize.disconnect();
  followed.delete(box);
}

/// Stops keeping the last clicked element in place, or following an opened
/// fold, as a jump to the end does.
export function releaseClick(box: ChatBody) {
  const current = followed.get(box);
  if (!current) return;

  if (current.hold) cancelAnimationFrame(current.hold.frame);
  if (current.reveal) cancelAnimationFrame(current.reveal.frame);
  current.hold = null;
  current.reveal = null;
}

/// Scrolls a log at its end down to its new end, a share of the way each
/// frame, while the fold a click opened settles. Only ever down, so the log
/// stays at its end; the reader scrolling stops it.
function reveal(box: ChatBody) {
  const follow = followed.get(box);
  if (!follow) return;

  releaseClick(box);
  const current: Reveal = { until: performance.now() + SETTLE_MS, frame: 0, scrollTop: box.scrollTop };
  const step = () => {
    if (follow.reveal !== current) return;
    if (!box.isConnected || box.stuck === false || scrolledAway(box, current.scrollTop)) { follow.reveal = null; return; }

    const end = box.scrollHeight - box.clientHeight;
    const gap = end - box.scrollTop;
    if (gap > 0) moveLog(box, box.scrollTop + Math.max(1, Math.ceil(gap * REVEAL_STEP)));
    current.scrollTop = box.scrollTop;

    if (performance.now() > current.until && box.scrollHeight - box.scrollTop - box.clientHeight <= END_SLACK) { moveLog(box, box.scrollHeight); follow.reveal = null; return; }
    current.frame = requestAnimationFrame(step);
  };
  follow.reveal = current;
  current.frame = requestAnimationFrame(step);
}

/// What to hold for `element`: the nearest box round it that no transform moves. A pressed
/// button shrinks as it is clicked and springs back after, which is not the log moving.
/// A `display: contents` wrapper has no box of its own, so the hold passes over it.
function steady(element: Element, box: ChatBody): Element {
  let held = element;
  for (let el: Element | null = element; el && el !== box; el = el.parentElement) {
    if (getComputedStyle(el).transform !== "none") held = el.parentElement ?? el;
  }
  while (held !== box && held.parentElement && getComputedStyle(held).display === "contents") held = held.parentElement;
  return held;
}

/// Holds what a click, or a key the log handles, lands on in `box`. Scroll
/// anchoring does not cover it: a log at its end is pinned there on every
/// resize, and WebKit moves the scroll while React swaps rows.
function holdClicks(box: ChatBody, hooks: EndHooks): () => void {
  let keyed: { element: Element; top: number } | null = null;
  const start = (element: Element, top: number) => {
    const follow = followed.get(box);
    if (!follow) return;
    releaseClick(box);
    const hold: Hold = { element, top, until: performance.now() + SETTLE_MS, frame: 0, scrollTop: null };
    const keep = () => {
      if (follow.hold !== hold) return;
      if (!element.isConnected || !box.isConnected || performance.now() > hold.until || (hold.scrollTop !== null && scrolledAway(box, hold.scrollTop))) { follow.hold = null; return; }

      const moved = element.getBoundingClientRect().top - hold.top;
      if (moved !== 0) moveLog(box, box.scrollTop + moved);
      hold.scrollTop = box.scrollTop;

      if (box.stuck !== false && !hooks.streaming() && box.scrollHeight - box.scrollTop - box.clientHeight > END_SLACK) {
        box.stuck = false;
        hooks.leftEnd();
      }
      hold.frame = requestAnimationFrame(keep);
    };
    follow.hold = hold;
    hold.frame = requestAnimationFrame(keep);
  };
  const target = (event: Event) => event.target instanceof Element && event.target !== box ? event.target : null;

  // Capture runs before the click's own handlers change the page. A fold
  // marked `data-reveal` opened at the end is followed instead, so what it
  // opens comes into view.
  const click = (event: MouseEvent) => {
    const on = target(event);
    if (!on) return;

    if (box.stuck !== false && on.closest("[data-reveal]")) { reveal(box); return; }

    // A button that goes once clicked, marked `data-hold-before`, holds what is just above it.
    const held = steady(on.closest("[data-hold-before]")?.previousElementSibling ?? on, box);
    start(held, held.getBoundingClientRect().top);
  };
  // A key only holds when a handler took it, like the arrows that page a
  // card's items; the others scroll the log or type.
  const keyDown = (event: KeyboardEvent) => { const on = target(event); const held = on && steady(on, box); keyed = held && { element: held, top: held.getBoundingClientRect().top }; };
  const keyHandled = (event: KeyboardEvent) => { if (keyed && event.defaultPrevented) start(keyed.element, keyed.top); keyed = null; };

  box.addEventListener("click", click, true);
  box.addEventListener("keydown", keyDown, true);
  box.addEventListener("keydown", keyHandled);
  return () => {
    box.removeEventListener("click", click, true);
    box.removeEventListener("keydown", keyDown, true);
    box.removeEventListener("keydown", keyHandled);
  };
}

/// Whether something other than the hold moved `box` since it left it at
/// `scrollTop`: the reader's wheel, finger, scrollbar or keys, or a jump in
/// code. The browser pulling it back to a shorter end is not.
function scrolledAway(box: ChatBody, scrollTop: number) {
  const end = box.scrollHeight - box.clientHeight;
  const clamped = box.scrollTop < scrollTop && box.scrollTop >= end - 1;
  return Math.abs(box.scrollTop - scrollTop) > 1 && !clamped;
}

import { frameResize } from "./dom.ts";
import type { ChatBody } from "./turn.ts";

/// How long, in milliseconds, the layout a click changes takes to settle;
/// a fold opens in .22s.
const SETTLE_MS = 600;
/// How near the end, in pixels, a held view still follows it.
const END_SLACK = 2;
/// How long, in milliseconds, a glide takes to close most of its gap to the end.
const GLIDE_MS = 60;
/// How long after something arrived what it changes in the layout still glides.
const ARRIVING_MS = 1000;

/// What the reader last clicked in a log, held where it was on screen.
/// `scrollTop` is where the hold last left the log; null until its first
/// frame, since the click's own changes can move it before then: WebKit
/// pulls a log at its end up as soon as React takes out rows it is about
/// to put back, and keeps it there once they are back.
interface Hold { element: Element; top: number; until: number; frame: number; scrollTop: number | null }
/// The log on its way down to its new end, as a fold opens there or a reply
/// arrives. It lasts until `until` and then until it is there. `at` is its
/// last frame, and `scrollTop` where that left the log.
interface Glide { until: number; frame: number; at: number; scrollTop: number }
/// `arriving` is until when growth is something arriving, which the log glides after.
interface Follow { resize: ResizeObserver; changes: MutationObserver; hold: Hold | null; glide: Glide | null; arriving: number; hooks: EndHooks; off: () => void }
const followed = new WeakMap<ChatBody, Follow>();

/// Scrolls a log to `to` and notes where that left it, so the scroll it fires
/// is not read as the reader's, even when the log grew again before then.
export function moveLog(box: ChatBody, to: number) {
  box.scrollTop = to;
  box.top = box.scrollTop;
}

/// Marks the element that keeps room under it, so its log can scroll further than it is long.
const ROOM = "data-room";

/// Takes away the room `keepRoom` made in a log.
export function dropRoom(box: ChatBody) {
  for (const element of box.querySelectorAll(`[${ROOM}]`)) element.removeAttribute(ROOM);
}

/// Lets a log too short for it scroll to `top`, with empty room that starts at `element`.
/// What the log gains later takes that room up.
export function keepRoom(box: ChatBody, element: HTMLElement, top: number) {
  if (top <= box.scrollHeight - box.clientHeight) return;
  const start = element.getBoundingClientRect().top - box.getBoundingClientRect().top + box.scrollTop;
  element.style.setProperty("--room", `${top + box.clientHeight - start}px`);
  element.setAttribute(ROOM, "");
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
  /// Whether the log may glide after what `followDown` tells it of, not jump.
  glides: () => boolean;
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
    if (box.isConnected && box.stuck !== false && !follow?.hold && !follow?.glide) toEnd(box);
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

    // A glide only undoes the pull, and goes on scrolling from there.
    if (follow?.glide) { if (box.scrollTop < follow.glide.scrollTop) moveLog(box, follow.glide.scrollTop); return; }
    toEnd(box);
  });
  changes.observe(box, { childList: true, subtree: true });
  const follow: Follow = { resize, changes, hold: null, glide: null, arriving: 0, hooks, off: holdClicks(box, hooks) };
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
  if (current.glide) cancelAnimationFrame(current.glide.frame);
  current.hold = null;
  current.glide = null;
}

/// Takes a following log to its end after something arrived in it.
export function followDown(box: ChatBody) {
  const follow = followed.get(box);
  if (follow) follow.arriving = performance.now() + ARRIVING_MS;
  if (follow?.hold) releaseClick(box);

  box.stuck = true;
  toEnd(box);
}

/// Glides a following log to its end while something arrives, else puts it there.
function toEnd(box: ChatBody) {
  const follow = followed.get(box);
  if (!follow || performance.now() > follow.arriving || !follow.hooks.glides()) {
    releaseClick(box);
    moveLog(box, box.scrollHeight);
    return;
  }

  // Undoes a pull the browser made since the log was last moved.
  if (box.top !== undefined && box.scrollTop < box.top) moveLog(box, box.top);
  if (!follow.glide) glide(box, follow, 0);
}

/// Scrolls a log at its end down to its new end, a share of the way each
/// frame, for at least `ms`. Only ever down, so the log stays at its end;
/// the reader scrolling up stops it. More than a screen behind a reply, it
/// goes there at once.
function glide(box: ChatBody, follow: Follow, ms: number) {
  const now = performance.now();
  const current: Glide = { until: now + ms, frame: 0, at: now, scrollTop: box.scrollTop };
  const step = () => {
    if (follow.glide !== current) return;
    if (!box.isConnected || box.stuck === false || (box.scrollTop < current.scrollTop && scrolledAway(box, current.scrollTop))) { follow.glide = null; return; }

    const now = performance.now(), settled = now > current.until;
    const gap = box.scrollHeight - box.clientHeight - box.scrollTop;
    if (settled && (gap <= END_SLACK || gap > box.clientHeight)) { moveLog(box, box.scrollHeight); follow.glide = null; return; }

    if (gap > 0) moveLog(box, box.scrollTop + Math.max(1, Math.ceil(gap * (1 - Math.exp((current.at - now) / GLIDE_MS)))));
    current.at = now;
    current.scrollTop = box.scrollTop;
    current.frame = requestAnimationFrame(step);
  };
  follow.glide = current;
  current.frame = requestAnimationFrame(step);
}

/// Follows down the fold a click opened at the end while it settles.
function reveal(box: ChatBody) {
  const follow = followed.get(box);
  if (!follow) return;

  releaseClick(box);
  glide(box, follow, SETTLE_MS);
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

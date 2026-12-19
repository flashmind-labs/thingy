import { frameResize } from "./dom.ts";
import type { ChatBody } from "./turn.ts";

/// How long, in milliseconds, the layout a click changes takes to settle;
/// a fold opens in .22s.
const SETTLE_MS = 600;
/// How near the end, in pixels, a held view still follows it.
const END_SLACK = 2;

/// What the reader last clicked in a log, held where it was on screen.
/// `scrollTop` is where the hold last left the log; null until its first
/// frame, since the click's own changes can move it before then: WebKit
/// pulls a log at its end up as soon as React takes out rows it is about
/// to put back, and keeps it there once they are back.
interface Hold { element: Element; top: number; until: number; frame: number; scrollTop: number | null }
interface Follow { resize: ResizeObserver; changes: MutationObserver; hold: Hold | null; off: () => void }
const followed = new WeakMap<ChatBody, Follow>();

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

/// Pins a following log when its content grows; a reader above the end stays
/// put. What the reader clicks stays where it was on screen while the layout
/// the click changed settles, whatever grew or shrank around it; when that
/// leaves the view above the end, the log lets go of it.
export function followEnd(box: ChatBody, hooks: EndHooks) {
  if (followed.has(box)) return;
  const resize = frameResize(() => {
    if (box.isConnected && box.stuck !== false && !followed.get(box)?.hold) box.scrollTop = box.scrollHeight;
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

    const hold = followed.get(box)?.hold;
    if (box.isConnected && box.stuck !== false && !hold?.element.isConnected) box.scrollTop = box.scrollHeight;
  });
  changes.observe(box, { childList: true, subtree: true });
  const follow: Follow = { resize, changes, hold: null, off: holdClicks(box, hooks) };
  followed.set(box, follow);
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

/// Stops keeping the last clicked element in place, as a jump to the end does.
export function releaseClick(box: ChatBody) {
  const current = followed.get(box);
  if (!current?.hold) return;
  cancelAnimationFrame(current.hold.frame);
  current.hold = null;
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
      if (moved !== 0) box.scrollTop += moved;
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

  // Capture runs before the click's own handlers change the page.
  const click = (event: MouseEvent) => { const on = target(event); if (on) start(on, on.getBoundingClientRect().top); };
  // A key only holds when a handler took it, like the arrows that page a
  // card's items; the others scroll the log or type.
  const keyDown = (event: KeyboardEvent) => { const on = target(event); keyed = on && { element: on, top: on.getBoundingClientRect().top }; };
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

// A press goes to what was on screen when the user aimed. What just came or
// moved under the pointer takes none for a moment, and the second press of a
// double one never counts. A key or a screen reader names its button, so
// neither waits.
import type { MouseEvent } from "react";
import { releaseClick } from "../ui/followend.ts";
import type { ChatBody } from "../ui/turn.ts";

/// How long a card or a dialog's step takes no press after it came or moved.
const SETTLE_MS = 1000;
const timers = new WeakMap<Element, ReturnType<typeof setTimeout>>();

/// `box` came, changed or moved just now.
export function settle(box: HTMLElement) {
  clearTimeout(timers.get(box));
  box.dataset.settling = "";
  timers.set(box, setTimeout(() => { delete box.dataset.settling; }, SETTLE_MS));
}

/// Whether `box`, or what holds it, takes no press yet.
export const settling = (box: Element) => box.closest("[data-settling]") !== null;

/// Whether the press going on now began on something that took none yet.
let early = false;
// The script that writes the assistant's guide to cards loads this with no page.
if (typeof document !== "undefined") document.addEventListener("pointerdown", event => { early = event.target instanceof Element && settling(event.target); }, true);

/// `run` for a button's click, unless the press was meant for what was there before. It is told
/// whether a key made the click.
export const pressed = (run: (byKey: boolean) => void) => (event: MouseEvent<HTMLElement>) => {
  // A key's click, and a screen reader's, count no presses.
  if (event.detail > 1 || (event.detail === 1 && (early || settling(event.currentTarget)))) return;
  run(event.detail === 0);
};

/// Scrolls to `element`. A chat holds its place after a click, so it is told that this one moves it.
export function bringIntoView(element: HTMLElement) {
  const log = element.closest<ChatBody>(".dbody");
  // Nor may it go back to its end as the element grows it.
  if (log) { releaseClick(log); log.stuck = false; }
  element.scrollIntoView({ block: "nearest" });
}

/// Whether all of `button` is in view. When it is not, it is brought there, for another press: its
/// words can say what the part that was pressed does not show.
export function inView(button: HTMLElement): boolean {
  const at = button.getBoundingClientRect(), box = button.closest(".dbody, .shr-preview")?.getBoundingClientRect();
  // WebKit scrolls to whole pixels, which can cut a part of one.
  const seen = at.top >= Math.max(0, box?.top ?? 0) - 1 && at.bottom <= Math.min(innerHeight, box?.bottom ?? innerHeight) + 1 && at.left >= Math.max(0, box?.left ?? 0) - 1 && at.right <= Math.min(innerWidth, box?.right ?? innerWidth) + 1;
  if (!seen) { bringIntoView(button); settle(button); }
  return seen;
}

/// `pressed`, for a button that names whom it reaches: all of it has to be on screen, for a key too.
export const pressedInView = (run: (byKey: boolean) => void) => (event: MouseEvent<HTMLElement>) => {
  const button = event.currentTarget;
  pressed(byKey => { if (inView(button)) run(byKey); })(event);
};

/// Calls `settle` for each child of `list` that is at another place on screen than when it was last looked at.
export function settleMoved(list: HTMLElement, tops: WeakMap<Element, number>) {
  for (const child of list.children) {
    const top = child.getBoundingClientRect().top;
    if (!(child instanceof HTMLElement) || tops.get(child) === top) continue;
    tops.set(child, top);
    settle(child);
  }
}

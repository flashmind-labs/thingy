// A press goes to what was on screen when the user aimed. What just came or
// moved under the pointer takes none for a moment, and the second press of a
// double one never counts. A key or a screen reader names its button, so
// neither waits.
import type { MouseEvent } from "react";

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
document.addEventListener("pointerdown", event => { early = event.target instanceof Element && settling(event.target); }, true);

/// `run` for a button's click, unless the press was meant for what was there before. It is told
/// whether a key made the click.
export const pressed = (run: (byKey: boolean) => void) => (event: MouseEvent<HTMLElement>) => {
  // A key's click, and a screen reader's, count no presses.
  if (event.detail > 1 || (event.detail === 1 && (early || settling(event.currentTarget)))) return;
  run(event.detail === 0);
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

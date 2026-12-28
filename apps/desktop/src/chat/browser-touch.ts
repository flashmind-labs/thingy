// A finger on the server's browser page: a tap clicks, and a drag scrolls and glides on.

/// A finger that moved less than this taps.
const TAP_PX = 10;
/// Scrolling is sent at most once in this many ms.
const SCROLL_MS = 33;
/// How fast a let go page slows, and the speed, in px a ms, it stops at.
const GLIDE_MS = 325, STILL = .04;

export interface Finger {
  tap(event: PointerEvent): void;
  /// The page goes by `dx` and `dy` px, from the finger's first place.
  scroll(from: { clientX: number; clientY: number }, dx: number, dy: number): void;
}

/// Follows one finger on `target` until the returned function is called.
export function followFinger(target: HTMLElement, { tap, scroll }: Finger): () => void {
  let drag: { id: number; clientX: number; clientY: number; x: number; y: number; at: number; vx: number; vy: number; moving: boolean } | null = null;
  let dx = 0, dy = 0, sent = 0, gliding = 0;

  const flush = (from: { clientX: number; clientY: number }, now: number, must: boolean) => {
    if ((!dx && !dy) || (!must && now - sent < SCROLL_MS)) return;
    scroll(from, dx, dy);
    dx = dy = 0;
    sent = now;
  };
  const down = (event: PointerEvent) => {
    cancelAnimationFrame(gliding);
    // A second finger ends the drag and does nothing else.
    if (drag) { drag = null; return; }
    if (!event.isPrimary) return;
    drag = { id: event.pointerId, clientX: event.clientX, clientY: event.clientY, x: event.clientX, y: event.clientY, at: event.timeStamp, vx: 0, vy: 0, moving: false };
    dx = dy = 0;
    target.setPointerCapture(event.pointerId);
  };
  const move = (event: PointerEvent) => {
    if (drag?.id !== event.pointerId) return;
    if (!drag.moving && Math.hypot(event.clientX - drag.clientX, event.clientY - drag.clientY) < TAP_PX) return;
    drag.moving = true;

    const mx = drag.x - event.clientX, my = drag.y - event.clientY, ms = Math.max(event.timeStamp - drag.at, 1);
    drag.vx = drag.vx * .6 + mx / ms * .4;
    drag.vy = drag.vy * .6 + my / ms * .4;
    drag.x = event.clientX; drag.y = event.clientY; drag.at = event.timeStamp;
    dx += mx; dy += my;
    flush(drag, event.timeStamp, false);
  };
  const up = (event: PointerEvent) => {
    if (drag?.id !== event.pointerId) return;
    const done = drag;
    drag = null;
    if (!done.moving) return tap(event);

    flush(done, event.timeStamp, true);
    // A finger that rested before it left throws nothing.
    if (event.timeStamp - done.at < 80) glide(done, done.vx, done.vy);
  };
  const glide = (from: { clientX: number; clientY: number }, vx: number, vy: number) => {
    let last = performance.now();
    const step = (now: number) => {
      const ms = now - last, slower = Math.exp(-ms / GLIDE_MS);
      last = now;
      dx += vx * ms; dy += vy * ms;
      vx *= slower; vy *= slower;
      const still = Math.hypot(vx, vy) < STILL;
      flush(from, now, still);
      if (!still) gliding = requestAnimationFrame(step);
    };
    gliding = requestAnimationFrame(step);
  };
  const cancel = () => { drag = null; };
  // A press would take the focus from the field that holds the keyboard.
  const keep = (event: Event) => event.preventDefault();

  target.addEventListener("pointerdown", down);
  target.addEventListener("pointermove", move);
  target.addEventListener("pointerup", up);
  target.addEventListener("pointercancel", cancel);
  target.addEventListener("mousedown", keep);
  return () => {
    cancelAnimationFrame(gliding);
    target.removeEventListener("pointerdown", down);
    target.removeEventListener("pointermove", move);
    target.removeEventListener("pointerup", up);
    target.removeEventListener("pointercancel", cancel);
    target.removeEventListener("mousedown", keep);
  };
}

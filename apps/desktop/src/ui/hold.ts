import { useEffect, useRef, type MouseEvent, type PointerEvent } from "react";

/// How long a press lasts before it is a hold, and how far it may drift.
const HOLD_MS = 450;
const DRIFT = 9;

/// Handlers for a button that does `tap` when tapped and `hold` when pressed
/// and held. A press that moves is a scroll, and does neither.
export function useHold(tap: () => void, hold: () => void) {
  const press = useRef<{ timer: number; x: number; y: number } | null>(null);
  const held = useRef(false);
  function cancel() {
    if (press.current) window.clearTimeout(press.current.timer);
    press.current = null;
  }
  useEffect(() => cancel, []);

  function run() {
    cancel();
    held.current = true;
    hold();
  }

  return {
    onPointerDown(e: PointerEvent) {
      held.current = false;
      cancel();
      if (e.button !== 0 || !e.isPrimary) return;
      press.current = {
        timer: window.setTimeout(run, HOLD_MS),
        x: e.clientX,
        y: e.clientY,
      };
    },
    onPointerMove(e: PointerEvent) {
      const p = press.current;
      if (p && Math.hypot(e.clientX - p.x, e.clientY - p.y) > DRIFT) cancel();
    },
    onPointerUp: cancel,
    onPointerCancel: cancel,
    onPointerLeave: cancel,
    onContextMenu(e: MouseEvent) {
      e.preventDefault();
      run();
    },
    onClick(e: MouseEvent) {
      if (!held.current || e.detail === 0) tap();
      held.current = false;
    },
  };
}

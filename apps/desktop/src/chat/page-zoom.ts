import { useEffect, useState, type RefObject } from "react";

export const PAGE_ZOOM_MAX = 5;
/// How long after the last change the pages are drawn again, sharp.
const SETTLE_MS = 150;

/// Zooms the pages in `box` with two fingers, or a trackpad's pinch, about the
/// point between them. The pages stretch at once, through `--zoom`; the
/// returned zoom follows when the fingers rest.
export function usePageZoom(box: RefObject<HTMLElement | null>): number {
  const [settled, setSettled] = useState(1);

  useEffect(() => {
    const el = box.current;
    if (!el) return;
    let zoom = 1, timer: ReturnType<typeof setTimeout> | null = null;
    let pinch: { gap: number; x: number; y: number } | null = null;

    const zoomBy = (factor: number, clientX: number, clientY: number, dx = 0, dy = 0) => {
      const next = Math.min(PAGE_ZOOM_MAX, Math.max(1, zoom * factor)), grown = next / zoom;
      const rect = el.getBoundingClientRect(), x = clientX - rect.left, y = clientY - rect.top;
      const [left, top] = [(el.scrollLeft + x) * grown - x - dx, (el.scrollTop + y) * grown - y - dy];
      zoom = next;
      el.style.setProperty("--zoom", String(zoom));
      el.scrollLeft = left;
      el.scrollTop = top;
      if (timer !== null) clearTimeout(timer);
      timer = setTimeout(() => setSettled(zoom), SETTLE_MS);
    };

    const fingers = ({ touches: [a, b] }: TouchEvent) => ({ gap: Math.hypot(a.clientX - b.clientX, a.clientY - b.clientY), x: (a.clientX + b.clientX) / 2, y: (a.clientY + b.clientY) / 2 });
    const touch = (event: TouchEvent) => {
      if (event.touches.length !== 2) { pinch = null; return; }
      const now = fingers(event);
      if (event.type === "touchmove" && pinch) {
        event.preventDefault();
        if (pinch.gap > 0) zoomBy(now.gap / pinch.gap, now.x, now.y, now.x - pinch.x, now.y - pinch.y);
      }
      pinch = now;
    };
    // A trackpad's pinch comes as a wheel with Control held.
    const wheel = (event: WheelEvent) => {
      if (!event.ctrlKey) return;
      event.preventDefault();
      zoomBy(Math.exp(-event.deltaY / 100), event.clientX, event.clientY);
    };

    const active = { passive: false };
    for (const type of ["touchstart", "touchmove", "touchend", "touchcancel"] as const) el.addEventListener(type, touch, active);
    el.addEventListener("wheel", wheel, active);
    return () => {
      if (timer !== null) clearTimeout(timer);
      for (const type of ["touchstart", "touchmove", "touchend", "touchcancel"] as const) el.removeEventListener(type, touch);
      el.removeEventListener("wheel", wheel);
    };
  }, [box]);

  return settled;
}

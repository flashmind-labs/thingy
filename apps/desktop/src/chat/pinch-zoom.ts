import { useLayoutEffect, useRef } from "react";
import { pinchStep, zoomAt, type ImageView, type Touches } from "./viewer-state.ts";

/// Two fingers zoom the picture about their midpoint and one pans it while
/// zoomed; a double tap goes back to fitted. Never smaller than fitted.
export function usePinchZoom() {
  const image = useRef<HTMLImageElement>(null);

  useLayoutEffect(() => {
    const img = image.current;
    if (!img) return;
    const touches: Touches = new Map();
    let view: ImageView = { scale: 1, x: 0, y: 0, fit: true };
    const show = (next: ImageView) => {
      view = next.scale <= 1 ? { scale: 1, x: 0, y: 0, fit: true } : next;
      img.style.transform = view.fit ? "" : `translate(${view.x}px, ${view.y}px) scale(${view.scale})`;
    };

    const down = (event: PointerEvent) => {
      touches.set(event.pointerId, { x: event.clientX, y: event.clientY });
      img.setPointerCapture(event.pointerId);
    };
    const move = (event: PointerEvent) => {
      const last = touches.get(event.pointerId);
      if (!last) return;

      // The picture's place before the transform, which moves its box by `x`, `y`.
      const rect = img.getBoundingClientRect(), left = rect.left - view.x, top = rect.top - view.y;
      const step = pinchStep(touches, event.pointerId, event.clientX, event.clientY);

      if (step) show(zoomAt({ ...view, x: view.x + step.dx, y: view.y + step.dy }, step.factor, step.x - left, step.y - top));
      else if (touches.size === 1 && !view.fit) show({ ...view, x: view.x + event.clientX - last.x, y: view.y + event.clientY - last.y });
    };
    const up = (event: PointerEvent) => { touches.delete(event.pointerId); };
    const double = () => show({ scale: 1, x: 0, y: 0, fit: true });

    img.addEventListener("pointerdown", down); img.addEventListener("pointermove", move);
    img.addEventListener("pointerup", up); img.addEventListener("pointercancel", up); img.addEventListener("dblclick", double);
    return () => {
      img.removeEventListener("pointerdown", down); img.removeEventListener("pointermove", move);
      img.removeEventListener("pointerup", up); img.removeEventListener("pointercancel", up); img.removeEventListener("dblclick", double);
    };
  }, []);

  return image;
}

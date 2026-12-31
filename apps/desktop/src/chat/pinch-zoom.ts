import { useLayoutEffect, useRef } from "react";
import {
  focusOfView, pinchStep, viewForFocus, zoomAt,
  type ImageView, type NormalizedImageFocus, type Touches,
} from "./viewer-state.ts";

interface ZoomSyncDetail {
  readonly source: HTMLImageElement;
  readonly focus: NormalizedImageFocus;
}

function wheelDeltaPx(delta: number, deltaMode: number): number {
  if (deltaMode === 1) return delta * 16;
  if (deltaMode === 2) return delta * 100;
  return delta;
}

/// Two fingers or Cmd/Ctrl + scroll zoom the picture about the pointer, and one
/// finger, two-finger scroll or Space/middle-drag pans it while zoomed; double
/// click or a `thingy:zoom-reset` event goes back to fitted. Never smaller than fitted.
export function usePinchZoom() {
  const image = useRef<HTMLImageElement>(null);

  useLayoutEffect(() => {
    const img = image.current;
    if (!img) return;
    const host = img.closest<HTMLElement>(".cc-studio-pane, .cc-studio-stage, .cc-beside-body, .vi, .ph-stage") ?? img.parentElement ?? img;
    const stage = img.closest<HTMLElement>(".cc-studio-stage");
    const touches: Touches = new Map();
    let view: ImageView = { scale: 1, x: 0, y: 0, fit: true };
    let panDrag: { pointer: number; x: number; y: number } | null = null;
    let spaceHeld = false;

    const broadcastSync = () => {
      const sbs = host.closest<HTMLElement>(".cc-studio-stage.sbs");
      if (!sbs || sbs.dataset.zoomSync === "0") return;
      const boxW = img.clientWidth || img.getBoundingClientRect().width / Math.max(view.scale, 1);
      const boxH = img.clientHeight || img.getBoundingClientRect().height / Math.max(view.scale, 1);
      const focus = focusOfView(view, boxW, boxH, img.naturalWidth, img.naturalHeight);
      sbs.dispatchEvent(new CustomEvent<ZoomSyncDetail>("thingy:zoom-sync", {
        detail: { source: img, focus },
      }));
    };

    const show = (next: ImageView, emitSync = true) => {
      view = next.scale <= 1.005 ? { scale: 1, x: 0, y: 0, fit: true } : next;
      img.style.transform = view.fit ? "" : `translate(${view.x}px, ${view.y}px) scale(${view.scale})`;
      const pct = view.fit ? "100" : String(Math.round(view.scale * 100));
      if (img.dataset.zoomPct !== pct) img.dataset.zoomPct = pct;
      if (host.dataset.zoomPct !== pct) host.dataset.zoomPct = pct;
      img.dispatchEvent(new Event("thingy:zoom", { bubbles: true }));
      if (emitSync) broadcastSync();
    };

    const reset = () => show({ scale: 1, x: 0, y: 0, fit: true });

    const onStageSync = (raw: Event) => {
      if (!stage?.classList.contains("sbs") || stage.dataset.zoomSync === "0") return;
      const detail = (raw as CustomEvent<ZoomSyncDetail>).detail;
      if (!detail || detail.source === img) return;
      const boxW = img.clientWidth || img.getBoundingClientRect().width / Math.max(view.scale, 1);
      const boxH = img.clientHeight || img.getBoundingClientRect().height / Math.max(view.scale, 1);
      show(viewForFocus(detail.focus, boxW, boxH, img.naturalWidth, img.naturalHeight), false);
    };

    const wheel = (event: WheelEvent) => {
      if ((event.target as Element | null)?.closest(".cc-iedit-tools")) return;
      const dx = wheelDeltaPx(event.deltaX, event.deltaMode);
      const dy = wheelDeltaPx(event.deltaY, event.deltaMode);

      if (event.metaKey || event.ctrlKey) {
        event.preventDefault();
        const rect = img.getBoundingClientRect();
        if (rect.width <= 0 || rect.height <= 0) return;
        const left = rect.left - view.x;
        const top = rect.top - view.y;
        const factor = Math.exp(-dy * 0.0045);
        show(zoomAt(view, factor, event.clientX - left, event.clientY - top));
        return;
      }

      if (!view.fit && (dx !== 0 || dy !== 0)) {
        event.preventDefault();
        show({ ...view, x: view.x - dx, y: view.y - dy });
      }
    };

    const onKeyDown = (event: KeyboardEvent) => {
      if (event.code !== "Space") return;
      const tag = (event.target as HTMLElement | null)?.tagName;
      if (tag === "INPUT" || tag === "TEXTAREA" || (event.target as HTMLElement | null)?.isContentEditable) return;
      spaceHeld = true;
    };
    const onKeyUp = (event: KeyboardEvent) => {
      if (event.code === "Space") spaceHeld = false;
    };

    const hostDown = (event: PointerEvent) => {
      if (view.fit) return;
      if (event.button === 1 || (event.button === 0 && spaceHeld)) {
        if ((event.target as Element | null)?.closest(".cc-iedit-tools, button, input, textarea")) return;
        event.preventDefault();
        event.stopPropagation();
        host.setPointerCapture(event.pointerId);
        panDrag = { pointer: event.pointerId, x: event.clientX, y: event.clientY };
      }
    };
    const hostMove = (event: PointerEvent) => {
      if (!panDrag || panDrag.pointer !== event.pointerId) return;
      const dx = event.clientX - panDrag.x;
      const dy = event.clientY - panDrag.y;
      panDrag = { pointer: event.pointerId, x: event.clientX, y: event.clientY };
      show({ ...view, x: view.x + dx, y: view.y + dy });
    };
    const hostUp = (event: PointerEvent) => {
      if (panDrag?.pointer === event.pointerId) panDrag = null;
    };

    const down = (event: PointerEvent) => {
      touches.set(event.pointerId, { x: event.clientX, y: event.clientY });
      img.setPointerCapture(event.pointerId);
    };
    const move = (event: PointerEvent) => {
      const last = touches.get(event.pointerId);
      if (!last) return;

      const rect = img.getBoundingClientRect(), left = rect.left - view.x, top = rect.top - view.y;
      const step = pinchStep(touches, event.pointerId, event.clientX, event.clientY);

      if (step) show(zoomAt({ ...view, x: view.x + step.dx, y: view.y + step.dy }, step.factor, step.x - left, step.y - top));
      else if (touches.size === 1 && !view.fit) show({ ...view, x: view.x + event.clientX - last.x, y: view.y + event.clientY - last.y });
    };
    const up = (event: PointerEvent) => { touches.delete(event.pointerId); };

    img.dataset.zoomPct = "100";
    host.dataset.zoomPct = "100";
    host.addEventListener("wheel", wheel, { passive: false });
    host.addEventListener("pointerdown", hostDown, true);
    host.addEventListener("pointermove", hostMove, true);
    host.addEventListener("pointerup", hostUp, true);
    host.addEventListener("pointercancel", hostUp, true);
    host.addEventListener("thingy:zoom-reset", reset);
    host.addEventListener("thingy:zoom-broadcast", broadcastSync);
    stage?.addEventListener("thingy:zoom-sync", onStageSync);
    window.addEventListener("keydown", onKeyDown);
    window.addEventListener("keyup", onKeyUp);
    img.addEventListener("thingy:zoom-reset", reset);
    img.addEventListener("thingy:zoom-broadcast", broadcastSync);
    img.addEventListener("pointerdown", down); img.addEventListener("pointermove", move);
    img.addEventListener("pointerup", up); img.addEventListener("pointercancel", up); img.addEventListener("dblclick", reset);
    return () => {
      delete host.dataset.zoomPct;
      host.removeEventListener("wheel", wheel);
      host.removeEventListener("pointerdown", hostDown, true);
      host.removeEventListener("pointermove", hostMove, true);
      host.removeEventListener("pointerup", hostUp, true);
      host.removeEventListener("pointercancel", hostUp, true);
      host.removeEventListener("thingy:zoom-reset", reset);
      host.removeEventListener("thingy:zoom-broadcast", broadcastSync);
      stage?.removeEventListener("thingy:zoom-sync", onStageSync);
      window.removeEventListener("keydown", onKeyDown);
      window.removeEventListener("keyup", onKeyUp);
      img.removeEventListener("thingy:zoom-reset", reset);
      img.removeEventListener("thingy:zoom-broadcast", broadcastSync);
      img.removeEventListener("pointerdown", down); img.removeEventListener("pointermove", move);
      img.removeEventListener("pointerup", up); img.removeEventListener("pointercancel", up); img.removeEventListener("dblclick", reset);
    };
  }, []);

  return image;
}

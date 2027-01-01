// Stage outpaint preview overlay: dashed expansion frame, hatched outpaint margin zone,
// draggable N/E/S/W handles, "Interior pixels locked" badge, and aspect-ratio preset pills.
import {
  useEffect, useMemo, useRef, useState,
  type PointerEvent, type RefObject,
} from "react";
import {
  EXPAND_PRESETS, MAX_EXPAND_PADDING,
  computeExpandPaddingForPreset, computeExpandedDimensions, matchingExpandPreset,
  type ExpandPadding1000, type ExpandPreset,
} from "./image-edits-state.ts";
import type { EditFlightState } from "./image-edit-view.tsx";

export type ExpandEdge = "n" | "e" | "s" | "w";

const EXPAND_EDGES: readonly {
  dir: ExpandEdge;
  label: string;
}[] = [
  { dir: "n", label: "Expand top edge" },
  { dir: "e", label: "Expand right edge" },
  { dir: "s", label: "Expand bottom edge" },
  { dir: "w", label: "Expand left edge" },
];

const KNOWN_ASPECTS: readonly { label: string; ratio: number }[] = [
  { label: "21:9", ratio: 21 / 9 },
  { label: "16:9", ratio: 16 / 9 },
  { label: "3:2", ratio: 3 / 2 },
  { label: "4:3", ratio: 4 / 3 },
  { label: "5:4", ratio: 5 / 4 },
  { label: "1:1", ratio: 1 },
  { label: "4:5", ratio: 4 / 5 },
  { label: "3:4", ratio: 3 / 4 },
  { label: "2:3", ratio: 2 / 3 },
  { label: "9:16", ratio: 9 / 16 },
];

function formatAspectTag(width: number, height: number): string {
  if (width <= 0 || height <= 0) return "1:1";
  const ratio = width / height;
  for (const item of KNOWN_ASPECTS) {
    if (Math.abs(ratio - item.ratio) / item.ratio <= 0.018) {
      return item.label;
    }
  }
  return ratio >= 1 ? `${ratio.toFixed(2)}:1` : `1:${(1 / ratio).toFixed(2)}`;
}

function findStageImg(container: HTMLElement | null): HTMLImageElement | null {
  if (!container) return null;
  return container.querySelector<HTMLImageElement>(
    ".cc-studio-picture img, .cc-beside-picture img, .vi > img, img:not(.cc-expand-photo)",
  );
}

function formatElapsedSeconds(ms: number): string {
  const secs = Math.max(0, ms) / 1000;
  return `${secs < 10 ? "0" : ""}${secs.toFixed(1)}s`;
}

function useElapsed(startedAt: number | null): string {
  const [now, setNow] = useState(() => Date.now());
  useEffect(() => {
    if (startedAt === null) return;
    setNow(Date.now());
    const timer = setInterval(() => setNow(Date.now()), 100);
    return () => clearInterval(timer);
  }, [startedAt]);
  return startedAt === null ? "00.0s" : formatElapsedSeconds(now - startedAt);
}

export function ImageExpandOverlay({
  container,
  baseSize,
  padding,
  onChangePadding,
  flight = null,
}: {
  container: RefObject<HTMLDivElement | null>;
  baseSize: { width: number; height: number } | null;
  padding: ExpandPadding1000;
  onChangePadding(next: ExpandPadding1000): void;
  flight?: EditFlightState | null;
}) {
  const layerRef = useRef<HTMLDivElement>(null);
  const inFlight = flight !== null;
  const elapsed = useElapsed(flight?.startedAt ?? null);

  const [layerSize, setLayerSize] = useState<{ width: number; height: number } | null>(null);
  const [imgState, setImgState] = useState<{
    src: string;
    width: number;
    height: number;
  } | null>(null);
  const [draggingEdge, setDraggingEdge] = useState<ExpandEdge | null>(null);

  const activeDrag = useRef<{
    pointerId: number;
    edge: ExpandEdge;
    startX: number;
    startY: number;
    startPadding: ExpandPadding1000;
    startInnerW: number;
    startInnerH: number;
  } | null>(null);

  useEffect(() => {
    const host = container.current;
    const overlay = layerRef.current;
    if (!host || !overlay) return;

    const measure = () => {
      const box = overlay.getBoundingClientRect();
      setLayerSize(
        box.width > 0 && box.height > 0
          ? { width: box.width, height: box.height }
          : null,
      );
      const img = findStageImg(host);
      if (img && img.complete && img.naturalWidth > 0 && img.naturalHeight > 0) {
        const src = img.currentSrc || img.src;
        if (src) {
          setImgState(prev => (
            prev
            && prev.src === src
            && prev.width === img.naturalWidth
            && prev.height === img.naturalHeight
              ? prev
              : { src, width: img.naturalWidth, height: img.naturalHeight }
          ));
          return;
        }
      }
      setImgState(null);
    };

    measure();
    const ro = new ResizeObserver(measure);
    ro.observe(overlay);
    host.addEventListener("load", measure, true);
    const mo = new MutationObserver(measure);
    mo.observe(host, { childList: true, subtree: true, attributes: true, attributeFilter: ["src"] });

    return () => {
      ro.disconnect();
      mo.disconnect();
      host.removeEventListener("load", measure, true);
    };
  }, [container]);

  const effectiveBase = useMemo(() => {
    if (baseSize && baseSize.width > 0 && baseSize.height > 0) return baseSize;
    if (imgState && imgState.width > 0 && imgState.height > 0) {
      return { width: imgState.width, height: imgState.height };
    }
    return null;
  }, [baseSize, imgState]);

  const activePreset = useMemo(
    () => matchingExpandPreset(padding, effectiveBase),
    [padding, effectiveBase],
  );

  const dims = useMemo(
    () => effectiveBase
      ? computeExpandedDimensions(effectiveBase.width, effectiveBase.height, padding)
      : null,
    [effectiveBase, padding],
  );

  const layout = useMemo(() => {
    if (!layerSize || !effectiveBase) return null;
    const topInset = inFlight ? 20 : 54;
    const bottomInset = inFlight ? 66 : 40;
    const sideInset = 32;
    const availW = Math.max(80, layerSize.width - sideInset * 2);
    const availH = Math.max(80, layerSize.height - topInset - bottomInset);

    const unitsW = 1 + (padding.left + padding.right) / 1000;
    const unitsH = 1 + (padding.top + padding.bottom) / 1000;
    const totalW = effectiveBase.width * unitsW;
    const totalH = effectiveBase.height * unitsH;
    const scale = Math.min(availW / totalW, availH / totalH);

    const outerW = Math.max(24, totalW * scale);
    const outerH = Math.max(24, totalH * scale);
    const outerLeft = sideInset + (availW - outerW) / 2;
    const outerTop = topInset + (availH - outerH) / 2;
    const innerW = Math.max(12, effectiveBase.width * scale);
    const innerH = Math.max(12, effectiveBase.height * scale);
    const innerLeft = (padding.left / 1000) * innerW;
    const innerTop = (padding.top / 1000) * innerH;

    return {
      outerLeft,
      outerTop,
      outerW,
      outerH,
      innerLeft,
      innerTop,
      innerW,
      innerH,
    };
  }, [layerSize, effectiveBase, padding, inFlight]);

  const onSelectPreset = (preset: ExpandPreset) => {
    if (inFlight) return;
    onChangePadding(computeExpandPaddingForPreset(preset, effectiveBase));
  };

  const onHandleDown = (edge: ExpandEdge, event: PointerEvent<HTMLButtonElement>) => {
    if (inFlight || event.button !== 0 || !layout) return;
    event.preventDefault();
    event.stopPropagation();
    event.currentTarget.setPointerCapture(event.pointerId);
    activeDrag.current = {
      pointerId: event.pointerId,
      edge,
      startX: event.clientX,
      startY: event.clientY,
      startPadding: padding,
      startInnerW: Math.max(24, layout.innerW),
      startInnerH: Math.max(24, layout.innerH),
    };
    setDraggingEdge(edge);
  };

  const onHandleMove = (event: PointerEvent<HTMLButtonElement>) => {
    const drag = activeDrag.current;
    if (!drag || drag.pointerId !== event.pointerId) return;
    const clamp = (val: number) => Math.max(0, Math.min(MAX_EXPAND_PADDING, Math.round(val)));
    const symmetric = event.altKey;
    const start = drag.startPadding;
    let next: ExpandPadding1000 = start;

    if (drag.edge === "n") {
      const delta = ((drag.startY - event.clientY) / drag.startInnerH) * 1000;
      const top = clamp(start.top + delta);
      next = {
        ...start,
        top,
        bottom: symmetric ? clamp(start.bottom + delta) : start.bottom,
      };
    } else if (drag.edge === "s") {
      const delta = ((event.clientY - drag.startY) / drag.startInnerH) * 1000;
      const bottom = clamp(start.bottom + delta);
      next = {
        ...start,
        bottom,
        top: symmetric ? clamp(start.top + delta) : start.top,
      };
    } else if (drag.edge === "e") {
      const delta = ((event.clientX - drag.startX) / drag.startInnerW) * 1000;
      const right = clamp(start.right + delta);
      next = {
        ...start,
        right,
        left: symmetric ? clamp(start.left + delta) : start.left,
      };
    } else if (drag.edge === "w") {
      const delta = ((drag.startX - event.clientX) / drag.startInnerW) * 1000;
      const left = clamp(start.left + delta);
      next = {
        ...start,
        left,
        right: symmetric ? clamp(start.right + delta) : start.right,
      };
    }

    if (
      next.top !== padding.top
      || next.right !== padding.right
      || next.bottom !== padding.bottom
      || next.left !== padding.left
    ) {
      onChangePadding(next);
    }
  };

  const onHandleUp = (event: PointerEvent<HTMLButtonElement>) => {
    if (activeDrag.current?.pointerId !== event.pointerId) return;
    activeDrag.current = null;
    setDraggingEdge(null);
  };

  const ready = Boolean(imgState && layout);
  const aspectTag = dims ? formatAspectTag(dims.outWidth, dims.outHeight) : null;

  return <div
    ref={layerRef}
    className={`cc-expand-layer${ready ? " ready" : ""}${inFlight ? " in-flight" : ""}`}
    role="region"
    aria-label="Expand canvas outpaint preview"
  >
    <div
      className="cc-expand-toolbar"
      hidden={inFlight}
      role="group"
      aria-label="Canvas aspect ratio presets"
      onPointerDown={e => e.stopPropagation()}
    >
      {EXPAND_PRESETS.map(preset => <button
        key={preset}
        type="button"
        className="cc-expand-preset"
        aria-pressed={activePreset === preset}
        onClick={() => onSelectPreset(preset)}
      >{preset}</button>)}
    </div>

    {ready && layout && imgState && <div
      className={`cc-expand-frame${inFlight ? " in-flight" : ""}${draggingEdge ? " dragging" : ""}`}
      data-owns-touch=""
      style={{
        left: layout.outerLeft,
        top: layout.outerTop,
        width: layout.outerW,
        height: layout.outerH,
      }}
    >
      <div
        className="cc-expand-inner"
        style={{
          left: layout.innerLeft,
          top: layout.innerTop,
          width: layout.innerW,
          height: layout.innerH,
        }}
      >
        <img
          src={imgState.src}
          alt=""
          draggable={false}
          className="cc-expand-photo"
        />
        <span className="cc-expand-lock-badge" aria-label="Interior pixels locked">
          <LockClosedIcon />
          <span>Interior pixels locked</span>
        </span>
      </div>

      {dims && aspectTag && <span className="cc-expand-dim-tag">
        {`${dims.outWidth} × ${dims.outHeight} px · ${aspectTag}`}
      </span>}

      {!inFlight && EXPAND_EDGES.map(({ dir, label }) => <button
        key={dir}
        type="button"
        data-expand-handle={dir}
        aria-label={label}
        title={`${label} (hold Option to mirror)`}
        className={`cc-expand-handle cc-expand-handle-${dir}${draggingEdge === dir ? " active" : ""}`}
        onPointerDown={event => onHandleDown(dir, event)}
        onPointerMove={onHandleMove}
        onPointerUp={onHandleUp}
        onPointerCancel={onHandleUp}
      ><i aria-hidden="true" /></button>)}
    </div>}

    {inFlight && flight ? <div
      className="cc-iedit-flight"
      role="status"
      aria-live="polite"
      onPointerDown={e => e.stopPropagation()}
    >
      <span className="cc-iedit-orbit" aria-hidden="true" />
      <div className="cc-iedit-flight-copy">
        <strong>{`Generating ${flight.nextBadge}`}</strong>
        <span>{`${flight.modelLabel} · Outpaint · Interior pixels locked`}</span>
      </div>
      <time className="cc-iedit-timer">{elapsed}</time>
      <button
        type="button"
        className="cc-iedit-cancel"
        aria-label="Cancel image edit"
        title="Cancel edit (Esc)"
        onClick={flight.cancel}
      ><StopIcon /></button>
    </div> : <div className="cc-expand-hint" role="status">
      Drag N/E/S/W handles or pick a ratio · Option-drag to mirror
    </div>}
  </div>;
}

function LockClosedIcon() {
  return <svg width="11" height="11" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2.3" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true">
    <rect x="4" y="11" width="16" height="10" rx="2.5" />
    <path d="M8 11V7a4 4 0 0 1 8 0v4" />
  </svg>;
}

function StopIcon() {
  return <svg width="12" height="12" viewBox="0 0 24 24" fill="currentColor" aria-hidden="true">
    <rect x="5" y="5" width="14" height="14" rx="2.5" />
  </svg>;
}

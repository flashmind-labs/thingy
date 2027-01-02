// Draggable before/after split curtain and `\` hold-to-peek for Image Studio and Viewer.
import {
  useEffect, useLayoutEffect, useRef, useState,
  type KeyboardEvent as ReactKeyboardEvent, type PointerEvent as ReactPointerEvent,
} from "react";
import type { ViewerPic } from "./media.ts";
import { ViewerImage } from "./viewer-view.tsx";

const DEFAULT_WIPE_PCT = 50;
const KEY_STEP_PCT = 5;
const KEY_FAST_STEP_PCT = 10;

export interface ImageWipeCurtainProps {
  readonly beforePic: ViewerPic;
  readonly afterPic: ViewerPic;
  readonly beforeKey: string;
  readonly afterKey: string;
  readonly beforeBadge: string;
  readonly afterBadge: string;
  readonly peeking: boolean;
}

function clampPct(value: number): number {
  if (!Number.isFinite(value)) return DEFAULT_WIPE_PCT;
  return Math.min(100, Math.max(0, value));
}

function isEditableElement(node: EventTarget | null): boolean {
  if (!(node instanceof HTMLElement)) return false;
  const tag = node.tagName;
  return tag === "INPUT" || tag === "TEXTAREA" || tag === "SELECT" || node.isContentEditable;
}

/// Holds `\` (when focus is outside text inputs) to temporarily peek at the full `Before` image.
export function useHoldToPeek(enabled: boolean): boolean {
  const [peeking, setPeeking] = useState(false);

  useEffect(() => {
    if (!enabled) {
      setPeeking(false);
      return;
    }

    const onKeyDown = (event: globalThis.KeyboardEvent) => {
      if (event.key !== "\\" || event.metaKey || event.ctrlKey || event.altKey) return;
      if (isEditableElement(event.target) || isEditableElement(document.activeElement)) return;

      event.preventDefault();
      setPeeking(true);
    };

    const onKeyUp = (event: globalThis.KeyboardEvent) => {
      if (event.key === "\\" || event.code === "Backslash") {
        setPeeking(false);
      }
    };

    const release = () => setPeeking(false);

    window.addEventListener("keydown", onKeyDown);
    window.addEventListener("keyup", onKeyUp);
    window.addEventListener("blur", release);
    return () => {
      setPeeking(false);
      window.removeEventListener("keydown", onKeyDown);
      window.removeEventListener("keyup", onKeyUp);
      window.removeEventListener("blur", release);
    };
  }, [enabled]);

  return enabled && peeking;
}

/// Temporary full-frame `Before` layer mounted over the active image while `\` is held,
/// keeping the active `<ViewerImage>` mounted underneath so its zoom and pan stay intact.
export function ImagePeekLayer({
  beforePic,
  beforeKey,
  beforeBadge,
}: {
  readonly beforePic: ViewerPic;
  readonly beforeKey: string;
  readonly beforeBadge: string;
}) {
  const layerRef = useRef<HTMLDivElement>(null);
  const [loadingFull, setLoadingFull] = useState(false);

  useLayoutEffect(() => {
    const host = layerRef.current?.closest<HTMLElement>(".cc-studio-pane, .vi") ?? null;
    host?.dispatchEvent(new Event("thingy:zoom-broadcast"));
  }, [beforeKey]);

  return <div ref={layerRef} className="cc-wipe-peek" data-wipe-role="peek">
    <ViewerImage key={beforeKey} picture={beforePic} preferFull onLoadingFullChange={setLoadingFull} />
    <span className="cc-wipe-pill before" role="status">{`Before · ${beforeBadge}`}</span>
    {loadingFull && <span className="cc-wipe-loading before">Loading full res…</span>}
  </div>;
}

export function ImageWipeCurtain({
  beforePic,
  afterPic,
  beforeKey,
  afterKey,
  beforeBadge,
  afterBadge,
  peeking,
}: ImageWipeCurtainProps) {
  const [wipePct, setWipePct] = useState(DEFAULT_WIPE_PCT);
  const [dragging, setDragging] = useState(false);
  const [zoomPct, setZoomPct] = useState(100);
  const [beforeLoadingFull, setBeforeLoadingFull] = useState(false);
  const [afterLoadingFull, setAfterLoadingFull] = useState(false);
  const stageRef = useRef<HTMLDivElement>(null);
  const afterLayerRef = useRef<HTMLDivElement>(null);
  const curtainRef = useRef<HTMLDivElement>(null);
  const handleRef = useRef<HTMLDivElement>(null);
  const dragPointerRef = useRef<number | null>(null);
  const stageBoundsRef = useRef<{ left: number; width: number } | null>(null);
  const livePctRef = useRef(DEFAULT_WIPE_PCT);
  const rafRef = useRef<number | null>(null);
  const peekingRef = useRef(peeking);
  peekingRef.current = peeking;

  useEffect(() => {
    const host = stageRef.current?.closest<HTMLElement>(".cc-studio-pane, .vi") ?? null;
    if (!host) return;

    const readZoom = () => {
      const pct = Number(host.dataset.zoomPct || "100");
      setZoomPct(Number.isFinite(pct) && pct > 0 ? pct : 100);
    };

    readZoom();
    host.addEventListener("thingy:zoom", readZoom);
    return () => host.removeEventListener("thingy:zoom", readZoom);
  }, []);

  useEffect(() => () => {
    if (rafRef.current !== null) {
      cancelAnimationFrame(rafRef.current);
      rafRef.current = null;
    }
  }, []);

  const paintDomPct = (pct: number) => {
    const shown = peekingRef.current ? 100 : pct;
    if (afterLayerRef.current) {
      afterLayerRef.current.style.clipPath = `inset(0 0 0 ${shown}%)`;
    }
    if (curtainRef.current) {
      curtainRef.current.style.left = `${pct}%`;
    }
    if (handleRef.current) {
      const rounded = Math.round(pct);
      handleRef.current.setAttribute("aria-valuenow", String(rounded));
      handleRef.current.setAttribute("aria-valuetext", `${rounded}% ${beforeBadge}, ${100 - rounded}% ${afterBadge}`);
    }
  };

  useLayoutEffect(() => {
    livePctRef.current = wipePct;
    paintDomPct(wipePct);
  }, [wipePct, peeking, beforeBadge, afterBadge]);

  const measureStageBounds = () => {
    const stage = stageRef.current;
    if (!stage) return null;
    const rect = stage.getBoundingClientRect();
    if (rect.width <= 0) return null;
    const bounds = { left: rect.left, width: rect.width };
    stageBoundsRef.current = bounds;
    return bounds;
  };

  const scheduleDragPct = (clientX: number, immediate: boolean) => {
    const bounds = stageBoundsRef.current ?? measureStageBounds();
    if (!bounds) return;

    const next = clampPct(((clientX - bounds.left) / bounds.width) * 100);
    livePctRef.current = next;

    if (immediate) {
      if (rafRef.current !== null) {
        cancelAnimationFrame(rafRef.current);
        rafRef.current = null;
      }
      paintDomPct(next);
      return;
    }

    if (rafRef.current === null) {
      rafRef.current = requestAnimationFrame(() => {
        rafRef.current = null;
        paintDomPct(livePctRef.current);
      });
    }
  };

  const onCurtainPointerDown = (event: ReactPointerEvent<HTMLDivElement>) => {
    if (event.button !== 0) return;

    event.preventDefault();
    event.stopPropagation();
    dragPointerRef.current = event.pointerId;
    measureStageBounds();
    setDragging(true);
    try {
      event.currentTarget.setPointerCapture(event.pointerId);
    } catch {
      // Synthetic pointer events in headless tests may not have an active pointer id.
    }
    handleRef.current?.focus({ preventScroll: true });
    scheduleDragPct(event.clientX, true);
  };

  const onCurtainPointerMove = (event: ReactPointerEvent<HTMLDivElement>) => {
    if (dragPointerRef.current !== event.pointerId) return;

    event.preventDefault();
    scheduleDragPct(event.clientX, false);
  };

  const onCurtainPointerEnd = (event: ReactPointerEvent<HTMLDivElement>) => {
    if (dragPointerRef.current !== event.pointerId) return;

    dragPointerRef.current = null;
    stageBoundsRef.current = null;
    if (rafRef.current !== null) {
      cancelAnimationFrame(rafRef.current);
      rafRef.current = null;
    }
    paintDomPct(livePctRef.current);
    setDragging(false);
    setWipePct(livePctRef.current);
  };

  const onHandleKeyDown = (event: ReactKeyboardEvent<HTMLDivElement>) => {
    const step = event.shiftKey ? KEY_FAST_STEP_PCT : KEY_STEP_PCT;

    if (event.key === "ArrowLeft") {
      event.preventDefault();
      event.stopPropagation();
      setWipePct(prev => clampPct(prev - step));
      return;
    }

    if (event.key === "ArrowRight") {
      event.preventDefault();
      event.stopPropagation();
      setWipePct(prev => clampPct(prev + step));
      return;
    }

    if (event.key === "Home") {
      event.preventDefault();
      event.stopPropagation();
      setWipePct(0);
      return;
    }

    if (event.key === "End") {
      event.preventDefault();
      event.stopPropagation();
      setWipePct(100);
    }
  };

  const effectivePct = peeking ? 100 : wipePct;
  const roundedPct = Math.round(wipePct);

  return <div ref={stageRef} className="cc-wipe-stage" data-peeking={peeking ? "1" : "0"}>
    <div className="cc-wipe-layer before" data-wipe-role="before">
      <ViewerImage key={beforeKey} picture={beforePic} preferFull onLoadingFullChange={setBeforeLoadingFull} />
    </div>
    <div
      ref={afterLayerRef}
      className="cc-wipe-layer after"
      data-wipe-role="after"
      style={{ clipPath: `inset(0 0 0 ${effectivePct}%)` }}
    >
      <ViewerImage key={afterKey} picture={afterPic} preferFull onLoadingFullChange={setAfterLoadingFull} />
    </div>

    <span className="cc-wipe-pill before">{`Before · ${beforeBadge}`}</span>
    {beforeLoadingFull && <span className="cc-wipe-loading before">Loading full res…</span>}
    {!peeking && <span className="cc-wipe-pill after">{`After · ${afterBadge}`}</span>}
    {!peeking && afterLoadingFull && <span className="cc-wipe-loading after">Loading full res…</span>}

    {!peeking && <div
      ref={curtainRef}
      className={`cc-wipe-curtain${dragging ? " dragging" : ""}`}
      style={{ left: `${wipePct}%` }}
      onPointerDown={onCurtainPointerDown}
      onPointerMove={onCurtainPointerMove}
      onPointerUp={onCurtainPointerEnd}
      onPointerCancel={onCurtainPointerEnd}
    >
      <span className="cc-wipe-line" aria-hidden="true" />
      <div
        ref={handleRef}
        className="cc-wipe-handle"
        role="slider"
        tabIndex={0}
        aria-label={`Before and after wipe (${beforeBadge} vs ${afterBadge})`}
        aria-valuemin={0}
        aria-valuemax={100}
        aria-valuenow={roundedPct}
        aria-valuetext={`${roundedPct}% ${beforeBadge}, ${100 - roundedPct}% ${afterBadge}`}
        onKeyDown={onHandleKeyDown}
      >
        <WipeHandleIcon />
      </div>
    </div>}

    {zoomPct > 100 && <button
      type="button"
      className="cc-iedit-zoom"
      aria-label={`Reset zoom from ${zoomPct}%`}
      title="Reset zoom to 100%"
      onClick={() => stageRef.current?.closest<HTMLElement>(".cc-studio-pane, .vi")?.dispatchEvent(new CustomEvent("thingy:zoom-reset"))}
    ><span>{`${zoomPct}%`}</span><WipeResetZoomIcon /></button>}
  </div>;
}

function WipeHandleIcon() {
  return <svg width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2.1" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true">
    <path d="M12 4v16" />
    <path d="m8 8-4 4 4 4" />
    <path d="m16 8 4 4-4 4" />
  </svg>;
}

function WipeResetZoomIcon() {
  return <svg width="12" height="12" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2.1" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true">
    <path d="M4 9V4h5M20 9V4h-5M4 15v5h5M20 15v5h-5" />
  </svg>;
}

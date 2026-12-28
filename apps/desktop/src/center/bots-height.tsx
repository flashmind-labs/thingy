// How tall the sidebar's Bots section is: dragged on its top edge, moved with
// the arrow keys there, and kept between launches. Until then, and after a
// double-click, it follows the chats above it.
import { useEffect, useLayoutEffect, useRef, useState } from "react";
import { dragHandle } from "../ui/drag.ts";

const BOTS_HEIGHT = "thingy.botsHeight";
/// The least each section keeps: its heading and a row or two. center.css has the same.
const BOTS_MIN = 60;
const CHATS_MIN = 90;
const STEP = 16;
/// A press that moves less than this is a click, not a drag.
const DRAG_PX = 4;

function load(): number | null {
  try {
    const height = Number(localStorage.getItem(BOTS_HEIGHT));
    return Number.isFinite(height) && height >= BOTS_MIN ? height : null;
  } catch { return null; }
}

function save(height: number | null) {
  try {
    if (height === null) localStorage.removeItem(BOTS_HEIGHT);
    else localStorage.setItem(BOTS_HEIGHT, String(height));
  } catch { /* Kept for this launch only. */ }
}

/// The section's height now, down to the list's end, and the most it may have.
function measure(grip: HTMLElement): { height: number; max: number } | null {
  const bots = grip.parentElement, list = grip.closest<HTMLElement>(".cc-side-list");
  if (!bots || !list) return null;

  const end = list.getBoundingClientRect().bottom - parseFloat(getComputedStyle(list).paddingBottom);
  const top = bots.getBoundingClientRect().top;
  const chats = bots.previousElementSibling?.getBoundingClientRect() ?? null;
  const spare = chats ? chats.height - CHATS_MIN : 0;
  return { height: end - top, max: Math.max(BOTS_MIN, end - top + spare) };
}

const clamp = (height: number, max: number) => Math.round(Math.min(max, Math.max(BOTS_MIN, height)));

/// The grip on the Bots section's top edge. It sizes the section through the list it sits in.
export function BotsGrip() {
  const grip = useRef<HTMLDivElement>(null);
  const [height, setHeight] = useState(load);

  useLayoutEffect(() => {
    const list = grip.current?.closest<HTMLElement>(".cc-side-list");
    if (!list) return;
    list.classList.toggle("bots-sized", height !== null);
    if (height === null) list.style.removeProperty("--bots-h");
    else list.style.setProperty("--bots-h", `${height}px`);
  }, [height]);

  useEffect(() => {
    const el = grip.current;
    if (!el) return;
    dragHandle(el, e => {
      const start = measure(el), from = e.clientY;
      if (!start) return;
      let moved = false, last = start.height;
      return {
        move: ev => {
          moved ||= Math.abs(ev.clientY - from) >= DRAG_PX;
          if (!moved) return;
          last = clamp(start.height + from - ev.clientY, start.max);
          setHeight(last);
        },
        end: () => { if (moved) save(last); },
      };
    });
  }, []);

  const set = (next: number | null) => { setHeight(next); save(next); };
  return <div ref={grip} className="cc-bots-grip" role="separator" aria-orientation="horizontal" aria-label="Resize the bots" title="Drag to resize, double-click to reset" tabIndex={0}
    aria-valuenow={height ?? BOTS_MIN} aria-valuetext={height === null ? "Automatic" : undefined} aria-valuemin={BOTS_MIN} aria-valuemax={Math.max(window.innerHeight, height ?? 0)}
    onDoubleClick={() => set(null)}
    onKeyDown={e => {
      const step = e.key === "ArrowUp" ? STEP : e.key === "ArrowDown" ? -STEP : 0;
      const now = step ? measure(e.currentTarget) : null;
      if (!now) return;
      // The page's own arrow keys are for its lists, not for this.
      e.preventDefault();
      e.stopPropagation();
      set(clamp(now.height + step, now.max));
    }} />;
}

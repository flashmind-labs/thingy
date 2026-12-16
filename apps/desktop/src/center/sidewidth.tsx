// The command center's sidebar width: dragged on its right edge, moved with
// the arrow keys there, reset by a double-click, and kept between launches.
import { useEffect, useLayoutEffect, useRef, useState } from "react";
import { SIDE_DEFAULT, SIDE_MAX, SIDE_MIN, clampWidth } from "../ui/appearance-state.ts";
import { dragHandle } from "../ui/drag.ts";
import { setSideWidth as save, sideWidth as load } from "../ui/skin.ts";

const SIDE_STEP = 16;

/// The grip on the sidebar's right edge. It sets `--side-w` on the window it sits in.
export function SideGrip() {
  const grip = useRef<HTMLDivElement>(null);
  const [width, setWidth] = useState(load);
  const current = useRef(width);
  current.current = width;

  useLayoutEffect(() => { grip.current?.parentElement?.style.setProperty("--side-w", `${width}px`); }, [width]);

  useEffect(() => {
    const el = grip.current, win = el?.parentElement;
    if (!el || !win) return;
    dragHandle(el, e => {
      const from = e.clientX, start = current.current;
      win.classList.add("resizing");
      return {
        move: ev => setWidth(clampWidth(start + ev.clientX - from)),
        end: () => { win.classList.remove("resizing"); save(current.current); },
      };
    });
  }, []);

  const set = (w: number) => { setWidth(w); save(w); };
  return <div ref={grip} className="cc-grip" id="side-grip" role="separator" aria-orientation="vertical" aria-label="Resize the sidebar" tabIndex={0}
    aria-valuenow={width} aria-valuemin={SIDE_MIN} aria-valuemax={SIDE_MAX}
    onDoubleClick={() => set(SIDE_DEFAULT)}
    onKeyDown={e => {
      const step = e.key === "ArrowLeft" ? -SIDE_STEP : e.key === "ArrowRight" ? SIDE_STEP : 0;
      if (!step) return;
      // The page's own arrow keys are for its lists, not for this.
      e.preventDefault();
      e.stopPropagation();
      set(clampWidth(width + step));
    }} />;
}

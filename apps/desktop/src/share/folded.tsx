// Text that has to show whole before its button works. It stands folded under a button that says
// how much more there is, or whole when it fits.
import { useLayoutEffect, useRef, useState, type ReactNode } from "react";
import { settle } from "./steady.ts";

interface Props {
  /// What the text belongs to, for finding it and the button that opens it.
  id: string;
  className: string;
  /// The card around it, which settles as its buttons move.
  holder: string;
  /// Changes when the text does.
  content: unknown;
  /// Told whether all of it shows. It keeps its identity while the text is the same.
  whole(all: boolean): void;
  children: ReactNode;
}

export function Folded({ id, className, holder, content, whole, children }: Props) {
  const box = useRef<HTMLDivElement>(null);
  const [open, setOpen] = useState(false), [hidden, setHidden] = useState(0);

  // The card came, or its buttons moved up to where the one that opened it was.
  useLayoutEffect(() => { const card = box.current?.closest<HTMLElement>(holder); if (card) settle(card); }, [holder, id, open]);

  useLayoutEffect(() => {
    const el = box.current;
    if (!el) return;
    if (open) { whole(true); return () => whole(false); }

    // By what is drawn, so a long line counts the lines it takes at this width.
    const measure = () => {
      const more = el.scrollHeight - el.clientHeight, lines = more > 1 ? Math.max(1, Math.ceil(more / parseFloat(getComputedStyle(el).lineHeight))) : 0;
      setHidden(lines);
      // One not on screen has no size to go by.
      whole(el.clientHeight > 0 && lines === 0);
    };
    measure();
    const resized = new ResizeObserver(measure);
    resized.observe(el);
    return () => { resized.disconnect(); whole(false); };
  }, [id, open, content, whole]);

  return <>
    <div className={`${className}${open ? "" : " folded"}`} ref={box} tabIndex={-1} data-whole={id}>{children}</div>
    {!open && hidden > 0 && <button type="button" className="dbtn dshow-all" data-show-all={id} onClick={() => { setOpen(true); box.current?.focus({ preventScroll: true }); }}>{`Show all (${hidden} more ${hidden === 1 ? "line" : "lines"})`}</button>}
  </>;
}

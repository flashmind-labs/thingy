import { useEffect, useLayoutEffect, useRef, useState, type CSSProperties, type ReactNode } from "react";
import { reason } from "./format.ts";
import { useLayer } from "./parts.ts";
import type { ConfirmOptions, RenameOptions } from "./menu.ts";

/// Where a menu opens: at a click, or above the button that opened it.
export type MenuPlace = { x: number; y: number } | HTMLElement;

/// The box of a menu at `at`, kept inside the window. A click outside it, leaving
/// the window or a scroll closes it; Esc also gives focus back. One above a button
/// follows it instead, as when a phone's keyboard closes under both.
export function MenuBox({ at, close, escape, children }: { at: MenuPlace; close(): void; escape(): void; children?: ReactNode }) {
  const menuBox = useRef<HTMLDivElement>(null);
  const [place, setPlace] = useState<CSSProperties>({});
  useLayoutEffect(() => {
    const box = menuBox.current;
    if (!box) return;

    const fit = () => {
      const r = box.getBoundingClientRect();
      const inside = (x: number) => Math.max(4, Math.min(x, innerWidth - r.width - 4));
      if (at instanceof HTMLElement) {
        // Held by its bottom edge, so it grows up from the button as its lines land.
        const button = at.getBoundingClientRect(), left = inside(button.left), bottom = innerHeight - button.top + 6;
        return setPlace(was => was.left === left && was.bottom === bottom ? was : { left, bottom });
      }
      const left = inside(at.x), top = Math.max(4, Math.min(at.y, innerHeight - r.height - 4));
      setPlace(was => was.left === left && was.top === top ? was : { left, top });
    };
    fit();

    // Lines can land after this pass, and a wider list must still fit.
    const resized = new ResizeObserver(fit);
    resized.observe(box);
    if (at instanceof HTMLElement && at.parentElement) resized.observe(at.parentElement);
    window.addEventListener("resize", fit);
    return () => { resized.disconnect(); window.removeEventListener("resize", fit); };
  }, [at, children]);
  useLayer(true, escape);
  useEffect(() => {
    const by = at instanceof HTMLElement ? at : null;
    const away = (event: MouseEvent) => { if (!(event.target instanceof Node) || !menuBox.current?.contains(event.target) && !by?.contains(event.target)) close(); };
    const keys = (event: KeyboardEvent) => {
      if (event.key !== "Escape") return;
      escape();
      event.preventDefault();
      event.stopImmediatePropagation();
    };
    window.addEventListener("mousedown", away, true);
    window.addEventListener("keydown", keys, true);
    window.addEventListener("blur", close);
    // Scrolling closes the menu, but not the scroll that brought the tapped
    // button into view, which lands in the next frame (the phone header).
    const frame = requestAnimationFrame(() => { if (!by) window.addEventListener("scroll", close, true); });
    return () => {
      cancelAnimationFrame(frame);
      window.removeEventListener("mousedown", away, true);
      window.removeEventListener("keydown", keys, true);
      window.removeEventListener("blur", close);
      window.removeEventListener("scroll", close, true);
    };
  }, [at, close, escape]);

  return <div className="cc-menu" ref={menuBox} style={place}>{children}</div>;
}

export function ConfirmView({ options, close, pending }: { options: ConfirmOptions; close(): void; pending(value: boolean): void }) {
  const [busy, setBusy] = useState(false), [ticked, setTicked] = useState(false);
  const [error, setError] = useState<string | null>(null), [result, setResult] = useState<string | null>(null);
  const action = useRef<HTMLButtonElement>(null), currentTick = useRef(false);
  useLayoutEffect(() => { action.current?.focus(); }, []);
  const run = async () => {
    if (busy) return;
    pending(true); setBusy(true); setError(null);
    try {
      const response = await options.run(ticked);
      pending(false); setBusy(false);
      if (currentTick.current && typeof response === "string" && response) setResult(response);
      else close();
    } catch (failure) {
      pending(false); setBusy(false); setError(reason(failure));
    }
  };
  if (result !== null) return <><Heading title={options.title} /><div className="am-msg">{result}</div><div className="gp-foot"><button type="button" className="dbtn" onClick={close}>Close</button></div></>;
  const note = ticked && options.tick ? options.tick.note : options.note;
  return <><Heading title={options.title} /><div className="am-msg">{options.text}</div>{options.tick && <label className="am-sub am-tick"><input type="checkbox" checked={ticked} onChange={event => { currentTick.current = event.currentTarget.checked; setTicked(currentTick.current); }} />{options.tick.label}</label>}<div className="am-sub" hidden={!note}>{note}</div><div className="am-msg bad" hidden={error === null}>{error}</div><div className="gp-foot"><button type="button" className="dbtn quiet" onClick={close}>Cancel</button><button ref={action} type="button" className="dbtn warn" disabled={busy} onClick={() => { void run(); }}>{options.action}</button></div></>;
}

export function RenameView({ options, close, pending }: { options: RenameOptions; close(): void; pending(value: boolean): void }) {
  const [text, setText] = useState(options.value), [busy, setBusy] = useState(false), [error, setError] = useState<string | null>(null);
  const field = useRef<HTMLInputElement>(null);
  useLayoutEffect(() => { field.current?.focus(); field.current?.select(); }, []);
  const save = async () => {
    const value = text.trim();
    if (busy) return;
    if (!value || value === options.value) return close();
    pending(true); setBusy(true); setError(null);
    try {
      await options.run(value);
      pending(false); setBusy(false); close();
    } catch (failure) {
      pending(false); setBusy(false); setError(reason(failure));
    }
  };
  return <><Heading title={options.title} /><div className="am-line"><input ref={field} className="gp-field" value={text} spellCheck={false} onChange={event => setText(event.currentTarget.value)} onKeyDown={event => { if (event.key === "Enter" && !event.nativeEvent.isComposing) { event.preventDefault(); void save(); } }} /></div><div className="am-msg bad" hidden={error === null}>{error}</div><div className="gp-foot"><button type="button" className="dbtn quiet" onClick={close}>Cancel</button><button type="button" className="dbtn pri" disabled={busy} onClick={() => { void save(); }}>Save</button></div></>;
}

function Heading({ title }: { title: string }) { return <div className="am-head"><b>{title}</b><kbd>esc</kbd></div>; }

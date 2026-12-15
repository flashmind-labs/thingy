import { useEffect, useLayoutEffect, useRef, useState } from "react";
import { invoke, listen } from "../ui/tauri.ts";
import { ZOOMED } from "../ui/zoom-state.ts";
import { panelLines, readPanelView, type PanelLines, type PanelView, type ThingyLine, type YouLine } from "./panel-state.ts";

type LiveEvent = { kind: "view" } | { kind: "sent"; text: string } | { kind: "left" } | { kind: "toast"; text: string } | { kind: "level" | "soon" | "approval" | "answered" | "withdrawn" };
const ignore = () => {};
/// How long a toast stands in for Thingy's line.
const TOAST_MS = 1600;

/// The live panel's window: the two lines, and a way out. Nothing in it takes the keyboard, and only the leave
/// button acts, so a click on it leaves live mode running.
export function LivePanel() {
  const [view, setView] = useState<PanelView | null>(null);
  const [said, setSaid] = useState("");
  const [toast, setToast] = useState<string | null>(null);
  const root = useRef<HTMLDivElement>(null);

  useEffect(() => {
    let closed = false, timer: ReturnType<typeof setTimeout> | null = null;
    const stops: (() => void)[] = [];
    const register = (promise: Promise<() => void>) => { void promise.then(stop => { if (closed) stop(); else stops.push(stop); }).catch(ignore); };
    register(listen<LiveEvent>("live", ({ payload: event }) => {
      switch (event.kind) {
        case "view": { const next = readPanelView(event); if (next) setView(next); return; }
        case "sent": return setSaid(event.text);
        case "left": setView(null); setSaid(""); setToast(null); return;
        case "toast":
          setToast(event.text);
          if (timer !== null) clearTimeout(timer);
          timer = setTimeout(() => setToast(null), TOAST_MS);
          return;
        default: return;
      }
    }));
    // Opened after live mode started: Rust sends the view again.
    void invoke("live_panel_ready").catch(ignore);
    return () => { closed = true; stops.forEach(stop => stop()); if (timer !== null) clearTimeout(timer); };
  }, []);

  // The window is as tall as the panel, so the screen around it keeps its clicks.
  useLayoutEffect(() => {
    const box = root.current;
    if (!box) return;
    const fit = () => void invoke("fit_live_panel", { height: Math.ceil(box.getBoundingClientRect().height) }).catch(ignore);
    const sizer = new ResizeObserver(fit);
    sizer.observe(box);
    // A new zoom sizes the window again at the same page height.
    window.addEventListener(ZOOMED, fit);
    return () => { sizer.disconnect(); window.removeEventListener(ZOOMED, fit); };
  }, []);

  return <div ref={root} className="lpwrap">{view && <Panel lines={panelLines(view, said)} toast={toast} />}</div>;
}

export function Panel({ lines, toast }: { lines: PanelLines; toast: string | null }) {
  return <div className={`lp ${lines.mode}`} id="panel" role="region" aria-label="Live mode">
    <span className="lpdot" aria-hidden="true" />
    <div className="lprows">
      {lines.you.kind !== "none" && <div className="lprow you" id="you" aria-live="polite"><span className="lpwho">You</span><You line={lines.you} /></div>}
      <div className="lprow thingy" id="thingy" aria-live="polite"><span className="lpwho">Thingy</span>{toast ? <span className="lptext toast"><span>{toast}</span></span> : <Thingy line={lines.thingy} />}</div>
    </div>
    <button className="lpx" id="leave" aria-label="Leave live mode" title="Leave live mode" onClick={() => void invoke("leave_live_panel").catch(ignore)}><CloseIcon /></button>
  </div>;
}

function You({ line }: { line: YouLine }) {
  switch (line.kind) {
    case "hint": return <span className="lptext ph">{line.text}</span>;
    case "hearing": return <span className="lptext">{line.words}{line.partial && <span className="pt">{line.partial}</span>}</span>;
    case "said": return <span className="lptext said">{line.text}</span>;
    case "none": return null;
  }
}

function Thingy({ line }: { line: ThingyLine }) {
  switch (line.kind) {
    case "none": return <span className="lptext ph">…</span>;
    case "thinking": return <span className="lptext step"><i className="lpspin" /><span>Thinking</span></span>;
    case "step": return <span className="lptext step"><i className="lpspin" /><span>{line.text}</span></span>;
    case "reply": return <span className={`lptext${line.streaming ? " live" : ""}`}>{line.text}</span>;
    case "waiting": return <span className="lptext step"><span>Waiting for your OK</span></span>;
  }
}

function CloseIcon() { return <svg width="10" height="10" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="3" strokeLinecap="round"><path d="M6 6l12 12M18 6L6 18" /></svg>; }

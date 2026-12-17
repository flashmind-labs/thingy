import { useEffect, useReducer, type CSSProperties } from "react";
import { AvatarFace } from "../ui/avatar.tsx";
import { invoke } from "../ui/tauri.ts";
import { IDLE, STRIP_PAUSED_LINE, type Part, type Place, type Shown, type Spot, type Work, goalLine, placeLine, readWork, step } from "./overlay-state.ts";

const ignore = () => {};

/// One of the overlay's windows: the ring over the whole screen, or the strip with Stop.
export function Overlay({ part }: { part: Part }) {
  const [shown, apply] = useReducer(step, IDLE);

  useEffect(() => {
    let closed = false;
    let stop: (() => void) | null = null;
    // The app sends work to each overlay window by its label, so only this window's events count.
    void window.__TAURI__.webviewWindow.getCurrentWebviewWindow().listen<unknown>("desktop-work", ({ payload }) => {
      const work = readWork(payload);
      if (work) apply(work);
    }).then(unlisten => { if (closed) unlisten(); else stop = unlisten; }).catch(ignore);
    // A page that loads while the assistant works catches up.
    void invoke<string | null>("desktop_work").then(goal => {
      if (!closed && typeof goal === "string") apply({ kind: "begin", goal } satisfies Work);
    }).catch(ignore);
    return () => { closed = true; stop?.(); };
  }, []);

  if (shown.kind === "idle") return null;
  return part === "ring" ? <Ring shown={shown} /> : <Strip goal={shown.goal} paused={shown.paused} place={shown.place} />;
}

type Working = Extract<Shown, { kind: "working" }>;

const at = (spot: Spot): CSSProperties => ({ transform: `translate(${spot.x}px, ${spot.y}px)` });

/// A glow round the screen's edge, and a ring where the assistant last clicked or scrolled.
function Ring({ shown }: { shown: Working }) {
  return <>
    <div className="wedge" aria-hidden="true" />
    {shown.spot && <div className="wspot" id="spot" style={at(shown.spot)} aria-hidden="true">
      <span key={shown.pointed} className="wpop" /><span className="wdot" />
    </div>}
  </>;
}

/// What the assistant is working on, and where when in the background, or that it waits while the user took over
/// with Continue, and Stop.
function Strip({ goal, paused, place }: { goal: string; paused: boolean; place: Place }) {
  const where = placeLine(place);
  return <div className="wstrip" id="strip" role="status">
    <AvatarFace mood="thinking" className="wface" />
    <div className="wtext"><small id="place">{paused ? STRIP_PAUSED_LINE : where ? `${where}, Thingy is working on:` : "Thingy is working on:"}</small><b title={goal}>{goalLine(goal)}</b></div>
    {paused
      ? <button type="button" className="dbtn wgo" id="go-on" onClick={() => void invoke("desktop_go_on").catch(ignore)}>Continue</button>
      : <span className="whint" aria-hidden="true"><kbd>esc</kbd><kbd>esc</kbd></span>}
    <button type="button" className="dbtn warn wstop" id="stop" onClick={() => void invoke("desktop_stop").catch(ignore)}>Stop</button>
  </div>;
}

// Talk in the prompt: the button that starts it, and over the field what it
// hears, with the microphone's button and End.
import { useEffect, useLayoutEffect, useRef } from "react";
import { useStore } from "zustand";
import { openMenuBy } from "../ui/menu.ts";
import { MOBILE } from "../ui/platform.ts";
import { invoke } from "../ui/tauri.ts";
import { clearTalkError, endTalk, failTalk, muteTalk, startTalk, talk, talking } from "./talk.ts";
import type { Talk } from "./talk-state.ts";

const WAVE = <svg width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2.4" strokeLinecap="round" aria-hidden="true"><path d="M4 10v4M9 6v12M14 3v18M19 8v8" /></svg>;
const MIC = <svg width="17" height="17" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2.2" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true"><rect x="9" y="3" width="6" height="11" rx="3" /><path d="M5 11a7 7 0 0 0 14 0M12 18v3" /></svg>;
const MIC_OFF = <svg width="17" height="17" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2.2" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true"><path d="M15 9.5V6a3 3 0 0 0-5.9-.8M9 9v2a3 3 0 0 0 4.6 2.5M5 11a7 7 0 0 0 11.4 5.4M19 11a7 7 0 0 1-.4 2.3M12 18v3M4 3l16 18" /></svg>;

/// Whether this computer can record a call: a Mac.
const MEETINGS = !MOBILE && /Mac/.test(navigator.userAgent);

const startMeeting = () => { invoke("meeting_start").catch((e: unknown) => failTalk(typeof e === "string" ? e : "The meeting did not start. Try again in a moment.")); };

/// Starts Talk or a meeting's notes; gone while Talk is on, as the bar over the field ends it.
export function LiveButton() {
  const state = useStore(talk);
  // Talk ends with the prompt: another chat has its own.
  useEffect(() => () => { endTalk(); clearTalkError(); }, []);
  if (state.phase !== "off") return null;
  return <>
    {MEETINGS
      ? <button type="button" className="dtalkgo" title="Talk hands-free, or take notes of a meeting" aria-haspopup="menu" onClick={event => openMenuBy(event.currentTarget, "Live", [{ label: "Talk", on: startTalk }, { label: "Meeting notes", on: startMeeting }])}>{WAVE}Live</button>
      : <button type="button" className="dtalkgo" title="Talk hands-free: a pause sends, and answers come in writing" onClick={startTalk}>{WAVE}Talk</button>}
    {state.error && <span className="dmicerr" role="alert">{state.error}<button type="button" className="dbtn" onClick={clearTalkError}>OK</button></span>}
  </>;
}

/// The words being heard. Those that may still change are dim.
function Hearing({ state }: { state: Talk }) {
  switch (state.phase) {
    case "off": return null;
    case "starting": return <span className="dim">Starting the microphone…</span>;
    case "muted": return <span className="dim">Microphone off. You can still type.</span>;
    case "listening": {
      const { words, partial } = state.heard;
      return words.trim() || partial.trim() ? <>{words.trimStart()}<span className="dim">{words.trim() ? partial : partial.trimStart()}</span></> : <span className="dim">Listening. Ask anything.</span>;
    }
  }
}

export function TalkBar() {
  const state = useStore(talk);
  const bar = useRef<HTMLDivElement>(null), said = useRef<HTMLParagraphElement>(null);
  const level = state.phase === "listening" ? state.level : 0;
  useLayoutEffect(() => { bar.current?.style.setProperty("--level", level.toFixed(2)); }, [level]);
  // The newest words stay in view.
  useLayoutEffect(() => { if (said.current) said.current.scrollTop = said.current.scrollHeight; });
  if (!talking(state)) return null;

  const muted = state.phase === "muted", note = state.phase === "off" ? null : state.note;
  const mic = muted ? "Turn the microphone on" : "Turn the microphone off";
  return <div className="dtalk" role="group" aria-label="Talk" data-phase={state.phase} ref={bar}>
    <span className="dtalkwave" aria-hidden="true"><i /><i /><i /><i /><i /></span>
    <p ref={said}><Hearing state={state} /></p>
    <button type="button" className="dtalkmic" aria-label={mic} title={mic} aria-pressed={!muted} onClick={muteTalk}>{muted ? MIC_OFF : MIC}</button>
    <button type="button" className="dbtn" title="End Talk (esc)" onClick={() => endTalk()}>End</button>
    {note && <span className="dtalknote" role="status">{note}</span>}
  </div>;
}

import { type FormEvent, useLayoutEffect, useRef, useState } from "react";
import { ICON } from "../ui/icons.tsx";
import { HintView } from "./hints-view.tsx";
import { hintModel, LIVE_SAY, LIVE_TALK } from "./hints.ts";
import { invoke } from "../ui/tauri.ts";
import type { LiveFace, LiveView } from "./live.ts";
import { liveFace, liveParts, LV } from "./live.ts";
import { useDialogRef } from "../ui/parts.ts";

export function LiveDock({ view }: { view: LiveView }) {
  return view.watching ? <LivePanel view={view} /> : <NoteDock view={view} />;
}

/// Live mode that watches the screen: what it does and hears, and where the user types.
function LivePanel({ view }: { view: LiveView }) {
  const parts = liveParts(view), progress = useRef<HTMLElement>(null);
  const [text, setText] = useState("");
  const left = LV.soon ? Math.max(0, LV.soon.until - Date.now()) : 0;
  useLayoutEffect(() => {
    if (!progress.current || !LV.soon) return;
    progress.current.style.setProperty("--from", (left / LV.soon.total).toFixed(3));
    progress.current.style.animationDuration = `${left}ms`;
  }, [left, LV.soon]);
  const ask = (event: FormEvent) => {
    event.preventDefault();
    if (!text.trim()) return;
    void invoke("live_ask", { text }).catch(() => {});
    setText("");
  };
  const mic = view.hears ? "Turn the microphone off" : "Turn the microphone on";
  return <div className="ddock dpanel" id="ldock" role="region" aria-label="Live mode">
    <div className="lphead"><b>Live</b><span className={`lpstate ${parts.word[1]}`} role="status">{parts.word[0]}</span>
      {LV.soon && parts.mode === "listen" && <div className="dsoon" role="progressbar" aria-label="Sending after the pause"><i ref={progress} /></div>}
      <button className="dbtn" id="lleave" onClick={() => { void invoke("leave_live").catch(() => {}); }}>Stop</button></div>
    {LV.toast && <div className="lpnote" role="status">{LV.toast}</div>}
    <form className="lpask" onSubmit={ask}>
      <input id="liveAsk" aria-label="Ask about the screen" autoComplete="off" placeholder={view.hears ? "Type, or just talk" : "Type a question"} value={text} onChange={event => setText(event.target.value)} />
      <button type="button" className={`dmic${view.hears ? " on" : ""}`} id="liveMic" aria-pressed={view.hears} aria-label={mic} title={mic} onClick={() => { void invoke("live_mic", { on: !view.hears }).catch(() => {}); }}>{view.hears ? MIC : MIC_OFF}</button>
      <button className="lpsend" aria-label="Ask" disabled={!text.trim()} dangerouslySetInnerHTML={{ __html: ICON.send }} />
    </form>
    {(parts.hearing || parts.hint) && <div className={`lphear${view.problem && !parts.said ? " bad" : ""}`} aria-live="polite">{parts.hearing || parts.hint}</div>}
  </div>;
}

/// A voice note playing: the orb, its title and the way out.
function NoteDock({ view }: { view: LiveView }) {
  const parts = liveParts(view);
  return <div className="ddock" id="ldock" role="region" aria-label="Voice note">
    <div className="drow1"><DockFace face={liveFace()} orb={parts.orb} label="Stop the voice note" />
      <div className="dtx"><div className={`word ${parts.word[1]}`}>{view.title && <><span className="tt">{view.title}</span> · </>}{parts.word[0]}</div><div className="cap" aria-live="polite">{parts.hint}</div></div>
      <button className="dleave" id="lleave" aria-label="Stop the voice note" onClick={() => { void invoke("cancel_live").catch(() => {}); }} dangerouslySetInnerHTML={{ __html: ICON.x }} /></div>
  </div>;
}

const MIC = <svg width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2" strokeLinecap="round" aria-hidden="true"><rect x="9" y="3" width="6" height="12" rx="3" /><path d="M5 11a7 7 0 0014 0M12 18v3" /></svg>;
const MIC_OFF = <svg width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2" strokeLinecap="round" aria-hidden="true"><path d="M15 10V6a3 3 0 00-6 0v5a3 3 0 004.5 2.6M5 11a7 7 0 0010.5 6M19 11a7 7 0 01-.6 2.8M12 18v3M4 4l16 16" /></svg>;

/// Thingy in the dock: the orb, which follows the microphone and Thingy's
/// voice. Clicking it acts as a tap of Option.
function DockFace({ face, orb, label }: { face: LiveFace; orb: string; label: string }) {
  switch (face) {
    case "orb": return <button className={`dorb ${orb}`} id="orb" aria-label={label} onClick={() => { void invoke("live_tap").catch(() => {}); }}><span className="ring b" /><span className="ring" /><span className="core" /></button>;
  }
}

export function LiveSheet() {
  const sections = [["Say", LIVE_SAY], ["Keys", LIVE_TALK]] as const, dialog = useDialogRef();
  return <div ref={dialog} className="dover lsheet" role="dialog" aria-label="What to say"><div className="vt"><span className="tt"><b>What to say</b></span></div><div className="dkeys">{sections.map(([title, rows]) => <div className="kg" key={title}><div className="dsec">{title}</div>{rows.map(([key, text]) => <div className="kr" key={`${key}:${text}`}><span>{text}</span><kbd>{key}</kbd></div>)}</div>)}</div><HintView value={hintModel([["esc", "close"], ["⌘/", "close"]])} /></div>;
}

// What the meeting window shows, from the first word to the notes. Rust records and asks the
// server; this draws the view it sends and passes on what the user presses.
import { type FormEvent, type MouseEvent as ReactMouseEvent, type ReactNode, useEffect, useLayoutEffect, useRef, useState } from "react";
import { MIC, MIC_OFF } from "../ui/mic-icons.tsx";
import { invoke } from "../ui/tauri.ts";

/// `name` is a guess from the conversation, empty when it gave none.
interface Speaker { speaker: number; sample: string; name: string }
interface Spoken { mine: boolean; text: string }

type Phase =
  | { phase: "idle" }
  | { phase: "starting" }
  | { phase: "recording"; began: number }
  | { phase: "listening" }
  | { phase: "naming"; speakers: Speaker[] }
  | { phase: "writing" }
  | { phase: "failed"; message: string; kept: boolean };

/// What Rust sends (MeetingView). `partial` holds the words that may still change, the user's first.
export type MeetingView = Phase & { lines: Spoken[]; partial: [string, string]; notes: string; hears: boolean; problem: string | null };

const act = (command: string, args: Record<string, unknown> = {}) => { void invoke(command, args).catch(e => console.warn(command, e)); };
const INTERACTIVE = "button, input, textarea, select, a, label, summary, [role='button'], [contenteditable='true']";

/// Any part of the card that is not a control or a vertical scrollbar drags the window.
function canDrag(target: EventTarget | null, clientX: number): boolean {
  if (!(target instanceof Element) || target.closest(INTERACTIVE)) return false;

  for (let el: Element | null = target; el instanceof HTMLElement; el = el.parentElement) {
    if (el.scrollHeight > el.clientHeight && el.clientWidth > 0) {
      const overflow = getComputedStyle(el).overflowY;
      if ((overflow === "auto" || overflow === "scroll") && clientX >= el.getBoundingClientRect().right - 16) return false;
    }
  }

  return true;
}

function startDrag(event: ReactMouseEvent<HTMLElement>) {
  if (event.button !== 0 || !canDrag(event.target, event.clientX)) return;
  if (document.activeElement instanceof HTMLElement) document.activeElement.blur();
  event.preventDefault();
  act("meeting_drag");
}

export function MeetingPanel() {
  const [view, setView] = useState<MeetingView | null>(null);
  const panel = useRef<HTMLElement>(null);

  useEffect(() => {
    let told = false;
    const heard = window.__TAURI__.webviewWindow.getCurrentWebviewWindow().listen<MeetingView>("meeting", event => { told = true; setView(event.payload); });
    // What happened before this page listened.
    void heard.then(() => invoke<MeetingView>("meeting_state")).then(now => { if (!told) setView(now); }).catch(e => console.warn(e));
    return () => { void heard.then(stop => stop()); };
  }, []);

  // The window is as tall as what it shows.
  useLayoutEffect(() => {
    const el = panel.current;
    if (!el) return;
    let last = 0;
    const fit = () => {
      const max = el.style.maxHeight;
      el.style.maxHeight = "none";
      const height = Math.ceil(el.getBoundingClientRect().height);
      el.style.maxHeight = max;
      if (height !== last) { last = height; act("meeting_fit", { height }); }
    };
    fit();
    const sizes = new ResizeObserver(fit), changes = new MutationObserver(fit);
    sizes.observe(el);
    changes.observe(el, { childList: true, characterData: true, subtree: true });
    return () => { sizes.disconnect(); changes.disconnect(); };
  }, [view === null]);

  if (!view || view.phase === "idle") return null;
  return <main className="mpanel" ref={panel} onMouseDown={startDrag}><Shown view={view} /></main>;
}

function Shown({ view }: { view: MeetingView }) {
  switch (view.phase) {
    case "idle": return null;
    case "starting": return <Head state={<><span className="mbusy" />Starting…</>} />;
    case "recording": return <Recording view={view} began={view.began} />;
    case "listening": return <>
      <Head state={<><span className="mbusy" />Working out who said what</>} />
      <p className="mdim">This can take a few minutes after a long meeting. You can go on working.</p>
    </>;
    case "naming": return <Naming speakers={view.speakers} problem={view.problem} />;
    case "writing": return <Head state={<><span className="mbusy" />Starting the notes…</>} />;
    case "failed": return <>
      <Head state={null} />
      <p role="alert">{view.message}</p>
      <div className="macts">
        {view.kept && <button type="button" className="dbtn mgo" onClick={() => act("meeting_retry")}>Write the notes</button>}
        {view.kept && <button type="button" className="dbtn" onClick={() => act("meeting_later")}>Later</button>}
        <Delete kept={view.kept} />
      </div>
    </>;
  }
}

function Head({ state, children }: { state: ReactNode; children?: ReactNode }) {
  return <header className="mhead"><h1>Meeting</h1><span className="mstate" role="status">{state}</span>{children}</header>;
}

/// `ms` as 12:41, or 1:02:41.
function clock(ms: number): string {
  const secs = Math.max(0, Math.floor(ms / 1000)), two = (n: number) => String(n).padStart(2, "0");
  const hours = Math.floor(secs / 3600), rest = `${two(Math.floor(secs / 60) % 60)}:${two(secs % 60)}`;
  return hours ? `${hours}:${rest}` : rest;
}

function Recording({ view, began }: { view: MeetingView; began: number }) {
  const [now, setNow] = useState(() => Date.now());
  useEffect(() => {
    const timer = setInterval(() => setNow(Date.now()), 1000);
    return () => clearInterval(timer);
  }, []);
  const lines = useRef<HTMLDivElement>(null);
  // The newest words stay in view.
  useLayoutEffect(() => { if (lines.current) lines.current.scrollTop = lines.current.scrollHeight; }, [view.lines, view.partial]);
  const coming = [true, false].map((mine, side) => ({ mine, text: (view.partial[side] ?? "").trim() })).filter(line => line.text);

  const mic = view.hears ? "Turn your microphone off" : "Turn your microphone on";
  return <>
    <Head state={<><span className="mrec" />Recording {clock(now - began)}</>}><button type="button" className="dtalkmic" aria-label={mic} title={mic} aria-pressed={view.hears} onClick={() => act("meeting_mic", { on: !view.hears })}>{view.hears ? MIC : MIC_OFF}</button><button type="button" className="dbtn" onClick={() => act("meeting_stop")}>Stop</button></Head>
    {view.problem && <p className="mwarn" role="alert">{view.problem}</p>}
    <div className="mlines" ref={lines} aria-label="What is being said" role="log">
      {view.lines.map((line, index) => <p key={index} className={line.mine ? "mine" : undefined}><b>{line.mine ? "You" : "Others"}</b>{line.text}</p>)}
      {coming.map(line => <p key={`coming-${line.mine}`} className={line.mine ? "mine" : undefined}><b>{line.mine ? "You" : "Others"}</b><span className="dim">{line.text}</span></p>)}
      {!view.lines.length && !coming.length && <p className="dim">The words show here as people speak.</p>}
    </div>
    {view.notes && <section className="mnotes"><h2>Notes so far</h2><p>{view.notes}</p></section>}
    <p className="mfoot">{view.hears ? "Let the others know you are recording. Muting yourself in the call does not mute you here." : "Your microphone is off, so only the others are written down."}</p>
  </>;
}

/// Asks who the speakers were, each by something they said.
function Naming({ speakers, problem }: { speakers: Speaker[]; problem: string | null }) {
  const [names, setNames] = useState<Record<number, string>>(() => Object.fromEntries(speakers.map(({ speaker, name }) => [speaker, name])));
  const write = (event: FormEvent) => { event.preventDefault(); act("meeting_write", { names }); };
  return <form className="mpanel-form" onSubmit={write} style={{ display: "contents" }}>
    <Head state={null} />
    {problem && <p className="mwarn" role="alert">{problem}</p>}
    {speakers.length > 0 && <h2>Who spoke? Leave a name empty if you are not sure.</h2>}
    {speakers.length > 0 && <div className="mwho">{speakers.map(({ speaker, sample }) => <label key={speaker}>
      <span>Speaker {speaker} <q>{sample}</q></span>
      <input value={names[speaker] ?? ""} placeholder="Name" aria-label={`Name of speaker ${speaker}`} autoComplete="off" spellCheck={false} maxLength={80} onChange={event => { const { value } = event.currentTarget; setNames(now => ({ ...now, [speaker]: value })); }} />
    </label>)}</div>}
    {!speakers.length && <p>Only you were heard.</p>}
    <div className="macts"><button className="dbtn mgo">Write the notes</button><Delete kept /></div>
  </form>;
}

/// Deletes the recording, once pressed twice.
function Delete({ kept }: { kept: boolean }) {
  const [sure, setSure] = useState(false);
  if (!kept) return <button type="button" className="dbtn" onClick={() => act("meeting_discard")}>Close</button>;
  return <button type="button" className="dbtn" onBlur={() => setSure(false)} onClick={() => sure ? act("meeting_discard") : setSure(true)}>{sure ? "Delete the recording?" : "Delete"}</button>;
}

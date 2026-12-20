import { createRef, lazy, Suspense, useEffect, useLayoutEffect, useRef, useState } from "react";
import { useStore } from "zustand";
import { dragHandle } from "../ui/drag.ts";
import { dragAsk, keepAskHeight, resetAskHeight } from "./ask-height.ts";
import { HintView, type HintViewModel } from "../bar/hints-view.tsx";
import { focusAsk } from "./chat.ts";
import { send, stop } from "./runs.ts";
import { composeMessage } from "./compose.ts";
import { LiveDock, LiveSheet } from "../bar/live-dock.tsx";
import { LIVE_CHATS, VOICE_ICON, type LiveView } from "../bar/live.ts";
import type { ChatRow } from "../bar/core.ts";
import { formatAgo } from "../ui/format.ts";
import { WINDOWS } from "../ui/platform.ts";
import { ICON } from "../ui/icons.tsx";
import { ChatNavigation } from "./navigation-view.tsx";
import { fileKind, fileSize } from "./media.ts";
import type { Attachment } from "./attach.ts";
import type { ChatBody } from "../ui/turn.ts";
import { AvatarFace } from "../ui/avatar.tsx";
import { cancelDictation, clearDictationError, dictation, toggleDictation } from "./dictation.ts";
import { active, micLabel, noteClock, recordingNote, type Purpose } from "./dictation-state.ts";
import { PANE } from "../bar/core.ts";
import { QuoteChip } from "./quote.tsx";

/// The thinking picker, loaded once the window draws the prompt: react-aria needs a DOM.
const ThinkingPicker = lazy(() => import("./thinking-view.tsx").then(({ ThinkingPicker }) => ({ default: ThinkingPicker })));

/// The chat's prompt while the chat shows.
export const chatAsk = createRef<HTMLTextAreaElement>();

/// The grip under the prompt: dragging it sets the prompt's height, kept for
/// next time; a double click lets it follow its lines again.
function AskGrip() {
  const grip = useRef<HTMLDivElement>(null);
  const [dragging, setDragging] = useState(false);
  useLayoutEffect(() => {
    const el = grip.current;
    if (!el) return;
    dragHandle(el, e => {
      const ask = chatAsk.current;
      if (!ask) return;
      setDragging(true);
      const startY = e.clientY, startH = ask.offsetHeight;
      return {
        // A click on the grip is not a drag: it would pin the prompt to one line.
        move: m => { if (Math.abs(m.clientY - startY) >= 4) dragAsk(ask, startH + m.clientY - startY); },
        end: () => { setDragging(false); keepAskHeight(); },
      };
    });
  }, []);
  return <div ref={grip} className={dragging ? "dgrip on" : "dgrip"} id="grip" role="separator" aria-orientation="horizontal" aria-label="Resize the prompt" title="Drag to resize, double-click to reset" onDoubleClick={() => { if (chatAsk.current) resetAskHeight(chatAsk.current); }} />;
}

/// The microphone, drawn as the mic button.
const MIC = <svg width="18" height="18" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2.2" strokeLinecap="round" strokeLinejoin="round"><rect x="9" y="3" width="6" height="11" rx="3" /><path d="M5 11a7 7 0 0 0 14 0M12 18v3" /></svg>;

/// What the mic button starts: a voice note in the bar, dictation in the window.
const MIC_PURPOSE: Purpose = PANE ? "dictate" : "note";

/// The mic button: press to dictate into the prompt, press again or Escape
/// to stop. In the bar it records a voice note, sent when pressed again; Escape
/// throws it away. A ring shows it listening and swells with the voice.
function MicButton() {
  const state = useStore(dictation);
  const button = useRef<HTMLButtonElement>(null);
  const level = state.phase === "listening" ? state.level : 0;
  useLayoutEffect(() => { button.current?.style.setProperty("--level", level.toFixed(2)); }, [level]);
  // The dictation ends with the prompt.
  useEffect(() => cancelDictation, []);
  const label = micLabel(state, MIC_PURPOSE);
  const idleTitle = MIC_PURPOSE === "note" ? "Voice note (press again to send, Esc to throw away, or hold Option for 3 seconds)" : "Dictate (press again or Esc to stop)";
  return <>
    {recordingNote(state) && <NoteMeter level={level} />}
    <button ref={button} type="button" className="dmic" id="micAsk" data-phase={state.phase} aria-label={label} title={state.phase === "idle" ? idleTitle : label} aria-pressed={active(state)} disabled={state.phase === "stopping"} onClick={() => toggleDictation(MIC_PURPOSE)}>{MIC}</button>
    {state.phase === "idle" && state.error && <span className="dmicerr" id="micError" role="alert">{state.error}</span>}
  </>;
}

/// Bars of the level meter, quietest first.
const METER = [0.08, 0.2, 0.35, 0.5, 0.7];

/// While a voice note records: how long it has run and how loud it is.
function NoteMeter({ level }: { level: number }) {
  const [since] = useState(() => Date.now());
  const [now, setNow] = useState(since);
  useEffect(() => {
    const timer = setInterval(() => setNow(Date.now()), 250);
    return () => clearInterval(timer);
  }, []);
  return <span className="dnote" id="noteMeter" role="status" aria-label="Recording a voice note"><span className="dnoterec" /><span className="dnotetime">{noteClock(now - since)}</span><span className="dnotelvl" aria-hidden="true">{METER.map(at => <i key={at} className={level > at ? "on" : undefined} />)}</span><kbd>esc</kbd></span>;
}

/// Sends what is typed, as Return does.
function sendTyped() {
  const ask = chatAsk.current;
  if (ask) void send(composeMessage(ask.value));
}

/// Things to ask first, for someone who has never used an assistant.
const STARTERS: readonly string[] = [
  "What can you help me with?",
  "What is on my calendar today?",
  "Do I have any important email?",
  "Remind me to call home tomorrow at 10",
];

/// A new chat's greeting: Thingy's face and a few things to ask.
function Welcome() {
  return <div className="dwelcome" id="welcome"><AvatarFace mood="idle" /><h1>Hi, I am Thingy</h1><p>Ask me anything, or pick one of these to start.</p><div className="dstarters">{STARTERS.map(text => <button type="button" className="dbtn" key={text} onClick={() => void send(text)}>{text}</button>)}</div></div>;
}

interface Attachments { pics: string[]; files: Attachment[]; error: string }
interface Queue { list: readonly string[]; sending: readonly string[]; held: boolean }
/// What the prompt asks for: about what is attached, else a follow-up in a chat
/// that has begun, else a first question.
function askPlaceholder({ pics, files }: Attachments, followUp: boolean) {
  const n = pics.length + files.length;
  if (n) return `Ask about ${files.length ? (n > 1 ? "these" : "this file") : (n > 1 ? "these images" : "this image")}…`;
  return followUp ? "Ask a follow-up…" : "Ask Thingy…";
}

/// A recent chat with the key that opens it, under a new chat's prompt or in the strip.
function KeyedChat({ row, index, current, open }: { row: ChatRow; index: number; current: boolean; open(id: string): void }) {
  return <button type="button" className="dchat" data-id={row.id} aria-current={current} onClick={() => open(row.id)}><kbd>{WINDOWS ? "Ctrl+" : "⌘"}{index + 1}</kbd>{LIVE_CHATS.has(row.id) && <span className="grp vmic" aria-label="Spoken" dangerouslySetInnerHTML={{ __html: VOICE_ICON.mic }} />}<span className="t"><span>{row.title}</span></span><span className="w">{formatAgo(row.updated_at, "chat")}</span></button>;
}

/// The bar's recent chats under a new chat's prompt.
function RecentChats({ rows, open }: { rows: readonly ChatRow[]; open(id: string): void }) {
  return <div className="drecent" id="recent" role="group" aria-label="Recent chats">{rows.map((row, index) => <KeyedChat key={row.id} row={row} index={index} current={false} open={open} />)}</div>;
}

/// The chats ⌘1 to ⌘9 go to, shown over a chat while the command key is held; the open one is marked.
export interface Switcher {
  rows: readonly ChatRow[];
  current: string | null;
}

function SwitchStrip({ switcher: { rows, current }, open }: { switcher: Switcher; open(id: string): void }) {
  return <div className="dhop" id="switcher" role="group" aria-label="Go to a recent chat">{rows.map((row, index) => <KeyedChat key={row.id} row={row} index={index} current={row.id === current} open={open} />)}</div>;
}

export function ChatShell({ body, hints, running, approval, steerable, followUp, queue, attachments, dock, recent, switcher, unattach, edit, remove, send, takeBack, openRecent }: { body: ChatBody; hints: HintViewModel; running: boolean; approval: boolean; steerable: boolean; followUp: boolean; queue: Queue | null; attachments: Attachments; dock: LiveView | null; recent: readonly ChatRow[]; switcher: Switcher | null; unattach(index: number): void; edit(index: number): void; remove(index: number): void; send(index: number): void; takeBack(index: number, edit: boolean): void; openRecent(id: string): void }) {
  const host = useRef<HTMLDivElement>(null);
  useLayoutEffect(() => {
    const current = host.current;
    if (!current) return;
    current.append(body);
    return () => { body.remove(); };
  }, [body]);
  const listening = useStore(dictation, state => state.phase === "listening");
  // Typing while words come in would be written over.
  const dictating = useStore(dictation, active);
  const seen = new Map<string, number>();
  return <>{(attachments.pics.length > 0 || attachments.files.length > 0 || attachments.error) && <div className="dthumbs" id="thumbs">{attachments.pics.map((url, index) => <span className="dthumb" key={`${url}:${index}`}><img src={url} alt={`Image ${index + 1}`} /><button aria-label={`Remove image ${index + 1}`} data-i={index} onClick={() => unattach(index)} dangerouslySetInnerHTML={{ __html: ICON.x }} /></span>)}{attachments.files.map((file, index) => <span className="dachip" key={`${file.name}:${index}`}><span className="ic" dangerouslySetInnerHTML={{ __html: ICON.doc }} /><span className="dcol0"><span className="nm">{file.name}</span><span className="sz">{[fileKind(file), fileSize(file.size)].filter(Boolean).join(", ")}</span></span><button aria-label={`Remove ${file.name}`} data-i={attachments.pics.length + index} onClick={() => unattach(attachments.pics.length + index)} dangerouslySetInnerHTML={{ __html: ICON.x }} /></span>)}{attachments.error && <span className="derr">{attachments.error}</span>}</div>}{!followUp && !running && <Welcome />}<div className={`dinput dgrow${dock ? " lhid" : ""}`} data-busy={running ? "" : undefined}><span className="drim" aria-hidden="true" /><AvatarFace mood={running ? "thinking" : "idle"} className={followUp ? "" : "big"} /><textarea ref={chatAsk} id="ask" rows={1} placeholder={listening ? "Listening…" : askPlaceholder(attachments, followUp)} autoComplete="off" spellCheck={false} readOnly={dictating} onInput={clearDictationError} />{PANE && <Suspense fallback={null}><ThinkingPicker /></Suspense>}<MicButton />{running && <button className="dbtn" id="stopRun" aria-label="Stop the reply" onClick={() => { stop(); focusAsk(); }}><span className="dstopico" />Stop</button>}{!running && <button className="dsend" id="sendAsk" aria-label="Send" title="Send" onClick={sendTyped} dangerouslySetInnerHTML={{ __html: ICON.send }} />}<AskGrip /></div>{recent.length > 0 && <RecentChats rows={recent} open={openRecent} />}{switcher && switcher.rows.length > 0 && <SwitchStrip switcher={switcher} open={openRecent} />}{dock && <LiveDock view={dock} />}{dock?.sheet && <LiveSheet />}<div ref={host} style={{ display: "contents" }} />{queue && !!(queue.list.length || queue.sending.length) && <div className="ag-queue" id="queue">{queue.sending.map((text, index) => <div className="it sending" key={`sending\0${index}\0${text}`}><span className="lbl">Sending</span><span className="t" title={text}>{text}</span><span className="w">at the reply's next step</span><button data-sending={index} data-act="edit" title="Take it back to edit" onClick={() => takeBack(index, true)}>Edit</button><button data-sending={index} aria-label="Take back" title="Take it back before the reply reads it" onClick={() => takeBack(index, false)} dangerouslySetInnerHTML={{ __html: ICON.x }} /></div>)}{queue.list.map((text, index) => {
    const occurrence = seen.get(text) ?? 0; seen.set(text, occurrence + 1);
    return <div className="it" key={`${text}\0${occurrence}`}><span className="lbl">Queued</span><span className="t" title={text}>{text}</span><span className="w">{queue.held ? "not sent" : approval ? "once you answer" : "after the reply"}</span>{running ? <button data-q="now" title={steerable ? "Send this into the reply now" : "Stop the reply and send the queue now"} onClick={() => send(index)}>Send now</button> : queue.held && !index && <button data-q="send" onClick={() => send(index)}>Send</button>}<button data-q={index} data-act="edit" onClick={() => edit(index)}>Edit</button><button data-q={index} aria-label="Remove" onClick={() => remove(index)} dangerouslySetInnerHTML={{ __html: ICON.x }} /></div>;
  })}</div>}<HintView value={hints} /><ChatNavigation body={body} /><QuoteChip /></>;
}

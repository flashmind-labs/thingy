import { MemoryPreview } from "./memory-preview.tsx";
import { createRef, useEffect, useLayoutEffect, useRef, useState } from "react";
import { useStore } from "zustand";
import { dragHandle } from "../ui/drag.ts";
import { dragAsk, keepAskHeight, resetAskHeight } from "./ask-height.ts";
import { HintView, type HintViewModel } from "../bar/hints-view.tsx";
import { focusAsk } from "./chat.ts";
import { send as sendMessage, stop } from "./runs.ts";
import { setAsk } from "./queue.ts";
import { composeMessage } from "./compose.ts";
import { LiveDock, LiveSheet } from "../bar/live-dock.tsx";
import { LIVE_CHATS, VOICE_ICON, type LiveView } from "../bar/live.ts";
import type { ChatRow } from "../bar/core.ts";
import { formatAgo } from "../ui/format.ts";
import { MOBILE, RETURN_SENDS, WINDOWS } from "../ui/platform.ts";
import { closeImageStudio, expandImageStudio, imageStudio, openImageStudio, setImageStudioCompanion, swapImageStudioCompanion } from "./image-edits-state.ts";
import { closePanel, openPanel, panelKind } from "./panel.ts";
import { chatModels } from "./model.ts";
import { mediaAskPlaceholder } from "./model-state.ts";
import { ICON, Icon } from "../ui/icons.tsx";
import { ReadFoot, ReadHead } from "./read-mode-view.tsx";
import { ChatNavigation } from "./navigation-view.tsx";
import { fileKind, fileSize } from "./media.ts";
import { carries, goesIn, type Attachment, type QueuedPrompt, type Steerable } from "./queue-state.ts";
import type { ChatBody } from "../ui/turn.ts";
import { reducedMotion } from "../ui/dom.ts";
import { approvalDock } from "./transcript.ts";
import { Welcome, type Suggestions } from "./welcome.tsx";
import { SharedStrip } from "../share/share-view.tsx";
import { useReconnecting } from "../ui/server-connection.tsx";
import { invoke } from "../ui/tauri.ts";
import type { Bot } from "../lists/bots-state.ts";
import { normalizeBotColor } from "../lists/bots-state.ts";
import { cancelDictation, clearDictationError, dictation, toggleDictation } from "./dictation.ts";
import { TalkBar, LiveButton } from "./talk-view.tsx";
import { talk, talking } from "./talk.ts";
import { active, micLabel, noteClock, recordingNote, type Purpose } from "./dictation-state.ts";
import { PANE, S } from "../bar/core.ts";
import { MentionMenu } from "./mentions.tsx";
import { SelectionActs } from "./quote.tsx";
import { AttachButton } from "./attach-menu.tsx";
import { ChatComposer } from "./composer-view.tsx";
import { RunningCommandsLine } from "./commands-view.tsx";

/// The chat's prompt while the chat shows.
export const chatAsk = createRef<HTMLTextAreaElement>();

/// Puts a suggested prompt in the message box to change it first, before what is typed there.
function editFirst(prompt: string) {
  setAsk([prompt, chatAsk.current?.value ?? ""].filter(value => value.trim()).join("\n\n"));
  // Edit was tapped to type, so the keyboard opens on a phone too.
  chatAsk.current?.focus();
}

/// The window's prompt holds the chat's waiting approval and moves; the bar's and a phone's do not.
const DOCKS = PANE && !MOBILE;

/// The place on top of the prompt where the open chat's waiting approval shows.
function ApprovalPlace({ body }: { body: ChatBody }) {
  const place = useRef<HTMLDivElement>(null);
  useLayoutEffect(() => {
    const host = place.current;
    if (!host) return;
    approvalDock.setState({ at: { body, host } });
    return () => { if (approvalDock.getState().at?.host === host) approvalDock.setState({ at: null }); };
  }, [body]);
  return <div className="dasks" ref={place} />;
}

/// Slides the prompt from under a new chat's greeting to the page's end as the first message is sent.
function usePromptSlide(greets: boolean) {
  const greeted = useRef(greets);
  const prompt = () => chatAsk.current?.closest<HTMLElement>(".dinput") ?? null;
  // Read before React moves the prompt: the page can have been resized since the last draw.
  const from = DOCKS && greeted.current && !greets ? prompt()?.getBoundingClientRect() ?? null : null;

  useLayoutEffect(() => {
    greeted.current = greets;
    const el = prompt();
    if (!from || !el || reducedMotion()) return;

    // The first turn fills the page after this draw and before the next frame; only then is the prompt at the end.
    requestAnimationFrame(() => {
      const to = el.getBoundingClientRect();
      el.animate([
        { transform: `translate(${from.left - to.left}px, ${from.top - to.top}px)`, width: `${from.width}px` },
        { transform: "none", width: `${to.width}px` },
      ], { duration: 450, easing: "cubic-bezier(.32, .72, 0, 1)" });
    });
  }, [greets]);
}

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

/// Whether the prompt has Talk: the window's on a computer, for now.
const TALKS = PANE && !MOBILE;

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

/// Sends what is typed, as Return does on a computer.
function sendTyped() {
  const ask = chatAsk.current;
  if (ask) void sendMessage(composeMessage(ask.value));
}

interface Attachments { pics: string[]; files: Attachment[]; error: string }
interface Queue { list: readonly QueuedPrompt[]; sending: readonly QueuedPrompt[]; held: boolean }
/// What the prompt asks for: about what is attached, else a follow-up in a chat
/// that has begun, else a first question.
function askPlaceholder({ pics, files }: Attachments, followUp: boolean, bot: Bot | null) {
  const n = pics.length + files.length;
  if (n) return `Ask about ${files.length ? (n > 1 ? "these" : "this file") : (n > 1 ? "these images" : "this image")}…`;
  return followUp ? "Ask a follow-up…" : bot ? `Ask ${bot.name}…` : "Ask Thingy…";
}

/// The pictures and files a queued prompt carries, small, before its text.
function QueuedAttachments({ prompt: { pics, files } }: { prompt: QueuedPrompt }) {
  return <>{pics.map((url, index) => <img className="qpic" src={url} alt={`Image ${index + 1}`} key={`${url}:${index}`} />)}{files.map((file, index) => <span className="qatt" title={file.name} key={`${file.name}:${index}`}>{file.name}</span>)}</>;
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

export function ChatShell({ body, session, hints, running, approval, steerable, followUp, bot = null, queue, attachments, dock, recent, switcher, unattach, edit, remove, send, takeBack, openRecent }: { body: ChatBody; session: string | null; hints: HintViewModel; running: boolean; approval: boolean; steerable: Steerable; followUp: boolean; bot?: Bot | null; queue: Queue | null; attachments: Attachments; dock: LiveView | null; recent: readonly ChatRow[]; switcher: Switcher | null; unattach(index: number): void; edit(index: number): void; remove(index: number): void; send(index: number): void; takeBack(index: number, edit: boolean): void; openRecent(id: string): void }) {
  const host = useRef<HTMLDivElement>(null);
  useLayoutEffect(() => {
    const current = host.current;
    if (!current) return;
    current.append(body);
    return () => { body.remove(); };
  }, [body]);
  const reconnecting = useReconnecting();
  const listening = useStore(dictation, state => state.phase === "listening");
  // Typing while words come in would be written over.
  const dictating = useStore(dictation, active);
  const inTalk = useStore(talk, talking);
  const seen = new Map<string, number>();
  const botColor = bot ? normalizeBotColor(bot.avatar_color) : null;
  const panelEditingUrl = useStore(panelKind, state => state.attachedUrl);
  const studioAttachedUrl = useStore(imageStudio, state => state.session?.attachedUrl ?? null);
  const studioMinimized = useStore(imageStudio, state => state.minimized);
  const editingUrl = studioAttachedUrl ?? panelEditingUrl;
  const mediaPick = useStore(chatModels, state => state.mediaPick);
  useLayoutEffect(() => {
    if (panelEditingUrl && !attachments.pics.includes(panelEditingUrl)) closePanel();
  }, [panelEditingUrl, attachments]);
  const greets = !followUp && !running;
  usePromptSlide(greets);
  return <>{(attachments.pics.length > 0 || attachments.files.length > 0 || attachments.error) && <div className="dthumbs" id="thumbs">{attachments.pics.map((url, index) => <span className="dthumb" key={`${url}:${index}`}><img src={url} alt={`Image ${index + 1}`} />{PANE && <button
    title="Edit image" aria-label={`Edit image ${index + 1}`} aria-pressed={editingUrl === url}
    style={{ top: "auto", bottom: -4, width: 22, height: 22 }}
    onClick={() => {
      if (!MOBILE) {
        if (studioAttachedUrl === url) {
          if (studioMinimized) expandImageStudio();
          else closeImageStudio();
          return;
        }
        if (openImageStudio({ pictures: [{ url, name: "Attached image" }], at: 0, attachedAt: index, attachedUrl: url, chatSession: S.session })) {
          if (panelKind.getState().kind === "pictures") closePanel();
          return;
        }
      }
      if (!MOBILE && panelEditingUrl === url) {
        closePanel();
        return;
      }
      openPanel({ kind: "pictures", pictures: [{ url, name: "Attached image" }], at: 0, editing: true, attachedAt: index, attachedUrl: url });
    }}
  ><Icon name="edit" /></button>}<button aria-label={`Remove image ${index + 1}`} data-i={index} onClick={() => {
    const activeStudio = imageStudio.getState().session;
    if (activeStudio?.attachedUrl === url) {
      if (activeStudio.companion) {
        swapImageStudioCompanion({ url, name: "Attached image" }, null);
        setImageStudioCompanion(null);
      } else {
        closeImageStudio();
      }
    } else if (activeStudio?.companion?.attachedUrl === url) {
      setImageStudioCompanion(null);
    }
    unattach(index);
  }} dangerouslySetInnerHTML={{ __html: ICON.x }} /></span>)}{attachments.files.map((file, index) => <span className="dachip" key={`${file.name}:${index}`}><span className="ic" dangerouslySetInnerHTML={{ __html: ICON.doc }} /><span className="dcol0"><span className="nm">{file.name}</span><span className="sz">{[fileKind(file), fileSize(file.size)].filter(Boolean).join(", ")}</span></span><button aria-label={`Remove ${file.name}`} data-i={attachments.pics.length + index} onClick={() => unattach(attachments.pics.length + index)} dangerouslySetInnerHTML={{ __html: ICON.x }} /></span>)}{attachments.error && <span className="derr">{attachments.error}</span>}</div>}{greets && <Welcome suggest={S.server && !S.signedOut ? suggestPrompts : null} bot={bot} send={text => void sendMessage(text)} edit={editFirst} />}<ChatComposer running={running} placeholder={listening ? "Listening…" : mediaPick ? mediaAskPlaceholder(mediaPick, attachments.pics.length) : askPlaceholder(attachments, followUp, bot)} botColor={botColor} bigAvatar={!followUp} hidden={!!dock} showThinking allowVideo textareaRef={chatAsk} textareaId="ask" readOnly={dictating} onInput={clearDictationError} stopId="stopRun" sendId="sendAsk" sendsWhileRunning={!RETURN_SENDS} onSend={sendTyped} onStop={() => { stop(); focusAsk(); }} leading={PANE ? <AttachButton send={sendTyped} /> : null} extra={<>{!inTalk && <MicButton />}{TALKS && <LiveButton />}</>} top={<>{PANE && !dock && !dictating && !inTalk && <MemoryPreview key={session} field={chatAsk} />}{PANE && <MentionMenu field={chatAsk} />}{PANE && session !== null && <RunningCommandsLine key={session} session={session} />}{DOCKS && !dock ? <ApprovalPlace body={body} /> : null}{TALKS && <TalkBar />}</>} trailing={<AskGrip />} />{recent.length > 0 && <RecentChats rows={recent} open={openRecent} />}{switcher && switcher.rows.length > 0 && <SwitchStrip switcher={switcher} open={openRecent} />}{dock && <LiveDock view={dock} />}{dock?.sheet && <LiveSheet />}{session !== null && <SharedStrip session={session} />}<ReadHead body={body} /><div ref={host} data-bot-color={botColor ?? undefined} style={{ display: "contents" }} /><ReadFoot body={body} />{queue && !!(queue.list.length || queue.sending.length) && <div className="ag-queue" id="queue">{queue.sending.map((prompt, index) => <div className="it sending" key={`sending\0${index}\0${prompt.text}`}><span className="lbl">Sending</span><QueuedAttachments prompt={prompt} /><span className="t" title={prompt.text}>{prompt.text}</span><span className="w">{running ? "at the reply's next step" : "after the reply"}</span><button data-sending={index} data-act="edit" title="Take it back to edit" onClick={() => takeBack(index, true)}>Edit</button><button data-sending={index} aria-label="Take back" title="Take it back before the reply reads it" onClick={() => takeBack(index, false)} dangerouslySetInnerHTML={{ __html: ICON.x }} /></div>)}{queue.list.map((prompt, index) => {
    const { text } = prompt, occurrence = seen.get(text) ?? 0; seen.set(text, occurrence + 1);
    return <div className="it" key={`${text}\0${occurrence}`}><span className="lbl">Queued</span><QueuedAttachments prompt={prompt} /><span className="t" title={text}>{text}</span><span className="w">{queue.held ? "not sent" : approval ? "once you answer" : reconnecting ? "once reconnected" : "after the reply"}</span>{running ? <button data-q="now" title={goesIn(steerable, carries(prompt)) ? "Send this into the reply now" : "Stop the reply and send the queue now"} onClick={() => send(index)}>Send now</button> : queue.held && !index && <button data-q="send" onClick={() => send(index)}>Send</button>}<button data-q={index} data-act="edit" onClick={() => edit(index)}>Edit</button><button data-q={index} aria-label="Remove" onClick={() => remove(index)} dangerouslySetInnerHTML={{ __html: ICON.x }} /></div>;
  })}</div>}<HintView value={hints} /><ChatNavigation body={body} /><SelectionActs body={body} /></>;
}

function suggestPrompts() {
  return invoke<Suggestions>("suggest_prompts", {}, 35000);
}

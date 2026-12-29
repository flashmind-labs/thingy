// Taking a chat that someone shares: the link, the question before anything
// is asked, the code while it waits, then the chat to add or discard.
import { useEffect, useLayoutEffect, useRef, useState, type ReactNode } from "react";
import { S, windowHooks } from "../bar/core.ts";
import { Spinner } from "../ui/kit.tsx";
import { MOBILE } from "../ui/platform.ts";
import { invoke } from "../ui/tauri.ts";
import { openSheet } from "../ui/parts.ts";
import { Code, Preview } from "./preview-view.tsx";
import { failure, NEWEST_ONLY, readLink, refused, type IncomingShare } from "./share-state.ts";
import { loadShares, noteSenders, readIncoming, shares } from "./shares.ts";
import { pressed, settle, settling } from "./steady.ts";
import { createStore, useStore } from "zustand";
import type { SessionSummary } from "../chat/chats.ts";

type Step =
  | { kind: "paste"; text: string; error: string | null }
  | { kind: "confirm"; link: string; server: string; error: string | null }
  | { kind: "asking" }
  | { kind: "share"; share: IncomingShare }
  | { kind: "over"; text: string };

/// The open dialog: how it closes, and the link it is about while that is known.
let current: { close(): void; link: string | null } | null = null;
/// Whether the dialog is open, for the connect screen behind it.
export const incomingOpen = createStore<{ open: boolean }>(() => ({ open: false }));
/// Links the app was opened with while the dialog was open, each once, the one opened last at
/// the end. That one comes next. `justOpened` while it is the one opened last of all. In memory only.
const waiting = createStore<{ links: readonly string[]; justOpened: boolean }>(() => ({ links: [], justOpened: false }));
/// Another app on a phone can send any number of links, so only the newest of them wait.
const WAITING_LIMIT = 20;

function openIncoming(first: Step | { kind: "read"; id: string }) {
  current?.close();
  const { sheet, close, render } = openSheet("Shared chat", "am-sheet shr-sheet", {
    // Above the connect screen, which can be up or come later.
    scrim: "shr-over",
    // A press beside a dialog that came just now was not meant for it; Escape was.
    canClose: () => !settling(sheet),
    onKey: event => { if (event.key !== "Escape") return false; close(); return true; },
    onClose: () => {
      if (current !== mine) return;
      current = null;
      incomingOpen.setState({ open: false });
      const { links } = waiting.getState(), next = links.at(-1);
      if (next === undefined) return;
      waiting.setState({ links: links.slice(0, -1), justOpened: false });
      // After what closed this one, such as going to the chat it added.
      setTimeout(() => openGivenLink(next));
    },
  });
  const mine = { close, link: first.kind === "confirm" ? first.link : null };
  current = mine;
  incomingOpen.setState({ open: true });
  settle(sheet);
  // The dialog, not one of its buttons, so a key held down presses nothing.
  sheet.tabIndex = -1;
  sheet.focus();
  render(<IncomingView first={first} close={close} changed={() => { settle(sheet); if (!sheet.contains(document.activeElement)) sheet.focus(); }} />);
}

/// Asks for a share link to paste.
export const openShareLink = () => openIncoming({ kind: "paste", text: "", error: null });
/// The app was opened with share link `link`. Nothing is asked before the user says so. With
/// the dialog open already, the link waits until it closes.
export function openGivenLink(link: string) {
  const step = afterLink(link);

  if (current) {
    if (step.kind !== "confirm") return;
    // The one on screen is the one opened last now.
    if (step.link === current.link) waiting.setState({ justOpened: false });
    else waiting.setState({ links: [...waiting.getState().links.filter(link => link !== step.link), step.link].slice(-WAITING_LIMIT), justOpened: true });
    return;
  }
  openIncoming(step.kind === "paste" ? { kind: "over", text: step.error ?? "" } : step);
}
/// A share the user opened before.
export const openIncomingShare = (id: string) => openIncoming({ kind: "read", id });

function afterLink(text: string): Extract<Step, { kind: "paste" | "confirm" }> {
  const read = readLink(text);
  switch (read.kind) {
    case "link": return { kind: "confirm", link: read.link, server: read.server, error: null };
    case "newer": return { kind: "paste", text, error: "This share link needs a newer version of Thingy." };
    case "none": return { kind: "paste", text, error: "This is not a share link." };
  }
}

const ANSWERED = "You answered this shared chat already.";

function IncomingView({ first, close, changed }: { first: Step | { kind: "read"; id: string }; close(): void; changed(): void }) {
  const [step, setStep] = useState<Step>(first.kind === "read" ? { kind: "asking" } : first);
  const [answer, setAnswer] = useState<{ busy: boolean; error: string | null }>({ busy: false, error: null });
  const share = step.kind === "share" ? step.share : null;
  const waitsFor = share?.state === "waiting" ? share.id : first.kind === "read" && step.kind === "asking" ? first.id : null;

  // The button that led here is gone with its step, and another can be in its place.
  useLayoutEffect(changed, [step.kind, share?.state, share?.code]);
  const queued = useStore(waiting);

  // A share that waits is read again with each change the server tells of.
  useEffect(() => {
    if (waitsFor === null) return;
    let active = true;
    const read = () => void readIncoming(waitsFor).then(now => { if (active) setStep(now ? { kind: "share", share: now } : { kind: "over", text: ANSWERED }); }, (error: unknown) => { if (active && share === null) setStep({ kind: "over", text: failure(error, ANSWERED) }); });
    if (share === null) read();
    const stop = shares.subscribe((now, was) => { if (now.incoming !== was.incoming) read(); });
    return () => { active = false; stop(); };
  }, [waitsFor]);

  const ask = async (from: Extract<Step, { kind: "confirm" }>) => {
    setStep({ kind: "asking" });

    try {
      setStep({ kind: "share", share: await invoke<IncomingShare>("open_share", { link: from.link }) });
      void loadShares();
    } catch (error) {
      setStep({ ...from, error: failure(error, "This link is not available.") });
    }
  };

  const finish = async (id: string, add: boolean) => {
    setAnswer({ busy: true, error: null });

    try {
      const chat = await invoke<SessionSummary | null>("answer_incoming_share", { id, add });
      void loadShares();
      close();
      if (!chat) return;
      noteSenders([chat]);
      windowHooks?.openChat(chat.id);
    } catch (error) {
      setAnswer({ busy: false, error: failure(error, ANSWERED) });
    }
  };

  const foot = (...buttons: ReactNode[]) => <>{answer.error !== null && <div className="am-msg bad" role="alert">{answer.error}</div>}<div className="gp-foot">{buttons}</div></>;
  const button = (label: string, run: () => void, look = "") => <button key={label} type="button" className={`dbtn${look}`} disabled={answer.busy} onClick={pressed(run)}>{label}</button>;

  const body = (): ReactNode => {
    switch (step.kind) {
      case "paste": return <Paste step={step} change={text => setStep({ kind: "paste", text, error: null })} next={() => setStep(afterLink(step.text))} close={close} />;
      case "confirm": return <>
        <p>This link comes from the Thingy with the ID <code>{step.server}</code>.</p>
        <p><b>Ask for this chat?</b> Asking tells that Thingy your Thingy's ID, its name and your IP address.</p>
        {step.error !== null && <div className="am-msg bad" role="alert">{step.error}</div>}
        {foot(button("Cancel", close, " quiet"), button("Ask", () => void ask(step), " pri"))}
      </>;
      case "asking": return <div className="dmuted"><Spinner /> Asking</div>;
      case "over": return <><p>{step.text}</p>{foot(button("Close", close))}</>;
      case "share": return shown(step.share);
    }
  };

  const shown = (now: IncomingShare): ReactNode => {
    switch (now.state) {
      case "waiting": return <>
        {now.code === null ? <p role="status"><Spinner /> Contacting the other Thingy. The code to check with them shows here once it answers.</p> : <>
          <p>{now.from === null ? "The person who sent the link" : <bdi>{now.from}</bdi>} has to approve you first. Tell them this code, and check that they see the same one.</p>
          <Code code={now.code} />
        </>}
        <p className="dmuted">You can close this. It goes on in the background, and the bell says when the chat is here.</p>
        {foot(button("Stop asking", () => void finish(now.id, false), " quiet"), button("Close", close))}
      </>;
      case "ready": return <>
        <p>Shared by <bdi>{now.from ?? now.code ?? "someone"}</bdi>: <b><bdi>{now.title ?? "Shared chat"}</bdi></b></p>
        {now.copy && <Preview copy={now.copy} whose={now.from ?? "Them"} />}
        <p className="dmuted">This is another person's text. Pictures in it load only when you click them.</p>
        {now.newest_only && <p>{NEWEST_ONLY}</p>}
        {foot(button("Discard", () => void finish(now.id, false)), button("Add", () => void finish(now.id, true), " pri"))}
      </>;
      case "unavailable": return <><p>{refused(now)}</p>{foot(button("OK", () => void finish(now.id, false)))}</>;
      case "added": return <><p>You added this chat already. It is in your chats.</p>{foot(button("Close", close))}</>;
      case "unknown": return <><p>Update Thingy to see this shared chat.</p>{foot(button("Close", close))}</>;
    }
  };

  return <><div className="am-head"><b>Shared chat</b>{!MOBILE && <kbd>esc</kbd>}</div><Waiting {...queued} />{S.link === "linked" ? body() : <><p>Connect to your Thingy first, then open the link again.</p>{foot(button("Close", close))}</>}</>;
}

/// Says that a link the app was opened with waits, and whose it is.
function Waiting({ links, justOpened }: { links: readonly string[]; justOpened: boolean }) {
  const last = links.at(-1);
  if (last === undefined) return null;
  const read = readLink(last), behind = links.length - 1;
  return <p className="shr-waiting" role="status">
    {justOpened ? "The link you just opened" : "Your next link"}, from the Thingy with the ID <code>{read.kind === "link" ? read.server : ""}</code>, is waiting. It opens when this closes.
    {behind > 0 && ` ${behind === 1 ? "1 more link waits" : `${behind} more links wait`} behind it.`} <button type="button" className="dbtn small" onClick={pressed(() => waiting.setState({ links: [], justOpened: false }))}>{behind === 0 ? "Discard the waiting link" : "Discard the waiting links"}</button>
  </p>;
}

function Paste({ step, change, next, close }: { step: Extract<Step, { kind: "paste" }>; change(text: string): void; next(): void; close(): void }) {
  const field = useRef<HTMLInputElement>(null);
  useLayoutEffect(() => { field.current?.focus(); }, []);
  return <>
    <p>Paste the link that someone sent you.</p>
    <div className="am-line"><input ref={field} className="gp-field" aria-label="Share link" placeholder="https://thingy.flashmind.com/s#…" value={step.text} autoComplete="off" autoCorrect="off" autoCapitalize="off" spellCheck={false} onChange={event => change(event.currentTarget.value)}
      onKeyDown={event => { if (event.key === "Enter" && !event.nativeEvent.isComposing) { event.preventDefault(); next(); } }} /></div>
    {step.error !== null && <div className="am-msg bad" role="alert">{step.error}</div>}
    <div className="gp-foot"><button type="button" className="dbtn quiet" onClick={pressed(close)}>Cancel</button><button type="button" className="dbtn pri" disabled={!step.text.trim()} onClick={pressed(next)}>Next</button></div>
  </>;
}

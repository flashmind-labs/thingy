// Sharing a chat: what the other person gets, who can get it, and the link.
import { useEffect, useRef, useState } from "react";
import { useStore } from "zustand";
import { confirmSheet } from "../ui/menu.ts";
import { IconAction, Spinner } from "../ui/kit.tsx";
import { MOBILE } from "../ui/platform.ts";
import { invoke } from "../ui/tauri.ts";
import { openSheet, writeClipboard } from "../ui/parts.ts";
import { Preview } from "./preview-view.tsx";
import { failure, linkSaid, NEWEST_ONLY, openLinks, type MadeShare, type SharedCopy, type SharePerson } from "./share-state.ts";
import { CANCELLED, cancelShare, loadShares, senders, shares, startedWithNewest } from "./shares.ts";

export interface SharedChat { id: string; title: string }

export function openShare(chat: SharedChat) {
  const label = `Share “${chat.title}”`;
  const { sheet, close, render } = openSheet(label, "am-sheet shr-sheet");
  render(<ShareView chat={chat} title={label} close={close} />);
  // The dialog, not one of its buttons, so a key held down presses nothing.
  sheet.tabIndex = -1;
  sheet.focus();
  void loadShares();
}

type Text = { kind: "loading" } | { kind: "refused"; why: string } | { kind: "ready"; copy: SharedCopy; changed: boolean };
/// The link the user makes. It is in this view alone, and goes with the dialog.
type Link = { kind: "none" } | { kind: "making" } | { kind: "failed"; why: string } | { kind: "made"; url: string; copied: boolean };

const GONE = "This chat is gone. It may have been deleted elsewhere.";

function ShareView({ chat, title, close }: { chat: SharedChat; title: string; close(): void }) {
  const { made, people } = useStore(shares);
  const [text, setText] = useState<Text>({ kind: "loading" }), [link, setLink] = useState<Link>({ kind: "none" });
  const [person, setPerson] = useState<string | null>(null);
  const chosen = people.some(each => each.id === person) ? person : null;

  useEffect(() => {
    let active = true;
    void preview(chat.id).then(copy => { if (active) setText({ kind: "ready", copy, changed: false }); }, (error: unknown) => { if (active) setText({ kind: "refused", why: failure(error, GONE) }); });
    return () => { active = false; };
  }, [chat.id]);

  const make = async (seen: SharedCopy) => {
    setLink({ kind: "making" });

    try {
      // The server freezes the text as it is now: what goes out is what the user saw.
      const copy = await preview(chat.id);
      if (JSON.stringify(copy) !== JSON.stringify(seen)) {
        setText({ kind: "ready", copy, changed: true });
        return setLink({ kind: "none" });
      }

      const { url } = await invoke<MadeShare>("make_share", { session: chat.id, person: chosen });
      if (!url) throw new Error("The server made no link");
      // A web view can refuse the clipboard this long after the click: the link then waits for another.
      const copied = await writeClipboard(url).then(() => true, () => false);
      setLink({ kind: "made", url, copied });
      void loadShares();
    } catch (error) {
      setLink({ kind: "failed", why: failure(error, GONE) });
    }
  };

  return <>
    <div className="am-head"><b>{title}</b>{!MOBILE && <kbd>esc</kbd>}</div>
    {text.kind === "loading" && <div className="dmuted"><Spinner /> Reading the chat</div>}
    {text.kind === "refused" && <div className="am-msg bad" role="alert">{text.why}</div>}
    {text.kind === "ready" && <>
      {text.changed && <div className="am-msg" role="alert"><b>The chat changed.</b> This is what they get now.</div>}
      <Preview copy={text.copy} whose="You" />
      <ul className="shr-facts"><li>Only text. No files or tool results.</li><li>They keep their copy: you cannot take it back.</li></ul>
      {link.kind === "made" ? <Made url={link.url} first={link.copied} /> : <>
        <Who people={people} chosen={chosen} pick={setPerson} />
        {link.kind === "failed" && <div className="am-msg bad" role="alert">{link.why}</div>}
      </>}
    </>}
    <OpenLinks links={openLinks(made, chat.id)} />
    <div className="gp-foot">
      <button type="button" className="dbtn quiet" onClick={close}>{link.kind === "made" ? "Done" : "Close"}</button>
      {text.kind === "ready" && link.kind !== "made" && <button type="button" className="dbtn pri" disabled={link.kind === "making"} onClick={() => void make(text.copy)}>Copy link</button>}
    </div>
  </>;
}

const preview = (session: string) => invoke<SharedCopy>("preview_share", { session });

function Who({ people, chosen, pick }: { people: readonly SharePerson[]; chosen: string | null; pick(id: string | null): void }) {
  const forget = ({ id, name }: SharePerson) => confirmSheet({
    title: `Forget ${name}?`,
    text: "Links you made for them stop working, and you approve them again next time.",
    action: "Forget",
    run: async () => { await invoke("remove_share_person", { id }); await loadShares(); },
  });

  return <fieldset className="shr-who"><legend>Who can get it</legend>
    <label><input type="radio" name="shr-who" checked={chosen === null} onChange={() => pick(null)} /><span>Anyone who asks with the link<small>Nothing is sent before you approve them. The first person you approve gets it.</small></span></label>
    {people.map(person => <div key={person.id}><label><input type="radio" name="shr-who" checked={chosen === person.id} onChange={() => pick(person.id)} /><span><bdi>{person.name}</bdi><small>Gets it without another question. The link works for nobody else.</small></span></label><IconAction icon="remove" label={`Forget ${person.name}`} disabled={false} run={() => forget(person)} /></div>)}
    <p>The link works once, for 7 days.</p>
  </fieldset>;
}

function Made({ url, first }: { url: string; first: boolean }) {
  const [copied, setCopied] = useState(first), field = useRef<HTMLInputElement>(null);
  const copy = () => { void writeClipboard(url).then(() => setCopied(true), () => { setCopied(false); field.current?.select(); }); };
  return <div className="shr-made" role="status">
    <div className="am-line"><input ref={field} className="gp-field" aria-label="Share link" value={url} readOnly onFocus={event => event.currentTarget.select()} /><button type="button" className="dbtn pri" onClick={copy}>{copied ? "Copy again" : "Copy"}</button></div>
    <p>{copied ? "Copied. Send it to them." : "The link is ready. Copy it now."} It is shown only once, here. You can make a new one later.</p>
  </div>;
}

/// How long it stays said what became of a link.
const SAID_MS = 10_000;

/// The links that still work, each with Cancel, and what became of the last one cancelled.
function OpenLinks({ links, className = "shr-links" }: { links: readonly MadeShare[]; className?: string }) {
  const [said, setSaid] = useState<{ text: string; bad: boolean } | null>(null), [busy, setBusy] = useState(false);
  const cancel = async (id: string) => {
    setBusy(true);
    await cancelShare(id).then(end => setSaid({ text: CANCELLED[end], bad: false }), (error: unknown) => setSaid({ text: failure(error, "This link is gone already."), bad: true }));
    setBusy(false);
  };
  useEffect(() => {
    if (!said) return;
    const timer = setTimeout(() => setSaid(null), SAID_MS);
    return () => clearTimeout(timer);
  }, [said]);
  if (!links.length && !said) return null;

  return <div className={className}>
    {links.map(link => <div key={link.id} role="note" aria-label="Open link"><span>{linkSaid(link)}</span><button type="button" className="dbtn small" disabled={busy} onClick={() => void cancel(link.id)}>Cancel link</button></div>)}
    {said && <div role="status" className={said.bad ? "derr" : "dmuted"}>{said.text}</div>}
  </div>;
}

/// Over an open chat: who shared it with the user, and its links that still work. It never scrolls away.
export function SharedStrip({ session }: { session: string }) {
  const made = useStore(shares, state => state.made), sender = useStore(senders, known => known[session] ?? null);
  return <>
    {sender !== null && <div className="dshared" role="note" aria-label="Shared chat"><span>Shared by <bdi>{sender}</bdi></span>{startedWithNewest(session) && <small>{NEWEST_ONLY}</small>}</div>}
    <OpenLinks key={session} links={openLinks(made, session)} className="shr-links dshared" />
  </>;
}

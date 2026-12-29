// Sharing a chat: what the other person gets, who can get it, and the link.
import { useEffect, useLayoutEffect, useRef, useState } from "react";
import { useStore } from "zustand";
import { confirmSheet } from "../ui/menu.ts";
import { IconAction, Spinner } from "../ui/kit.tsx";
import { MOBILE } from "../ui/platform.ts";
import { invoke } from "../ui/tauri.ts";
import { openSheet, writeClipboard } from "../ui/parts.ts";
import { CLOUDFLARE_SUB, openSub, selectPage, type SettingsPlace } from "../settings/settings-nav.ts";
import { openSettings } from "../settings/sheet.ts";
import { Preview } from "./preview-view.tsx";
import { failure, linkSaid, NEWEST_ONLY, noAddress, openLinks, type AddressProblem, type MadeShare, type NoShareAddress, type SharePerson, type SharePreview } from "./share-state.ts";
import { CANCELLED, cancelShare, loadShares, senders, shares } from "./shares.ts";
import { pressed, settle, settling } from "./steady.ts";

export interface SharedChat { id: string; title: string }

export function openShare(chat: SharedChat) {
  const label = `Share “${chat.title}”`;
  // A link that no clipboard took is only in the dialog, so only Done closes it then. Beside a
  // link, or a dialog that changed just now, a press closes nothing.
  let keep: "nothing" | "from a press" | "until done" = "nothing";
  const { sheet, close, render } = openSheet(label, "am-sheet shr-sheet", {
    canClose: () => keep === "nothing" && !settling(sheet),
    onKey: event => { if (event.key !== "Escape") return false; if (keep !== "until done") close(); return true; },
  });
  settle(sheet);
  render(<ShareView chat={chat} title={label} close={close} changed={() => settle(sheet)} keep={how => { keep = how; }} />);
  // The dialog, not one of its buttons, so a key held down presses nothing.
  sheet.tabIndex = -1;
  sheet.focus();
  void loadShares();
}

type Text = { kind: "loading" } | { kind: "refused"; why: string } | { kind: "no_address"; why: NoShareAddress } | { kind: "ready"; seen: SharePreview; changed: boolean };
/// The link the user makes. It is in this view alone, and goes with the dialog.
type Link = { kind: "none" } | { kind: "making" } | { kind: "failed"; why: string } | { kind: "made"; url: string; copied: boolean };

/// What the user sees of preview `seen`: without an address there is no link to read it for.
const textOf = (seen: SharePreview, changed: boolean): Text => seen.no_address ? { kind: "no_address", why: seen.no_address } : { kind: "ready", seen, changed };

/// Where the admin changes the server's address.
const settingOf = (problem: AddressProblem): SettingsPlace => problem === "publish_again"
  ? { path: openSub(CLOUDFLARE_SUB), rows: [], start: null }
  : { path: selectPage("webhooks"), rows: ["Public URL"], start: null };

const GONE = "This chat is gone. It may have been deleted elsewhere.";

function ShareView({ chat, title, close, changed, keep }: { chat: SharedChat; title: string; close(): void; changed(): void; keep(how: "nothing" | "from a press" | "until done"): void }) {
  const { made, people } = useStore(shares);
  const [text, setText] = useState<Text>({ kind: "loading" }), [link, setLink] = useState<Link>({ kind: "none" });
  const [person, setPerson] = useState<string | null>(null);
  const chosen = people.some(each => each.id === person) ? person : null;

  // Another button comes where the last one was.
  useLayoutEffect(changed, [text, link.kind]);
  useLayoutEffect(() => { keep(link.kind !== "made" ? "nothing" : link.copied ? "from a press" : "until done"); }, [link]);

  useEffect(() => {
    let active = true;
    void preview(chat.id).then(seen => { if (active) setText(textOf(seen, false)); }, (error: unknown) => { if (active) setText({ kind: "refused", why: failure(error, GONE) }); });
    return () => { active = false; };
  }, [chat.id]);

  const make = async ({ digest }: SharePreview) => {
    if (link.kind === "making") return;
    setLink({ kind: "making" });

    try {
      const { url } = await invoke<MadeShare>("make_share", { session: chat.id, person: chosen, digest });
      if (!url) throw new Error("The server made no link");
      // A web view can refuse the clipboard this long after the click: the link then waits for another.
      const copied = await writeClipboard(url).then(() => true, () => false);
      setLink({ kind: "made", url, copied });
      void loadShares();
    } catch (error) {
      // The server shares only the text the user saw: the one there is now shows, to look at again.
      const now = await preview(chat.id).catch(() => null);
      if (now && (now.no_address || now.digest !== digest)) { setText(textOf(now, true)); return setLink({ kind: "none" }); }
      setLink({ kind: "failed", why: failure(error, GONE) });
    }
  };

  return <>
    <div className="am-head"><b>{title}</b>{!MOBILE && <kbd>esc</kbd>}</div>
    {text.kind === "loading" && <div className="dmuted"><Spinner /> Reading the chat</div>}
    {text.kind === "refused" && <div className="am-msg bad" role="alert">{text.why}</div>}
    {text.kind === "no_address" && <div className="am-msg" role="alert">{noAddress(text.why)}</div>}
    {text.kind === "ready" && <>
      {text.changed && <div className="am-msg" role="alert"><b>The chat changed.</b> This is what they get now.</div>}
      <Preview copy={text.seen.copy} whose="You" />
      <ul className="shr-facts"><li>Only text. No files or tool results.</li><li>They keep their copy: you cannot take it back.</li></ul>
      {link.kind === "made" ? <Made url={link.url} copied={link.copied} said={copied => setLink({ ...link, copied })} /> : <>
        <Who people={people} chosen={chosen} pick={setPerson} />
        {link.kind === "failed" && <div className="am-msg bad" role="alert">{link.why}</div>}
      </>}
    </>}
    <OpenLinks links={openLinks(made, chat.id)} />
    <div className="gp-foot">
      <button type="button" className="dbtn quiet" onClick={pressed(close)}>{link.kind === "made" ? "Done" : "Close"}</button>
      {text.kind === "no_address" && text.why.can_set && <button type="button" className="dbtn pri" onClick={pressed(() => { close(); openSettings(settingOf(text.why.problem)); })}>{text.why.problem === "publish_again" ? "Open Cloudflare" : "Set the address"}</button>}
      {text.kind === "ready" && link.kind !== "made" && <button type="button" className="dbtn pri" disabled={link.kind === "making"} onClick={pressed(() => void make(text.seen))}>Copy link</button>}
    </div>
  </>;
}

const preview = (session: string) => invoke<SharePreview>("preview_share", { session });

function Who({ people, chosen, pick }: { people: readonly SharePerson[]; chosen: string | null; pick(id: string | null): void }) {
  const forget = ({ id, name }: SharePerson) => confirmSheet({
    title: `Forget ${name}?`,
    text: "Links you made for them stop working, and you approve them again next time.",
    action: "Forget",
    run: async () => { await invoke("remove_share_person", { id }); await loadShares(); },
  });

  return <fieldset className="shr-who"><legend>Who can get it</legend>
    <label><input type="radio" name="shr-who" checked={chosen === null} onChange={() => pick(null)} /><span>Anyone who asks with the link<small>Nothing is sent before you approve them. The first person you approve gets it.</small></span></label>
    {people.map(person => <div key={person.id}><label><input type="radio" name="shr-who" checked={chosen === person.id} onChange={() => pick(person.id)} /><span><bdi>{person.name}</bdi><small>Gets it without another question. So does anyone else on their server who has the link.</small></span></label><IconAction icon="remove" label={`Forget ${person.name}`} disabled={false} run={() => forget(person)} /></div>)}
    <p>The link works once, for 7 days.</p>
  </fieldset>;
}

function Made({ url, copied, said }: { url: string; copied: boolean; said(copied: boolean): void }) {
  const field = useRef<HTMLInputElement>(null);
  const copy = () => { void writeClipboard(url).then(() => said(true), () => { said(false); field.current?.select(); }); };
  return <div className="shr-made" role="status">
    <div className="am-line"><input ref={field} className="gp-field" aria-label="Share link" value={url} readOnly onFocus={event => event.currentTarget.select()} /><button type="button" className="dbtn pri" onClick={pressed(copy)}>{copied ? "Copy again" : "Copy"}</button></div>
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
  // The next link comes up to where the last one was.
  const box = useRef<HTMLDivElement>(null), ids = links.map(link => link.id).join();
  useLayoutEffect(() => { if (box.current) settle(box.current); }, [ids]);
  if (!links.length && !said) return null;

  return <div className={className} ref={box}>
    {links.map(link => <div key={link.id} role="note" aria-label="Open link"><span>{linkSaid(link)}</span><button type="button" className="dbtn small" disabled={busy} onClick={pressed(() => void cancel(link.id))}>Cancel link</button></div>)}
    {said && <div role="status" className={said.bad ? "derr" : "dmuted"}>{said.text}</div>}
  </div>;
}

/// Over an open chat: who shared it with the user, and its links that still work. It never scrolls away.
export function SharedStrip({ session }: { session: string }) {
  const made = useStore(shares, state => state.made), sender = useStore(senders, known => known[session] ?? null);
  return <>
    {sender !== null && <div className="dshared" role="note" aria-label="Shared chat"><span>Shared by <bdi>{sender.name}</bdi></span>{sender.newestOnly && <small>{NEWEST_ONLY}</small>}</div>}
    <OpenLinks key={session} links={openLinks(made, session)} className="shr-links dshared" />
  </>;
}

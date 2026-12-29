// The bell's part of sharing: who waits for the user's approval, and the
// chats that others shared with the user.
import { useId, useLayoutEffect, useRef, useState } from "react";
import { invoke } from "../ui/tauri.ts";
import { Code } from "./preview-view.tsx";
import { failure, type IncomingShare, type ShareRequest } from "./share-state.ts";
import { loadShares } from "./shares.ts";
import { pressed, settleMoved } from "./steady.ts";

export function SharesInBell({ requests, incoming, open }: { requests: readonly ShareRequest[]; incoming: readonly IncomingShare[]; open(id: string): void }) {
  // The server's order and list change while the user reads a code. Here a card keeps its
  // place until the bell closes, and a new one goes below. One that started over, with another
  // code, takes the place of its old card.
  const [cards, setCards] = useState(requests);
  const fresh = requests.filter(request => !cards.some(shown => shown.id === request.id));
  if (fresh.length) {
    const current = cards.map(shown => fresh.find(request => request.card === shown.card) ?? shown);
    setCards([...current, ...fresh.filter(request => !current.includes(request))]);
  }

  const list = useRef<HTMLDivElement>(null), tops = useRef(new WeakMap<Element, number>());
  const look = () => { if (list.current) settleMoved(list.current, tops.current); };
  useLayoutEffect(look);
  useLayoutEffect(() => {
    if (!list.current) return;
    // A card that grows, as with an error, moves those below it.
    const resized = new ResizeObserver(look);
    resized.observe(list.current);
    // A scroll brings another card under the pointer. It does not bubble, so it is caught on the way down.
    document.addEventListener("scroll", look, true);
    window.addEventListener("resize", look);
    return () => { resized.disconnect(); document.removeEventListener("scroll", look, true); window.removeEventListener("resize", look); };
  }, []);

  return <>
    <div className="shr-asks" ref={list}>{cards.map(request => <Request key={request.id} request={request} waits={requests.some(each => each.id === request.id)} />)}</div>
    {incoming.map(share => <Incoming key={share.id} share={share} open={() => open(share.id)} />)}
  </>;
}

type Answer = { kind: "none" } | { kind: "sending" } | { kind: "failed"; why: string } | { kind: "done"; said: string };

/// Puts the focus on the next card that waits, or on the bell's panel, when it was in `card`.
/// A pointer keeps its place: only keys scroll the list to where the focus goes.
function focusNext(card: HTMLElement, byKey: boolean) {
  if (document.activeElement !== document.body && !card.contains(document.activeElement)) return;
  const cards = [...card.parentElement?.children ?? []].filter(each => each instanceof HTMLElement), at = cards.indexOf(card);
  const next = [...cards.slice(at + 1), ...cards.slice(0, at)].find(each => each.dataset.waits !== undefined);
  (next ?? card.closest<HTMLElement>(".nt-pop"))?.focus({ preventScroll: !byKey });
}

/// One person who asks for a chat. Nothing here is a form or takes the focus by itself, so
/// only a press on Approve approves.
function Request({ request: { id, title, code, claimed_name, person }, waits }: { request: ShareRequest; waits: boolean }) {
  const [name, setName] = useState(""), [answer, setAnswer] = useState<Answer>({ kind: "none" });
  const heading = useId(), field = useId(), card = useRef<HTMLDivElement>(null);
  const done = answer.kind === "done" ? answer.said : !waits && answer.kind !== "sending" ? "No longer waiting." : null;
  const busy = answer.kind === "sending" || done !== null;

  const send = async (approve: boolean, byKey: boolean) => {
    if (busy) return;
    setAnswer({ kind: "sending" });

    try {
      await invoke("answer_share_request", { id, approve, saveAs: approve && person === null ? name.trim() || null : null });
      setAnswer({ kind: "done", said: approve ? "Approved." : "Refused." });
      void loadShares();
    } catch (error) {
      setAnswer({ kind: "failed", why: failure(error, "This request does not wait any more.") });
      return;
    }

    if (card.current) focusNext(card.current, byKey);
  };

  return <div className="shr-ask" role="group" aria-labelledby={heading} ref={card} tabIndex={-1} data-waits={busy ? undefined : ""}>
    <b id={heading}>{person === null ? "Someone" : <bdi>{person}</bdi>} wants “<bdi>{title}</bdi>”</b>
    <Code code={code} />
    <p className="shr-check" role="status">{done ?? "Check it with them first."}</p>
    {person === null && <>
      {claimed_name !== null && <p className="shr-claim">Calls itself “<bdi>{claimed_name}</bdi>”. Nobody checked this name.</p>}
      <label htmlFor={field}>Save this person as</label>
      <input id={field} className="ip-field" value={name} maxLength={64} placeholder="Optional" autoComplete="off" spellCheck={false} disabled={busy} onChange={event => setName(event.currentTarget.value)} />
    </>}
    {answer.kind === "failed" && done === null && <p className="derr" role="alert">{answer.why}</p>}
    <div className="shr-acts"><button type="button" className="dbtn" disabled={busy} onClick={pressed(byKey => void send(false, byKey))}>Refuse</button><button type="button" className="dbtn" disabled={busy} onClick={pressed(byKey => void send(true, byKey))}>Approve</button></div>
  </div>;
}

function Incoming({ share: { state, title, code, from }, open }: { share: IncomingShare; open(): void }) {
  const who = <bdi>{from ?? code ?? "No code yet"}</bdi>, ready = state === "ready", news = ready || state === "unavailable";
  // The title is the sender's: the words before it are the app's, so it cannot pose as a notice.
  const text = ready ? <>Shared chat: <bdi>{title ?? "no title"}</bdi></> : state === "unavailable" ? "A shared chat did not arrive" : "Waiting for a shared chat";
  return <button type="button" className={`nt-row${news ? " unread" : ""}`} onClick={open}><span className="nt-dot" /><span className="nt-t"><b>{text}</b><span>{ready ? <>Shared by {who}, ready to add</> : who}</span></span></button>;
}

// The bell's part of sharing: who waits for the user's approval, and the
// chats that others shared with the user.
import { useId, useState } from "react";
import { invoke } from "../ui/tauri.ts";
import { Code } from "./preview-view.tsx";
import { failure, type IncomingShare, type ShareRequest } from "./share-state.ts";
import { loadShares } from "./shares.ts";

export function SharesInBell({ requests, incoming, open }: { requests: readonly ShareRequest[]; incoming: readonly IncomingShare[]; open(id: string): void }) {
  return <>
    {requests.map(request => <Request key={request.id} request={request} />)}
    {incoming.map(share => <Incoming key={share.id} share={share} open={() => open(share.id)} />)}
  </>;
}

/// One person who asks for a chat. Nothing here is a form or takes the focus by itself, so
/// only a press on Approve approves.
function Request({ request: { id, title, code, claimed_name, person } }: { request: ShareRequest }) {
  const [name, setName] = useState(""), [busy, setBusy] = useState(false), [error, setError] = useState<string | null>(null);
  const heading = useId(), field = useId();
  const answer = async (approve: boolean) => {
    setBusy(true);
    setError(null);

    try {
      await invoke("answer_share_request", { id, approve, saveAs: approve && person === null ? name.trim() || null : null });
      await loadShares();
    } catch (failed) {
      setError(failure(failed, "This request does not wait any more."));
    }

    setBusy(false);
  };

  return <div className="shr-ask" role="group" aria-labelledby={heading}>
    <b id={heading}>{person === null ? "Someone" : <bdi>{person}</bdi>} wants “<bdi>{title}</bdi>”</b>
    <Code code={code} />
    <p className="shr-check">Check it with them first.</p>
    {person === null && <>
      {claimed_name !== null && <p className="shr-claim">Calls itself “<bdi>{claimed_name}</bdi>”. Nobody checked this name.</p>}
      <label htmlFor={field}>Save this person as</label>
      <input id={field} className="ip-field" value={name} maxLength={64} placeholder="Optional" autoComplete="off" spellCheck={false} disabled={busy} onChange={event => setName(event.currentTarget.value)} />
    </>}
    {error !== null && <p className="derr" role="alert">{error}</p>}
    <div className="shr-acts"><button type="button" className="dbtn" disabled={busy} onClick={() => void answer(false)}>Refuse</button><button type="button" className="dbtn" disabled={busy} onClick={() => void answer(true)}>Approve</button></div>
  </div>;
}

/// What a share the user opened is now, for its row.
function said({ state, title, code, from }: IncomingShare): { text: string; about: string; news: boolean } {
  const who = from ?? code;
  switch (state) {
    case "ready": return { text: title ?? "Shared chat", about: `Shared by ${who}, ready to add`, news: true };
    case "unavailable": return { text: "A shared chat did not arrive", about: who, news: true };
    case "waiting":
    case "added":
    case "unknown": return { text: "Waiting for a shared chat", about: who, news: false };
  }
}

function Incoming({ share, open }: { share: IncomingShare; open(): void }) {
  const { text, about, news } = said(share);
  return <button type="button" className={`nt-row${news ? " unread" : ""}`} onClick={open}><span className="nt-dot" /><span className="nt-t"><b>{text}</b><span>{about}</span></span></button>;
}

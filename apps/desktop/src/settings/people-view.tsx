import { useState } from "react";
import { invoke } from "../ui/tauri.ts";
import { CopyAction, FormEnd, FormRow, IconAction } from "../ui/kit.tsx";
import { inviteLeft, memberLine, useAbout, useTitle, type Invitation, type Member, type People, type SharedUse } from "./people-state.ts";

/// Settings > People: for the admin, who is on the server and what they may use; for a member,
/// what is shared with them.
export function PeopleView({ people, update }: { people: People; update(people: People): void }) {
  const [busy, setBusy] = useState(false), [error, setError] = useState("");
  const [inviting, setInviting] = useState(false);
  const [invitation, setInvitation] = useState<(Invitation & { name: string }) | null>(null);

  /// Runs a change that answers with the people as they are now.
  const change = async (command: string, args: Record<string, unknown>) => {
    setBusy(true);
    setError("");
    try { update(await invoke<People>(command, args)); }
    catch (e) { setError(String(e)); }
    finally { setBusy(false); }
  };

  const invited = async (made: Invitation & { name: string }) => {
    setInviting(false);
    setInvitation(made);
    // The new row; the link is on screen whether or not this read works.
    await invoke<People | null>("list_people").then(next => { if (next) update(next); }, e => console.warn(e));
  };

  if (!people.admin) return <MemberUses people={people} />;

  return <>
    <div className="dmuted dmodels-intro">Each person has their own chats, memory, apps and ChatGPT. They see nothing of yours.</div>
    <div className="dsec-title dsplit"><h3>People</h3>{!inviting && <IconAction icon="plus" label="Invite someone" disabled={busy} run={() => { setInvitation(null); setInviting(true); }} />}</div>
    {invitation && <InvitationCard invitation={invitation} dismiss={() => setInvitation(null)} />}
    {inviting && <InviteForm invited={made => void invited(made)} cancel={() => setInviting(false)} />}
    <div className="dfrows new">
      <div className="dsecret-top" role="group" aria-label="You"><span className="tt"><b>You</b><small>Admin</small></span></div>
      {people.members.map(member => <MemberRow key={member.id} member={member} busy={busy} change={change} />)}
      {people.invites.map(invite => <div className="dsecret-top" key={invite.id} role="group" aria-label={invite.name}>
        <span className="tt"><b>{invite.name}</b><small>{inviteLeft(invite.expires_at, Date.now())}</small></span>
        <IconAction icon="x" label={`Cancel the invitation for ${invite.name}`} disabled={busy} run={() => void change("cancel_person_invite", { id: invite.id })} />
      </div>)}
    </div>
    {error && <div className="derr" role="alert">{error}</div>}
    <h3 className="dsec-title">Shared with everyone you invite</h3>
    <div className="dmuted dmodels-intro">You pay for what they use. Your ChatGPT, apps and secrets are never shared.</div>
    {people.uses.length === 0
      ? <div className="dmuted">Add a key in Settings, Models to share it.</div>
      : <div className="dcard">{people.uses.map(({ shared_use, service, shared }) => <div className="dtoggle" key={shared_use}>
        <span><b>{useTitle(shared_use)}</b><small>{useAbout(shared_use)} · {service}</small></span>
        <button type="button" className="dswitch" role="switch" aria-label={`Share ${useTitle(shared_use)}`} aria-checked={shared} disabled={busy}
          onClick={() => void change("share_use", { sharedUse: shared_use satisfies SharedUse, shared: !shared })} />
      </div>)}</div>}
  </>;
}

/// What a member may use of the server's keys.
function MemberUses({ people }: { people: People }) {
  return <>
    <div className="dmuted dmodels-intro">Your chats, memory and apps are your own account's. The admin runs the computer they are kept on.</div>
    <h3 className="dsec-title">Shared with you</h3>
    {people.uses.length === 0
      ? <div className="dmuted">Nothing yet. Connect your own ChatGPT in Settings, Models.</div>
      : <div className="dfrows new">{people.uses.map(({ shared_use }) => <div className="dsecret-top" key={shared_use}><span className="tt"><b>{useTitle(shared_use)}</b><small>{useAbout(shared_use)}</small></span></div>)}</div>}
  </>;
}

function InviteForm({ invited, cancel }: { invited(made: Invitation & { name: string }): void; cancel(): void }) {
  const [name, setName] = useState(""), [busy, setBusy] = useState(false), [error, setError] = useState("");

  const invite = async () => {
    const who = name.trim();
    if (!who) { setError("Enter a name."); return; }

    setBusy(true);
    setError("");
    try { invited({ ...await invoke<Invitation>("invite_person", { name: who }), name: who }); }
    catch (e) { setError(String(e)); setBusy(false); }
  };

  return <form className="dfrows new" aria-label="Invite someone" onSubmit={e => { e.preventDefault(); void invite(); }}>
    <FormRow title="Name" id="person-name" error={error} note="What you call them here.">
      <input id="person-name" autoFocus maxLength={64} autoComplete="off" disabled={busy} value={name} onChange={e => setName(e.currentTarget.value)} />
    </FormRow>
    <FormEnd submit="Create invitation" busy={busy ? "Creating…" : null} ready={true} error="" cancel={cancel} />
  </form>;
}

/// A new invitation, which the server shows only once.
function InvitationCard({ invitation, dismiss }: { invitation: Invitation & { name: string }; dismiss(): void }) {
  return <div className="dfrows new" role="status" aria-label={`Invitation for ${invitation.name}`}>
    <div className="dsecret-top">
      <span className="tt"><b>Invitation for {invitation.name}</b><small>Send the link, or let them scan the code in Thingy. It works once, for 7 days, and is shown only now.</small><span className="dmono">{invitation.link}</span></span>
      <CopyAction label="Copy link" text={invitation.link} />
      <IconAction icon="x" label="Dismiss" disabled={false} run={dismiss} />
    </div>
    <div className="qr" role="img" aria-label="Invitation QR code" dangerouslySetInnerHTML={{ __html: invitation.qr_svg }} />
  </div>;
}

/// One person, with the question before their access or their data goes.
function MemberRow({ member, busy, change }: { member: Member; busy: boolean; change(command: string, args: Record<string, unknown>): Promise<void> }) {
  const [asking, setAsking] = useState(false);
  const { command, action, note } = member.removed
    ? { command: "delete_person_data", action: "Delete data", note: "Deletes their chats, memory and everything else they have here. This cannot be undone." }
    : { command: "remove_person", action: "Remove", note: "Their devices sign out and their routines stop now. Their data stays until you delete it." };

  return <div role="group" aria-label={member.name}>
    <div className="dsecret-top">
      <span className="tt"><b>{member.name}</b><small>{memberLine(member)}</small></span>
      {!asking && <IconAction icon={member.removed ? "remove" : "x"} label={`${action}: ${member.name}`} disabled={busy} run={() => setAsking(true)} />}
    </div>
    {asking && <div className="dask"><div className="dmuted dblock">{note}</div><div className="dline">
      <button type="button" className="dbtn warn" disabled={busy} onClick={() => void change(command, { id: member.id }).then(() => setAsking(false))}>{action}</button>
      <button type="button" className="dbtn quiet" disabled={busy} onClick={() => setAsking(false)}>Cancel</button>
    </div></div>}
  </div>;
}

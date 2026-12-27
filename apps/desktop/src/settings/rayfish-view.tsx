import { useEffect, useRef, useState } from "react";
import { invoke } from "../ui/tauri.ts";
import { Icon } from "../ui/icons.tsx";
import { Spinner } from "../ui/kit.tsx";
import { writeClipboard } from "../ui/parts.ts";
import { BackToApps } from "./app-permissions-view.tsx";
import { machineLabel, networkLabel, networkName, rayfishSubtitle, type RayfishForm, type RayfishInvite, type RayfishMachine, type RayfishNetwork, type RayfishState } from "./rayfish-state.ts";

/// How often the open page reads the networks: another machine may let Thingy in, or join.
const REFRESH_MS = 3000;

/// Rayfish under Integrations; it opens the user's networks. There is nothing to turn on.
export function RayfishRow({ state, open }: { state: RayfishState; open(): void }) {
  const usable = state.unavailable === null;
  return <div className={`dappr${usable ? " on" : ""}`} data-integration="rayfish" role={usable ? "button" : undefined} tabIndex={usable ? 0 : undefined} onClick={usable ? open : undefined}
    onKeyDown={usable ? event => { if (event.key === "Enter" || event.key === " ") { event.preventDefault(); open(); } } : undefined}>
    <img className="dalogo" src="rayfish.png" alt="" />
    <span className="tt"><b>Rayfish</b><small>{rayfishSubtitle(state)}</small></span>
    {usable ? <span className="dmuted"><Icon name="chev" /></span> : <span className="dmuted">Unavailable</span>}
  </div>;
}

/// What the page shows when it opens on a server that does not know Rayfish.
const TOO_OLD: RayfishState = { unavailable: "This server is too old for Rayfish. Update it to use your networks.", networks: [] };

interface Invite { network: string; code: string }

/// The user's networks: create one, join one, invite a machine, leave.
export function RayfishPage({ back, initial, changed }: { back: (() => void) | null; initial: RayfishState | null; changed(state: RayfishState): void }) {
  const [state, setState] = useState(initial);
  const [form, setForm] = useState<RayfishForm>({ kind: "closed" });
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");
  const [invite, setInvite] = useState<Invite | null>(null);
  const [leaving, setLeaving] = useState<string | null>(null);
  // An answer to a read that began before a change would show the list as it was.
  const version = useRef(0);

  const show = (next: RayfishState) => { version.current++; setState(next); changed(next); };

  useEffect(() => {
    let open = true, timer: ReturnType<typeof setTimeout>;

    const read = async () => {
      const started = version.current;
      try {
        const next = await invoke<RayfishState | null>("get_rayfish");
        if (open && version.current === started) {
          const now = next ?? TOO_OLD;
          setState(now);
          changed(now);
        }
      } catch (failure) {
        // One missed read keeps what is shown; with nothing to show, it says why.
        if (open && version.current === started) setState(current => current ?? { unavailable: String(failure), networks: [] });
      }
      if (open) timer = setTimeout(() => void read(), REFRESH_MS);
    };
    void read();

    return () => { open = false; clearTimeout(timer); };
    // The page reads for as long as it is open, whatever it draws meanwhile.
  }, []);

  /// Runs one change at a time and shows why it failed.
  const run = async (change: () => Promise<void>) => {
    if (busy) return;
    setBusy(true);
    setError("");
    try { await change(); } catch (failure) { setError(String(failure)); } finally { setBusy(false); }
  };

  const makeInvite = async (network: string) => {
    const made = await invoke<RayfishInvite>("invite_to_rayfish_network", { network });
    setInvite({ network, code: made.code });
  };

  const create = (name: string) => {
    if (!name) return setError("Type a name for the network");

    void run(async () => {
      const known = new Set(state?.networks.map(network => network.name));
      const next = await invoke<RayfishState>("create_rayfish_network", { name });
      show(next);
      setForm({ kind: "closed" });
      const made = next.networks.find(network => network.can_invite && !known.has(network.name));
      if (made) await makeInvite(made.name);
    });
  };

  const join = (code: string) => {
    if (!code) return setError("Paste an invite code or a network key");

    void run(async () => {
      show(await invoke<RayfishState>("join_rayfish_network", { code }));
      setForm({ kind: "closed" });
    });
  };

  const submit = () => {
    if (form.kind === "create") create(form.name.trim());
    if (form.kind === "join") join(form.code.trim());
  };

  const leave = (network: string) => run(async () => {
    show(await invoke<RayfishState>("leave_rayfish_network", { network }));
    setLeaving(null);
    if (invite?.network === network) setInvite(null);
  });

  return <>
    {back && <div className="dhead"><BackToApps back={back} /><img className="dalogo" src="rayfish.png" alt="" /><span className="tt"><b>Rayfish</b><small>Private networks between your machines. Thingy reaches the MCP servers on them.</small></span></div>}
    <div className="dlist dapps">
      {error && <div className="derr dpad" role="alert">{error}</div>}
      {!state && !error && <div className="dmuted dpad"><Spinner /></div>}
      {state?.networks.map(network => <NetworkRow key={`${network.state}:${network.name}`} network={network} busy={busy} leaving={leaving === network.name}
        invite={() => void run(() => makeInvite(network.name))} askLeave={() => setLeaving(network.name)} cancelLeave={() => setLeaving(null)} leave={() => void leave(network.name)} />)}
      {state?.unavailable && <div className="dmuted dpad dblock" role="status">{state.unavailable}</div>}
      {state?.unavailable === null && state.networks.length === 0 && <div className="dmuted dpad dblock">No networks yet. Create one and invite your machines, or join one you have.</div>}
      {invite && <InviteCard key={invite.code} invite={invite} dismiss={() => setInvite(null)} />}
      {state?.unavailable === null && (form.kind === "closed"
        ? <div className="dpad dline">
          <button type="button" className="dbtn pri" disabled={busy} onClick={() => { setError(""); setForm({ kind: "create", name: "" }); }}>Create network</button>
          <button type="button" className="dbtn" disabled={busy} onClick={() => { setError(""); setForm({ kind: "join", code: "" }); }}>Join network</button>
          {busy && <Spinner />}
        </div>
        : <NetworkForm key={form.kind} form={form} busy={busy} change={setForm} submit={submit} cancel={() => { setError(""); setForm({ kind: "closed" }); }} />)}
    </div>
  </>;
}

function NetworkRow({ network, busy, leaving, invite, askLeave, cancelLeave, leave }: { network: RayfishNetwork; busy: boolean; leaving: boolean; invite(): void; askLeave(): void; cancelLeave(): void; leave(): void }) {
  const name = networkName(network), waits = network.state === "waiting_for_approval";
  return <><div className="dappr" data-network={network.name}>
    <span className="tt"><b>{name}</b><small>{leaving ? `Leave ${name}?${network.can_invite ? " Other machines may lose the only one that can invite to it." : ""}` : `${networkLabel(network)}${network.address ? ` · ${network.address}` : ""}`}</small></span>
    {leaving
      ? <><button type="button" className="dbtn quiet small" disabled={busy} onClick={cancelLeave}>Cancel</button><button type="button" className="dbtn warn small" disabled={busy} onClick={leave}>Leave</button></>
      : <>
        {network.can_invite && <button type="button" className="dbtn quiet small" disabled={busy} onClick={invite}>Invite</button>}
        {!waits && <button type="button" className="dbtn quiet small" disabled={busy} onClick={askLeave}>Leave</button>}
      </>}
  </div>
  {network.peers.length > 0 && <Machines network={name} machines={network.peers} />}</>;
}

function Machines({ network, machines }: { network: string; machines: RayfishMachine[] }) {
  return <ul className="dmachines" aria-label={`Machines on ${network}`}>
    {machines.map(machine => <li key={machine.address} data-state={machine.state}>
      <i className="ddot" aria-hidden="true" /><b>{machine.name}</b><span className="addr">{machine.address}</span><span className="state">{machineLabel(machine.state)}</span>
    </li>)}
  </ul>;
}

function InviteCard({ invite, dismiss }: { invite: Invite; dismiss(): void }) {
  const [copied, setCopied] = useState(false);
  const copy = async () => { try { await writeClipboard(invite.code); setCopied(true); } catch { setCopied(false); } };

  return <div className="dcard" role="status">
    <div className="head"><b>Invite to {invite.network}</b></div>
    <small className="dmuted">Works once, for 7 days. On the other machine, run <span className="dmono">ray join</span> with this code.</small>
    <div className="kv"><span>Code</span><span className="dmono" style={{ overflowWrap: "anywhere" }}>{invite.code}</span></div>
    <div className="acts">
      <button type="button" className="dbtn small pri" onClick={() => void copy()}>{copied ? "Copied" : "Copy invite"}</button>
      <button type="button" className="dbtn small quiet" onClick={dismiss}>Done</button>
    </div>
  </div>;
}

function NetworkForm({ form, busy, change, submit, cancel }: { form: Exclude<RayfishForm, { kind: "closed" }>; busy: boolean; change(form: RayfishForm): void; submit(): void; cancel(): void }) {
  const input = { autoComplete: "off", spellCheck: false, autoFocus: true, disabled: busy } as const;
  return <form className="dform dmcp" onSubmit={event => { event.preventDefault(); submit(); }} onKeyDown={event => { if (event.key === "Escape") { event.stopPropagation(); cancel(); } }}>
    {form.kind === "create"
      ? <label className="dfield"><span>Network name</span><input {...input} maxLength={60} placeholder="home" value={form.name} onChange={event => change({ kind: "create", name: event.currentTarget.value })} />
        <small className="note">Machines get names on it, such as nas.home.ray.</small></label>
      : <label className="dfield"><span>Invite code or network key</span><input {...input} maxLength={1000} value={form.code} onChange={event => change({ kind: "join", code: event.currentTarget.value })} />
        <small className="note">With a network key, someone on the network has to let Thingy in.</small></label>}
    <div className="dline">{busy
      ? <span className="dmuted"><Spinner /> {form.kind === "create" ? "Creating…" : "Joining…"}</span>
      : <><button type="submit" className="dbtn pri">{form.kind === "create" ? "Create" : "Join"}</button><button type="button" className="dbtn quiet" onClick={cancel}>Cancel</button></>}</div>
  </form>;
}

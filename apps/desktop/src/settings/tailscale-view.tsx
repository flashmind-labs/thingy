import { useEffect, useRef, useState } from "react";
import { invoke } from "../ui/tauri.ts";
import { Icon } from "../ui/icons.tsx";
import { Spinner } from "../ui/kit.tsx";
import { BackToApps } from "./app-permissions-view.tsx";
import { tailscaleSubtitle, type TailscaleMachine, type TailscaleState } from "./tailscale-state.ts";

/// How often the open page reads the tailnet: the user signs in elsewhere, and machines come and go.
const REFRESH_MS = 3000;

function TailscaleLogo() { return <img className="dalogo" src="tailscale.svg" alt="" />; }

/// Tailscale under Integrations; it opens the sign-in and the machines.
export function TailscaleRow({ state, open }: { state: TailscaleState; open(): void }) {
  const usable = state.unavailable === null;
  return <div className={`dappr${state.status === "connected" ? " on" : ""}`} data-integration="tailscale" role={usable ? "button" : undefined} tabIndex={usable ? 0 : undefined} onClick={usable ? open : undefined}
    onKeyDown={usable ? event => { if (event.key === "Enter" || event.key === " ") { event.preventDefault(); open(); } } : undefined}>
    <TailscaleLogo />
    <span className="tt"><b>Tailscale</b><small>{tailscaleSubtitle(state)}</small></span>
    {usable ? <span className="dmuted"><Icon name="chev" /></span> : <span className="dmuted">Unavailable</span>}
  </div>;
}

type Busy = "sign_in" | "sign_out" | null;

/// The user's tailnet: sign in, see its machines, sign out.
export function TailscalePage({ back, initial, changed }: { back: (() => void) | null; initial: TailscaleState | null; changed(state: TailscaleState): void }) {
  const [state, setState] = useState(initial);
  const [busy, setBusy] = useState<Busy>(null);
  const [error, setError] = useState("");
  const [leaving, setLeaving] = useState(false);
  // An answer to a read that began before a change would show what was there before.
  const version = useRef(0);

  const show = (next: TailscaleState) => { version.current++; setState(next); changed(next); };

  useEffect(() => {
    let open = true, timer: ReturnType<typeof setTimeout>;

    const read = async () => {
      const started = version.current;
      // One missed read keeps what is shown.
      const next = await invoke<TailscaleState | null>("get_tailscale").catch(() => null);
      if (open && next && version.current === started) { setState(next); changed(next); }
      if (open) timer = setTimeout(() => void read(), REFRESH_MS);
    };
    void read();

    return () => { open = false; clearTimeout(timer); };
    // The page reads for as long as it is open, whatever it draws meanwhile.
  }, []);

  const openPage = (url: string) => { invoke("open_url", { url }).catch((failure: unknown) => setError(String(failure))); };

  /// Runs one change at a time and shows why it failed.
  const run = async (what: Exclude<Busy, null>, change: () => Promise<TailscaleState>) => {
    if (busy) return null;
    setBusy(what);
    setError("");
    try {
      const next = await change();
      show(next);
      return next;
    } catch (failure) {
      setError(String(failure));
      return null;
    } finally {
      setBusy(null);
    }
  };

  const signIn = async () => {
    const next = await run("sign_in", () => invoke<TailscaleState>("sign_in_tailscale"));
    if (next?.sign_in_url) openPage(next.sign_in_url);
  };

  const signOut = async () => {
    await run("sign_out", () => invoke<TailscaleState>("sign_out_tailscale"));
    setLeaving(false);
  };

  return <>
    {back && <div className="dhead"><BackToApps back={back} /><TailscaleLogo /><span className="tt"><b>Tailscale</b><small>Your tailnet. Thingy reaches the MCP servers on it.</small></span></div>}
    <div className="dlist dapps">
      {error && <div className="derr dpad" role="alert">{error}</div>}
      {state ? <Body state={state} busy={busy} leaving={leaving} openPage={openPage} signIn={() => void signIn()} signOut={() => void signOut()} askLeave={setLeaving} /> : <div className="dmuted dpad"><Spinner /></div>}
    </div>
  </>;
}

interface BodyProps { state: TailscaleState; busy: Busy; leaving: boolean; openPage(url: string): void; signIn(): void; signOut(): void; askLeave(ask: boolean): void }

function Body({ state, busy, leaving, openPage, signIn, signOut, askLeave }: BodyProps) {
  if (state.unavailable) return <div className="dmuted dpad dblock" role="status">{state.unavailable}</div>;

  if (state.status === "signed_out") return <>
    <div className="dmuted dpad dblock">Thingy joins your tailnet as a machine named thingy. No machine on it can connect to Thingy.</div>
    <div className="dpad dline"><button type="button" className="dbtn pri" disabled={busy !== null} onClick={signIn}>Sign in with Tailscale</button>{busy && <Spinner />}</div>
  </>;

  const page = state.sign_in_url;
  if (state.status === "signing_in") return <>
    <div className="dmuted dpad dblock" role="status">Finish signing in in your browser. This page follows on its own.</div>
    <div className="dpad dline">
      {page && <button type="button" className="dbtn" disabled={busy !== null} onClick={() => openPage(page)}>Open the page again</button>}
      <button type="button" className="dbtn quiet" disabled={busy !== null} onClick={signOut}>Cancel</button>
      {busy && <Spinner />}
    </div>
  </>;

  const name = state.tailnet ?? "Your tailnet";
  return <>
    <div className="dappr" data-tailnet={name}>
      <span className="tt"><b>{name}</b><small>{leaving ? "Sign out? MCP servers on your tailnet stop working." : `${tailscaleSubtitle(state)}${state.address ? ` · ${state.address}` : ""}`}</small></span>
      {leaving
        ? <><button type="button" className="dbtn quiet small" disabled={busy !== null} onClick={() => askLeave(false)}>Cancel</button><button type="button" className="dbtn warn small" disabled={busy !== null} onClick={signOut}>Sign out</button></>
        : <>
          {state.status === "expired" && <button type="button" className="dbtn pri small" disabled={busy !== null} onClick={signIn}>Sign in again</button>}
          <button type="button" className="dbtn quiet small" disabled={busy !== null} onClick={() => askLeave(true)}>Sign out</button>
        </>}
      {busy && <Spinner />}
    </div>
    {state.machines.length > 0 && <Machines machines={state.machines} />}
  </>;
}

function Machines({ machines }: { machines: TailscaleMachine[] }) {
  return <ul className="dmachines" aria-label="Machines on your tailnet">
    {machines.map(machine => <li key={machine.address} data-state={machine.online ? "connected" : "offline"}>
      <i className="ddot" aria-hidden="true" /><b>{machine.name}</b><span className="addr">{machine.address}</span><span className="state">{machine.online ? "Online" : "Offline"}</span>
    </li>)}
  </ul>;
}

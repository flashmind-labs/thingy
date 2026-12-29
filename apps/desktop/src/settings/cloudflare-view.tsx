import { useCallback, useEffect, useState } from "react";
import { IS_TAURI, invoke } from "../ui/tauri.ts";
import { Icon } from "../ui/icons.tsx";
import { CopyAction, FormEnd, FormRow, Spinner } from "../ui/kit.tsx";
import { AppToolList, BackToApps } from "./app-permissions-view.tsx";
import {
  CLOUDFLARE_APP, addressOf, cloudflareCard, cloudflareOpen, cloudflareSubtitle, cloudflareUnsettled, replaceQuestion,
  type CloudflarePublished, type CloudflareRecord, type CloudflareState, type CloudflareZone,
} from "./cloudflare-state.ts";
import { allowedTools, chooseTool, needsConfirm, stateOf, type AppTools } from "./tool-permissions-state.ts";
import { refusal } from "./webhooks-state.ts";

/// How often a card that waits for its address looks again.
const LOOK_AGAIN_MS = 5000;

/// Runs one change at a time and shows what is going on.
type Run = (doing: string, work: () => Promise<void>) => void;

function CloudflareLogo() { return <img className="dalogo" src="cloudflare.svg" alt="" />; }

/// Cloudflare under Integrations; it opens the server's address.
export function CloudflareRow({ state, open }: { state: CloudflareState | null; open(): void }) {
  const subtitle = cloudflareSubtitle(state);
  if (subtitle === null) return null;
  return <div className={`dappr${state?.published?.connected ? " on" : ""}`} data-integration="cloudflare" role="button" tabIndex={0} onClick={open}
    onKeyDown={event => { if (event.key === "Enter" || event.key === " ") { event.preventDefault(); open(); } }}>
    <CloudflareLogo />
    <span className="tt"><b>Cloudflare</b><small>{subtitle}</small></span>
    <span className="dmuted"><Icon name="chev" /></span>
  </div>;
}

/// Gives webhooks and share links an address on the owner's domain, and shows whether it works.
export function CloudflarePage({ back, initial, changed }: {
  back: (() => void) | null; initial: CloudflareState | null; changed(state: CloudflareState | null): void;
}) {
  const [state, setState] = useState(initial);
  const change = useCallback((next: CloudflareState | null) => { setState(next); changed(next); }, [changed]);
  const [doing, setDoing] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);

  // A server from before this answers with an error: the card stays hidden.
  useEffect(() => {
    let live = true;
    invoke<CloudflareState | null>("get_cloudflare").then(next => { if (live) change(next); }, e => console.warn(e));
    return () => { live = false; };
  }, [change]);

  useEffect(() => {
    if (!cloudflareUnsettled(state) || doing !== null) return;
    let live = true;
    const timer = window.setTimeout(() => {
      invoke<CloudflareState | null>("get_cloudflare").then(next => { if (live) change(next); }, e => console.warn(e));
    }, LOOK_AGAIN_MS);
    return () => { live = false; window.clearTimeout(timer); };
  }, [state, doing, change]);

  const run: Run = (what, work) => {
    setDoing(what);
    setError(null);
    void work().catch(async e => {
      setError(refusal(e).message);
      // The server may have finished, or ended the sign-in: show what is true now.
      const now = await invoke<CloudflareState | null>("get_cloudflare").catch(() => null);
      if (now !== null) change(now);
    }).finally(() => setDoing(null));
  };
  const signIn = () => run("Waiting for the browser…", async () => change(await invoke<CloudflareState>("connect_cloudflare")));
  const stop = () => run("Stopping…", async () => change(await invoke<CloudflareState>("stop_cloudflare")));
  const restart = () => run("Starting…", async () => change(await invoke<CloudflareState>("restart_cloudflare")));
  const signOut = () => run("Signing out…", async () => change(await invoke<CloudflareState>("sign_out_cloudflare")));
  const letAssistant = (on: boolean) => run("Saving…", async () => change(await invoke<CloudflareState>("set_cloudflare_assistant", { on })));
  const remove = (forget: boolean) => run("Removing…", async () => change(await invoke<CloudflareState>("remove_cloudflare", { forget })));

  const card = cloudflareCard(state, IS_TAURI);
  if (card.kind === "hidden") return null;

  const leftover = card.kind === "sign_in" || card.kind === "pick" ? card.leftover : null;

  return <>
    {back && <div className="dhead"><BackToApps back={back} /><CloudflareLogo /><span className="tt"><b>Cloudflare</b></span></div>}
    <div className="dcloud" role="group" aria-label="Cloudflare">
      <div className="dmuted dmodels-intro">A public address for webhooks and share links, on your own domain. The app and your chats stay private.</div>
      {card.kind === "unavailable" && <div className="dmuted" role="status">{card.why}</div>}
      {card.kind === "sign_in" && <div className="dfrows new"><div className="dsecret-top">
        <span className="tt"><b>Connect your account</b><small>When Cloudflare asks, pick <b>Requested scopes</b>, then Continue.</small></span>
        {doing !== null ? <Doing what={doing} /> : <button type="button" className="dbtn pri" onClick={signIn}>Sign in with Cloudflare</button>}
      </div></div>}
      {card.kind === "pick" && <PublishForm zones={card.zones} doing={doing} run={run} change={change} />}
      {card.kind === "published" && <div className="dfrows new"><div className="dsecret-top">
        <i className={`dcloud-dot${card.site.connected ? " on" : ""}`} aria-hidden="true" />
        <span className="tt"><b className="dmono">{card.site.url}</b><small>{card.site.connected ? cloudflareOpen(card.site) : `Not connected: ${card.site.problem ?? "no answer"}`}</small></span>
        {doing !== null ? <Doing what={doing} /> : <>
          <CopyAction label="Copy address" text={card.site.url} />
          {state?.can_change === true && <button type="button" className="dbtn quiet small" onClick={stop}>Stop publishing</button>}
        </>}
      </div></div>}
      {error !== null && <div className="derr" role="alert">{error}</div>}
      {leftover !== null && doing === null && <div className="dfrows new"><div className="dsecret-top">
        <span className="tt"><b className="dmono">{leftover}</b><small>Stopped, but still set up on Cloudflare.{card.kind === "sign_in" && " Sign in to remove it there."}</small></span>
        {state?.can_restart === true && <button type="button" className="dbtn small" onClick={restart}>Start again</button>}
        {card.kind === "pick" && <button type="button" className="dbtn warn small" onClick={() => remove(false)}>Remove</button>}
        <button type="button" className="dbtn quiet small" title="Leaves it on Cloudflare" onClick={() => remove(true)}>Forget</button>
      </div></div>}
      {state?.signed_in === true && state.can_change && typeof state.assistant === "boolean" && <div className="dfrows new"><div className="dsecret-top">
        <span className="tt"><b>Let the assistant use Cloudflare</b><small>Your domains, DNS records and tunnels, with this sign-in. It asks before it changes anything.</small></span>
        <button type="button" className="dswitch" role="switch" aria-label="Let the assistant use Cloudflare" aria-checked={state.assistant} disabled={doing !== null} onClick={() => letAssistant(state.assistant !== true)} />
      </div>{state.assistant && <CloudflareTools />}</div>}
      {state?.signed_in === true && state.can_change && doing === null && <div className="dcloud-account dmuted">
        <span>Signed in to Cloudflare, which asks again every 30 days. Your address keeps working either way.</span>
        <button type="button" className="dbtn quiet small" onClick={signOut}>Sign out</button>
      </div>}
    </div>
  </>;
}

/// The tools the assistant gets, and which of them run without asking.
function CloudflareTools() {
  const [tools, setTools] = useState<AppTools | null>(null);
  const [confirming, setConfirming] = useState<string | null>(null);
  const [saving, setSaving] = useState(false);
  const [error, setError] = useState<string | null>(null);

  // A server from before this list answers with an error: only the switch shows.
  useEffect(() => {
    let live = true;
    invoke<AppTools | null>("app_tools", { slug: CLOUDFLARE_APP }).then(next => { if (live) setTools(next); }, e => console.warn(e));
    return () => { live = false; };
  }, []);

  if (tools === null || tools.tools.length === 0) return null;

  const save = async (next: AppTools) => {
    setConfirming(null);
    setError(null);
    setSaving(true);
    setTools(next);
    try {
      await invoke("set_app_permissions", { slug: CLOUDFLARE_APP, level: next.level, allowed: allowedTools(next) });
    } catch (e) {
      setTools(tools);
      setError(refusal(e).message);
    } finally { setSaving(false); }
  };
  const choose = (name: string, state: "allow" | "ask") => {
    const tool = tools.tools.find(item => item.tool === name);
    if (!tool || stateOf(tools, tool) === state) return;
    if (needsConfirm(tools, tool, state)) setConfirming(name);
    else void save(chooseTool(tools, name, state));
  };
  const confirm = () => { if (confirming !== null) void save(chooseTool(tools, confirming, "allow")); };

  return <>
    <AppToolList tools={tools} p={{ confirming, saving, choose, confirm, cancel: () => setConfirming(null) }} />
    {error !== null && <div className="derr dpad" role="alert">{error}</div>}
  </>;
}

function Doing({ what }: { what: string }) { return <span className="dmuted"><Spinner /> {what}</span>; }

/// The address to publish at: a name, on one of the owner's domains.
function PublishForm({ zones, doing, run, change }: {
  zones: CloudflareZone[]; doing: string | null; run: Run;
  change: (state: CloudflareState) => void;
}) {
  const [name, setName] = useState("thingy");
  const [picked, setPicked] = useState("");
  const [inUse, setInUse] = useState<CloudflareRecord[]>([]);
  const zone = zones.find(z => z.id === picked) ?? zones[0] ?? null;
  if (zone === null) return <div className="dmuted">This Cloudflare account has no active domain. Add one there, then sign in again.</div>;

  const busy = doing !== null;
  const address = addressOf(name, zone);
  const asking = "host" in address && inUse.length > 0;
  const publish = (replace: boolean) => run("Publishing…", async () => {
    const done = await invoke<CloudflarePublished>("publish_on_cloudflare", { zone: zone.id, name: name.trim(), replace });
    setInUse(done.in_use);
    change(done.state);
  });

  return <form className="dfrows new" aria-label="Publish with Cloudflare" onSubmit={e => { e.preventDefault(); if ("host" in address) publish(asking); }}>
    <FormRow title="Address" id="cloudflare-name" error={"error" in address ? address.error : ""} note={null}>
      <span className="dcloud-address dmono">
        <span className="dmuted">https://</span>
        <input id="cloudflare-name" aria-label="Name" size={Math.max(name.length, 1)} maxLength={63} autoComplete="off" autoCapitalize="none" spellCheck={false} disabled={busy}
          value={name} onChange={e => { setName(e.currentTarget.value); setInUse([]); }} />
        {name.trim() !== "" && <span>.</span>}
        {zones.length === 1 ? <span>{zone.name}</span> : <span className="dfrow-pick">
          <select aria-label="Domain" disabled={busy} value={zone.id} onChange={e => { setPicked(e.currentTarget.value); setInUse([]); }}>
            {zones.map(z => <option key={z.id} value={z.id}>{z.name}</option>)}
          </select><Icon name="caretDown" size={14} />
        </span>}
      </span>
    </FormRow>
    <FormEnd submit={asking ? "Replace" : "Publish"} busy={doing} ready={"host" in address} error={asking ? replaceQuestion(address.host, inUse) : ""} cancel={asking ? () => setInUse([]) : null} />
  </form>;
}

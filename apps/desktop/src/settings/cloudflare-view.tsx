import { useEffect, useState } from "react";
import { IS_TAURI, invoke } from "../ui/tauri.ts";
import { Spinner } from "../ui/kit.tsx";
import {
  addressOf, cloudflareCard, cloudflareUnsettled, replaceQuestion,
  type CloudflarePublished, type CloudflareRecord, type CloudflareState, type CloudflareZone,
} from "./cloudflare-state.ts";
import { refusal } from "./webhooks-state.ts";

/// How often a card that waits for its address looks again.
const LOOK_AGAIN_MS = 5000;

/// Runs one change at a time and shows what is going on.
type Run = (doing: string, work: () => Promise<void>) => void;

export function CloudflareView({ state, change, setPublicUrl }: {
  state: CloudflareState | null; change: (state: CloudflareState | null) => void; setPublicUrl: (url: string | null) => void;
}) {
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
      if (now === null) return;
      change(now);
      if (now.published !== null) setPublicUrl(now.published.url);
    }).finally(() => setDoing(null));
  };
  const signIn = () => run("Waiting for the browser…", async () => change(await invoke<CloudflareState>("connect_cloudflare")));
  const stop = () => run("Stopping…", async () => {
    change(await invoke<CloudflareState>("stop_cloudflare"));
    setPublicUrl(null);
  });
  const remove = (forget: boolean) => run("Removing…", async () => change(await invoke<CloudflareState>("remove_cloudflare", { forget })));

  const card = cloudflareCard(state, IS_TAURI);
  if (card.kind === "hidden") return null;

  const canStop = card.kind === "published" && state?.can_change === true;
  const canForget = (card.kind === "sign_in" || card.kind === "pick") && card.leftover !== null;
  const canRemove = canForget && card.kind === "pick";

  return <div className="dcard dcloud" role="group" aria-label="Cloudflare">
    <div className="head"><span className="tt">
      <b>{card.kind === "published" ? card.site.url : "Publish on your own domain"}</b>
      <small>{card.kind === "published"
        ? card.site.connected ? "Connected through Cloudflare" : `Not connected: ${card.site.problem ?? "no answer"}`
        : card.kind === "unavailable" ? card.why : "Cloudflare gives this server a public address. Thingy keeps it running."}</small>
    </span></div>
    {(card.kind === "sign_in" || card.kind === "pick") && card.leftover !== null && <div className="dmuted">
      The tunnel and DNS record of {card.leftover} are still on Cloudflare.{card.kind === "sign_in" && " Sign in to remove them."} Forget leaves them there.
    </div>}
    {card.kind === "pick" && <PublishForm zones={card.zones} busy={doing !== null} run={run}
      published={next => { change(next); setPublicUrl(next.published?.url ?? null); }} change={change} />}
    {error !== null && <div className="derr" role="alert">{error}</div>}
    {(doing !== null || card.kind === "sign_in" || canStop || canForget) && <div className="acts">
      {doing !== null ? <span className="dmuted"><Spinner /> {doing}</span> : <>
        {card.kind === "sign_in" && <button type="button" className="dbtn pri small" onClick={signIn}>Sign in with Cloudflare</button>}
        {canRemove && <button type="button" className="dbtn warn small" onClick={() => remove(false)}>Remove from Cloudflare</button>}
        {canForget && <button type="button" className="dbtn quiet small" onClick={() => remove(true)}>Forget</button>}
        {canStop && <button type="button" className="dbtn warn small" onClick={stop}>Stop publishing</button>}
      </>}
    </div>}
  </div>;
}

function PublishForm({ zones, busy, run, published, change }: {
  zones: CloudflareZone[]; busy: boolean; run: Run;
  published: (state: CloudflareState) => void; change: (state: CloudflareState) => void;
}) {
  const [name, setName] = useState("thingy");
  const [picked, setPicked] = useState("");
  const [inUse, setInUse] = useState<CloudflareRecord[]>([]);
  const zone = zones.find(z => z.id === picked) ?? zones[0] ?? null;
  if (zone === null) return <div className="dmuted">This Cloudflare account has no active domain. Add one there, then sign in again.</div>;

  const address = addressOf(name, zone);
  const publish = (replace: boolean) => run("Publishing…", async () => {
    const done = await invoke<CloudflarePublished>("publish_on_cloudflare", { zone: zone.id, name: name.trim(), replace });
    if (done.in_use.length) { change(done.state); setInUse(done.in_use); return; }
    published(done.state);
  });

  return <form className="dform" aria-label="Publish with Cloudflare" onSubmit={e => { e.preventDefault(); if ("host" in address) publish(false); }}>
    <label className="dfield">
      <span>Name</span>
      <input className="dmono" maxLength={63} autoComplete="off" spellCheck={false} disabled={busy}
        value={name} onChange={e => { setName(e.currentTarget.value); setInUse([]); }} />
      <small className="note">{"error" in address ? address.error : `Anyone can reach the sign-in page at https://${address.host}.`}</small>
    </label>
    <label className="dfield">
      <span>Domain</span>
      <select disabled={busy} value={zone.id} onChange={e => { setPicked(e.currentTarget.value); setInUse([]); }}>
        {zones.map(z => <option key={z.id} value={z.id}>{z.name}</option>)}
      </select>
    </label>
    {"host" in address && inUse.length > 0
      ? <div className="dline">
        <span className="dmuted">{replaceQuestion(address.host, inUse)}</span>
        <button type="button" className="dbtn quiet small" disabled={busy} onClick={() => setInUse([])}>Cancel</button>
        <button type="button" className="dbtn warn small" disabled={busy} onClick={() => publish(true)}>Replace</button>
      </div>
      : <div className="dline"><button type="submit" className="dbtn pri" disabled={busy || "error" in address}>Publish</button></div>}
  </form>;
}

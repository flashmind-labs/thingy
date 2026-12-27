import { useEffect, useState, type DragEvent, type KeyboardEvent } from "react";
import { invoke } from "../ui/tauri.ts";
import {
  QUANTIZATIONS, hostGroups, matching, modelCards, perMillion, reasonLine, reordered, retention, roleOf, routingProblem, servedLine, sharedNote, summary, toggleQuantization, withRole,
  type HostRole, type HostRow, type ModelCard, type ModelEndpoint, type ModelPrivacy, type ProviderRouting, type ProviderRoutingSettings, type RoutedModels, type Sort,
} from "./providers-state.ts";

/// How many passing hosts outside the preferred ones, and how many filtered out, show before "Show more".
const PASSING_SHOWN = 5;
const OUT_SHOWN = 3;

/// The global privacy as read: not yet, not offered by a server too old for it, or the values.
type Privacy = { kind: "loading" } | { kind: "unsupported" } | { kind: "read"; privacy: ModelPrivacy };

/// How calls through OpenRouter pick hosts: the privacy asked of all of them, shown
/// whichever provider the jobs use, then a card per model that runs on OpenRouter.
export function OpenRouterRouting({ routed }: { routed: RoutedModels | null }) {
  const [state, setState] = useState<Privacy>({ kind: "loading" });
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);

  useEffect(() => {
    let alive = true;
    invoke<ModelPrivacy | null>("model_privacy").then(
      privacy => { if (alive) setState(privacy ? { kind: "read", privacy } : { kind: "unsupported" }); },
      (e: unknown) => { console.warn("reading the model privacy:", e); if (alive) setState({ kind: "unsupported" }); });
    return () => { alive = false; };
  }, []);

  const save = async (next: ModelPrivacy) => {
    const before = state;
    setState({ kind: "read", privacy: next });
    setBusy(true);
    setError(null);
    try { setState({ kind: "read", privacy: await invoke<ModelPrivacy>("set_model_privacy", { privacy: next }) }); }
    catch (e) { setState(before); setError(String(e)); }
    finally { setBusy(false); }
  };

  return <>
    {state.kind === "read" && <PrivacySwitches privacy={state.privacy} busy={busy} error={error} change={next => void save(next)} />}
    {routed && <HostsPerModel routed={routed} zdr={state.kind === "read" && !busy ? state.privacy.zdr : null} perModelZdr={state.kind === "unsupported"} />}
  </>;
}

/// The privacy asked of every OpenRouter host. Every change saves at once.
function PrivacySwitches(p: { privacy: ModelPrivacy; busy: boolean; error: string | null; change(next: ModelPrivacy): void }) {
  const { zdr, deny_data_collection } = p.privacy;

  return <section className="dslot" aria-label="Privacy">
    <h3 className="dsec-title">Privacy</h3>
    <div className="dmuted">For every model on OpenRouter. Models on your ChatGPT plan and the Decisions job do not use these settings.</div>
    <div className="dtoggle"><span><b>Zero data retention</b><small>Only use hosts that keep no prompts</small></span>
      <button type="button" className="dswitch" role="switch" aria-label="Zero data retention" aria-checked={zdr} disabled={p.busy} onClick={() => p.change({ ...p.privacy, zdr: !zdr })} /></div>
    <div className="dtoggle"><span><b>Block data collection</b><small>Only use hosts that do not collect prompts, such as for training</small></span>
      <button type="button" className="dswitch" role="switch" aria-label="Block data collection" aria-checked={deny_data_collection} disabled={p.busy} onClick={() => p.change({ ...p.privacy, deny_data_collection: !deny_data_collection })} /></div>
    {p.error && <div className="derr" role="alert">{p.error}</div>}
  </section>;
}

/// Hosts per model: one card per model the jobs above run on, tagged with those
/// jobs. The first card starts open. Hidden on a server too old for provider routing.
function HostsPerModel({ routed, zdr, perModelZdr }: { routed: RoutedModels; zdr: boolean | null; perModelZdr: boolean }) {
  const cards = modelCards(routed);
  if (!cards.length) return null;

  return <section className="dhosts" aria-label="Hosts per model">
    <h3 className="dsec-title">Hosts per model</h3>
    {cards.map((card, i) => <HostCard key={card.model} card={card} startOpen={i === 0} served={routed.served.find(s => s.model === card.model) ?? null} zdr={zdr} perModelZdr={perModelZdr} />)}
  </section>;
}

/// The endpoints as read: loading, read, or why OpenRouter could not be read.
type Endpoints = { kind: "loading" } | { kind: "read"; list: ModelEndpoint[] } | { kind: "failed"; error: string };

/// One model's card: a header with its jobs and a summary, and a body with the
/// filters and its hosts in three groups. Every change saves at once.
/// `zdr` is the saved global one, and a change to it reads the routing again.
function HostCard(p: { card: ModelCard; startOpen: boolean; served: RoutedModels["served"][number] | null; zdr: boolean | null; perModelZdr: boolean }) {
  const { card } = p;
  const [open, setOpen] = useState(p.startOpen);
  const [settings, setSettings] = useState<ProviderRoutingSettings | null>(null);
  const [routing, setRouting] = useState<ProviderRouting | null>(null);
  const [endpoints, setEndpoints] = useState<Endpoints>({ kind: "loading" });
  const [error, setError] = useState<string | null>(null);
  const [query, setQuery] = useState("");
  const [morePassing, setMorePassing] = useState(false);
  const [moreOut, setMoreOut] = useState(false);
  const [dragging, setDragging] = useState<string | null>(null);

  useEffect(() => {
    let alive = true;
    invoke<ProviderRoutingSettings | null>("provider_routing", { model: card.model }).then(
      s => { if (alive && s) { setSettings(s); setRouting(s.routing); } },
      (e: unknown) => { if (alive) setError(String(e)); });
    return () => { alive = false; };
  }, [card.model, p.zdr]);

  useEffect(() => {
    let alive = true;
    invoke<ModelEndpoint[]>("model_endpoints", { model: card.model }).then(
      list => { if (alive) setEndpoints({ kind: "read", list }); },
      (e: unknown) => { if (alive) setEndpoints({ kind: "failed", error: String(e) }); });
    return () => { alive = false; };
  }, [card.model]);

  if (!settings || !routing) return error ? <div className="derr" role="alert">{error}</div> : null;

  const save = async (next: ProviderRouting | null) => {
    const problem = next ? routingProblem(next) : "";
    if (problem) { setError(problem); return; }
    const before = routing;
    if (next) setRouting(next);
    setError(null);
    try {
      const saved = await invoke<ProviderRoutingSettings>("set_provider_routing", { model: card.model, routing: next });
      setSettings(saved);
      // An edit made while this one saved stays; only going back to the server's routing takes its answer.
      if (!next) setRouting(saved.routing);
    } catch (e) { setRouting(before); setError(String(e)); }
  };
  const list = endpoints.kind === "read" ? endpoints.list : [];
  const groups = hostGroups(list, routing, card.tools);
  const head = summary(groups, routing);
  const note = sharedNote(card);
  const bodyId = `hosts-${card.model.replace(/[^a-z0-9]+/gi, "-")}`;

  return <div className="dcard" role="group" aria-label={card.name} data-open={open}>
    <button type="button" className="dcard-head" aria-expanded={open} aria-controls={bodyId} onClick={() => setOpen(!open)}>
      <span><b className="dcard-name">{card.name}</b>
        <span className="dcard-tags">{card.tags.map(tag => <span key={tag} className="dtag">{tag}</span>)}{!settings.saved && <span className="dtag quiet">server routing</span>}</span></span>
      <span className="dcard-sum"><b>{endpoints.kind === "read" ? head.count : "Reading hosts…"}</b><small>{head.detail}</small></span>
    </button>
    {open && <div className="dcard-body" id={bodyId}>
      {note && <p className="dmuted dcard-note">{note}</p>}
      <Filters routing={routing} perModelZdr={p.perModelZdr} query={query} setQuery={setQuery} change={next => void save(next)} />
      {endpoints.kind === "loading" && <div className="dmuted" role="status">Reading OpenRouter's hosts…</div>}
      {endpoints.kind === "failed" && <div className="derr" role="alert">{endpoints.error}</div>}
      {endpoints.kind === "read" && <div className="dhosts-scroll">
        <table className="dhosts-tbl" aria-label={`Hosts for ${card.name}`}>
          <thead><tr><th>Host</th><th>Precision</th><th>{list.some(e => e.output_price !== null) ? "Per 1M in / out" : "Per 1M in"}</th><th>Uptime</th><th>Retention</th>{card.tools && <th>Tools</th>}<th>Status</th><th>Use</th></tr></thead>
          <tbody>
            <Section title="Preferred, in order" rows={matching(groups.preferred, query)} card={card} routing={routing} change={next => void save(next)}
              drag={{ dragging, start: setDragging, drop: (provider, to) => { setDragging(null); void save(reordered(routing, provider, to)); } }} />
            <Section title={routing.allow_fallbacks === false ? "Also pass your filters (not used: fallbacks are off)" : "Also pass your filters (used only if fallbacks are on)"}
              rows={matching(groups.passing, query)} card={card} routing={routing} change={next => void save(next)} limit={morePassing ? null : PASSING_SHOWN} more={() => setMorePassing(true)} moreText={n => `Show ${n} more that pass`} />
            <Section title="Filtered out" rows={matching(groups.out, query)} card={card} routing={routing} change={next => void save(next)} limit={moreOut ? null : OUT_SHOWN} more={() => setMoreOut(true)} moreText={n => `Show ${n} more filtered out`} />
          </tbody>
        </table>
      </div>}
      <div className="dcard-foot">
        <p className="dmuted dcard-served" id={`${bodyId}-served`}>{servedLine(p.served)}</p>
        {settings.saved && <button type="button" className="dbtn quiet small" onClick={() => void save(null)}>Use server routing</button>}
      </div>
      {error && <div className="derr" role="alert">{error}</div>}
    </div>}
  </div>;
}

/// Precision chips, the fallbacks switch, the sort and a host search. `perModelZdr` adds
/// zero data retention, for a server too old to keep it for every model.
function Filters(p: { routing: ProviderRouting; perModelZdr: boolean; query: string; setQuery(query: string): void; change(next: ProviderRouting): void }) {
  const r = p.routing;
  const sorts: [string, Sort | null][] = [["Your order", null], ["Price", "price"], ["Speed", "throughput"], ["Latency", "latency"]];

  return <div className="dfilters">
    <div className="dfilter"><span>Precision</span><span className="dchips" role="group" aria-label="Precision">
      {QUANTIZATIONS.map(q => <button type="button" key={q} className="dchip" aria-pressed={r.quantizations.includes(q)} onClick={() => p.change({ ...r, quantizations: toggleQuantization(r, q) })}>{q}</button>)}
    </span></div>
    {p.perModelZdr && <div className="dfilter"><span>Zero data retention</span>
      <button type="button" className="dswitch" role="switch" aria-label="Zero data retention" aria-checked={r.zdr === true} onClick={() => p.change({ ...r, zdr: r.zdr !== true })} /></div>}
    <div className="dfilter"><span>Fallbacks</span>
      <button type="button" className="dswitch" role="switch" aria-label="Fallbacks" aria-checked={r.allow_fallbacks !== false} onClick={() => p.change({ ...r, allow_fallbacks: r.allow_fallbacks === false ? null : false })} /></div>
    <label className="dfilter"><span>Sort</span>
      <select aria-label="Sort" value={r.sort ?? ""} onChange={e => p.change({ ...r, sort: sorts.find(([, s]) => (s ?? "") === e.currentTarget.value)?.[1] ?? null })}>
        {sorts.map(([text, s]) => <option key={text} value={s ?? ""}>{text}</option>)}
      </select></label>
    <input type="search" className="dfilter-find" aria-label="Find a host" placeholder="Find a host" value={p.query} onChange={e => p.setQuery(e.currentTarget.value)} />
  </div>;
}

/// Dragging preferred rows: which host is held, and where it was dropped.
interface Drag {
  dragging: string | null;
  start(provider: string | null): void;
  drop(provider: string, to: number): void;
}

/// One group of rows under its heading row, cut at `limit` with a "Show more" row.
function Section(p: { title: string; rows: HostRow[]; card: ModelCard; routing: ProviderRouting; change(next: ProviderRouting): void; drag?: Drag; limit?: number | null; more?: () => void; moreText?: (n: number) => string }) {
  if (!p.rows.length) return null;
  const columns = p.card.tools ? 8 : 7;
  const shown = p.limit == null ? p.rows : p.rows.slice(0, p.limit);
  const hidden = p.rows.length - shown.length;

  return <>
    <tr className="dhosts-sec"><th colSpan={columns} scope="colgroup">{p.title}</th></tr>
    {shown.map(row => <Row key={row.endpoint.tag + row.endpoint.provider} row={row} card={p.card} routing={p.routing} change={p.change} drag={p.drag ?? null} />)}
    {hidden > 0 && p.more && p.moreText && <tr><td colSpan={columns}><button type="button" className="dbtn quiet small dhosts-more" onClick={p.more}>{p.moreText(hidden)}</button></td></tr>}
  </>;
}

/// One host: what it costs and serves, whether it passes and its role buttons.
/// A preferred row has a handle to drag it, or to move it with the arrow keys.
function Row(p: { row: HostRow; card: ModelCard; routing: ProviderRouting; change(next: ProviderRouting): void; drag: Drag | null }) {
  const { endpoint: e, reasons } = p.row;
  const role = roleOf(p.routing, e.provider);
  const at = p.routing.order.indexOf(e.provider);
  const roles: [string, HostRole][] = [["Any", "any"], ["Prefer", "preferred"], ["Only", "only"], ["Skip", "ignored"]];
  const drag = p.drag;
  const dragProps = drag ? {
    onDragOver: (event: DragEvent) => { if (drag.dragging) event.preventDefault(); },
    onDrop: (event: DragEvent) => { event.preventDefault(); if (drag.dragging && drag.dragging !== e.provider) drag.drop(drag.dragging, at); else drag.start(null); },
  } : {};
  const keys = (event: KeyboardEvent) => {
    const by = event.key === "ArrowUp" ? -1 : event.key === "ArrowDown" ? 1 : 0;
    if (!by) return;
    event.preventDefault();
    p.change(reordered(p.routing, e.provider, at + by));
  };

  return <tr aria-label={p.row.label} data-passing={!reasons.length} className={reasons.length ? "out" : undefined} {...dragProps}>
    <th scope="row">
      {drag && <button type="button" className="dhosts-drag" draggable aria-label={`Reorder ${e.provider}`} title="Drag, or use the arrow keys"
        onDragStart={event => { event.dataTransfer.effectAllowed = "move"; event.dataTransfer.setData("text/plain", e.provider); drag.start(e.provider); }}
        onDragEnd={() => drag.start(null)} onKeyDown={keys}>⋮⋮</button>}
      {drag && <span className="dhosts-rank">{at + 1}</span>}
      {p.row.label}
    </th>
    <td>{e.quantization}</td>
    <td>{perMillion(e.input_price)}{e.output_price !== null && ` / ${perMillion(e.output_price)}`}</td>
    <td>{e.uptime === null ? "?" : `${e.uptime.toFixed(1)}%`}</td>
    <td>{retention(e)}</td>
    {p.card.tools && <td>{e.tools ? "Yes" : "No"}</td>}
    <td>{reasons.length ? <span className="dhosts-why">{reasonLine(reasons)}</span> : <span className="dhosts-ok">Passes</span>}</td>
    <td><span className="dseg" role="group" aria-label={`Use ${p.row.label}`}>{roles.map(([text, value]) =>
      <button type="button" key={value} className={value === "ignored" ? "skip" : undefined} aria-pressed={role === value} onClick={() => { if (role !== value) p.change(withRole(p.routing, e.provider, value)); }}>{text}</button>)}</span></td>
  </tr>;
}

import { useEffect, useState, type ReactNode } from "react";
import { invoke } from "../ui/tauri.ts";
import { formatPrice } from "./models-state.ts";
import {
  QUANTIZATIONS, SORTS, moved, passingLine, providerRows, roleOf, routingChanged, routingProblem, toggleQuantization, withRole,
  type ModelEndpoint, type ProviderRole, type ProviderRouting, type ProviderRoutingSettings, type Sort,
} from "./providers-state.ts";

/// The endpoints as read: loading, read, or why OpenRouter could not be read.
type Endpoints = { kind: "loading" } | { kind: "read"; list: ModelEndpoint[] } | { kind: "failed"; error: string };

/// Providers: how calls to the chat model pick among OpenRouter's providers,
/// with Beep's routing options, the providers that serve the model and which
/// of them pass. Edits stay a draft until Save. Hidden on a server too old to say.
export function ProvidersSection() {
  const [settings, setSettings] = useState<ProviderRoutingSettings | null>(null);
  const [draft, setDraft] = useState<ProviderRouting | null>(null);
  const [endpoints, setEndpoints] = useState<Endpoints>({ kind: "loading" });
  const [saving, setSaving] = useState(false);
  const [error, setError] = useState<string | null>(null);

  useEffect(() => {
    let alive = true;
    invoke<ProviderRoutingSettings | null>("provider_routing").then(s => { if (alive) setSettings(s); }, (e: unknown) => console.warn("reading provider routing:", e));
    invoke<ModelEndpoint[]>("model_endpoints").then(
      list => { if (alive) setEndpoints({ kind: "read", list }); },
      (e: unknown) => { if (alive) setEndpoints({ kind: "failed", error: String(e) }); });
    return () => { alive = false; };
  }, []);

  if (!settings) return null;
  const routing = draft ?? settings.routing;
  const set = (change: Partial<ProviderRouting>) => { setDraft({ ...routing, ...change }); setError(null); };
  const problem = routingProblem(routing);
  const changed = routingChanged(settings.routing, routing);

  const save = async (next: ProviderRouting | null) => {
    setSaving(true); setError(null);
    try {
      setSettings(await invoke<ProviderRoutingSettings>("set_provider_routing", { routing: next }));
      setDraft(null);
    } catch (e) { setError(String(e)); } finally { setSaving(false); }
  };

  const sorts: [string, Sort | null][] = [["Default", null], ...SORTS.map((s): [string, Sort] => [s[0]?.toUpperCase() + s.slice(1), s])];

  return <div className="dslot dprov" role="group" aria-label="Providers">
    <div className="dslot-title"><b>Providers{!settings.saved && <span className="dtag">server routing</span>}</b>
      <small>How calls to <code>{settings.model}</code> pick among OpenRouter's providers. Yours only.</small></div>
    <Field label="Zero data retention" help="Only endpoints that keep no prompts."><Chips label="Zero data retention" values={[["Account setting", null], ["Require", true], ["Off", false]]} selected={v => routing.zdr === v} pick={v => set({ zdr: v })} /></Field>
    <Field label="Allowed quantizations" help={routing.quantizations.length ? "Weight precisions providers may serve." : "None picked: any precision."}><Chips label="Allowed quantizations" values={QUANTIZATIONS.map(q => [q, q])} selected={v => routing.quantizations.includes(v)} pick={v => set({ quantizations: toggleQuantization(routing, v) })} /></Field>
    <Field label="Sort providers by" help="Default: OpenRouter balances price and uptime."><Chips label="Sort providers by" values={sorts} selected={v => routing.sort === v} pick={v => set({ sort: v })} /></Field>
    <Field label="Allow fallbacks" help="Try other providers when the first ones fail."><Chips label="Allow fallbacks" values={[["On (OpenRouter default)", null], ["Off", false]]} selected={v => (routing.allow_fallbacks === true ? null : routing.allow_fallbacks) === v} pick={v => set({ allow_fallbacks: v })} /></Field>
    <Field label="Preferred order" help={routing.order.length ? "Tried first, top to bottom." : "None: OpenRouter's ranking. Prefer a provider below."}>
      <ol className="dprov-order" aria-label="Preferred order">{routing.order.map((provider, i) => <li key={provider}>
        <span>{provider}</span>
        <button type="button" className="dbtn quiet small" aria-label={`Move ${provider} up`} disabled={i === 0} onClick={() => set(moved(routing, provider, -1))}>Up</button>
        <button type="button" className="dbtn quiet small" aria-label={`Move ${provider} down`} disabled={i === routing.order.length - 1} onClick={() => set(moved(routing, provider, 1))}>Down</button>
        <button type="button" className="dbtn quiet small" aria-label={`Stop preferring ${provider}`} onClick={() => set(withRole(routing, provider, "any"))}>Remove</button>
      </li>)}</ol>
    </Field>
    <Endpoints endpoints={endpoints} routing={routing} set={set} />
    <div className="dprov-acts">
      <button type="button" className="dbtn pri" id="providersSave" disabled={saving || !changed || problem !== ""} onClick={() => void save(routing)}>{saving ? "Saving…" : "Save"}</button>
      <button type="button" className="dbtn quiet" hidden={!changed} onClick={() => { setDraft(null); setError(null); }}>Discard</button>
      {settings.saved && !changed && <button type="button" className="dbtn quiet" disabled={saving} onClick={() => void save(null)}>Use server routing</button>}
      <span className="derr" role="alert">{problem || error}</span>
    </div>
  </div>;
}

/// The providers serving the chat model, each with what it costs, whether it passes, and its role.
function Endpoints(p: { endpoints: Endpoints; routing: ProviderRouting; set(change: Partial<ProviderRouting>): void }) {
  if (p.endpoints.kind === "loading") return <div className="dmuted" role="status">Reading OpenRouter's providers…</div>;
  if (p.endpoints.kind === "failed") return <div className="derr" role="alert">{p.endpoints.error}</div>;
  const rows = providerRows(p.endpoints.list, p.routing);
  const roles: [string, ProviderRole][] = [["Any", "any"], ["Prefer", "preferred"], ["Only", "only"], ["Ignore", "ignored"]];

  return <>
    <div className="dmuted" role="status" id="providersPassing">{passingLine(rows)}</div>
    <table className="dprov-tbl" aria-label="OpenRouter providers">
      <thead><tr><th>Provider</th><th>Precision</th><th>Per 1M in / out</th><th>Uptime</th><th>ZDR</th><th>Passes</th><th>Use</th></tr></thead>
      <tbody>{rows.map(row => {
        const role = roleOf(p.routing, row.provider);
        return <tr key={row.provider} aria-label={row.provider} data-passing={row.passing > 0}>
          <th scope="row">{row.provider}</th>
          <td>{row.quantizations.join(", ")}</td>
          <td>{formatPrice(row.input_price)} / {formatPrice(row.output_price)}</td>
          <td>{row.uptime === null ? "?" : `${row.uptime.toFixed(1)}%`}</td>
          <td>{row.zdr === null ? "?" : row.zdr ? "Yes" : "No"}</td>
          <td>{row.blocked ?? (row.passing === row.total ? "Yes" : `${row.passing} of ${row.total}`)}</td>
          <td><Chips label={`Use ${row.provider}`} values={roles} selected={v => role === v} pick={v => p.set(withRole(p.routing, row.provider, v))} /></td>
        </tr>;
      })}</tbody>
    </table>
  </>;
}

function Field({ label, help, children }: { label: string; help: string; children: ReactNode }) {
  return <div className="dprov-f"><span><b>{label}</b><small>{help}</small></span>{children}</div>;
}

function Chips<T>({ label, values, selected, pick }: { label: string; values: readonly (readonly [string, T])[]; selected(value: T): boolean; pick(value: T): void }) {
  return <span className="dchips" role="group" aria-label={label}>{values.map(([text, value]) =>
    <button type="button" className="dchip" key={text} aria-pressed={selected(value)} onClick={() => pick(value)}>{text}</button>)}</span>;
}

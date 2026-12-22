import { lazy, Suspense, useEffect, useState } from "react";
import { Icon } from "../ui/icons.tsx";
import { Combo, type ComboAfterPick } from "./combo-view.tsx";
import { HostsPerModel } from "./providers-view.tsx";
import { lastHost, type ProviderRoutingSettings, type RoutedModels } from "./providers-state.ts";
import { invoke } from "../ui/tauri.ts";
import { MAKER_LOGO_SVG } from "../ui/maker-logos.ts";
import { CAP_CHOICES, compactionNote, parseCap, parsePercent, PERCENT_CHOICES, withChoice, type CompactionSettings, type Parsed } from "./compaction-state.ts";
import { litModel, modelFacts, moveView, pickerLocked, pickFor, type EmbeddingSettings } from "./embedding-state.ts";
import { currentModel, defaultLabel, isChatGptModel, picksThinking, type JobThinking, formatContext, groupHeading, isCurrent, jobModelsKey, optionKey, pickableUses, settingOf, optionModel, pickerOptions, pricePair, seconds, makerLogo, testLine, type ListedModel, type ModelProviderAuth, type ModelTest, type ModelUse, type OwnerModels, type PickerOption, type ProviderAuthStatus } from "./models-state.ts";

/// A job's thinking menu, loaded on its own, as react-aria needs a DOM.
const JobThinkingMenu = lazy(() => import("./job-thinking-view.tsx").then(({ JobThinkingMenu }) => ({ default: JobThinkingMenu })));

/// A pick being checked on the server, or one it refused, for one kind of turn.
export interface ModelNote {
  use: ModelUse;
  text: string;
}

/// A test of the model one kind of turn runs on: running, or how it went.
export type ModelTesting = { use: ModelUse; state: "running" } | { use: ModelUse; state: "done"; test: ModelTest };

interface ModelsViewProps {
  models: OwnerModels;
  /// OpenRouter's models that write text and call tools, sorted; null when the server does not list them.
  choices: ListedModel[] | null;
  /// OpenRouter's decision models, sorted; null when the server does not list them.
  decisionChoices: ListedModel[] | null;
  /// The pick the server is saving.
  busy: ModelNote | null;
  /// Why the server refused the last pick.
  error: ModelNote | null;
  /// The last test, or none.
  testing: ModelTesting | null;
  /// Picks `model` for `use`; null goes back to the server's own.
  pick(use: ModelUse, model: string | null): void;
  /// Picks how long `use` thinks; "default" goes back to the level it has with no pick.
  think(use: ModelUse, thinking: JobThinking): void;
  /// Tries the model `use` runs on with a one-token request.
  test(use: ModelUse): void;
  /// When the user's chats compact on their own; null when the server has no such setting.
  compaction: CompactionSettings | null;
  /// The server is saving a change to it.
  compactionBusy: boolean;
  /// Why the server refused the last change.
  compactionError: string | null;
  /// Saves a change to it.
  compact(settings: CompactionSettings): void;
  /// The model the user's memories are embedded with; null when the server has no such setting.
  embedding: EmbeddingSettings | null;
  /// The server is saving a pick or a retry.
  embeddingBusy: boolean;
  /// Why the server refused the last pick.
  embeddingError: string | null;
  /// Picks the embedding model; null goes back to the server's default.
  pickEmbedding(model: string | null): void;
  /// Starts a failed move again.
  retryEmbedding(): void;
  /// Connected status of ChatGPT plan usage and OpenRouter; null from an older server.
  providerAuth: ProviderAuthStatus | null;
  /// Which provider OAuth action is currently in flight, if any.
  providerAuthBusy: ModelProviderAuth | null;
  /// Last OAuth connect/disconnect error, if any.
  providerAuthError: string | null;
  /// Runs the browser OAuth flow to connect ChatGPT or OpenRouter.
  connectProvider(provider: ModelProviderAuth): void;
  /// Disconnects ChatGPT or OpenRouter OAuth from the server.
  disconnectProvider(provider: ModelProviderAuth): void;
}

/// Settings > Models: connected providers (ChatGPT plan usage and OpenRouter),
/// what each job uses, and which hosts may run OpenRouter models.
export function ModelsView(p: ModelsViewProps) {
  const routed = useRouted(p.models, p.embedding);
  const usageUrl = p.providerAuth?.chatgpt_usage_url ?? "https://chatgpt.com/settings/usage";

  return <>
    <div className="dmuted dmodels-intro">Connect ChatGPT or OpenRouter, choose which model does each job, and control routing.</div>
    {!p.models.can_change && <div className="dmuted">Only the assistant's owner can change its models or providers.</div>}
    {p.providerAuth && <ProviderAccounts status={p.providerAuth} busy={p.providerAuthBusy} error={p.providerAuthError} connect={p.connectProvider} disconnect={p.disconnectProvider} />}
    <h3 className="dsec-title">What each job uses</h3>
    <div className="djobs-box"><div className="djobs">
      {pickableUses(p.models).map(({ use, title, about }) => {
        const testing = p.testing?.use === use ? p.testing : null;
        const model = settingOf(p.models, use).model;
        const rowChoices = use === "decisions" ? p.decisionChoices : p.choices;
        return <div key={use} className="djob" role="group" aria-label={title}>
          <div className="djob-text">
            <div className="djob-k">{title}</div>
            <div className="djob-about">{about}</div>
            <div className="djob-h">{use === "decisions"
              ? "OpenRouter Decisions API"
              : isChatGptModel(model)
                ? <>Using ChatGPT plan · <button type="button" className="dlink" onClick={() => void invoke("open_url", { url: usageUrl })}>Manage usage</button></>
                : servedBy(routed, model, use === "chat" ? "Last reply" : "Last call")}</div>
          </div>
          <div className="djob-picks">
            <ModelPicker use={use} title={title} models={p.models} choices={rowChoices} locked={p.busy !== null || !p.models.can_change} pick={model => p.pick(use, model)} />
            {picksThinking(p.models, use) && <Suspense fallback={null}><JobThinkingMenu use={use} models={p.models} choices={rowChoices}
              locked={p.busy !== null || !p.models.can_change} think={thinking => p.think(use, thinking)} /></Suspense>}
          </div>
          {p.models.can_change && <button type="button" className="dbtn quiet small" id={`model-${use}-test`} disabled={p.busy !== null || testing?.state === "running"} onClick={() => p.test(use)}>{testing?.state === "running" ? "Testing…" : "Test"}</button>}
          {p.busy?.use === use && <div className="dmuted djob-note" role="status">Saving {p.busy.text}…</div>}
          {p.error?.use === use && <div className="derr djob-note" role="alert">{p.error.text}</div>}
          {testing?.state === "done" && <div className={testing.test.ok ? "dmuted dslot-ok djob-note" : "derr djob-note"} role="status">{testLine(testing.test)}</div>}
        </div>;
      })}
      {p.embedding && <MemorySearch settings={p.embedding} routed={routed} busy={p.embeddingBusy} error={p.embeddingError} pick={p.pickEmbedding} retry={p.retryEmbedding} />}
    </div></div>
    {routed && routed.uses.length > 0 && <HostsPerModel routed={routed} />}
    {p.compaction && <AutoCompact settings={p.compaction} model={currentModel(p.models, "chat", p.choices)} busy={p.compactionBusy} error={p.compactionError} change={p.compact} />}
  </>;
}

/// Connected model providers: ChatGPT plan usage (SIWC) and OpenRouter OAuth PKCE.
function ProviderAccounts(p: {
  status: ProviderAuthStatus;
  busy: ModelProviderAuth | null;
  error: string | null;
  connect(provider: ModelProviderAuth): void;
  disconnect(provider: ModelProviderAuth): void;
}) {
  const s = p.status;
  const chatgptLabel = [s.chatgpt_email, s.chatgpt_plan ? `${s.chatgpt_plan} plan` : null].filter(Boolean).join(" · ");

  return <>
    <h3 className="dsec-title">Model providers</h3>
    <div className="dproviders">
      <div className="dprovider" role="group" aria-label="ChatGPT plan">
        <div className="djob-text">
          <div className="djob-k">ChatGPT</div>
          <div className="djob-about">Use models included in your ChatGPT subscription</div>
          <div className="djob-h">
            {s.chatgpt_connected
              ? <>Using ChatGPT plan{chatgptLabel ? ` (${chatgptLabel})` : ""} · <button type="button" className="dlink" onClick={() => void invoke("open_url", { url: s.chatgpt_usage_url })}>Manage usage</button></>
              : "Not connected"}
          </div>
        </div>
        {s.can_change && <div className="dprovider-actions">
          {s.chatgpt_connected
            ? <button type="button" className="dbtn quiet small" id="chatgpt-disconnect" disabled={p.busy !== null} onClick={() => p.disconnect("chat_gpt")}>{p.busy === "chat_gpt" ? "Disconnecting…" : "Disconnect"}</button>
            : <button type="button" className="dbtn small" id="chatgpt-connect" disabled={p.busy !== null} onClick={() => p.connect("chat_gpt")}>{p.busy === "chat_gpt" ? "Waiting for browser…" : "Continue with ChatGPT"}</button>}
        </div>}
      </div>

      <div className="dprovider" role="group" aria-label="OpenRouter">
        <div className="djob-text">
          <div className="djob-k">OpenRouter</div>
          <div className="djob-about">Access OpenRouter models, decision routing, and vector memory search</div>
          <div className="djob-h">
            {s.openrouter_connected
              ? (s.openrouter_source === "config" ? "Connected via server config" : "Connected via OAuth")
              : "Not connected"}
          </div>
        </div>
        {s.can_change && <div className="dprovider-actions">
          {s.openrouter_connected
            ? (s.openrouter_source === "oauth"
              ? <button type="button" className="dbtn quiet small" id="openrouter-disconnect" disabled={p.busy !== null} onClick={() => p.disconnect("open_router")}>{p.busy === "open_router" ? "Disconnecting…" : "Disconnect"}</button>
              : <span className="dmuted">Managed in config.toml</span>)
            : <button type="button" className="dbtn small" id="openrouter-connect" disabled={p.busy !== null} onClick={() => p.connect("open_router")}>{p.busy === "open_router" ? "Waiting for browser…" : "Connect with OpenRouter"}</button>}
        </div>}
      </div>

      {!s.embeddings_enabled && (s.chatgpt_connected || s.openrouter_connected) && (
        <div className="dmuted djob-note">Memory search uses keywords and recency until OpenRouter (or an OpenAI API key) is connected.</div>
      )}
      {p.error && <div className="derr djob-note" role="alert">{p.error}</div>}
    </div>
  </>;
}

/// The jobs and their models, read again when a pick changes one. A server too old
/// to list them but with provider routing gets the chat model alone; one too old for
/// that gets null, and no hosts show.
function useRouted(models: OwnerModels, embedding: EmbeddingSettings | null): RoutedModels | null {
  const [routed, setRouted] = useState<RoutedModels | null>(null);
  const key = [jobModelsKey(models), embedding?.current ?? ""].join("|");

  useEffect(() => {
    let alive = true;
    const chatOnly = async (): Promise<RoutedModels | null> => {
      const chat = await invoke<ProviderRoutingSettings | null>("provider_routing", {});
      return chat && { uses: [{ purpose: "chat", label: "Chat", model: chat.model, name: chat.model, tools: true }], served: [] };
    };
    invoke<RoutedModels | null>("routed_models").then(r => r ?? chatOnly()).then(
      r => { if (alive) setRouted(r); },
      (e: unknown) => console.warn("reading the models each job uses:", e));
    return () => { alive = false; };
  }, [key]);

  return routed;
}

/// "Last reply served by Cohere", or that nothing served the model lately.
function servedBy(routed: RoutedModels | null, model: string, what: string) {
  const host = lastHost(routed, model);
  return host ? <>{what} served by <b>{host}</b></> : "No calls in the last 24 hours";
}

/// Memory search: the model that finds memories by meaning. A pick moves every memory
/// to the new model on the server; the picker is greyed out until the move ends, and
/// recall reads the old model until then. A move that stopped says why, with Retry and a way back.
function MemorySearch(p: { settings: EmbeddingSettings; routed: RoutedModels | null; busy: boolean; error: string | null; pick(model: string | null): void; retry(): void }) {
  const s = p.settings;
  if (s.models.length === 0) {
    return <div className="djob" role="group" aria-label="Memory search">
      <div className="djob-text">
        <div className="djob-k">Memory search</div>
        <div className="djob-about">Finds memories by meaning</div>
        <div className="djob-h">Connect OpenRouter to enable vector search; keyword and recency recall is active.</div>
      </div>
    </div>;
  }
  const view = moveView(s);
  const locked = p.busy || pickerLocked(s);
  const lit = litModel(s);
  const host = lastHost(p.routed, s.current);
  const chosen = s.models.find(model => model.id === lit);

  return <div className="djob" role="group" aria-label="Memory search" aria-busy={view.kind === "moving"}>
    <div className="djob-text">
      <div className="djob-k">Memory search</div>
      <div className="djob-about">Finds memories by meaning</div>
      <div className="djob-h">{host ? <>Served by <b>{host}</b></> : "No calls in the last 24 hours"}</div>
    </div>
    <select className="djob-pick" id="embedding-model" aria-label="Memory search model" value={lit} disabled={locked}
      onChange={e => { const id = e.currentTarget.value; if (id !== lit) p.pick(pickFor(s, id)); }}>
      {s.models.map(model => <option key={model.id} value={model.id}>{model.label}{model.id === s.default ? " (server default)" : ""}</option>)}
    </select>
    {chosen && <div className="dmuted djob-facts djob-note">{modelFacts(chosen)}</div>}
    {view.kind === "moving" && <div className="dmuted djob-note" role="status" id="embeddingMove">{view.line}…</div>}
    {view.kind === "failed" && <>
      <div className="derr djob-note" role="alert" id="embeddingMove">{view.line} {view.error}</div>
      <div className="dslot-actions djob-note">
        <button type="button" className="dbtn" id="embedding-retry" disabled={p.busy} onClick={p.retry}>Retry</button>
        <button type="button" className="dbtn" id="embedding-back" disabled={p.busy} onClick={() => p.pick(pickFor(s, s.current))}>Switch back to {view.back}</button>
      </div>
    </>}
    {p.error && <div className="derr djob-note" role="alert">{p.error}</div>}
  </div>;
}

/// Auto-compact: whether and when the server summarizes a long chat's older
/// messages on its own, with what that gives on the chat model. Each user sets their own.
function AutoCompact(p: { settings: CompactionSettings; model: ListedModel; busy: boolean; error: string | null; change(settings: CompactionSettings): void }) {
  const s = p.settings;

  return <div className="dslot" role="group" aria-label="Auto-compact">
    <div className="dtoggle"><span><b>Auto-compact</b><small>Summarizes a long chat's older messages so it stays fast and cheap. The chat itself keeps every message.</small></span>
      <button type="button" className="dswitch" role="switch" id="autoCompact" aria-label="Auto-compact" aria-checked={s.enabled} disabled={p.busy} onClick={() => p.change(withChoice(s, { enabled: !s.enabled }))} /></div>
    {s.enabled && <div className="dset-nest">
      <div className="dtoggle"><span><b>When</b><small>Share of the model's context window</small></span></div>
      <CompactChoice label="When" field="percent" choices={PERCENT_CHOICES} current={s.percent} show={showPercent} parse={parsePercent} placeholder="Custom, e.g. 70%" busy={p.busy} pick={percent => p.change(withChoice(s, { percent }))} />
      <div className="dtoggle"><span><b>At most</b><small>Tokens, whatever the window</small></span></div>
      <CompactChoice label="At most" field="cap" choices={CAP_CHOICES} current={s.cap_tokens} show={formatContext} parse={parseCap} placeholder="Custom, e.g. 1.5M" busy={p.busy} pick={cap_tokens => p.change(withChoice(s, { cap_tokens }))} />
    </div>}
    <div className="dmuted" role="status" id="compactNote">{compactionNote(s, p.model.name, p.model.context_length)}</div>
    {p.error && <div className="derr" role="alert">{p.error}</div>}
  </div>;
}

const showPercent = (n: number) => `${n}%`;

/// One auto-compact value: chips for quick picks and a box to type any other.
/// A typed value saves on Enter or when the box loses focus; one that matches a chip lights it.
/// The box shows a saved value that no chip offers.
function CompactChoice(p: { label: string; field: string; choices: readonly number[]; current: number; show(n: number): string; parse(text: string): Parsed; placeholder: string; busy: boolean; pick(n: number): void }) {
  const { choices, current, show } = p;
  // The box is empty while a chip shows the saved value, and holds it otherwise.
  const saved = choices.includes(current) ? "" : show(current);
  const [text, setText] = useState(saved);
  const [error, setError] = useState<string | null>(null);

  useEffect(() => { setText(saved); setError(null); }, [saved]);

  const typed = p.parse(text);
  const lit = typed.ok ? typed.value : current;
  const save = () => {
    if (text.trim() === "") { setText(saved); setError(null); return; }
    if (!typed.ok) { setError(typed.error); return; }
    setError(null);
    if (typed.value !== p.current) p.pick(typed.value);
  };
  const errorId = `compact-${p.field}-error`;

  return <>
    <div className="dchips dgap" role="radiogroup" aria-label={p.label}>
      {p.choices.map(n => {
        const on = lit === n;
        return <button key={n} type="button" className="dchip" role="radio" aria-checked={on} aria-pressed={on} id={`compact-${p.field}-${n}`} disabled={p.busy} onClick={() => { if (n !== p.current) p.pick(n); }}>{p.show(n)}</button>;
      })}
      <input className="dchip dchip-input" id={`compact-${p.field}-custom`} aria-label={`${p.label}: type a value`} placeholder={p.placeholder} inputMode="decimal" autoComplete="off" spellCheck={false}
        value={text} disabled={p.busy} aria-invalid={error !== null} aria-describedby={error ? errorId : undefined}
        onChange={e => { setText(e.currentTarget.value); setError(null); }}
        onKeyDown={e => {
          if (e.key === "Enter") e.currentTarget.blur();
          if (e.key === "Escape") { setText(saved); setError(null); }
        }}
        onBlur={save} />
    </div>
    {error && <div className="derr" role="alert" id={errorId}>{error}</div>}
  </>;
}

/// The maker's logo, or a plain model mark for a maker without one.
function Badge(p: { id: string }) {
  const logo = makerLogo(p.id);
  if (!logo) return <span className="dvendor" aria-hidden="true"><Icon name="paneModel" /></span>;
  return <span className="dvendor" data-logo={logo} aria-hidden="true" dangerouslySetInnerHTML={{ __html: MAKER_LOGO_SVG[logo] }} />;
}

/// The model picker: the shared searchable dropdown over the models one kind of turn may run on.
function ModelPicker(p: { use: ModelUse; title: string; models: OwnerModels; choices: ListedModel[] | null; locked: boolean; pick(model: string | null): void }) {
  const setting = settingOf(p.models, p.use);
  const current = currentModel(p.models, p.use, p.choices);
  const label = setting.picked ? current.name : `${defaultLabel(p.models, p.use)} (${current.name})`;

  const search = (query: string) => {
    const { options, more } = pickerOptions(p.models, p.use, p.choices, query);
    const emptyText = p.use === "decisions"
      ? "No decision model matches. Type an id, such as vendor/model, to try it anyway."
      : "No model that calls tools matches. Type a full id, such as vendor/model, to try it anyway.";
    const note = <>
      {!options.length && <div className="dcombo-note">{emptyText}</div>}
      {more > 0 && <div className="dcombo-note">{more} more: keep typing to narrow the list.</div>}
    </>;
    return { options, note };
  };
  const pick = (option: PickerOption): ComboAfterPick => {
    if (!isCurrent(p.models, p.use, option)) p.pick(optionModel(option));
    return "close";
  };

  return <Combo id={`model-${p.use}`} label={`${p.title}: ${label}`} field={<><Badge id={current.id} /><span>{current.name}{!setting.picked && <span className="dmuted"> (default)</span>}</span></>}
    listLabel={p.title} searchLabel={`Search models for ${p.title}`} placeholder="Search all models, or type vendor/model"
    locked={p.locked} multiple={false} size={null} search={search} optionKey={optionKey} selected={option => isCurrent(p.models, p.use, option)}
    row={option => <Row option={option} />} heading={groupHeading} pick={pick} />;
}

/// One option after its check: the maker's badge, name and id, then prices,
/// context and speed on the right.
function Row({ option }: { option: PickerOption }) {
  const row = option.kind === "default" ? { badge: option.model, name: option.label, id: option.model, price: "", meta: "" }
    : option.kind === "typed" ? { badge: option.id, name: `Use ${option.id}`, id: "Not in the list", price: "", meta: "" }
    : {
      badge: option.model.id, name: option.model.name, id: option.model.id, price: pricePair(option.model),
      meta: [formatContext(option.model.context_length), option.model.first_token_ms ? `~${seconds(option.model.first_token_ms)}` : ""].filter(Boolean).join(" · "),
    };

  return <>
    <Badge id={row.badge} />
    <span className="dcombo-name"><b>{row.name}</b><small>{row.id}</small></span>
    {(row.price || row.meta) && <span className="dcombo-meta"><span>{row.price}</span><small>{row.meta}</small></span>}
  </>;
}

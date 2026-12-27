import { ProviderAccounts } from "./provider-accounts.tsx";
import { lazy, Suspense, useEffect, useState } from "react";
import { Combo, type ComboAfterPick } from "./combo-view.tsx";
import { HostsPerModel } from "./providers-view.tsx";
import { type ProviderRoutingSettings, type RoutedModels } from "./providers-state.ts";
import { invoke } from "../ui/tauri.ts";
import { MOBILE } from "../ui/platform.ts";
import { Badge, Logo } from "./model-badge.tsx";
import { CAP_CHOICES, compactionNote, parseCap, parsePercent, PERCENT_CHOICES, withChoice, type CompactionSettings, type Parsed } from "./compaction-state.ts";
import { embeddingProvider, litModel, modelDimensions, modelLabel, modelPrice, moveView, pickerLocked, pickFor, searchModels, type EmbeddingModelChoice, type EmbeddingSettings } from "./embedding-state.ts";
import { MEDIA_KEY_META, currentModel, defaultLabel, picksThinking, providerLabel, type JobThinking, type KeyGuide, formatContext, groupHeading, isCurrent, jobModelsKey, optionKey, pickableUses, settingOf, optionModel, pickerOptions, pricePair, seconds, testLine, SERVER_KEY_META, firecrawlLine, type FirecrawlIntegration, type ListedModel, type MakerLogo, type ModelProviderAuth, type ModelTest, type ModelUse, type OwnerModels, type PickerOption, type ProviderAuthStatus, type ServerKeysStatus, type ServerServiceKey } from "./models-state.ts";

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
  /// Lets chat models run on OpenRouter, or keeps them off it.
  allowOpenRouterChat(allowed: boolean): void;
  /// Configurable server API keys (Firecrawl, ElevenLabs, Mistral, OpenAI, Google); null from an older server.
  serverKeys: ServerKeysStatus | null;
  /// Which server key save/remove call is in flight, if any.
  serverKeyBusy: ServerServiceKey | null;
  /// Last server key error, if any.
  serverKeyError: string | null;
  /// Saves or removes a server API key (null removes).
  setServerKey(service: ServerServiceKey, apiKey: string | null): Promise<boolean>;
  /// Whose Firecrawl key the user's chats use; null from an older server.
  firecrawl: FirecrawlIntegration | null;
  firecrawlBusy: boolean;
  firecrawlError: string | null;
  /// Saves or removes the user's own Firecrawl key (null removes).
  setFirecrawl(apiKey: string | null): Promise<boolean>;
}

/// Settings > Models: connected providers (ChatGPT plan usage and OpenRouter),
/// what each job uses, and which hosts may run OpenRouter models.
export function ModelsView(p: ModelsViewProps) {
  const routed = useRouted(p.models, p.embedding);

  return <>
    <div className="dmuted dmodels-intro">Connect ChatGPT or OpenRouter, choose which model does each job, and control routing.</div>
    {!p.models.can_change && <div className="dmuted">Only the assistant's owner can change its models or providers.</div>}
    {p.providerAuth && <ProviderAccounts openUsage={url => void invoke("open_url", { url })} status={p.providerAuth} busy={p.providerAuthBusy} error={p.providerAuthError} connect={p.connectProvider} disconnect={p.disconnectProvider} allowChat={p.allowOpenRouterChat} />}
    {p.serverKeys && <ServiceKeys status={p.serverKeys} busy={p.serverKeyBusy} error={p.serverKeyError} save={p.setServerKey} />}
    {p.firecrawl && <OwnFirecrawlKey info={p.firecrawl} busy={p.firecrawlBusy} error={p.firecrawlError} save={p.setFirecrawl} />}
    <h3 className="dsec-title">What each job uses</h3>
    <div className="djobs-box"><div className="djobs">
      {pickableUses(p.models).map(({ use, title, about }) => {
        const testing = p.testing?.use === use ? p.testing : null;
        const model = settingOf(p.models, use).model;
        const rowChoices = use === "decisions" ? p.decisionChoices : p.choices;
        return <div key={use} className="djob" role="group" aria-label={title}>
          <div className="djob-text">
            <div className="djob-k">{title}</div>
            {about && <div className="djob-about">{about}</div>}
          </div>
          <div className="djob-picks">
            <ModelPicker use={use} title={title} models={p.models} choices={rowChoices} locked={p.busy !== null || !p.models.can_change} pick={model => p.pick(use, model)} />
            {picksThinking(p.models, use) && <Suspense fallback={null}><JobThinkingMenu use={use} models={p.models} choices={rowChoices}
              locked={p.busy !== null || !p.models.can_change} think={thinking => p.think(use, thinking)} /></Suspense>}
          </div>
          <div className="djob-via">{providerLabel(model)}</div>
          {p.models.can_change && <button type="button" className="dbtn quiet small" id={`model-${use}-test`} disabled={p.busy !== null || testing?.state === "running"} onClick={() => p.test(use)}>{testing?.state === "running" ? "Testing…" : "Test"}</button>}
          {p.busy?.use === use && <div className="dmuted djob-note" role="status">Saving {p.busy.text}…</div>}
          {p.error?.use === use && <div className="derr djob-note" role="alert">{p.error.text}</div>}
          {testing?.state === "done" && <div className={testing.test.ok ? "dmuted dslot-ok djob-note" : "derr djob-note"} role="status">{testLine(testing.test)}</div>}
        </div>;
      })}
      {p.embedding && <MemorySearch settings={p.embedding} busy={p.embeddingBusy} error={p.embeddingError} pick={p.pickEmbedding} retry={p.retryEmbedding} />}
    </div></div>
    {routed && routed.uses.length > 0 && <HostsPerModel routed={routed} />}
    {p.compaction && <AutoCompact settings={p.compaction} model={currentModel(p.models, "chat", p.choices)} busy={p.compactionBusy} error={p.compactionError} change={p.compact} />}
  </>;
}

/// Connected model providers: ChatGPT plan usage (SIWC) and OpenRouter OAuth PKCE.

/// Configurable server-wide API keys: search, voice, memory and media.
function ServiceKeys(p: {
  status: ServerKeysStatus;
  busy: ServerServiceKey | null;
  error: string | null;
  save(service: ServerServiceKey, apiKey: string | null): Promise<boolean>;
}) {
  const byService = new Map(p.status.keys.map(entry => [entry.service, entry]));

  return <>
    <h3 className="dsec-title">Service API keys</h3>
    <div className="dproviders">
      {[...SERVER_KEY_META, ...MEDIA_KEY_META.filter(meta => byService.has(meta.service))].map(meta => {
        const entry = byService.get(meta.service);
        const configured = entry?.configured ?? false;
        const suffix = entry?.last4 ? ` · ••••${entry.last4}` : "";
        const line = configured
          ? `${entry?.source === "config" ? "Connected via server config" : "Saved on server"}${suffix}`
          : "Not configured";

        return <KeyRow key={meta.service} id={`key-${meta.service}`} name={meta.name} logo={meta.logo} label={`${meta.name} API key`} about={meta.about} line={line}
          placeholder={meta.placeholder} guide={meta.guide} configured={configured} canChange={p.status.can_change}
          busy={p.busy === meta.service} locked={p.busy !== null} save={apiKey => p.save(meta.service, apiKey)} />;
      })}
      {p.error && <div className="derr djob-note" role="alert">{p.error}</div>}
    </div>
  </>;
}

/// The user's own Firecrawl key, which their chats use before the server's.
function OwnFirecrawlKey(p: { info: FirecrawlIntegration; busy: boolean; error: string | null; save(apiKey: string | null): Promise<boolean> }) {
  return <>
    <h3 className="dsec-title">Your own keys</h3>
    <div className="dproviders">
      <KeyRow id="own-firecrawl" name="Firecrawl" logo="firecrawl" label="Your Firecrawl API key" about="Web search and page reading in your chats, on your own Firecrawl account" line={firecrawlLine(p.info)}
        placeholder="fc-…" guide={null} configured={p.info.user_key} canChange busy={p.busy} locked={p.busy} save={p.save} />
      {p.error && <div className="derr djob-note" role="alert">{p.error}</div>}
    </div>
  </>;
}

/// One API key: what it is for, whether it is set, and a form to add, replace or remove it.
function KeyRow(p: {
  /// Starts the ids of the row's controls.
  id: string;
  name: string;
  logo: MakerLogo;
  /// Names the box the key is typed in.
  label: string;
  about: string;
  line: string;
  placeholder: string;
  guide: KeyGuide | null;
  configured: boolean;
  canChange: boolean;
  /// This key is being saved or removed.
  busy: boolean;
  /// A key of the same section is, so no other change starts.
  locked: boolean;
  save(apiKey: string | null): Promise<boolean>;
}) {
  const [draft, setDraft] = useState<string | null>(null);
  const [open, setOpen] = useState(false);
  const editing = p.canChange && draft !== null;

  const submit = async () => {
    const key = (draft ?? "").trim();
    if (key && await p.save(key)) setDraft(null);
  };

  if (MOBILE) {
    const expanded = open || editing;
    const statusText = p.configured
      ? (p.line.includes("····") || p.line.includes("••••") ? p.line.slice(p.line.lastIndexOf("·") + 1).trim() : "Connected")
      : "Not set";
    return <div className="dprovider-m" role="group" aria-label={p.name}>
      <button type="button" className="dprovider-mhead" aria-expanded={expanded} onClick={() => setOpen(cur => !cur)}>
        <Logo logo={p.logo} />
        <span className="dprovider-mname">{p.name}</span>
        <span className={`dprovider-mpill${p.configured ? " on" : ""}`}>
          <span className="dprovider-mdot" />
          {statusText}
        </span>
        <svg className={`dprovider-mchev${expanded ? " open" : ""}`} width="15" height="15" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2.2" strokeLinecap="round" strokeLinejoin="round"><path d="M9 6l6 6-6 6" /></svg>
      </button>
      {expanded && <div className="dprovider-mbody">
        <div className="djob-about">{p.about}</div>
        <div className="djob-h">{p.line}</div>
        {p.canChange && !editing && <div className="dprovider-macts">
          {p.configured ? <>
            <button type="button" className="dbtn small" id={`${p.id}-replace`} disabled={p.locked} onClick={() => setDraft("")}>Replace key</button>
            <button type="button" className="dbtn quiet small" id={`${p.id}-remove`} disabled={p.locked} onClick={() => void p.save(null)}>{p.busy ? "Removing…" : "Disconnect"}</button>
          </> : <button type="button" className="dbtn pri small" id={`${p.id}-add`} disabled={p.locked} onClick={() => setDraft("")}>Add key</button>}
        </div>}
        {editing && p.guide && <KeySteps guide={p.guide} />}
        {editing && <form className="dkey-edit" onSubmit={event => { event.preventDefault(); void submit(); }}>
          <input
            type="password"
            className="dinput-sm"
            id={`${p.id}-input`}
            aria-label={p.label}
            placeholder={p.placeholder}
            autoComplete="off"
            spellCheck={false}
            autoFocus
            disabled={p.busy}
            value={draft}
            onChange={event => setDraft(event.currentTarget.value)}
          />
          <button type="submit" className="dbtn pri small" id={`${p.id}-save`} disabled={p.locked || !draft.trim()}>{p.busy ? "Saving…" : "Save"}</button>
          <button type="button" className="dbtn quiet small" disabled={p.busy} onClick={() => setDraft(null)}>Cancel</button>
        </form>}
      </div>}
    </div>;
  }

  return <div className="dprovider" role="group" aria-label={p.name}>
    <Logo logo={p.logo} />
    <div className="djob-text">
      <div className="djob-k">{p.name}</div>
      <div className="djob-about">{p.about}</div>
      <div className="djob-h">{p.line}</div>
    </div>
    {p.canChange && !editing && <div className="dprovider-actions">
      {p.configured ? <>
        <button type="button" className="dbtn quiet small" id={`${p.id}-replace`} disabled={p.locked} onClick={() => setDraft("")}>Replace</button>
        <button type="button" className="dbtn quiet small" id={`${p.id}-remove`} disabled={p.locked} onClick={() => void p.save(null)}>{p.busy ? "Removing…" : "Disconnect"}</button>
      </> : <button type="button" className="dbtn small" id={`${p.id}-add`} disabled={p.locked} onClick={() => setDraft("")}>Add key</button>}
    </div>}
    {editing && p.guide && <KeySteps guide={p.guide} />}
    {editing && <form className="dkey-edit" onSubmit={event => { event.preventDefault(); void submit(); }}>
      <input
        type="password"
        className="dinput-sm"
        id={`${p.id}-input`}
        aria-label={p.label}
        placeholder={p.placeholder}
        autoComplete="off"
        spellCheck={false}
        autoFocus
        disabled={p.busy}
        value={draft}
        onChange={event => setDraft(event.currentTarget.value)}
      />
      <button type="submit" className="dbtn small" id={`${p.id}-save`} disabled={p.locked || !draft.trim()}>{p.busy ? "Saving…" : "Save"}</button>
      <button type="button" className="dbtn quiet small" disabled={p.busy} onClick={() => setDraft(null)}>Cancel</button>
    </form>}
  </div>;
}

/// How to get a key, step by step, with a button to the page that makes one.
function KeySteps({ guide }: { guide: KeyGuide }) {
  return <div className="dkey-steps">
    <ol>{guide.steps.map(step => <li key={step}>{step}</li>)}</ol>
    <button type="button" className="dbtn small" onClick={() => void invoke("open_url", { url: guide.url })}>{guide.open}</button>
  </div>;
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

/// Memory search: the model that finds memories by meaning. A pick moves every memory
/// to the new model on the server; the picker is greyed out until the move ends, and
/// recall reads the old model until then. A move that stopped says why, with Retry and a way back.
function MemorySearch(p: { settings: EmbeddingSettings; busy: boolean; error: string | null; pick(model: string | null): void; retry(): void }) {
  const s = p.settings;
  if (s.models.length === 0) {
    return <div className="djob" role="group" aria-label="Memory search">
      <div className="djob-text">
        <div className="djob-k">Memory search</div>
        <div className="djob-about">Add an OpenRouter or Google AI key to search by meaning</div>
      </div>
    </div>;
  }
  const view = moveView(s);
  const locked = p.busy || pickerLocked(s);
  const lit = litModel(s);

  return <div className="djob" role="group" aria-label="Memory search" aria-busy={view.kind === "moving"}>
    <div className="djob-text">
      <div className="djob-k">Memory search</div>
    </div>
    <EmbeddingPicker settings={s} lit={lit} locked={locked} pick={p.pick} />
    <div className="djob-via">{embeddingProvider(s, s.current)}</div>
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

/// The embedding models in the shared searchable dropdown, each with its price and width.
function EmbeddingPicker(p: { settings: EmbeddingSettings; lit: string; locked: boolean; pick(model: string | null): void }) {
  const s = p.settings;
  const name = modelLabel(s, p.lit);

  const search = (query: string) => {
    const options = searchModels(s, query);
    return { options, note: options.length ? null : <div className="dcombo-note">No model matches.</div> };
  };
  const pick = (model: EmbeddingModelChoice): ComboAfterPick => {
    if (model.id !== p.lit) p.pick(pickFor(s, model.id));
    return "close";
  };

  return <Combo toolbar={null} disabled={null} id="embedding-model" label={`Memory search: ${name}`} field={<><Badge id={p.lit} /><span>{name}</span></>}
    listLabel="Memory search" searchLabel="Search models for Memory search" placeholder={`Search ${s.models.length} models`}
    locked={p.locked} multiple={false} size={null} search={search} optionKey={model => model.id} selected={model => model.id === p.lit}
    row={model => <>
      <Badge id={model.id} />
      <span className="dcombo-name"><b>{model.label}</b><small>{model.id === s.default ? "Server default" : model.id}</small></span>
      <span className="dcombo-meta"><span>{modelPrice(model)}</span><small>{modelDimensions(model)}</small></span>
    </>} heading={() => null} pick={pick} />;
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

  return <Combo toolbar={null} disabled={null} id={`model-${p.use}`} label={`${p.title}: ${label}`} field={<><Badge id={current.id} /><span>{current.name}</span></>}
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

import { useEffect, useState } from "react";
import { Icon } from "../ui/icons.tsx";
import { Combo, type ComboAfterPick } from "./combo-view.tsx";
import { ProvidersSection } from "./providers-view.tsx";
import { MAKER_LOGO_SVG } from "../ui/maker-logos.ts";
import { CAP_CHOICES, compactionNote, parseCap, parsePercent, PERCENT_CHOICES, withChoice, type CompactionSettings, type Parsed } from "./compaction-state.ts";
import { litModel, modelFacts, moveView, pickerLocked, pickFor, type EmbeddingSettings } from "./embedding-state.ts";
import { currentModel, formatContext, formatPrice, groupHeading, isCurrent, MODEL_USES, optionKey, optionModel, pickerOptions, pricePair, seconds, makerLogo, testLine, type ListedModel, type ModelTest, type ModelUse, type OwnerModels, type PickerOption } from "./models-state.ts";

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
  /// The pick the server is checking.
  busy: ModelNote | null;
  /// Why the server refused the last pick.
  error: ModelNote | null;
  /// The last test, or none.
  testing: ModelTesting | null;
  /// Picks `model` for `use`; null goes back to the server's own.
  pick(use: ModelUse, model: string | null): void;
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
}

/// The models the assistant runs on: a searchable dropdown per kind of turn, with the
/// running model's price, context and a test. Only the owner may change them.
export function ModelsView(p: ModelsViewProps) {
  return <>
    <div className="dmuted dmodels-intro">The OpenRouter models the assistant thinks with. Every request keeps to providers that retain no data.</div>
    {!p.models.can_change && <div className="dmuted">Only the assistant's owner can change its models.</div>}
    {MODEL_USES.map(({ use, title, about }) => {
      const testing = p.testing?.use === use ? p.testing : null;
      return <div key={use} className="dslot">
        <div className="dslot-head">
          <div className="dslot-title"><b>{title}</b><small>{about}</small></div>
          <div className="dslot-actions">
            {p.models.can_change && <button type="button" className="dbtn" id={`model-${use}-test`} disabled={p.busy !== null || testing?.state === "running"} onClick={() => p.test(use)}>{testing?.state === "running" ? "Testing…" : "Test"}</button>}
            <ModelPicker use={use} title={title} models={p.models} choices={p.choices} locked={p.busy !== null || !p.models.can_change} pick={model => p.pick(use, model)} />
          </div>
        </div>
        <Current models={p.models} use={use} choices={p.choices} />
        {p.busy?.use === use && <div className="dmuted" role="status">Checking {p.busy.text}…</div>}
        {p.error?.use === use && <div className="derr" role="alert">{p.error.text}</div>}
        {testing?.state === "done" && <div className={testing.test.ok ? "dmuted dslot-ok" : "derr"} role="status">{testLine(testing.test)}</div>}
      </div>;
    })}
    <ProvidersSection key={p.models.chat.model} />
    {p.compaction && <AutoCompact settings={p.compaction} model={currentModel(p.models, "chat", p.choices)} busy={p.compactionBusy} error={p.compactionError} change={p.compact} />}
    {p.embedding && <MemoryEmbeddings settings={p.embedding} busy={p.embeddingBusy} error={p.embeddingError} pick={p.pickEmbedding} retry={p.retryEmbedding} />}
  </>;
}

/// The model the user's memories are embedded with. A pick moves every memory to the new
/// model on the server; the list is greyed out until the move ends, and recall reads the
/// old model until then. A move that stopped says why, with Retry and a way back.
function MemoryEmbeddings(p: { settings: EmbeddingSettings; busy: boolean; error: string | null; pick(model: string | null): void; retry(): void }) {
  const s = p.settings;
  const view = moveView(s);
  const locked = p.busy || pickerLocked(s);
  const lit = litModel(s);

  return <div className="dslot" role="group" aria-label="Memory embeddings" aria-busy={view.kind === "moving"}>
    <div className="dtoggle"><span><b>Memory embeddings</b><small>The model that finds memories by meaning. Switching moves every memory to the new model; recall keeps using the old one until the move is done.</small></span></div>
    <div className="dembeds dgap" role="radiogroup" aria-label="Embedding model" aria-disabled={locked}>
      {s.models.map(model => {
        const on = lit === model.id;
        return <button key={model.id} type="button" className="dembed" role="radio" aria-checked={on} id={`embedding-${model.id.replace(/[^a-z0-9]+/gi, "-")}`} disabled={locked}
          onClick={() => { if (!on) p.pick(pickFor(s, model.id)); }}>
          <b>{model.label}{model.id === s.default && <span className="dtag">server default</span>}</b><small>{modelFacts(model)}</small>
        </button>;
      })}
    </div>
    {view.kind === "moving" && <div className="dmuted" role="status" id="embeddingMove">{view.line}…</div>}
    {view.kind === "failed" && <>
      <div className="derr" role="alert" id="embeddingMove">{view.line} {view.error}</div>
      <div className="dslot-actions">
        <button type="button" className="dbtn" id="embedding-retry" disabled={p.busy} onClick={p.retry}>Retry</button>
        <button type="button" className="dbtn" id="embedding-back" disabled={p.busy} onClick={() => p.pick(pickFor(s, s.current))}>Switch back to {view.back}</button>
      </div>
    </>}
    {p.error && <div className="derr" role="alert">{p.error}</div>}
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

/// The running model: its maker's badge, name, id, prices per million, context and speed.
function Current(p: { models: OwnerModels; use: ModelUse; choices: ListedModel[] | null }) {
  const model = currentModel(p.models, p.use, p.choices);
  const facts = [
    model.input_price !== null || model.output_price !== null ? `${formatPrice(model.input_price)} in · ${formatPrice(model.output_price)} out per 1M` : "",
    model.context_length !== null ? `${formatContext(model.context_length)} context` : "",
    model.first_token_ms ? `first words in ~${seconds(model.first_token_ms)}` : "",
  ].filter(Boolean);

  return <div className="dslot-now">
    <Badge id={model.id} />
    <span><b>{model.name}{!p.models[p.use].picked && <span className="dtag">server default</span>}</b>
      <small><code>{model.id}</code>{facts.length > 0 && ` · ${facts.join(" · ")}`}</small></span>
  </div>;
}

/// The maker's logo, or a plain model mark for a maker without one.
function Badge(p: { id: string }) {
  const logo = makerLogo(p.id);
  if (!logo) return <span className="dvendor" aria-hidden="true"><Icon name="paneModel" /></span>;
  return <span className="dvendor" data-logo={logo} aria-hidden="true" dangerouslySetInnerHTML={{ __html: MAKER_LOGO_SVG[logo] }} />;
}

/// The model picker: the shared searchable dropdown over the models one kind of turn may run on.
function ModelPicker(p: { use: ModelUse; title: string; models: OwnerModels; choices: ListedModel[] | null; locked: boolean; pick(model: string | null): void }) {
  const setting = p.models[p.use];
  const current = currentModel(p.models, p.use, p.choices);
  const label = setting.picked ? current.name : `Server default (${current.name})`;

  const search = (query: string) => {
    const { options, more } = pickerOptions(p.models, p.use, p.choices, query);
    const note = <>
      {!options.length && <div className="dcombo-note">No model that calls tools matches. Type a full id, such as vendor/model, to try it anyway.</div>}
      {more > 0 && <div className="dcombo-note">{more} more: keep typing to narrow the list.</div>}
    </>;
    return { options, note };
  };
  const pick = (option: PickerOption): ComboAfterPick => {
    if (!isCurrent(p.models, p.use, option)) p.pick(optionModel(option));
    return "close";
  };

  return <Combo id={`model-${p.use}`} label={`${p.title}: ${label}`} field={<><Badge id={current.id} /><span>{current.name}</span></>}
    listLabel={p.title} searchLabel={`Search models for ${p.title}`} placeholder="Search all models, or type vendor/model"
    locked={p.locked} multiple={false} size={null} search={search} optionKey={optionKey} selected={option => isCurrent(p.models, p.use, option)}
    row={option => <Row option={option} />} heading={groupHeading} pick={pick} />;
}

/// One option after its check: the maker's badge, name and id, then prices,
/// context and speed on the right.
function Row({ option }: { option: PickerOption }) {
  const row = option.kind === "default" ? { badge: option.model, name: "Server default", id: option.model, price: "", meta: "" }
    : option.kind === "typed" ? { badge: option.id, name: `Use ${option.id}`, id: "Not in the list: tried when picked", price: "", meta: "" }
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

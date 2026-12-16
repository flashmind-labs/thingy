import { Icon } from "../ui/icons.tsx";
import { Combo, type ComboAfterPick } from "./combo-view.tsx";
import { MAKER_LOGO_SVG } from "../ui/maker-logos.ts";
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

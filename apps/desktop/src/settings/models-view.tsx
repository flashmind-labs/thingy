import { useEffect, useId, useRef, useState, type KeyboardEvent } from "react";
import { Icon } from "../ui/icons.tsx";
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

/// A searchable dropdown: the current model, and on open a search box over the
/// options. Arrows move, Enter picks, Escape closes.
function ModelPicker(p: { use: ModelUse; title: string; models: OwnerModels; choices: ListedModel[] | null; locked: boolean; pick(model: string | null): void }) {
  const [open, setOpen] = useState(false);
  const [query, setQuery] = useState("");
  const [active, setActive] = useState(0);
  const root = useRef<HTMLDivElement>(null);
  const button = useRef<HTMLButtonElement>(null);
  const list = useRef<HTMLDivElement>(null);
  const listId = useId();
  const { options, more } = pickerOptions(p.models, p.use, p.choices, query);
  const setting = p.models[p.use];
  const current = currentModel(p.models, p.use, p.choices);
  const label = setting.picked ? current.name : `Server default (${current.name})`;

  const close = (refocus: boolean) => {
    setOpen(false);
    setQuery("");
    if (refocus) button.current?.focus();
  };
  const choose = (option: PickerOption) => {
    close(true);
    if (!isCurrent(p.models, p.use, option)) p.pick(optionModel(option));
  };
  const show = (text: string) => {
    setQuery(text);
    const at = pickerOptions(p.models, p.use, p.choices, text).options.findIndex(option => isCurrent(p.models, p.use, option));
    setActive(text ? 0 : Math.max(at, 0));
    setOpen(true);
  };

  useEffect(() => {
    if (!open) return;
    const outside = (event: PointerEvent) => {
      if (event.target instanceof Node && !root.current?.contains(event.target)) close(false);
    };
    document.addEventListener("pointerdown", outside);
    return () => document.removeEventListener("pointerdown", outside);
  }, [open]);

  useEffect(() => {
    list.current?.querySelector(`[data-index="${active}"]`)?.scrollIntoView({ block: "nearest" });
  }, [active, open]);

  const keys = (event: KeyboardEvent<HTMLInputElement>) => {
    const last = options.length - 1;
    switch (event.key) {
      case "ArrowDown": event.preventDefault(); setActive(at => Math.min(at + 1, last)); break;
      case "ArrowUp": event.preventDefault(); setActive(at => Math.max(at - 1, 0)); break;
      case "Home": event.preventDefault(); setActive(0); break;
      case "End": event.preventDefault(); setActive(last); break;
      case "Enter": {
        event.preventDefault();
        const option = options[active];
        if (option) choose(option);
        break;
      }
      case "Escape": event.preventDefault(); close(true); break;
      case "Tab": close(false); break;
    }
  };

  return <div className="dcombo" ref={root}>
    <button ref={button} type="button" id={`model-${p.use}`} className="dcombo-field" aria-haspopup="listbox" aria-expanded={open} aria-label={`${p.title}: ${label}`} disabled={p.locked}
      onClick={() => (open ? close(true) : show(""))}
      onKeyDown={event => {
        if (event.key === "ArrowDown" || event.key === "Enter" || event.key === " ") { event.preventDefault(); show(""); }
        else if (event.key.length === 1 && !event.metaKey && !event.ctrlKey && !event.altKey) { event.preventDefault(); show(event.key); }
      }}>
      <Badge id={current.id} /><span>{current.name}</span><Icon name="caretDown" size={12} />
    </button>
    {open && <div className="dcombo-panel" data-keeps-escape="">
      <input type="text" role="combobox" autoFocus aria-label={`Search models for ${p.title}`} aria-expanded="true" aria-controls={listId} aria-autocomplete="list"
        aria-activedescendant={options[active] ? `${listId}-${active}` : undefined} placeholder="Search all models, or type vendor/model" autoComplete="off" spellCheck={false}
        value={query} onChange={event => { setQuery(event.currentTarget.value); setActive(0); }} onKeyDown={keys} />
      <div className="dcombo-list" role="listbox" id={listId} ref={list} aria-label={p.title}>
        {options.map((option, index) => {
          const heading = groupHeading(options, index, query);
          return <div key={optionKey(option)} role="presentation">
            {heading && <div className="dcombo-group" role="presentation">{heading}</div>}
            <Row id={`${listId}-${index}`} index={index} option={option} active={index === active}
              current={isCurrent(p.models, p.use, option)} hover={() => setActive(index)} choose={() => choose(option)} />
          </div>;
        })}
        {!options.length && <div className="dcombo-note">No model that calls tools matches. Type a full id, such as vendor/model, to try it anyway.</div>}
        {more > 0 && <div className="dcombo-note">{more} more: keep typing to narrow the list.</div>}
      </div>
    </div>}
  </div>;
}

/// One option: a check on the current one, the maker's badge, name and id, then prices,
/// context and speed on the right.
function Row(p: { id: string; index: number; option: PickerOption; active: boolean; current: boolean; hover(): void; choose(): void }) {
  const { option } = p;
  const row = option.kind === "default" ? { badge: option.model, name: "Server default", id: option.model, price: "", meta: "" }
    : option.kind === "typed" ? { badge: option.id, name: `Use ${option.id}`, id: "Not in the list: tried when picked", price: "", meta: "" }
    : {
      badge: option.model.id, name: option.model.name, id: option.model.id, price: pricePair(option.model),
      meta: [formatContext(option.model.context_length), option.model.first_token_ms ? `~${seconds(option.model.first_token_ms)}` : ""].filter(Boolean).join(" · "),
    };

  return <div id={p.id} data-index={p.index} role="option" aria-selected={p.current} className={`dcombo-row${p.active ? " on" : ""}`}
    onPointerMove={p.hover} onPointerDown={event => event.preventDefault()} onClick={p.choose}>
    <span className="dcombo-check">{p.current && <Icon name="check" size={12} />}</span>
    <Badge id={row.badge} />
    <span className="dcombo-name"><b>{row.name}</b><small>{row.id}</small></span>
    {(row.price || row.meta) && <span className="dcombo-meta"><span>{row.price}</span><small>{row.meta}</small></span>}
  </div>;
}

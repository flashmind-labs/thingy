import { useState, type ReactNode } from "react";
import { chosen, choiceLabel, choiceValue, MODEL_USES, modelChoices, modelDetails, searchModels, typedModel, type ListedModel, type ModelUse, type OwnerModels } from "./models-state.ts";

/// How many matches a list shows before asking for more words.
const SHOWN = 80;

/// A pick being checked on the server, or one it refused, for one kind of turn.
export interface ModelNote {
  use: ModelUse;
  text: string;
}

interface ModelsViewProps {
  models: OwnerModels;
  /// OpenRouter's models that write text and call tools, sorted; null when the server does not list them.
  choices: ListedModel[] | null;
  /// The pick the server is checking.
  busy: ModelNote | null;
  /// Why the server refused the last pick.
  error: ModelNote | null;
  /// Picks `model` for `use`; null goes back to the server's own.
  pick(use: ModelUse, model: string | null): void;
}

/// The models the assistant runs on: per kind of turn, a searchable list of
/// OpenRouter's models and any id typed in. Only the owner may change them.
export function ModelsView(p: ModelsViewProps) {
  const [typed, setTyped] = useState<Record<ModelUse, string>>({ chat: "", voice: "" });
  const [query, setQuery] = useState<Record<ModelUse, string>>({ chat: "", voice: "" });
  const [typedError, setTypedError] = useState<ModelNote | null>(null);
  const locked = p.busy !== null || !p.models.can_change;
  const useTyped = (use: ModelUse) => {
    const id = typedModel(typed[use]);
    if (!id.ok) return setTypedError({ use, text: id.error });
    setTypedError(null);
    setTyped({ ...typed, [use]: "" });
    p.pick(use, id.id);
  };

  return <>
    {!p.models.can_change && <div className="dmuted">Only the assistant's owner can change its models.</div>}
    {MODEL_USES.map(({ use, title, about }) => {
      const setting = p.models[use];
      const name = p.choices?.find(model => model.id === setting.model)?.name ?? setting.model;
      const error = [typedError, p.error].find(note => note?.use === use);
      return <div key={use} className="dmodel">
        <div className="dtoggle"><span><b>{title}</b><small>{about}</small></span></div>
        <div className="dmuted">Runs on {name}{name !== setting.model && <code>{setting.model}</code>}{!setting.picked && " (server default)"}</div>
        {p.choices
          ? <ModelList use={use} title={title} models={p.models} choices={p.choices} query={query[use]} locked={locked} pick={p.pick}
            search={text => setQuery(q => ({ ...q, [use]: text }))} />
          : <select id={`model-${use}`} aria-label={title} value={chosen(p.models, use)} disabled={locked} onChange={e => p.pick(use, e.currentTarget.value || null)}>
            {modelChoices(p.models, use).map(choice => <option key={choiceValue(choice)} value={choiceValue(choice)}>{choiceLabel(choice)}</option>)}
          </select>}
        {p.models.can_change && <label className="dfield"><span>Another OpenRouter model id</span>
          <input id={`model-${use}-id`} className="mono" placeholder="vendor/model" autoComplete="off" spellCheck={false} value={typed[use]} disabled={locked}
            onChange={e => { const text = e.currentTarget.value; setTyped(t => ({ ...t, [use]: text })); }}
            onKeyDown={e => { if (e.key === "Enter") { e.preventDefault(); useTyped(use); } }} />
          <button type="button" className="dbtn" disabled={locked || !typed[use].trim()} onClick={() => useTyped(use)}>Use</button>
        </label>}
        {p.busy?.use === use && <div className="dmuted" role="status">Checking {p.busy.text} with a one-token request…</div>}
        {error && <div className="derr" role="alert">{error.text}</div>}
      </div>;
    })}
  </>;
}

/// The search box and the models that match it, the server's own first.
function ModelList(p: {
  use: ModelUse; title: string; models: OwnerModels; choices: ListedModel[]; query: string; locked: boolean;
  pick(use: ModelUse, model: string | null): void; search(text: string): void;
}) {
  const setting = p.models[p.use];
  const found = searchModels(p.choices, p.query);
  const shown = found.slice(0, SHOWN);
  const row = (key: string, selected: boolean, pick: () => void, body: ReactNode) =>
    <button key={key} type="button" role="option" className="dmodel-row" aria-selected={selected} disabled={p.locked} onClick={() => { if (!selected) pick(); }}>{body}</button>;

  return <>
    <input id={`model-${p.use}-search`} type="search" className="dmodel-search" aria-label={`Search models for ${p.title}`} placeholder={`Search ${p.choices.length} models that call tools`}
      autoComplete="off" spellCheck={false} value={p.query} onChange={e => p.search(e.currentTarget.value)} />
    <div className="dmodel-list" role="listbox" aria-label={p.title}>
      {!p.query.trim() && row("default", !setting.picked, () => p.pick(p.use, null),
        <><b>Server default</b><code>{setting.default}</code></>)}
      {shown.map(model => row(model.id, setting.picked && setting.model === model.id, () => p.pick(p.use, model.id),
        <><b>{model.name}{model.suggested && <span className="dtag">fast</span>}</b><code>{model.id}</code><small>{modelDetails(model)}</small></>))}
      {!found.length && <div className="dmuted">No model that calls tools matches "{p.query.trim()}". Type its id below to try it anyway.</div>}
      {found.length > shown.length && <div className="dmuted">{found.length - shown.length} more: type to narrow the list.</div>}
    </div>
  </>;
}

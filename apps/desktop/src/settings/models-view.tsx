import { useState } from "react";
import { chosen, choiceLabel, choiceValue, MODEL_USES, modelChoices, typedModel, type ModelUse, type OwnerModels } from "./models-state.ts";

interface ModelsViewProps {
  models: OwnerModels;
  busy: boolean;
  error: string;
  /// Picks `model` for `use`; null goes back to the server's own.
  pick(use: ModelUse, model: string | null): void;
}

/// The models the assistant runs on: a picker per kind of turn, and any
/// OpenRouter id typed in. Only the owner may change them.
export function ModelsView(p: ModelsViewProps) {
  const [typed, setTyped] = useState<Record<ModelUse, string>>({ chat: "", voice: "" });
  const [typedError, setTypedError] = useState("");
  const locked = p.busy || !p.models.can_change;
  const useTyped = (use: ModelUse) => {
    const id = typedModel(typed[use]);
    if (!id.ok) return setTypedError(id.error);
    setTypedError("");
    setTyped({ ...typed, [use]: "" });
    p.pick(use, id.id);
  };

  return <>
    {!p.models.can_change && <div className="dmuted">Only the assistant's owner can change its models.</div>}
    {MODEL_USES.map(({ use, title, about }) => <div key={use}>
      <div className="dtoggle"><span><b>{title}</b><small>{about}</small></span>
        <select id={`model-${use}`} aria-label={title} value={chosen(p.models, use)} disabled={locked} onChange={e => p.pick(use, e.currentTarget.value || null)}>
          {modelChoices(p.models, use).map(choice => <option key={choiceValue(choice)} value={choiceValue(choice)}>{choiceLabel(choice)}</option>)}
        </select>
      </div>
      {p.models.can_change && <label className="dfield"><span>Another OpenRouter model</span>
        <input id={`model-${use}-id`} className="mono" placeholder="vendor/model" autoComplete="off" spellCheck={false} value={typed[use]} disabled={locked}
          onChange={e => { const text = e.currentTarget.value; setTyped(t => ({ ...t, [use]: text })); }}
          onKeyDown={e => { if (e.key === "Enter") { e.preventDefault(); useTyped(use); } }} />
        <button type="button" className="dbtn" disabled={locked || !typed[use].trim()} onClick={() => useTyped(use)}>Use</button>
      </label>}
    </div>)}
    <div className="derr" id="modelsErr">{typedError || p.error}</div>
  </>;
}

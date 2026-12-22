// The composer's model picker: lets the user switch models across turns while
// defaulting to Settings > Models > Chat.

import { useEffect } from "react";
import { useStore } from "zustand";
import { Combo, type ComboAfterPick } from "../settings/combo-view.tsx";
import { Icon } from "../ui/icons.tsx";
import { MAKER_LOGO_SVG } from "../ui/maker-logos.ts";
import { formatContext, groupHeading, makerLogo, optionKey, optionModel, pricePair, searchModels, seconds, SHOWN, typedModel, type ListedModel, type PickerOption } from "../settings/models-state.ts";
import { chatModels, defaultChatModel, ensureChatModelsLoaded, setModelPick } from "./model.ts";
import { modelOverrideOf, shortModelName } from "./model-state.ts";

function Badge({ id }: { id: string }) {
  const logo = makerLogo(id);
  if (!logo) return <span className="dvendor" aria-hidden="true"><Icon name="paneModel" /></span>;
  return <span className="dvendor" data-logo={logo} aria-hidden="true" dangerouslySetInnerHTML={{ __html: MAKER_LOGO_SVG[logo] }} />;
}

function bare(id: string): ListedModel {
  return { id, name: id, context_length: null, input_price: null, output_price: null, images: false, audio: false, suggested: true, first_token_ms: null, reasoning: null };
}

export function ChatModelPicker() {
  const state = useStore(chatModels);
  useEffect(() => { ensureChatModelsLoaded(); }, []);

  const defaultId = defaultChatModel(state.owner);
  if (!state.owner || !defaultId) return null;

  const override = modelOverrideOf(state.picks, state.session);
  const activeId = override ?? defaultId;
  const isDefault = override === null || override === defaultId;
  const all = state.choices ?? state.owner.suggested.map(bare);
  const activeListed = all.find(model => model.id === activeId) ?? bare(activeId);
  const defaultListed = all.find(model => model.id === defaultId) ?? bare(defaultId);
  const short = shortModelName(activeListed.name);
  const label = isDefault ? `Model: ${short} (default)` : `Model: ${short}`;

  const search = (query: string) => {
    const found = searchModels(all, query);
    const shown = found.slice(0, SHOWN);
    const options: PickerOption[] = shown.map(model => ({ kind: "listed", model }));
    const words = query.trim().toLowerCase();
    const defaultLabel = `Default (${shortModelName(defaultListed.name)})`;
    if (!words || `${defaultLabel} ${defaultId} ${defaultListed.name}`.toLowerCase().includes(words)) {
      options.unshift({ kind: "default", model: defaultId, label: defaultLabel });
    }
    const typed = typedModel(query);
    if (typed.ok && !all.some(model => model.id === typed.id)) {
      options.push({ kind: "typed", id: typed.id });
    }
    const note = <>
      {!options.length && <div className="dcombo-note">No model matches. Type a full id, such as vendor/model, to use it anyway.</div>}
      {found.length > shown.length && <div className="dcombo-note">{found.length - shown.length} more: keep typing to narrow the list.</div>}
    </>;
    return { options, note };
  };

  const selected = (option: PickerOption): boolean => {
    switch (option.kind) {
      case "default": return isDefault;
      case "listed": return !isDefault && activeId === option.model.id;
      case "typed": return !isDefault && activeId === option.id;
    }
  };

  const pick = (option: PickerOption): ComboAfterPick => {
    setModelPick(optionModel(option));
    return "close";
  };

  return <Combo
    id="modelAsk"
    label={label}
    field={<><Badge id={activeId} /><span className={isDefault ? "dmodel-lbl" : "dmodel-lbl picked"}>{short}</span></>}
    listLabel="Model for this turn"
    searchLabel="Search models"
    placeholder="Search models, or type vendor/model"
    locked={false}
    multiple={false}
    size="dcombo-composer"
    search={search}
    optionKey={optionKey}
    selected={selected}
    row={option => <Row option={option} />}
    heading={groupHeading}
    pick={pick}
  />;
}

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

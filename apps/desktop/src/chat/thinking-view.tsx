// The thinking picker: the composer's, and each job's in Settings > Models. Loaded on
// its own in the composer, as react-aria needs a DOM.

import { useEffect } from "react";
import { useStore } from "zustand";
import { Button, Menu, MenuItem, MenuTrigger, Popover } from "react-aria-components";
import { pickLabel, THINKING_PICKS, type ThinkingLevel } from "./thinking-state.ts";
import { picks, setPick, shownPick } from "./thinking.ts";
import { chatModels, defaultChatModel, defaultChatThinking, ensureChatModelsLoaded } from "./model.ts";
import { modelOverrideOf } from "./model-state.ts";

/// The composer's picker: defaults to Settings > Models > Chat, or a level fixed for the open chat.
export function ThinkingPicker() {
  const picksState = useStore(picks);
  const modelsState = useStore(chatModels);
  useEffect(() => { ensureChatModelsLoaded(); }, []);

  const settingsDefault = defaultChatThinking(modelsState.owner);
  const pick = shownPick(picksState, settingsDefault);
  const activeModelId = modelOverrideOf(modelsState.picks, modelsState.session) ?? defaultChatModel(modelsState.owner);
  const activeListed = activeModelId ? modelsState.choices?.find(model => model.id === activeModelId) ?? null : null;
  const reasons = activeListed?.reasoning !== false;
  const choices: readonly ThinkingChoice<ThinkingLevel>[] = THINKING_PICKS
    .filter(choice => reasons || choice.pick === "off" || choice.pick === pick)
    .map(choice => choice.pick === settingsDefault
      ? { ...choice, hint: `${choice.hint} (default)` }
      : choice);

  return <ThinkingMenu id="thinkAsk" label={pickLabel(pick)} pick={pick} plain={settingsDefault} choices={choices} locked={false} placement="top end" choose={setPick} />;
}

/// One choice of a thinking menu.
export interface ThinkingChoice<K extends string> {
  pick: K;
  label: string;
  hint: string;
}

/// A thinking menu: a button with the light bulb and the current choice's label, and a
/// menu of `choices`. `plain` is the choice that follows the default, shown muted.
export function ThinkingMenu<K extends string>(p: { id: string; label: string; pick: K; plain: K; choices: readonly ThinkingChoice<K>[]; locked: boolean; placement: "top end" | "bottom end"; choose(pick: K): void }) {
  return <MenuTrigger>
    <Button className="dthinkpick" id={p.id} aria-label={`Thinking: ${p.label}`} data-pick={p.pick === p.plain ? "default" : p.pick} isDisabled={p.locked}>
      <span className="dthinkico" aria-hidden="true">{THINK}</span>{p.label}
    </Button>
    <Popover className="agctx dthinkmenu" placement={p.placement} offset={6} containerPadding={8} data-keeps-escape="">
      <Menu aria-label="Thinking" selectionMode="single" selectedKeys={[p.pick]} disallowEmptySelection autoFocus="first"
        onAction={key => p.choose(p.choices.find(choice => choice.pick === key)?.pick ?? p.plain)}>
        {p.choices.map(choice => <MenuItem key={choice.pick} id={choice.pick} textValue={choice.label}>
          <span className="nm">{choice.label}</span><span className="hint">{choice.hint}</span>
        </MenuItem>)}
      </Menu>
    </Popover>
  </MenuTrigger>;
}

/// A small light bulb, for thinking.
const THINK = <svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2" strokeLinecap="round" strokeLinejoin="round"><path d="M9 18h6M10 21h4M12 3a6 6 0 0 0-3.5 10.9c.6.5 1 1.2 1 2.1h5c0-.9.4-1.6 1-2.1A6 6 0 0 0 12 3z" /></svg>;

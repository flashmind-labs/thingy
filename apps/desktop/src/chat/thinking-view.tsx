// The composer's thinking picker. Loaded on its own, as react-aria needs a DOM.

import { useStore } from "zustand";
import { Button, Menu, MenuItem, MenuTrigger, Popover } from "react-aria-components";
import { pickLabel, THINKING_PICKS } from "./thinking-state.ts";
import { picks, setPick, shownPick } from "./thinking.ts";

/// The composer's picker: Auto, or a level fixed for the open chat.
export function ThinkingPicker() {
  const pick = useStore(picks, shownPick);
  const label = pickLabel(pick);
  return <MenuTrigger>
    <Button className="dthinkpick" id="thinkAsk" aria-label={`Thinking: ${label}`} data-pick={pick}>
      <span className="dthinkico" aria-hidden="true">{THINK}</span>{label}
    </Button>
    <Popover className="agctx dthinkmenu" placement="top end" offset={6} containerPadding={8}>
      <Menu aria-label="Thinking" selectionMode="single" selectedKeys={[pick]} disallowEmptySelection autoFocus="first"
        onAction={key => setPick(THINKING_PICKS.find(choice => choice.pick === key)?.pick ?? "auto")}>
        {THINKING_PICKS.map(choice => <MenuItem key={choice.pick} id={choice.pick} textValue={choice.label}>
          <span className="nm">{choice.label}</span><span className="hint">{choice.hint}</span>
        </MenuItem>)}
      </Menu>
    </Popover>
  </MenuTrigger>;
}

/// A small light bulb, for thinking.
const THINK = <svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2" strokeLinecap="round" strokeLinejoin="round"><path d="M9 18h6M10 21h4M12 3a6 6 0 0 0-3.5 10.9c.6.5 1 1.2 1 2.1h5c0-.9.4-1.6 1-2.1A6 6 0 0 0 12 3z" /></svg>;

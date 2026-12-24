// A suggestion on the start screen, with the prompt it sends. Loaded on its
// own, as react-aria needs a DOM.

import { useRef, useState } from "react";
import { Button, Dialog, Focusable, Popover, Tooltip, TooltipTrigger } from "react-aria-components";
import { useHold } from "../ui/hold.ts";
import type { Starter } from "./welcome-content.tsx";

/// Which view of the prompt shows: `peek` while the pointer or the keyboard is
/// on the suggestion, `card` with the actions after a hold or a right click.
type Shown = "none" | "peek" | "card";

/// A suggestion: a click sends its prompt, and pointing at it or holding it
/// shows the whole prompt first.
export function StarterButton({ starter: { title, prompt }, send, edit }: { starter: Starter; send(text: string): void; edit(text: string): void }) {
  const [shown, show] = useState<Shown>("none");
  const button = useRef<HTMLButtonElement>(null);
  const press = useHold(() => send(prompt), () => show("card"));

  const peek = (on: boolean) => show(now => now === "card" ? now : on ? "peek" : "none");
  const use = (action: (text: string) => void) => {
    show("none");
    // The card gives focus back to the suggestion as it closes; the action has the last word.
    window.setTimeout(() => action(prompt), 50);
  };

  return <>
    <TooltipTrigger delay={300} isOpen={shown === "peek"} onOpenChange={peek}>
      <Focusable><button type="button" ref={button} className="dbtn" aria-haspopup="dialog" {...press}>{title}</button></Focusable>
      <Tooltip className="dprompt-peek" placement="top" offset={8} containerPadding={12}>
        <p>{prompt}</p>
        <span className="hint">Right click to edit</span>
      </Tooltip>
    </TooltipTrigger>
    <Popover className="dprompt-peek dprompt-card" triggerRef={button} isOpen={shown === "card"} onOpenChange={on => show(on ? "card" : "none")} placement="top" offset={8} containerPadding={12} data-keeps-escape="">
      <Dialog aria-label="Suggested prompt">
        <p>{prompt}</p>
        <div className="acts">
          <Button className="dbtn" onPress={() => use(edit)}>Edit</Button>
          <Button className="dbtn pri" onPress={() => use(send)}>Send</Button>
        </div>
      </Dialog>
    </Popover>
  </>;
}

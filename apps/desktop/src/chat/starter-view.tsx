// A suggestion on the start screen, with the prompt it sends. Loaded on its
// own, as react-aria needs a DOM.

import { useLayoutEffect, useRef, useState, type MouseEvent, type PointerEvent } from "react";
import { Focusable, Tooltip, TooltipTrigger } from "react-aria-components";
import { useHold } from "../ui/hold.ts";
import { openMenu } from "../ui/menu.ts";
import { openSheet } from "../ui/parts.ts";
import { MOBILE } from "../ui/platform.ts";
import type { Starter } from "./welcome-content.tsx";

interface StarterProps { starter: Starter; send(text: string): void; edit(text: string): void }

/// A suggestion: a click or tap sends its prompt. The whole prompt shows
/// first in a tip on a computer, and in a sheet after a hold on a phone.
export const StarterButton = MOBILE ? HeldStarter : PointedStarter;

function PointedStarter({ starter: { title, prompt }, send, edit }: StarterProps) {
  const menu = (event: MouseEvent) => {
    openMenu(event.nativeEvent, title, [
      { label: "Send", on: () => send(prompt) },
      { label: "Edit before sending", on: () => edit(prompt) },
    ]);
  };

  return <TooltipTrigger delay={350} closeDelay={80} isDisabled={prompt === title}>
    <Focusable><button type="button" className="dbtn" aria-haspopup="menu" onClick={() => send(prompt)} onContextMenu={menu}>{title}</button></Focusable>
    <Tooltip className="dprompt-tip" placement="top" offset={8} containerPadding={12}>{prompt}</Tooltip>
  </TooltipTrigger>;
}

function HeldStarter({ starter, send, edit }: StarterProps) {
  const press = useHold(() => send(starter.prompt), () => showPrompt(starter, send, edit));

  return <button type="button" className="dbtn" aria-haspopup="dialog" {...press}>{starter.title}</button>;
}

/// How long the sheet takes to leave, as its styles have it.
const LEAVE_MS = 220;

let showing = false;

/// The phone's sheet with a suggestion's whole prompt.
function showPrompt({ title, prompt }: Starter, send: (text: string) => void, edit: (text: string) => void) {
  // The timer and the system's own long press can both ask for it.
  if (showing) return;
  showing = true;

  let leaving = false;
  const dismiss = (then: (() => void) | null = null) => {
    if (leaving) return;
    leaving = true;
    root.dataset.leaving = "";
    window.setTimeout(() => { close(); then?.(); }, matchMedia("(prefers-reduced-motion: reduce)").matches ? 0 : LEAVE_MS);
  };
  const { root, render, close } = openSheet("Suggested prompt", "dpsheet", {
    scrim: "dpsheet-scrim",
    // The finger that held the suggestion lifts over the scrim: only a new touch dismisses.
    canClose: () => false,
    onKey: event => { if (event.key === "Escape") dismiss(); return event.key === "Escape"; },
    onClose: () => { showing = false; },
  });
  root.addEventListener("pointerdown", event => { if (event.target === root) dismiss(); });

  render(<PromptSheet title={title === prompt ? null : title} prompt={prompt} dismiss={() => dismiss()}
    send={() => dismiss(() => send(prompt))} edit={() => dismiss(() => edit(prompt))} />);
}

/// How far down, in pixels, or how fast, in pixels a millisecond, a drag dismisses the sheet.
const DRAG_FAR = 96;
const DRAG_FAST = 0.5;

function PromptSheet({ title, prompt, dismiss, send, edit }: { title: string | null; prompt: string; dismiss(): void; send(): void; edit(): void }) {
  const body = useRef<HTMLDivElement>(null), text = useRef<HTMLParagraphElement>(null);
  const [long, setLong] = useState(false);
  const drag = useRef<{ y: number; at: number } | null>(null);

  useLayoutEffect(() => {
    const el = text.current;
    if (el) setLong(el.scrollHeight > el.clientHeight + 1);
  }, [prompt]);

  const slide = (distance: number | null) => {
    const sheet = body.current?.parentElement;
    if (!sheet) return;
    sheet.classList.toggle("dragging", distance !== null);
    if (distance === null) sheet.style.removeProperty("--drag");
    else sheet.style.setProperty("--drag", `${distance}px`);
  };
  const start = (event: PointerEvent<HTMLDivElement>) => {
    if (!event.isPrimary || !(event.target instanceof Element) || event.target.closest("button, .long")) return;
    drag.current = { y: event.clientY, at: event.timeStamp };
    event.currentTarget.setPointerCapture(event.pointerId);
  };
  const move = (event: PointerEvent) => { if (drag.current) slide(Math.max(0, event.clientY - drag.current.y)); };
  const end = (event: PointerEvent) => {
    const from = drag.current;
    if (!from) return;
    drag.current = null;

    const distance = event.clientY - from.y, speed = distance / Math.max(1, event.timeStamp - from.at);
    slide(null);
    if (event.type === "pointerup" && (distance > DRAG_FAR || (distance > 24 && speed > DRAG_FAST))) dismiss();
  };

  return <div className="in" ref={body} onPointerDown={start} onPointerMove={move} onPointerUp={end} onPointerCancel={end}>
    <span className="grab" aria-hidden="true" />
    {title !== null && <h2>{title}</h2>}
    <p ref={text} className={long ? "long" : undefined}>{prompt}</p>
    <div className="acts">
      <button type="button" onClick={edit}>Edit</button>
      <button type="button" className="pri" onClick={send}>Send</button>
    </div>
  </div>;
}

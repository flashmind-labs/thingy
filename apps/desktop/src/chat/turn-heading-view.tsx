// Parts a turn's rows share in a Thingy chat and a coding agent's log: the
// heading, a step's mark and a running clock.
import { memo, useLayoutEffect, useRef, useState, useSyncExternalStore } from "react";
import type { LiveKind, LiveLine } from "./turn-steps-state.ts";
import { clock, duration, heading, type TurnState } from "./turn-format.ts";
import { Icon } from "../ui/icons.tsx";
import { Spinner, spinPhase } from "../ui/kit.tsx";
import { onShownChange, paneShown } from "../ui/active.ts";

export interface TurnHeading {
  kind: "heading";
  id: string;
  state: TurnState;
  start: number | null;
  ms: number | null;
  stats: string;
  turn: string | number | null;
  opened: boolean;
}

/// A turn's heading: how long it worked and what it did. With a `turn` it is
/// a button that opens or folds the steps. A running turn's clock is on its
/// live line, so without a `turn` it has none.
export function turnHeading(value: Omit<TurnHeading, "kind" | "id">): TurnHeading | null {
  if (value.state !== "done" && value.turn === null) return null;
  return { kind: "heading", id: value.turn === null ? "turn" : `steps:${value.turn}`, ...value };
}

export const AgentTurnHeading = memo(function AgentTurnHeading({ value, onToggle = null }: { value: TurnHeading; onToggle?: (() => void) | null }) {
  const done = value.state === "done";
  const label = done ? <><span>{heading(value.state, value.ms)}</span>{value.stats && <span className="stats">· {value.stats}</span>}</> : <span>{value.stats || "Steps"}</span>;
  return <div className={`dcoderturn ${value.turn === null ? "dheading" : "dfold"}`}>{value.turn === null ? <span className="hd">{label}</span> : <button className={`hd${value.opened ? " open" : ""}`} data-turn={value.turn} data-reveal="" aria-expanded={value.opened} title={value.opened ? "Fold the steps" : "Show the steps"} onClick={onToggle ?? undefined}>{label}<Icon name="chev" /></button>}{value.start !== null && <span className="when">{clock(value.start)}</span>}</div>;
});

/// How a step stands: done, failed, running or did not finish.
export type StepMark = "done" | "failed" | "running" | "stopped" | "none";

/// A step seen running hands its spinner over to a check that draws itself;
/// one already done when it showed, as in a reopened chat, shows a plain check.
export function StepMarkView({ mark }: { mark: StepMark }) {
  const [seenRunning] = useState(mark === "running");
  if (mark === "done" && seenRunning) return <span className="dok drawn" title="Done"><HandedRing /><Icon name="check" /></span>;
  if (mark === "done") return <span className="dok" title="Done"><Icon name="check" /></span>;
  if (mark === "failed") return <span className="dbad" title="Failed"><Icon name="x" /></span>;
  if (mark === "running") return <Spinner title="Running" />;
  if (mark === "stopped") return <span className="ddot off" title="Did not finish" />;
  return null;
}

/// The spinner a finished step hands over from, fading out. It keeps the
/// page clock's point in the turn, as the spinner it took over from did.
function HandedRing() {
  const [style] = useState(spinPhase);
  return <span className="dring"><i style={style} /></span>;
}

/// How long since `start`, moving on each second while the pane shows.
/// A clock out of the page, in a log kept for later, keeps its second and does not draw.
export function Since({ start, className, title }: { start: number; className?: string; title?: string }) {
  const el = useRef<HTMLSpanElement | null>(null), seen = useRef(second);
  const shown = () => { if (el.current?.isConnected !== false) seen.current = second; return seen.current; };
  useSyncExternalStore(subscribeSecond, shown, shown);
  useLayoutEffect(tickClocks);
  return <span ref={node => { el.current = node; return placeClock(node); }} className={className} data-since={start} title={title}>{duration(Date.now() - start)}</span>;
}

const LIVE_LEADS: Record<LiveKind, string> = {
  thinking: "Thinking",
  working: "Working",
  compacting: "Compacting the chat",
  unreachable: "Can't reach Thingy's server, retrying",
  unsent: "Not sent yet, goes out once reconnected",
};
/// The line under a running turn, its text swept by a highlight.
export function LiveLineView({ value }: { value: LiveLine }) {
  const lead = value.doing ?? LIVE_LEADS[value.kind];
  return <div className="dthink dlive live"><span className="lb" title={lead}>{lead}</span>{value.start !== null && <Since className="since" start={value.start} />}</div>;
}

// One timer serves every clock, and stops while none is in the page or the
// pane hides. Whatever puts a kept log back in the page starts it again.
const clocks = new Set<() => void>();
let second = 0;
let ticking: ReturnType<typeof setInterval> | null = null;

function subscribeSecond(listener: () => void) {
  clocks.add(listener);
  tickClocks();
  return () => {
    clocks.delete(listener);
    tickClocks();
  };
}

/// The clocks' elements: a log kept out of the page keeps its clocks mounted, not shown.
const placed = new Set<HTMLElement>();
function placeClock(el: HTMLElement | null) {
  if (!el) return;
  placed.add(el);
  return () => { placed.delete(el); };
}

const shownClock = () => clocks.size > 0 && paneShown() && [...placed].some(el => el.isConnected);

/// Starts the clocks' timer when one shows. Clocks stopped while away, as in a kept log put
/// back, show the time at once.
export function tickClocks() {
  const run = shownClock();
  if (run && ticking === null) {
    ticking = setInterval(() => {
      if (!shownClock()) { tickClocks(); return; }
      nextSecond();
    }, 1000);
    nextSecond();
  } else if (!run && ticking !== null) {
    clearInterval(ticking);
    ticking = null;
  }
}

function nextSecond() {
  second++;
  for (const listener of clocks) listener();
}

onShownChange(shown => {
  const started = ticking === null;
  tickClocks();
  // What was hidden catches up at once; a timer started now did so already.
  if (shown && !(started && ticking !== null)) nextSecond();
}, true);

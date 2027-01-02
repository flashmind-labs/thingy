// The rows of a turn's tool calls and agents, on the desktop and the phone.
import { Fragment, memo, useEffect, useId, useLayoutEffect, useRef, useState } from "react";
import { Badge } from "../settings/model-badge.tsx";
import { ICON, Icon } from "../ui/icons.tsx";
import { fadeIn } from "../ui/dom.ts";
import { writeClipboard } from "../ui/parts.ts";
import { invoke } from "../ui/tauri.ts";
import type { StepOutput } from "../ui/turn.ts";
import { foldsAgents, nowLine, stepCount, tally } from "./agents-state.ts";
import { shortModelName } from "./model-state.ts";
import { argumentsView, OUTPUT_FIRST, OUTPUT_MORE, outputView } from "./step-details-state.ts";
import type { StepDetails, WorkAgent, WorkStep, WorkStepGroup } from "./step-rows-state.ts";
import { plural } from "../ui/format.ts";
import { duration, KIND_ICONS } from "./turn-format.ts";
import { Since, StepMarkView } from "./turn-heading-view.tsx";

/// Fades an element in as it is first drawn, when it `arrived` while its chat was watched.
export function useArrival<T extends HTMLElement>(arrived: boolean) {
  const box = useRef<T>(null);
  useLayoutEffect(() => { if (arrived && box.current) fadeIn(box.current); }, []);
  return box;
}

const STEP_MARKS = { run: "running", ok: "done", bad: "failed", stop: "stopped" } as const;
const XLogo = () => <svg className="xlogo" viewBox="0 0 24 24" fill="currentColor" role="img" aria-label="X"><path d="M18.244 2.25h3.308l-7.227 8.26 8.502 11.24H16.17l-5.214-6.817L4.99 21.75H1.68l7.73-8.835L1.254 2.25H8.08l4.713 6.231zm-1.161 17.52h1.833L7.084 4.126H5.117z" /></svg>;
const agentTime = (agent: WorkAgent, running: boolean) => running && agent.began !== null ? <Since start={agent.began} /> : agent.ms !== null ? <span>{duration(agent.ms)}</span> : null;
/// The agents a turn spawned one after another, as one card: a head that
/// counts them and stops them all, and a row each. One alone has no head.
export const AgentsCard = memo(function AgentsCard({ steps }: { steps: readonly WorkStep[] }) {
  const [chosen, setChosen] = useState<boolean | null>(null);
  const card = useArrival<HTMLDivElement>(steps.some(step => step.state === "run"));
  const states = steps.map(step => step.state);
  const open = chosen ?? !foldsAgents(states);
  const stops = steps.flatMap(step => step.agent?.stop ?? []);
  const calls = steps.reduce((sum, step) => sum + (step.agent ? step.agent.steps.length + step.agent.dropped : 0), 0);
  return <div className="dteam" ref={card}>
    {steps.length > 1 && <div className="dteam-head">
      <button className="dteam-fold" aria-expanded={open} onClick={() => setChosen(!open)}><b>{steps.length} agents</b><span>{[tally(states), stepCount(calls)].filter(Boolean).join(" · ")}</span><span className={`cv${open ? " on" : ""}`}><Icon name="chev" /></span></button>
      {stops.length > 1 && <button className="dteam-stop" onClick={() => stops.forEach(stop => stop())}>Stop all</button>}
    </div>}
    {(open || steps.length === 1) && steps.map(step => step.agent && <AgentRow key={step.key} step={step} agent={step.agent} />)}
  </div>;
});
/// An agent: its title, its model and what it does now. Opens to its whole
/// task, its calls and its report.
const AgentRow = memo(function AgentRow({ step, agent }: { step: WorkStep; agent: WorkAgent }) {
  const [open, setOpen] = useState(false);
  const line = nowLine(step.state, agent.summary, agent.steps.map(call => ({ state: call.state, label: [call.verb, call.onX ? "X" : "", call.target].filter(Boolean).join(" ") })));
  const count = stepCount(agent.steps.length + agent.dropped);
  return <div className={`dteam-row${open ? " open" : ""}`}>
    <button className="dteam-open" aria-expanded={open} onClick={() => setOpen(shown => !shown)}>
      <span className="mk"><StepMarkView mark={STEP_MARKS[step.state]} /></span>
      <span className="tl" title={agent.title}>{agent.title}</span>
      <span className="meta">{agent.model !== null && <span className="model" title={`Runs on ${agent.model}`}><Badge id={agent.model} />{shortModelName(agent.model)}</span>}{count && <span>{count}</span>}{agentTime(agent, step.state === "run")}</span>
      <span className="cv"><Icon name="chev" /></span>
      <span className={`now${step.state === "bad" ? " bad" : ""}`}>{line}</span>
    </button>
    {agent.stop && <button className="dteam-stop" aria-label={`Stop ${agent.title}`} onClick={() => agent.stop?.()}>Stop</button>}
    {open && <div className="dteam-body"><p className="task">{agent.task}</p>{agent.dropped > 0 && <p className="task">{`${plural(agent.dropped, "earlier step", "earlier steps")} not kept`}</p>}{agent.steps.map(call => <WorkStepRow key={call.key} step={call} />)}{agent.summary !== null && <div className="sum">{agent.summary}</div>}</div>}
  </div>;
});
/// A call as one row. Opened, it shows its whole target and, under it,
/// what it was called with and what it returned, drawn only while open.
export const WorkStepRow = memo(function WorkStepRow({ step }: { step: WorkStep }) {
  const [open, setOpen] = useState(false);
  const { output, retry } = useOutput(step.details?.output ?? NO_OUTPUT, open);
  // A call that shows up running arrived while watched, so it fades in.
  const row = useArrival<HTMLDivElement>(step.state === "run");
  const panel = useId();
  const toggle = () => { if (!window.getSelection()?.toString()) setOpen(shown => !shown); };
  return <>
    <div className={`dcoderen tool row step${open ? " full" : ""}`} ref={row} role="button" tabIndex={0} aria-expanded={open} aria-controls={open && step.details ? panel : undefined} onClick={toggle} onKeyDown={event => { if (event.key === "Enter" || event.key === " ") { event.preventDefault(); setOpen(shown => !shown); } }}><span className="ki" dangerouslySetInnerHTML={{ __html: KIND_ICONS[step.kind] }} /><span className="vb">{step.verb}{step.onX && <XLogo />}</span><code className="tt" title={step.label}>{step.target}</code><span className={`rm${step.state === "bad" ? " bad" : ""}`}>{[step.approval, step.state === "bad" ? "failed" : null].filter(Boolean).join(", ")}</span><span className="mk"><StepMarkView mark={STEP_MARKS[step.state]} /></span></div>
    {open && step.details && <StepDetailsView id={panel} args={step.details.args} output={output} retry={retry} running={step.state === "run"} />}
  </>;
});
const NO_OUTPUT: StepOutput = { kind: "none" };
/// An output as an open row shows it: one the server left out loads first.
type ShownOutput = Exclude<StepOutput, { kind: "unloaded" }> | { kind: "loading" } | { kind: "failed" };
/// `output`, loaded once the row opens and kept while it is on the page.
function useOutput(output: StepOutput, open: boolean): { output: ShownOutput; retry: () => void } {
  const message = output.kind === "unloaded" ? output.message : null;
  const [loaded, setLoaded] = useState<{ message: number; output: ShownOutput } | null>(null);
  const current = loaded !== null && loaded.message === message ? loaded.output : null;
  const wanted = open && message !== null && current === null;
  useEffect(() => {
    if (!wanted) return;
    let active = true;
    const show = (output: ShownOutput) => { if (active) setLoaded({ message, output }); };
    void invoke<string>("tool_output", { message }).then(text => show({ kind: "text", text }), error => { console.warn("loading a step's output:", error); show({ kind: "failed" }); });
    return () => { active = false; };
  }, [message, wanted]);
  return { output: output.kind === "unloaded" ? current ?? { kind: "loading" } : output, retry: () => setLoaded(null) };
}
/// What an open call was called with and what it returned, its output cut
/// short until "Show more", and never past `OUTPUT_MORE`.
function StepDetailsView({ id, args: called, output, retry, running }: { id: string; args: StepDetails["args"]; output: ShownOutput; retry: () => void; running: boolean }) {
  const args = argumentsView(called);
  return <div className="dstepd" id={id} role="region" aria-label="Step details">
    <div className="hd">Called with</div>
    {args.kind === "lines" ? <dl>{args.lines.map(line => <Fragment key={line.key}><dt>{line.key}</dt><dd>{line.value}</dd></Fragment>)}</dl>
      : args.kind === "text" ? <pre>{args.text}</pre>
      : args.kind === "empty" ? <div className="none">Nothing</div>
      : <div className="none">{running ? "Shows once the reply finishes" : "Not kept for this step"}</div>}
    <div className="hd">Returned{output.kind === "text" && output.text.trim() !== "" && <CopyText text={output.text} />}</div>
    <OutputView output={output} retry={retry} running={running} />
  </div>;
}
function OutputView({ output, retry, running }: { output: ShownOutput; retry: () => void; running: boolean }) {
  const [limit, setLimit] = useState(OUTPUT_FIRST);
  switch (output.kind) {
    case "none": return <div className="none">{running ? "Still running" : "Nothing kept"}</div>;
    case "loading": return <div className="none" role="status"><span className="dspin" />Loading</div>;
    case "failed": return <><div className="none">This output could not be loaded</div><button className="more" onClick={retry}>Try again</button></>;
    case "text": {
      const view = outputView(output.text, limit);
      if (view.text.trim() === "") return <div className="none">Nothing</div>;
      return <>
        <pre>{view.text}</pre>
        {view.more > 0 && (limit < OUTPUT_MORE
          ? <button className="more" onClick={() => setLimit(OUTPUT_MORE)}>Show more</button>
          : <div className="none">Cut short</div>)}
      </>;
    }
  }
}
/// Copies `text`, then shows a check for a moment.
function CopyText({ text }: { text: string }) {
  const [copied, setCopied] = useState(false);
  useEffect(() => {
    if (!copied) return;
    const timer = setTimeout(() => setCopied(false), 1200);
    return () => clearTimeout(timer);
  }, [copied]);
  return <button className="cp" aria-label={copied ? "Copied" : "Copy output"} title="Copy output" onClick={() => void writeClipboard(text).then(() => setCopied(true), error => console.warn(error))}>{copied ? <Icon name="check" /> : <Icon name="copy" />}</button>;
}
/// Repeated calls of one tool as one line with their count, which opens to each call.
export const WorkStepsRow = memo(function WorkStepsRow({ group }: { group: WorkStepGroup }) {
  const [open, setOpen] = useState(false);
  const status = group.state === "run" ? "running" : group.state === "stop" ? "stopped" : group.failed ? `${group.failed} failed` : "";
  return <div className={`dtrun${open ? " open" : ""}`}>
    <button aria-expanded={open} aria-label={`${group.label}, ${group.count} calls${status ? `, ${status}` : ""}`} onClick={() => setOpen(shown => !shown)}><span className="ki" dangerouslySetInnerHTML={{ __html: KIND_ICONS[group.kind] }} /><span>{group.lead}{group.onX && <XLogo />} ×{group.count}</span><span className="sm">{status}</span><span className="cv" dangerouslySetInnerHTML={{ __html: ICON.chev }} /></button>
    <div className="bd"><div><div className="in">{group.steps.map(step => <WorkStepRow key={step.key} step={step} />)}</div></div></div>
  </div>;
});

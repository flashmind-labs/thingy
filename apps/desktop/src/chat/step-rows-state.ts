// A turn's tool calls as their rows show them, on the desktop and the phone.
import type { Step, StepOutput } from "../ui/turn.ts";
import type { ToolKind } from "./turn-format.ts";
import { stepKind } from "./turn-steps-state.ts";
import { DESCRIBED, doneLabel, stepDetail, toolLabel } from "./tools.ts";

/// A call's row. `approval` is how the user answered when it asked to run.
/// `onX` is a search on X, whose row shows X's logo after its verb.
export interface WorkStep { key: string; kind: ToolKind; verb: string; onX: boolean; target: string; label: string; state: "run" | "ok" | "bad" | "stop"; agent: WorkAgent | null; details: StepDetails | null; approval: string | null }
/// What a call was called with and returned, shown when its row opens.
export interface StepDetails { args: string | null; output: StepOutput }
/// An agent's step opens to its own calls and its report. `stop` stops it
/// while it runs, and is `null` once it ended.
export interface WorkAgent { title: string; task: string; model: string | null; ms: number | null; began: number | null; steps: WorkStep[]; dropped: number; summary: string | null; stop: (() => void) | null }
/// Calls of one tool that read the same, one after another, as one row
/// that counts them and opens to each. `failed` counts the calls that failed.
export interface WorkStepGroup { key: string; kind: ToolKind; onX: boolean; lead: string; label: string; count: number; failed: number; state: WorkStep["state"]; steps: WorkStep[] }
/// Stops the agent of a call, by the call's id; `null` where agents cannot be stopped.
export type StopAgent = ((id: string) => void) | null;

/// A tool's stable, typed row; React updates its status in place. An
/// agent's row holds its own calls' rows, and `stop` stops it. `approvals`
/// says how the calls that asked to run were answered, by call id.
export function stepRow(step: Step, index: number, stop: StopAgent, approvals: ReadonlyMap<string, string>): WorkStep {
  const done = (text: string) => step.state === "ok" || step.state === "bad" ? doneLabel(text) : text;
  const label = done(step.label);
  // The row says what the call was about; a row of repeated calls keeps the
  // tool's words. A described tool's own words say it already, except
  // memory's (which name only the action) or a saved step with no stored label.
  const generic = step.label === toolLabel(step.name);
  const detail = DESCRIBED.has(step.name) && step.name !== "memory" && !generic ? null : stepDetail(step.name, step.args);
  const shown = detail === null ? label : done(detail);
  const [, first = shown, rest = ""] = /^(\S+)\s+([\s\S]*)$/.exec(shown) ?? [];
  // "Searched X" becomes "Searched on" and the logo, which says X.
  const onX = step.name === "x_search";
  const verb = onX ? `${first} on` : first;
  const target = onX && rest === "X" ? "" : rest;
  const key = step.id || `step:${index}`;
  const agent: WorkAgent | null = step.agent && {
    title: step.agent.title,
    task: step.agent.task,
    model: step.agent.model,
    ms: step.agent.ms,
    began: step.agent.began,
    dropped: step.agent.dropped,
    steps: step.agent.steps.map((call, at) => ({ ...stepRow(call, at, stop, approvals), key: call.id || `${key}:${at}` })),
    summary: step.agent.summary,
    stop: stop && step.state === "run" && step.id ? () => stop(step.id) : null,
  };
  const details = agent ? null : { args: step.args, output: step.output };
  return { key, kind: stepKind(step.name), verb, onX, target, label, state: step.state, agent, details, approval: approvals.get(step.id) ?? null };
}

/// Repeated calls of one tool as one row: running while one runs, stopped
/// when one stopped, failed only when every one failed.
export function stepsRow(steps: readonly Step[], index: number, stop: StopAgent, approvals: ReadonlyMap<string, string>): WorkStepGroup {
  const rows = steps.map((step, at) => ({ ...stepRow(step, index, stop, approvals), key: step.id || `step:${index}:${at}` }));
  const first = rows[0];
  const failed = rows.filter(row => row.state === "bad").length;
  const state = rows.some(row => row.state === "run") ? "run" : rows.some(row => row.state === "stop") ? "stop" : failed === rows.length ? "bad" : "ok";
  return { key: `steps:${first.key}`, kind: first.kind, onX: first.onX, lead: first.onX ? first.verb : first.label, label: first.label, count: rows.length, failed, state, steps: rows };
}

// A turn's steps in the order they happened: thinking, the text written
// after it, tool calls, more thinking and more text. What the turn shows of
// them depends on whether it runs and whether its steps are open.
import type { AgentRun, Step, TurnThought } from "../ui/turn.ts";

/// One step of a turn. A text step from a live run carries its `segment`,
/// the number the run gave that piece of text; one read back has none.
export type TurnStep =
  | { kind: "thinking"; thought: TurnThought }
  | { kind: "text"; segment: number | null; html: string }
  | { kind: "tool"; step: Step };

/// A step of a saved turn, as `open_session` lists it (`ReplyStep`), with
/// its tool calls as `T`.
export type SavedStep<T> =
  | { kind: "thinking"; text: string }
  | { kind: "text"; html: string }
  | ({ kind: "tool" } & T);

/// What the line under a running turn says it is doing: the model thinking,
/// tools working, the chat's older messages being summarized, or the server
/// out of reach while the app keeps trying it.
export type LiveKind = "thinking" | "working" | "compacting" | "unreachable";
export interface LiveLine { kind: LiveKind; start: number | null }

/// What holds a running turn up besides the model, each since when: the
/// server summarizing the chat, and the server out of reach.
export interface Holdups { compacting: number | null; unreachable: number | null }

export const noHoldups = (): Holdups => ({ compacting: null, unreachable: null });

/// What a run said that moves its holdups on: summarizing started or
/// ended, the server was lost or came back, or the model or a tool did
/// something, which says the server answers and is not summarizing.
export type HoldupEvent =
  | { kind: "compacting" }
  | { kind: "compacted" }
  | { kind: "connection"; reach: "lost" | "back" }
  | { kind: "progress" };

/// `holdups` after `event`, at `now`. A holdup already going keeps its start.
export function heldUp(holdups: Holdups, event: HoldupEvent, now: number): Holdups {
  switch (event.kind) {
    case "compacting": return { ...holdups, compacting: holdups.compacting ?? now };
    case "compacted": return { ...holdups, compacting: null };
    case "connection": return { ...holdups, unreachable: event.reach === "lost" ? holdups.unreachable ?? now : null };
    case "progress": return noHoldups();
  }
}

/// The line under a running turn that started at `begun`, `null` while
/// the text it writes last says it is alive. A server out of reach shows
/// over everything, then summarizing, each with its own clock.
export function liveLine(steps: readonly TurnStep[], holdups: Holdups, begun: number | null): LiveLine | null {
  if (holdups.unreachable !== null) return { kind: "unreachable", start: holdups.unreachable };
  if (holdups.compacting !== null) return { kind: "compacting", start: holdups.compacting };
  const last = steps.at(-1);
  if (last?.kind === "text") return null;
  const thinking = (last?.kind === "thinking" && last.thought.ms === null) || !toolSteps(steps).some(step => step.state === "run");
  return { kind: thinking ? "thinking" : "working", start: begun };
}

/// The model thought `delta`: it goes on the thought it is writing, or
/// starts the next one.
export function think(steps: TurnStep[], delta: string, now: number) {
  const last = steps.at(-1);
  if (last?.kind === "thinking" && last.thought.ms === null) { last.thought.text += delta; return; }
  endThinking(steps, now);
  steps.push({ kind: "thinking", thought: newThought(delta, now) });
}

const newThought = (text: string, start: number): TurnThought => ({ text, start, ms: null, touched: false, open: false, ended: false });

/// Something other than a thought came: the one being written ends.
export function endThinking(steps: TurnStep[], now: number) {
  for (const step of steps) if (step.kind === "thinking" && step.thought.ms === null) step.thought.ms = now - step.thought.start;
}

/// The text of `segment` so far is `html`: it replaces the text of that
/// segment, or starts a new text step after the steps before it.
export function write(steps: TurnStep[], segment: number, html: string, now: number) {
  endThinking(steps, now);
  const last = steps.findLast(step => step.kind === "text");
  if (last?.kind === "text" && last.segment === segment) { last.html = html; return; }
  steps.push({ kind: "text", segment, html });
}

/// A tool call started.
export function startTool(steps: TurnStep[], step: Step, now: number) {
  endThinking(steps, now);
  steps.push({ kind: "tool", step });
}

/// The agent of call `parent` made the call `step`; it goes inside that
/// agent's step, or after the turn's steps when the agent is not shown.
export function startAgentCall(steps: TurnStep[], parent: string, step: Step, now: number) {
  const agent = findCall(steps, parent)?.agent;
  if (agent) agent.steps.push(step);
  else startTool(steps, step, now);
}

/// Tool call `id`, of the turn or one of its agents, ended with `output`.
export function endTool(steps: TurnStep[], id: string, ok: boolean, output: string) {
  const call = findCall(steps, id);
  if (!call) return;
  call.state = ok ? "ok" : "bad";
  call.output = output;
}

/// The calls the server lists, `args` by call id, take what they were
/// called with. Whether any did.
export function giveArguments(steps: readonly TurnStep[], args: ReadonlyMap<string, string>): boolean {
  let given = false;

  for (const call of allCalls(toolSteps(steps))) {
    const found = call.id ? args.get(call.id) : undefined;
    if (found === undefined || call.args === found) continue;
    call.args = found;
    given = true;
  }

  return given;
}

/// The agent of call `id` ended as `agent` says: its report and its calls
/// as the server kept them.
export function endAgent(steps: TurnStep[], id: string, agent: AgentRun, state: Step["state"]) {
  const call = findCall(steps, id);
  if (!call) return;
  call.agent = agent;
  call.state = state;
}

/// The turn ended: calls still running, its own and its agents', did not finish.
export function stopTools(steps: TurnStep[]) {
  for (const call of allCalls(toolSteps(steps))) if (call.state === "run") call.state = "stop";
}

/// Every call of `calls` and of their agents, depth first.
function allCalls(calls: readonly Step[]): Step[] {
  return calls.flatMap(call => [call, ...allCalls(call.agent?.steps ?? [])]);
}

/// Call `id`, of the turn or one of its agents.
export function findCall(steps: readonly TurnStep[], id: string): Step | null {
  return allCalls(toolSteps(steps)).find(call => call.id === id) ?? null;
}

export const toolSteps = (steps: readonly TurnStep[]) => steps.flatMap(step => step.kind === "tool" ? [step.step] : []);

/// The whole answer's markup, every text step in order.
export const replyHtml = (steps: readonly TurnStep[]) => steps.flatMap(step => step.kind === "text" ? [step.html] : []).join("");

/// A saved turn's steps; `tool` makes a call's row, or `null` for one the
/// chat leaves out. Thinking split only by steps left out shows as one.
export function savedSteps<T>(saved: readonly SavedStep<T>[], tool: (step: T) => Step | null): TurnStep[] {
  const steps: TurnStep[] = [];

  for (const step of saved) {
    const last = steps.at(-1);

    if (step.kind === "thinking") {
      if (!step.text.trim()) continue;
      if (last?.kind === "thinking") last.thought.text += `\n\n${step.text}`;
      else steps.push({ kind: "thinking", thought: newThought(step.text, 0) });
    } else if (step.kind === "text") {
      if (step.html) steps.push({ kind: "text", segment: null, html: step.html });
    } else {
      const row = tool(step);
      if (row) steps.push({ kind: "tool", step: row });
    }
  }

  return steps;
}

/// `fresh`, the server's copy of a turn's steps, keeping what the reader
/// did to the thoughts already shown: a thought in the same place keeps
/// its state and how long it took, and takes the server's text.
export function mergeSteps(shown: readonly TurnStep[], fresh: readonly TurnStep[]): TurnStep[] {
  return fresh.map((step, index) => {
    const was = shown[index];
    if (step.kind !== "thinking" || was?.kind !== "thinking") return step;
    return { kind: "thinking", thought: { ...was.thought, text: step.thought.text, ms: was.thought.ms ?? step.thought.ms } };
  });
}

/// How a turn ended, as far as folding its steps goes.
export interface TurnEnd { stopped: boolean; failed: boolean; status: string | null }

/// Whether a turn that is done folds its steps under its heading: only a
/// reply that finished does. One stopped, failed or cut off keeps showing
/// every step as it was when it ended.
export function foldsWhenDone(end: TurnEnd): boolean {
  if (end.stopped || end.failed) return false;
  return end.status === null || end.status === "completed" || end.status === "waiting";
}

/// A row of a work box: a thought or a tool call, by its place in the steps.
/// Calls of one tool that read the same, one after another, share a row
/// that counts them, placed where the first ran.
export type WorkRowAt =
  | { kind: "thinking"; index: number; thought: TurnThought }
  | { kind: "tool"; index: number; step: Step }
  | { kind: "tools"; index: number; steps: Step[] };

/// Whether `step` joins the calls of `row`: the same tool, reading the same.
function joins(row: WorkRowAt | undefined, step: Step): row is Extract<WorkRowAt, { kind: "tool" | "tools" }> {
  const first = row?.kind === "tool" ? row.step : row?.kind === "tools" ? row.steps[0] : null;
  // An agent keeps its own row: each opens to what it did.
  return first !== null && first.agent === null && step.agent === null && first.name === step.name && first.label === step.label;
}

/// Adds the call `step` at `index` to the rows of a box, in the row of the
/// calls before it when it repeats them.
function addTool(rows: WorkRowAt[], index: number, step: Step) {
  const last = rows.at(-1);
  if (!joins(last, step)) { rows.push({ kind: "tool", index, step }); return; }
  if (last.kind === "tools") last.steps.push(step);
  else rows[rows.length - 1] = { kind: "tools", index: last.index, steps: [last.step, step] };
}

/// What a turn shows, in order: boxes of work rows between its texts. A text
/// is named by its count among the texts and a box by the text before it,
/// or `start`, so opening the steps keeps them. The first block is always the `start` box, which holds the heading.
export type TurnBlock =
  | { kind: "work"; key: string; rows: WorkRowAt[] }
  | { kind: "text"; key: string; index: number; html: string };

/// The blocks of a turn. Running or open, it shows every step, so each call
/// stays where it ran between the thoughts. Done and folded, it shows its
/// texts, and its thoughts when it called no tool.
export function layout(steps: readonly TurnStep[], running: boolean, opened: boolean): TurnBlock[] {
  const tools = steps.some(step => step.kind === "tool");
  const blocks: TurnBlock[] = [{ kind: "work", key: "start", rows: [] }];
  // Texts are named by their count, so a thought the server's copy lacks
  // does not draw a text again.
  let texts = 0;

  steps.forEach((step, index) => {
    const box = blocks.at(-1);

    if (step.kind === "text") {
      blocks.push({ kind: "text", key: `text:${texts++}`, index, html: step.html });
      return;
    }

    const shown = opened || running || (step.kind === "thinking" && !tools);
    if (!shown) return;
    const work = box?.kind === "work" ? box : { kind: "work" as const, key: `after:${box?.key ?? "start"}`, rows: [] };
    if (work !== box) blocks.push(work);
    if (step.kind === "thinking") work.rows.push({ kind: "thinking", index, thought: step.thought });
    else addTool(work.rows, index, step.step);
  });

  return blocks;
}

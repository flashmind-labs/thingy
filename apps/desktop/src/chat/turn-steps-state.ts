// A turn's steps in the order they happened: thinking, the text written
// after it, tool calls, more thinking and more text. What the turn shows of
// them depends on whether it runs and whether its steps are open.
import type { AgentRun, Step, TurnThought } from "../ui/turn.ts";
import { thoughtLabel, type ToolKind } from "./turn-format.ts";
import { plural } from "../ui/format.ts";
import type { AnsweredChoice } from "./choice-cards-state.ts";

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
/// out of reach while the app keeps trying it, with the prompt taken or not.
export type LiveKind = "thinking" | "working" | "compacting" | "unreachable" | "unsent";
/// `doing` is what the thought being written says now, for `thinking`.
export interface LiveLine { kind: LiveKind; start: number | null; doing: string | null }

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
export function liveLine(steps: readonly TurnStep[], holdups: Holdups, begun: number | null, unsent = false): LiveLine | null {
  if (holdups.unreachable !== null) return { kind: unsent ? "unsent" : "unreachable", start: holdups.unreachable, doing: null };
  if (holdups.compacting !== null) return { kind: "compacting", start: holdups.compacting, doing: null };
  const last = steps.at(-1);
  if (last?.kind === "text") return null;
  const thinking = (last?.kind === "thinking" && isWriting(last.thought)) || !toolSteps(steps).some(step => step.state === "run");
  return { kind: thinking ? "thinking" : "working", start: begun, doing: thinking ? thinkingNow(steps) : null };
}

/// The model thought `delta`: it goes on the thought it is writing, or
/// starts the next one.
export function think(steps: TurnStep[], delta: string, now: number) {
  const last = steps.at(-1);
  if (last?.kind === "thinking" && isWriting(last.thought)) { last.thought.text += delta; return; }
  endThinking(steps, now);
  steps.push({ kind: "thinking", thought: newThought(delta, now) });
}

const newThought = (text: string, start: number | null): TurnThought => ({ text, start, ms: null, touched: false, open: false, ended: false });

/// Whether `thought` is the one being written: a saved one never is.
export const isWriting = (thought: TurnThought) => thought.ms === null && thought.start !== null;

/// Something other than a thought came: the one being written ends.
export function endThinking(steps: TurnStep[], now: number) {
  for (const step of steps) if (step.kind === "thinking" && step.thought.ms === null && step.thought.start !== null) step.thought.ms = now - step.thought.start;
}

/// The text of `segment` so far is `html`: it replaces the text of that
/// segment, or starts a new text step after the steps before it.
export function write(steps: TurnStep[], segment: number, html: string, now: number) {
  endThinking(steps, now);
  const last = steps.findLast(step => step.kind === "text");
  if (last?.kind === "text" && last.segment === segment) { last.html = html; return; }
  steps.push({ kind: "text", segment, html });
}

/// A tool call started. One that waited for an approval starts again once
/// allowed, and goes on in the row it has.
export function startTool(steps: TurnStep[], step: Step, now: number) {
  endThinking(steps, now);
  const waited = step.id ? findCall(steps, step.id) : null;
  if (waited) { waited.state = "run"; return; }
  steps.push({ kind: "tool", step });
}

/// The agent of call `parent` made the call `step`; it goes inside that
/// agent's step, or after the turn's steps when the agent is not shown.
export function startAgentCall(steps: TurnStep[], parent: string, step: Step, now: number) {
  const agent = findCall(steps, parent)?.agent;
  if (agent) agent.steps.push(step);
  else startTool(steps, step, now);
}

/// Tool call `id`, of the turn or one of its agents, ended with `output`,
/// and with `choice` when it asked the user a question.
export function endTool(steps: TurnStep[], id: string, ok: boolean, output: string, choice: AnsweredChoice | null) {
  const call = findCall(steps, id);
  if (!call) return;
  call.state = ok ? "ok" : "bad";
  call.output = { kind: "text", text: output };
  call.choice = choice;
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
  // A server that keeps no model or time leaves what was seen live.
  call.agent = { ...agent, model: agent.model ?? call.agent?.model ?? null, ms: agent.ms ?? (call.agent?.began == null ? null : Date.now() - call.agent.began) };
  call.state = state;
}

/// The agent of call `id` runs on `model`, with `task` as its whole task.
export function nameAgent(steps: TurnStep[], id: string, model: string, task: string) {
  const agent = findCall(steps, id)?.agent;
  if (!agent) return;
  agent.model = model;
  agent.task = task;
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
      else steps.push({ kind: "thinking", thought: newThought(step.text, null) });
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

/// How a turn ended, as far as its reply goes.
export interface TurnEnd { stopped: boolean; failed: boolean; status: string | null }

/// Whether a turn that is done was cut short: stopped, failed or ended any
/// way but with a finished reply.
export function wasCutShort(end: TurnEnd): boolean {
  if (end.stopped || end.failed) return true;
  return end.status !== null && end.status !== "completed" && end.status !== "waiting";
}

/// Where a turn is, as far as what its folded steps keep in view goes.
export type TurnPhase = "running" | "finished" | "cut_short";

/// A row of a work box: a thought or a tool call, by its place in the steps.
/// Calls of one tool that read the same, one after another, share a row
/// that counts them, placed where the first ran.
export type WorkRowAt =
  | { kind: "thinking"; index: number; thought: TurnThought }
  | { kind: "tool"; index: number; step: Step }
  | { kind: "tools"; index: number; steps: Step[] }
  /// A script, with the rows of the calls it made inside it.
  | { kind: "script"; index: number; step: Step; calls: WorkRowAt[] }
  /// Agents spawned one after another share a card.
  | { kind: "agents"; index: number; steps: Step[] };

/// The call whose script made call `id`, as the server names such calls.
const scriptOf = (id: string): string | null => /^(.+):js:\d+$/.exec(id)?.[1] ?? null;

/// How many calls of a script show one by one; those of a longer script
/// share a row where they repeat, so a loop does not fill the box.
const SCRIPT_CALLS_APART = 5;

type IndexedCall = { index: number; step: Step };

/// The calls among `shown` that a script also in `shown` made, by the
/// script's id. Agents keep their own card.
function callsByScript(shown: readonly IndexedCall[]): Map<string, IndexedCall[]> {
  const ids = new Set(shown.map(call => call.step.id));
  const calls = new Map<string, IndexedCall[]>();

  for (const call of shown) {
    const script = scriptOf(call.step.id);
    if (script === null || !ids.has(script) || call.step.agent) continue;
    calls.set(script, [...calls.get(script) ?? [], call]);
  }

  return calls;
}

/// The row of the script `step` at `index`, which made `calls`.
function scriptRow(index: number, step: Step, calls: readonly IndexedCall[]): WorkRowAt {
  const rows: WorkRowAt[] = [];

  for (const call of calls) {
    if (calls.length > SCRIPT_CALLS_APART) addTool(rows, call.index, call.step);
    else rows.push({ kind: "tool", ...call });
  }

  return { kind: "script", index, step, calls: rows };
}

/// Whether `step` joins the calls of `row`: the same tool, reading the same.
function joins(row: WorkRowAt | undefined, step: Step): row is Extract<WorkRowAt, { kind: "tool" | "tools" }> {
  const first = row?.kind === "tool" ? row.step : row?.kind === "tools" ? row.steps[0] : null;
  return first !== null && first.agent === null && step.agent === null && first.name === step.name && first.label === step.label;
}

/// Adds the call `step` at `index` to the rows of a box, in the row of the
/// calls before it when it repeats them.
function addTool(rows: WorkRowAt[], index: number, step: Step) {
  const last = rows.at(-1);

  if (step.agent) {
    if (last?.kind === "agents") last.steps.push(step);
    else rows.push({ kind: "agents", index, steps: [step] });
    return;
  }

  if (!joins(last, step)) { rows.push({ kind: "tool", index, step }); return; }
  if (last.kind === "tools") last.steps.push(step);
  else rows[rows.length - 1] = { kind: "tools", index: last.index, steps: [last.step, step] };
}

/// A box's fold: the line that sums up the steps it hides, and whether the
/// reader opened it.
export interface Fold { summary: string; opened: boolean }

/// What a turn shows, in order: boxes of work rows between its texts and the
/// questions the user answered. A text is named by its count among the
/// texts, a question by its count among the questions, and a box by the one
/// before it, or `start`, so opening a box keeps it open. The first block is always
/// the `start` box, which holds the turn's heading. A box with steps to
/// hide has a `fold`.
export type TurnBlock =
  | { kind: "work"; key: string; fold: Fold | null; rows: WorkRowAt[] }
  | { kind: "text"; key: string; index: number; html: string }
  | { kind: "choice"; key: string; choice: AnsweredChoice };

/// The blocks of a turn. Each run of thoughts and calls between two texts or questions
/// is a box that folds under one line, as a coding agent's log does. Boxes
/// start folded; `openBoxes` holds the keys of the ones the reader opened.
/// An open box shows every step. Folded, it keeps in view the calls of
/// agents, the turn's latest call unless the turn finished and the call
/// worked, and its thoughts when it has nothing else to hide. The
/// thought being written never shows folded, as the live line says it, so
/// it is hidden under its box's line, which opens to it.
export function layout(steps: readonly TurnStep[], phase: TurnPhase, openBoxes: ReadonlySet<string> = new Set()): TurnBlock[] {
  const latest = steps.findLastIndex(step => step.kind === "tool");
  const blocks: TurnBlock[] = [];
  // Texts are named by their count, so a thought the server's copy lacks
  // does not draw a text again.
  let texts = 0, choices = 0, box: { key: string; at: number[] } = { key: "start", at: [] };
  const boxes: { key: string; at: number[] }[] = [box];

  steps.forEach((step, index) => {
    const choice = step.kind === "tool" ? step.step.choice : null;
    if (step.kind === "text") blocks.push({ kind: "text", key: `text:${texts++}`, index, html: step.html });
    else if (choice) blocks.push({ kind: "choice", key: `choice:${choices++}`, choice });
    else { box.at.push(index); return; }

    box = { key: `after:${blocks[blocks.length - 1].key}`, at: [] };
    boxes.push(box);
  });

  const work = boxes.map((each): TurnBlock => {
    const kept = (index: number) => {
      const step = steps[index];
      if (step.kind !== "tool") return false;
      return step.step.agent !== null || (index === latest && (phase !== "finished" || step.step.state === "bad"));
    };
    const live = (index: number) => {
      const step = steps[index];
      return phase === "running" && step.kind === "thinking" && isWriting(step.thought) && index === steps.length - 1;
    };
    const thinking = each.at.some(live);
    const hides = thinking || each.at.some(index => steps[index].kind === "tool" && !kept(index));
    const opened = openBoxes.has(each.key);
    const shown = opened ? each.at : each.at.filter(index => kept(index) || (!hides && steps[index].kind === "thinking" && !live(index)));
    const scripts = callsByScript(shown.flatMap(index => {
      const step = steps[index];
      return step.kind === "tool" ? [{ index, step: step.step }] : [];
    }));
    const nested = new Set([...scripts.values()].flat().map(call => call.index));
    const rows: WorkRowAt[] = [];

    for (const index of shown) {
      const step = steps[index];

      if (step.kind === "thinking") rows.push({ kind: "thinking", index, thought: step.thought });
      else if (step.kind === "tool" && !nested.has(index)) {
        const calls = scripts.get(step.step.id);
        if (calls) rows.push(scriptRow(index, step.step, calls));
        else addTool(rows, index, step.step);
      }
    }

    const fold = hides ? { summary: progressSummary(each.at.map(index => steps[index]), thinking), opened } : null;
    return { kind: "work", key: each.key, fold, rows };
  });

  // Each box goes before the text or question that ends it; one with nothing to show is
  // left out, but for the first, which holds the heading.
  const shows = (block: TurnBlock) => block.kind === "work" && (block.key === "start" || block.fold !== null || block.rows.length > 0);
  return work.flatMap((block, at) => [...shows(block) ? [block] : [], ...at < blocks.length ? [blocks[at]] : []]);
}

/// The log's kind of call for a Thingy tool, for its row's icon and the
/// line that sums up a box.
export function stepKind(name: string): ToolKind {
  if (/^(web_search|web_scrape|web_extract|web_map|web_crawl|web_search_read|x_search|browser|open_browser)$/.test(name)) return "web";
  if (/^(run_command|mac_run_command|server_run_command|command_session|execute_code|exec|node|desktop)$/.test(name)) return "command";
  if (/^(attach|read_file)$/.test(name)) return "read";
  return name.startsWith("mcp") || (name && name === name.toUpperCase()) ? "mcp" : "other";
}

/// A box's steps as one line: how long it thought, then its calls, naming
/// at most two kinds and counting the rest, each with how many failed:
/// "Thought for 21s · Ran 8 commands, used 2 other tools (1 failed)".
/// Thoughts whose length is not known count as none; with none known, it
/// says "Thinking" while a thought is being written.
export function progressSummary(steps: readonly TurnStep[], thinking = false): string {
  const thoughts = steps.flatMap(step => step.kind === "thinking" ? [step.thought] : []);
  const ms = thoughts.reduce((total, thought) => total + (thought.ms ?? 0), 0);
  const thought = !thoughts.length ? "" : ms > 0 ? thoughtLabel(ms) : thinking ? "Thinking" : thoughtLabel(null);
  const calls = toolSteps(steps);
  return [thought, calls.length ? callsSummary(calls) : ""].filter(Boolean).join(" · ");
}

/// What each kind of call reads as, in the order a summary names them.
const KIND_WORDS: readonly { kind: ToolKind; words: (n: number, after: boolean) => string }[] = [
  { kind: "command", words: n => `ran ${plural(n, "command", "commands")}` },
  { kind: "web", words: n => `made ${plural(n, "web request", "web requests")}` },
  { kind: "read", words: n => `read ${plural(n, "file", "files")}` },
  { kind: "mcp", words: n => `used ${plural(n, "app tool", "app tools")}` },
  { kind: "other", words: (n, after) => after ? `used ${plural(n, "other tool", "other tools")}` : `used ${plural(n, "tool", "tools")}` },
];

function callsSummary(calls: readonly Step[]): string {
  const withFailed = (text: string, list: readonly Step[]) => {
    const failed = list.filter(call => call.state === "bad").length;
    return failed ? `${text} (${failed} failed)` : text;
  };
  const of = (kind: ToolKind) => calls.filter(call => stepKind(call.name) === kind);
  const named = KIND_WORDS.filter(each => of(each.kind).length).slice(0, 2);
  const rest = calls.filter(call => !named.some(each => each.kind === stepKind(call.name)));
  const parts = named.map((each, at) => withFailed(each.words(of(each.kind).length, at > 0), of(each.kind)));
  if (rest.length) parts.push(withFailed(`performed ${plural(rest.length, "other action", "other actions")}`, rest));
  const line = parts.join(", ");
  return line[0].toUpperCase() + line.slice(1);
}

/// What the thought being written says now, on one line: its newest
/// heading (a Markdown heading or a line all in bold), or else its first
/// line, without the marks. `null` when the turn's newest step is not a
/// thought still going.
export function thinkingNow(steps: readonly TurnStep[]): string | null {
  const last = steps.at(-1);
  if (last?.kind !== "thinking" || !isWriting(last.thought)) return null;
  const lines = last.thought.text.split("\n").map(line => line.trim()).filter(Boolean);
  const heading = lines.findLast(line => /^#+\s/.test(line) || /^\*\*[^*]+\*\*$/.test(line));
  const line = (heading ?? lines[0] ?? "").replace(/^#+\s*/, "").replaceAll("**", "").trim();
  return line || null;
}

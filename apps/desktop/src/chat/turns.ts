// A chat's turns: the prompt, the work before the answer, the answer and
// what tools sent under it.
import { turnState } from "./turn-state.ts";
import { appendTurn, createTurn, setView, turnsOf, viewOf, type Sent, type SentItem, type Turn, type WorkBlock, type WorkRow, type WorkAgent, type WorkStep, type WorkStepGroup, type WorkThought, type WorkView } from "./transcript.ts";
import { endThinking, layout, liveLine, stepKind, think, write } from "./turn-steps-state.ts";
import type { AskFile } from "./attach.ts";
import { type Chart } from "./charts.ts";
import type { AnsweredChoice } from "./choice-cards-state.ts";

import { picMime, type PicRef, type ProductCard, type SentFile, type SentImage } from "./media.ts";
import { DESCRIBED, doneLabel, stepDetail, toolLabel } from "./tools.ts";
import { endLive, trackLive } from "./thoughtlive.ts";
import { turnHeading } from "./turn-heading-view.tsx";
import { linkified } from "../ui/format.ts";
import { refreshStatus } from "../bar/views.ts";
import type { ChatBody, Step, TurnThought } from "../ui/turn.ts";
import { body } from "./chat.ts";
import { send, stopAgent } from "./runs.ts";
import { invoke } from "../ui/tauri.ts";
import type { CalledCard } from "./shown-state.ts";

/// What a tool sent with its result, shown under the reply.
export interface ToolOutput {
  file: SentFile | null;
  /// A `send_image` result's pictures.
  images: SentImage[];
  /// A `show_products` result's cards.
  products: ProductCard[] | null;
  /// A `show_cards` result's cards, as HTML.
  cards: string | null;
  chart: Chart | null;
  /// An `ask_user` result's card, answered.
  choice: AnsweredChoice | null;
}

/// A turn for `question` at the end of the open chat. Its prompt shows as
/// typed until the desktop draws its Markdown, as it draws a reply's.
export function newTurn(question: string, images?: PicRef[], files?: AskFile[]) {
  const owner = body();
  if (!owner) throw new Error("Cannot create a chat turn without a body");
  return turnIn(owner, question, images, files);
}

/// A turn for `question` at the end of chat body `owner`, which need not be on screen.
export function turnIn(owner: ChatBody, question: string, images?: PicRef[], files?: AskFile[]) {
  const turn = makeTurn(owner, question, images, files);
  if (question) setView(turn, { fresh: true, at: Date.now() });
  appendTurn(turn);
  if (question) void drawPrompt(turn, question);
  return turn;
}

/// A turn of `owner` for `question`, not yet in its chat.
export function makeTurn(owner: ChatBody, question: string, images?: PicRef[], files?: AskFile[]) {
  const turn = createTurn(owner, {
    prompt: question ? typedHtml(question) : null,
    pictures: images?.length ? images : null,
    files: files?.length ? files : null,
  });
  turnState(turn).question = question;
  return turn;
}

/// Shows `text` as what the user said in `turn`.
export function setPrompt(turn: Turn, text: string, html: string) {
  turnState(turn).question = text;
  setView(turn, { prompt: html });
}

/// What the prompt of `turn` says.
export const askText = (turn: Turn) => turnState(turn).question ?? "";

/// `text` as HTML before its Markdown is drawn: its links and line breaks.
const typedHtml = (text: string) => linkified(text).replaceAll("\n", "<br>");

/// Shows the prompt of `turn` as Markdown, unless it says something else by then.
async function drawPrompt(turn: Turn, text: string) {
  const html: unknown = await invoke("prompt_markup", { text }).catch(() => null);
  if (typeof html === "string" && html && askText(turn) === text) setView(turn, { prompt: html });
}

/// A tool's stable, typed row; React updates its status in place. An
/// agent's row of `turn` holds its own calls' rows.
function stepRow(step: Step, index: number, turn: Turn): WorkStep {
  const done = (text: string) => step.state === "ok" || step.state === "bad" ? doneLabel(text) : text;
  const label = done(step.label);
  // The row says what the call was about; a row of repeated calls keeps the
  // tool's words. A described tool's own words say it already, except
  // memory's (which name only the action) or a saved step with no stored label.
  const generic = step.label === toolLabel(step.name);
  const detail = DESCRIBED.has(step.name) && step.name !== "memory" && !generic ? null : stepDetail(step.name, step.args);
  const shown = detail === null ? label : done(detail);
  const [, verb = shown, target = ""] = /^(\S+)\s+([\s\S]*)$/.exec(shown) ?? [];
  const key = step.id || `step:${index}`;
  const agent: WorkAgent | null = step.agent && {
    title: step.agent.title,
    task: step.agent.task,
    model: step.agent.model,
    ms: step.agent.ms,
    began: step.agent.began,
    steps: step.agent.steps.map((call, at) => ({ ...stepRow(call, at, turn), key: call.id || `${key}:${at}` })),
    summary: step.agent.summary,
    stop: step.state === "run" && step.id ? () => stopAgent(turn, step.id) : null,
  };
  const details = agent ? null : { args: step.args, output: step.output };
  return { key, kind: stepKind(step.name), verb, target, label, state: step.state, agent, details };
}

/// Repeated calls of one tool as one row: running while one runs, stopped
/// when one stopped, failed only when every one failed.
function stepsRow(steps: readonly Step[], index: number, turn: Turn): WorkStepGroup {
  const rows = steps.map((step, at) => ({ ...stepRow(step, index, turn), key: step.id || `step:${index}:${at}` }));
  const first = rows[0];
  const failed = rows.filter(row => row.state === "bad").length;
  const state = rows.some(row => row.state === "run") ? "run" : rows.some(row => row.state === "stop") ? "stop" : failed === rows.length ? "bad" : "ok";
  return { key: `steps:${first.key}`, kind: first.kind, label: first.label, count: rows.length, failed, state, steps: rows };
}

/// Turns drawn so far, so each turn's thoughts have their own keys.
let turnCount = 0;

/// Draws what the turn did, in order, as a coding agent's turn shows it:
/// the heading with how long it worked, then its texts, each run of
/// thoughts and calls between them folded under one line until the reader
/// opens it (`layout` says what shows).
export function drawWork(turn: Turn) {
  const data = turnState(turn), view = viewOf(turn);
  const key = view.work?.key ?? String(++turnCount);
  const running = !data.done, steps = data.steps;
  const firstText = steps.findIndex(step => step.kind === "text");
  const laid = layout(steps, running, !data.folded, data.toggled);
  const drawn = new Set(laid.flatMap(block => block.kind === "work" ? block.rows.map(row => row.index) : []));
  // A thought written while folded away never showed open, so it does not fold once it ends.
  for (const [index, step] of steps.entries()) if (step.kind === "thinking" && !drawn.has(index)) step.thought.ended = true;
  const blocks = laid.map((block): WorkBlock => block.kind === "text"
    ? { kind: "text", key: block.key, html: block.html, face: block.index === firstText }
    : { kind: "work", key: block.key, fold: block.fold && turnHeading({ state: "working", start: null, ms: null, stats: block.fold.summary, turn: `${key}:${block.key}`, opened: block.fold.opened }), rows: block.rows.map((row): WorkRow => {
      switch (row.kind) {
        case "tool": return { kind: "tool", step: stepRow(row.step, row.index, turn) };
        case "tools": return { kind: "tools", group: stepsRow(row.steps, row.index, turn) };
        case "agents": {
          const steps = row.steps.map((step, at) => ({ ...stepRow(step, row.index, turn), key: step.id || `step:${row.index}:${at}` }));
          return { kind: "agents", key: `agents:${steps[0].key}`, steps };
        }
        case "thinking": return { kind: "thinking", thought: thoughtRow(row.thought, `chat:${key}:${row.index}`, row.index, running) };
      }
    }) });

  const ms = data.begun == null ? null : (data.ended ?? Date.now()) - data.begun;
  const thoughtAt = (index: number) => {
    const step = data.steps[index];
    return step?.kind === "thinking" ? step.thought : null;
  };
  const work: WorkView = {
    key,
    // A turn that ended having done nothing, such as one a second prompt sent into the run cut at once, has nothing to head, as when read back.
    heading: running || steps.length ? turnHeading({ state: running ? "working" : "done", start: null, ms, stats: "", turn: null, opened: false }) : null,
    blocks,
    live: running ? liveLine(steps, data.holdups, data.begun) : null,
    running,
    toggleThought: (index, open) => {
      const thought = thoughtAt(index);
      if (!thought) return;
      thought.touched = true;
      thought.open = open;
      drawWork(turn);
    },
    toggleSteps: box => {
      if (!data.toggled.delete(box)) data.toggled.add(box);
      drawWork(turn);
    },
    touched: thoughtKey => {
      const index = Number(thoughtKey.split(":").at(-1));
      const thought = Number.isInteger(index) ? thoughtAt(index) : null;
      if (thought) thought.touched = true;
    },
  };
  setView(turn, { work });
}

/// A thought as its row draws it: the live one open and following its
/// newest line, one that just ended laid out open once so it folds.
function thoughtRow(th: TurnThought, key: string, index: number, running: boolean): WorkThought {
  const live = running && th.ms === null, folding = !live && !th.touched && !th.ended;
  if (!live) th.ended = true;
  if (live) trackLive(key); else if (folding) endLive(key);
  return { key, index, text: th.text, ms: th.ms, live, folding, open: live ? !th.touched || th.open : th.open || folding };
}

/// The thought streaming into `turn` ended: something else came.
export function endThought(turn: Turn) { endThinking(turnState(turn).steps, Date.now()); }

/// The model thought `delta` in `turn`.
export function addThought(turn: Turn, delta: string) { think(turnState(turn).steps, delta, Date.now()); }

/// The text of `segment` of the reply so far is `html`, sanitized.
export function setChatText(turn: Turn, segment: number, html: string) { write(turnState(turn).steps, segment, html, Date.now()); }

/// What a tool sent, under the reply. `called` is a card its call names,
/// fetched by the call's id: a transit route or what `show` put in the chat.
export function toolOutput(turn: Turn, x: ToolOutput, called: CalledCard | null) {
  const before = viewOf(turn).sent, pictures = [...before?.pictures ?? []], items: SentItem[] = [...before?.items ?? []];

  if (x.file) {
    const mime = picMime(x.file);
    if (mime) pictures.push({ file: { ...x.file, mime }, caption: "" });
    else items.push({ kind: "file", file: x.file });
  }

  pictures.push(...x.images ?? []);
  if (x.products) items.push({ kind: "products", cards: { kind: "products", cards: x.products } });
  if (x.cards) items.push({ kind: "products", cards: { kind: "html", html: x.cards } });
  if (x.chart) items.push({ kind: "chart", chart: x.chart });
  if (called) items.push(called);
  if (x.choice) items.push({ kind: "choice", choice: x.choice });
  const sent: Sent = { pictures, items };
  if (pictures.length || items.length) setView(turn, { sent });
}

/// Follow-ups under the reply; picking one sends it.
export function suggestions(turn: Turn, replies: string[]) {
  setView(turn, { replies: { list: replies, send: reply => void send(reply) } });
}

export function removeChatSuggestions(owner: ChatBody) {
  for (const turn of turnsOf(owner)) if (viewOf(turn).replies) setView(turn, { replies: null });
}

export function failed(turn: Turn, message: string) {
  turnState(turn).failed = true;
  setView(turn, { error: message });
  if (/removed|not linked/i.test(message)) refreshStatus();
}

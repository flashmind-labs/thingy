// A chat's turns: the prompt, the work before the answer, the answer and
// what tools sent under it.
import { turnState } from "./turn-state.ts";
import { appendTurn, createTurn, setView, turnsOf, viewOf, type Sent, type SentItem, type Turn, type WorkBlock, type WorkRow, type WorkThought, type WorkView } from "./transcript.ts";
import { endThinking, findCall, isWriting, layout, liveLine, think, toolSteps, write, type WorkRowAt } from "./turn-steps-state.ts";
import type { AskFile } from "./attach.ts";
import { type Chart } from "./charts.ts";
import type { AnsweredChoice } from "./choice-cards-state.ts";

import { picMime, type PicRef, type ProductCard, type SentFile, type SentImage } from "./media.ts";
import type { Mention } from "./mentions-state.ts";
import { stepRow, stepsRow } from "./step-rows-state.ts";
import { endLive, trackLive } from "./thoughtlive.ts";
import { turnHeading } from "./turn-heading-view.tsx";
import { linkified } from "../ui/format.ts";
import { refreshStatus } from "../bar/views.ts";
import type { ChatBody, TurnThought } from "../ui/turn.ts";
import { body } from "./chat.ts";
import { send, stopAgent } from "./runs.ts";
import { invoke } from "../ui/tauri.ts";
import { failureReason, VIDEO_TOOL, videoInfo, type VideoCard } from "./video-state.ts";
import { wantsLocation, type CalledCard, type MapCard, type TripCard } from "./shown-state.ts";

/// What a tool sent with its result, shown under the reply.
export interface ToolOutput {
  name: string;
  success: boolean;
  /// `opens` marks a web page Thingy wrote, which the side panel shows by itself.
  file: SentFile & { opens: boolean } | null;
  /// A `send_image` result's pictures.
  images: SentImage[];
  /// A `show_products` result's cards.
  products: ProductCard[] | null;
  /// A `show_cards` result's cards, as HTML.
  cards: string | null;
  chart: Chart | null;
  /// An `open_maps` result's places.
  map: MapCard | null;
  /// A `show_route` result's trip.
  trip: TripCard | null;
  /// The question an `ask_user` call asked, answered. It shows among the steps.
  choice: AnsweredChoice | null;
}

/// A turn for `question` at the end of the open chat. Its prompt shows as
/// typed until the desktop draws its Markdown, as it draws a reply's.
export function newTurn(question: string, images?: PicRef[], files?: AskFile[], mentions?: readonly Mention[]) {
  const owner = body();
  if (!owner) throw new Error("Cannot create a chat turn without a body");
  return turnIn(owner, question, images, files, mentions);
}

/// A turn for `question` at the end of chat body `owner`, which need not be on screen.
export function turnIn(owner: ChatBody, question: string, images?: PicRef[], files?: AskFile[], mentions?: readonly Mention[]) {
  const turn = makeTurn(owner, question, images, files, mentions);
  if (question || images?.length || files?.length) setView(turn, { fresh: !!question, at: Date.now() });
  appendTurn(turn);
  if (question) void drawPrompt(turn, question);
  return turn;
}

/// A turn of `owner` for `question`, not yet in its chat.
export function makeTurn(owner: ChatBody, question: string, images?: PicRef[], files?: AskFile[], mentions?: readonly Mention[]) {
  const turn = createTurn(owner, {
    prompt: question ? typedHtml(question) : null,
    mentions: mentions?.length ? [...mentions] : [],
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
  const stop = (id: string) => stopAgent(turn, id);
  const firstText = steps.findIndex(step => step.kind === "text");
  const laid = layout(steps, running ? "running" : data.cutShort ? "cut_short" : "finished", data.openBoxes);
  const drawn = new Set(laid.flatMap(block => block.kind === "work" ? block.rows.map(row => row.index) : []));
  // A thought written while folded away never showed open, so it does not fold once it ends.
  for (const [index, step] of steps.entries()) if (step.kind === "thinking" && !drawn.has(index)) step.thought.ended = true;
  const drawRow = (row: WorkRowAt): WorkRow => {
    switch (row.kind) {
      case "tool": return { kind: "tool", step: stepRow(row.step, row.index, stop, data.approvals) };
      case "tools": return { kind: "tools", group: stepsRow(row.steps, row.index, stop, data.approvals) };
      case "script": return { kind: "script", step: stepRow(row.step, row.index, stop, data.approvals), calls: row.calls.map(drawRow) };
      case "agents": {
        const steps = row.steps.map((step, at) => ({ ...stepRow(step, row.index, stop, data.approvals), key: step.id || `step:${row.index}:${at}` }));
        return { kind: "agents", key: `agents:${steps[0].key}`, steps };
      }
      case "thinking": return { kind: "thinking", thought: thoughtRow(row.thought, `chat:${key}:${row.index}`, row.index, running) };
    }
  };
  const blocks = laid.map((block): WorkBlock => {
    switch (block.kind) {
      case "text": return { kind: "text", key: block.key, html: block.html, face: block.index === firstText };
      case "choice": return block;
      case "work": return { kind: "work", key: block.key, fold: block.fold && turnHeading({ state: "working", start: null, ms: null, stats: block.fold.summary, turn: `${key}:${block.key}`, opened: block.fold.opened }), rows: block.rows.map(drawRow) };
    }
  });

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
    live: running ? liveLine(steps, data.holdups, data.begun, data.unsent) : null,
    running,
    toggleThought: (index, open) => {
      const thought = thoughtAt(index);
      if (!thought) return;
      thought.touched = true;
      thought.open = open;
      drawWork(turn);
    },
    toggleSteps: box => {
      if (!data.openBoxes.delete(box)) data.openBoxes.add(box);
      drawWork(turn);
    },
    touched: thoughtKey => {
      const index = Number(thoughtKey.split(":").at(-1));
      const thought = Number.isInteger(index) ? thoughtAt(index) : null;
      if (thought) thought.touched = true;
    },
  };
  // The row of the call says how its approval was answered.
  const answered = view.answered?.call && findCall(steps, view.answered.call) ? null : view.answered;
  setView(turn, { work, answered, videos: videoCards(turn) });
}

function videoCards(turn: Turn): VideoCard[] {
  const data = turnState(turn);
  return toolSteps(data.steps).flatMap((step): VideoCard[] => {
    if (step.name !== VIDEO_TOOL) return [];
    const seen = data.videos.get(step.id) ?? null;
    const info = videoInfo(step.args, null, seen);
    if (step.state === "run") return [{ call: step.id, info, state: { kind: "making", since: seen?.since ?? null } }];
    // Only a job the user allowed failed for them: a call refused before its card gets corrected.
    const allowed = data.approvals.get(step.id)?.startsWith("Allowed");
    if (step.state !== "bad" || step.output.kind !== "text" || !allowed) return [];
    return [{ call: step.id, info, state: { kind: "failed", reason: failureReason(step.output.text) } }];
  });
}

/// A thought as its row draws it: the live one open and following its
/// newest line, one that just ended laid out open once so it folds.
function thoughtRow(th: TurnThought, key: string, index: number, running: boolean): WorkThought {
  const live = running && isWriting(th), folding = !live && !th.touched && !th.ended;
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
export function toolOutput(turn: Turn, x: ToolOutput, called: CalledCard | null, call: { id: string; args: string | null; output: string }) {
  const before = viewOf(turn).sent, pictures = [...before?.pictures ?? []], items: SentItem[] = [...before?.items ?? []];

  if (x.file) {
    const mime = picMime(x.file);
    if (mime) pictures.push({ file: { ...x.file, mime }, caption: "" });
    else items.push({ kind: "file", file: x.file, video: x.name === VIDEO_TOOL ? videoInfo(call.args, call.output, turnState(turn).videos.get(call.id) ?? null) : null });
  }

  pictures.push(...x.images ?? []);
  if (x.products) items.push({ kind: "products", cards: { kind: "products", cards: x.products } });
  if (x.cards) items.push({ kind: "products", cards: { kind: "html", html: x.cards } });
  if (x.chart) items.push({ kind: "chart", chart: x.chart });
  if (x.map) items.push({ kind: "map", map: x.map });
  if (x.trip) items.push({ kind: "trip", trip: x.trip });
  if (wantsLocation(x.name, x.success) && !items.some(item => item.kind === "location")) items.push({ kind: "location" });
  if (called) items.push(called);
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

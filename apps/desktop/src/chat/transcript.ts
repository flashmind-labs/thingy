// A chat's transcript: its turns as typed views in a store, drawn as one
// React list inside the chat's body. A turn is a handle; what it shows is
// its view here, and what it knows while it runs is its `turnState`.
import { createElement } from "react";
import { flushSync } from "react-dom";
import { createStore, type StoreApi } from "zustand";
import { createDocumentView, type DocumentView } from "../ui/document-root.tsx";
import { TranscriptView } from "./work-view.tsx";

import type { ApprovalField, Decision } from "./approval-cards.ts";
import type { VideoCard, VideoInfo } from "./video-state.ts";
import type { AskFile } from "./attach.ts";
import type { BackgroundQuestions } from "./background-view.tsx";
import type { Chart } from "./charts.ts";
import type { MemoryReference, Source } from "./sources-view.tsx";
import type { PicRef, SentCards, SentFile, SentImage } from "./media.ts";
import type { Mention } from "./mentions-state.ts";
import type { WorkStep, WorkStepGroup } from "./step-rows-state.ts";
import type { LiveLine } from "./turn-steps-state.ts";
import type { TurnHeading } from "./turn-heading-view.tsx";
import type { ChatBody } from "../ui/turn.ts";
import type { SecretAnswer, SecretAsk, SecretPhase } from "./secret-cards-state.ts";
import type { CalledCard, MapCard, TripCard } from "./shown-state.ts";
import type { AnsweredChoice, ChoiceAsk, ChoicePhase, ChoiceReply } from "./choice-cards-state.ts";

/// A turn of one chat's transcript.
export interface Turn {
  readonly key: number;
  readonly body: ChatBody;
}

/// A thought of the turn; `index` is its place in the turn's steps.
export interface WorkThought { key: string; index: number; text: string; ms: number | null; live: boolean; open: boolean; folding: boolean }
export type WorkLive = LiveLine;
export type WorkRow = { kind: "thinking"; thought: WorkThought } | { kind: "agents"; key: string; steps: WorkStep[] } | { kind: "tool"; step: WorkStep } | { kind: "tools"; group: WorkStepGroup } | { kind: "script"; step: WorkStep; calls: WorkRow[] };
/// A box of thoughts and tool calls, or a text the turn wrote between them.
/// `face` marks the turn's first text, which Thingy's face sits beside; a
/// box's `fold` is the line that opens and folds its steps. A question the
/// user answered shows between the steps around it.
export type WorkBlock = { kind: "work"; key: string; fold: TurnHeading | null; rows: WorkRow[] } | { kind: "text"; key: string; html: string; face: boolean } | { kind: "choice"; key: string; choice: AnsweredChoice };
/// What the turn did, in order, with its toggles. `key` names the turn; the
/// heading heads the first box and the live line ends the last.
export interface WorkView { key: string; heading: TurnHeading | null; blocks: WorkBlock[]; live: WorkLive | null; running: boolean; toggleThought(index: number, open: boolean): void; toggleSteps(box: string): void; touched(key: string): void }
export interface ReplyActions { at: number | null; copy: boolean; agent: string | null }
export interface ApprovalView { queryId: string; app: string; action: string; fields: ApprovalField[]; arguments: string; once: boolean; answer: (decision: Decision) => void }
/// A command asking for a secret: its card while it asks, then what became
/// of it. The secret itself is never part of the view.
export interface SecretView { ask: SecretAsk; phase: SecretPhase; answer: (answer: SecretAnswer) => void }
/// A question the run waits on, with answers to click: `press` presses an
/// option (sending it, or ticking it on a card that takes several).
export interface ChoiceView { ask: ChoiceAsk; phase: ChoicePhase; press: (index: number) => void; answer: (reply: ChoiceReply) => void }
export interface Replies { list: readonly string[]; send(text: string): void }
export interface StoppedView { message: string | null; retry: (() => void) | null }

/// What a tool sent under the reply, besides pictures.
export type SentItem =
  | { kind: "products"; cards: SentCards }
  | { kind: "file"; file: SentFile; video: VideoInfo | null }
  | { kind: "chart"; chart: Chart }
  | { kind: "map"; map: MapCard }
  | { kind: "trip"; trip: TripCard }
  /// The button that shares the phone's location, for a call that lacked it.
  | { kind: "location" }
  | CalledCard;
export interface Sent { pictures: readonly SentImage[]; items: readonly SentItem[] }

/// What a turn shows, part by part, in the order it shows them. Null leaves
/// a part out.
export interface TurnView {
  turn: Turn;
  /// Video calls being made or failed; a made one is in `sent`.
  videos: readonly VideoCard[];
  /// Another person wrote it: it came with a chat they shared.
  copied: boolean;
  /// A webhook posted it: its line names the webhook, and no run made the text.
  posted: boolean;
  /// It read a chat that another person shared, or can have, so its reply can repeat theirs.
  readShared: boolean;
  /// When the prompt was sent. The saved time replaces the local one on sync.
  at: number | null;
  /// The line of a turn the server started, such as a routine's.
  system: string | null;
  /// The prompt, as HTML.
  prompt: string | null;
  /// `@` picks sent with the prompt, highlighted and clickable in the sent bubble.
  mentions: readonly Mention[];
  /// Whether the user sent the prompt just now, so its bubble pops up once.
  /// A turn read back from history is never fresh.
  fresh: boolean;
  /// Whether the user sent the prompt into the reply before it, while it ran.
  steered: boolean;
  pictures: readonly PicRef[] | null;
  files: readonly AskFile[] | null;
  /// What the turn did and wrote, in order.
  work: WorkView | null;
  sent: Sent | null;
  sources: readonly Source[];
  memories: readonly MemoryReference[];
  approval: ApprovalView | null;
  /// How the approval card was answered, in its place until the row of its
  /// call says it. `call` is `null` for a line that stays.
  answered: { call: string | null; said: string } | null;
  /// A running command asking for a secret, or how that card was answered.
  secret: SecretView | null;
  /// A question the run waits on, until its call returns.
  choice: ChoiceView | null;
  error: string | null;
  stopped: StoppedView | null;
  actions: ReplyActions | null;
  /// Follow-ups under the reply; picking one sends it.
  replies: Replies | null;
}

/// What a chat's body draws: its turns and the background work waiting on it.
export interface TranscriptState {
  turns: readonly TurnView[];
  background: BackgroundQuestions | null;
  /// Another person shared the chat, so any of its texts can repeat theirs.
  shared: boolean;
  /// The chat's ID, `null` until it has one.
  session: string | null;
}

/// Where a waiting approval shows instead of its turn: the prompt of the chat whose `body` is open.
interface ApprovalDock { at: { body: ChatBody; host: HTMLElement } | null }
export const approvalDock = createStore<ApprovalDock>(() => ({ at: null }));

interface Transcript { store: StoreApi<TranscriptState>; view: DocumentView; revision: number; disposed: boolean }

const transcripts = new WeakMap<ChatBody, Transcript>();
const views = new WeakMap<Turn, TurnView>();
const elements = new WeakMap<Turn, HTMLDivElement>();
let nextKey = 0;

/// A chat's scrolling body, which draws its transcript.
export function createChatBody(): ChatBody {
  const body = document.createElement("div");
  body.className = "dbody";
  body.id = "body";
  transcript(body);
  return body;
}

/// A body evicted from the cache: its transcript unmounts.
export function disposeChatBody(body: ChatBody) {
  const current = transcripts.get(body);
  if (!current || current.disposed) return;
  current.disposed = true;
  current.view.unmount();
}

function transcript(body: ChatBody): Transcript {
  const known = transcripts.get(body);
  if (known) return known;

  const store = createStore<TranscriptState>(() => ({ turns: [], background: null, shared: false, session: null }));
  const made: Transcript = { store, view: createDocumentView(body), revision: 0, disposed: false };
  transcripts.set(body, made);
  flushSync(() => made.view.render(createElement(TranscriptView, { store, body })));
  return made;
}

function update(body: ChatBody, change: (state: TranscriptState) => Partial<TranscriptState>) {
  const current = transcript(body);
  if (current.disposed) return;
  flushSync(() => current.store.setState(change(current.store.getState())));
}

// ---------- Turns ----------

/// A new turn of `body`, not yet in its transcript.
export function createTurn(body: ChatBody, view: Partial<Omit<TurnView, "turn">> = {}): Turn {
  const turn: Turn = { key: ++nextKey, body };
  views.set(turn, {
    turn, videos: [], copied: false, posted: false, readShared: false, at: null, system: null, prompt: null, mentions: [], fresh: false, steered: false, pictures: null, files: null, work: null,
    sent: null, sources: [], memories: [], approval: null, answered: null, secret: null, choice: null, error: null, stopped: null, actions: null, replies: null, ...view,
  });
  return turn;
}

export function viewOf(turn: Turn): TurnView {
  const view = views.get(turn);
  if (!view) throw new Error("A chat turn has no view");
  return view;
}

/// Changes what `turn` shows. A turn on screen draws again at once, alone,
/// unless `batchViews` holds its drawing; a change to nothing draws nothing.
export function setView(turn: Turn, change: Partial<Omit<TurnView, "turn">>) {
  const was = viewOf(turn), next = { ...was, ...change };
  const before = Object.values(was), after = Object.values(next);
  if (after.every((value, i) => Object.is(value, before[i]))) return;
  views.set(turn, next);
  const current = transcripts.get(turn.body);
  if (!current || current.disposed) return;

  if (batched) {
    batched.add(current);
    return;
  }

  const list = current.store.getState().turns, index = list.findIndex(view => view.turn === turn);
  if (index < 0) return;

  const turns = list.slice();
  turns[index] = next;
  flushSync(() => current.store.setState({ turns }));
}

/// Transcripts whose turns changed while `batchViews` runs.
let batched: Set<Transcript> | null = null;

/// Runs `change`, then draws each transcript it changed once.
export function batchViews<T>(change: () => T): T {
  if (batched) return change();
  const dirty = new Set<Transcript>();
  batched = dirty;
  let result: T;

  try {
    result = change();
  } finally {
    batched = null;
  }

  for (const current of dirty) {
    if (current.disposed) continue;
    const turns = current.store.getState().turns;
    const next = turns.map(view => viewOf(view.turn));
    if (next.some((view, i) => view !== turns[i])) flushSync(() => current.store.setState({ turns: next }));
  }

  return result;
}

/// The turns `body` shows, in order.
export const turnsOf = (body: ChatBody): readonly Turn[] => transcript(body).store.getState().turns.map(view => view.turn);
export const peekTranscriptStore = (body: ChatBody | null): StoreApi<TranscriptState> | null => body ? transcripts.get(body)?.store ?? null : null;
/// Whether `turn` is still in its chat.
export const shownTurn = (turn: Turn) => turnsOf(turn.body).includes(turn);

/// Puts `turns` in `body` in this order; turns left out go.
export function placeTurns(body: ChatBody, turns: readonly Turn[]) {
  const current = transcript(body), before = turnsOf(body);
  if (turns.length === before.length && turns.every((turn, index) => turn === before[index])) return;
  current.revision++;
  update(body, () => ({ turns: turns.map(viewOf) }));
}

export const appendTurn = (turn: Turn) => placeTurns(turn.body, [...turnsOf(turn.body), turn]);
export const prependTurns = (body: ChatBody, turns: readonly Turn[]) => placeTurns(body, [...turns, ...turnsOf(body)]);
/// `turn` and every turn after it, or none once it left its chat.
export function turnsFrom(turn: Turn): readonly Turn[] {
  const turns = turnsOf(turn.body), index = turns.indexOf(turn);
  return index < 0 ? [] : turns.slice(index);
}
export const dropTurns = (body: ChatBody, gone: readonly Turn[]) => placeTurns(body, turnsOf(body).filter(turn => !gone.includes(turn)));
/// Drops `turn` and every turn after it.
export const dropFrom = (turn: Turn) => dropTurns(turn.body, turnsFrom(turn));

/// Counts changes to which turns `body` shows, so a read of the server's
/// copy started before one knows it is stale.
export const transcriptRevision = (body: ChatBody) => transcript(body).revision;
export function invalidateTranscript(body: ChatBody) { transcript(body).revision++; }

export function setBackground(body: ChatBody, background: BackgroundQuestions | null) { update(body, () => ({ background })); }

/// The chat `body` shows.
export function setSession(body: ChatBody, session: string) { if (transcript(body).store.getState().session !== session) update(body, () => ({ session })); }

/// Whether what `turn` wrote and sent can repeat a chat that another person shared.
export const repeatsShared = (turn: Turn) => viewOf(turn).copied || viewOf(turn).readShared || transcript(turn.body).store.getState().shared;

/// Another person shared the chat `body` shows.
export function setShared(body: ChatBody) { if (!transcript(body).store.getState().shared) update(body, () => ({ shared: true })); }

/// The body is on screen again: parts that read while it was away read now.

/// The element a turn on screen draws into, for scrolling to it.
export const turnElement = (turn: Turn) => elements.get(turn) ?? null;
export function placeTurnElement(turn: Turn, element: HTMLDivElement | null) {
  if (element) elements.set(turn, element);
  else if (!shownTurn(turn)) elements.delete(turn);
}

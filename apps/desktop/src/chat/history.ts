import { sourceSite } from "../ui/format.ts";
import { turnState } from "./turn-state.ts";
import { batchViews, placeTurns, prependTurns, setSession, setShared, setView, shownTurn, transcriptRevision, turnElement, turnsOf, viewOf, type Turn } from "./transcript.ts";
import { savedCard } from "./shown-state.ts";
import { turnAt } from "./jump-state.ts";
import { askText, drawWork, failed, makeTurn, newTurn, suggestions, toolOutput } from "./turns.ts";
import { mergeSteps, savedSteps, type SavedStep } from "./turn-steps-state.ts";
import { answeredTurns, approvalCard, dropAnsweredCard } from "./approval-cards.ts";
import { body, drawLatest, forgetChat, newChat, renderChat, scrollDown } from "./chat.ts";
import { forgetDraft } from "./drafts-sync.ts";
import { sendQueued } from "./queue.ts";
import { markSeen } from "./chats.ts";
import { watchRun } from "./runs.ts";
import type { Asking } from "./approval-cards.ts";
import type { ToolOutput } from "./turns.ts";
import { answerHtml } from "./turnrows.ts";
import { changed, live, queued, S } from "../bar/core.ts";
import type { AskFile } from "./attach.ts";
import { setSessionStudioEdits, type StudioImageEditRecord } from "./image-edits-state.ts";
import { pictures as pictureCache, type ImageRef, type PicRef } from "./media.ts";
import type { Mention } from "./mentions-state.ts";
import { replyActs, stoppedRow, stoppedView } from "./rerun.ts";
import { QUIET_TOOLS, stepLabel } from "./tools.ts";
import { isReading, leaveReadMode } from "./read-mode.ts";
import { HISTORY_CHUNK, chatGone, savedTimes, windowStart } from "./history-state.ts";
import { keepWaitingQuestions } from "../bar/work.ts";
import { senders } from "../share/shares.ts";
import type { MemoryReference } from "./sources-view.tsx";
import { latest, STALE } from "../ui/active.ts";
import { invoke } from "../ui/tauri.ts";
import type { AgentRun, ChatBody, Step, StepOutput } from "../ui/turn.ts";

/// A tool call of a saved reply (`ToolStep`).
export interface ToolStep extends ToolOutput {
  /// The call's id, which names the script that made it; empty for an agent's call.
  call_id: string;
  name: string;
  /// What the step showed while it ran, or what it did, when the server kept it.
  label: string | null;
  success: boolean;
  /// A `get_route` call's id, to fetch its transit card.
  route: string | null;
  /// A `show` call's id, to fetch its card of emails and files.
  shown: string | null;
  /// A `spawn_agent` call's agent.
  agent: SpawnedAgent | null;
  /// What it returned, with secrets blanked and cut short.
  output: string;
  /// The message to load `output` by, when the server left it out.
  unloaded: number | null;
  /// What it was called with, as JSON; `null` when the server kept none.
  arguments: string | null;
}

/// An agent a turn spawned, as its `spawn_agent` step was kept (`SpawnedAgent`).
export interface SpawnedAgent {
  task: string;
  title: string | null;
  model: string | null;
  ms: number | null;
  state: "running" | "done" | "failed" | "stopped";
  summary: string;
  steps: ToolStep[];
  /// How many earlier calls `steps` leaves out.
  dropped: number;
}

function savedOutput(x: ToolStep): StepOutput {
  if (typeof x.unloaded === "number") return { kind: "unloaded", message: x.unloaded };
  return typeof x.output === "string" ? { kind: "text", text: x.output } : { kind: "none" };
}

/// The row of a saved call, or `null` for a call the chat leaves out.
export function savedCall(x: ToolStep): Step | null {
  if (QUIET_TOOLS.has(x.name)) return null;
  // Copies from before details carried neither.
  const details = { args: typeof x.arguments === "string" ? x.arguments : null, output: savedOutput(x), choice: x.choice ?? null };
  // Copies from before steps had their call's id carry none.
  const id = x.call_id ?? "";
  if (!x.agent) return { id, name: x.name, label: stepLabel(x.name, x.label), state: x.success ? "ok" : "bad", agent: null, ...details };
  return { id, name: x.name, label: stepLabel(x.name, x.label ?? x.agent.task), state: agentState(x.agent), agent: agentRun(x.agent), ...details };
}

/// What the chat shows of an agent the server kept.
export function agentRun(agent: SpawnedAgent): AgentRun {
  // Copies kept from before agents had these carry no key at all.
  const title = agent.title ?? agent.task.split("\n")[0];
  return { title, task: agent.task, model: agent.model ?? null, ms: agent.ms ?? null, began: null, summary: agent.summary || null, steps: agent.steps.flatMap(step => savedCall(step) ?? []), dropped: agent.dropped ?? 0 };
}

/// The state of an agent's step: one still running when kept did not finish.
export function agentState(agent: SpawnedAgent): Step["state"] {
  switch (agent.state) {
    case "done": return "ok";
    case "failed": return "bad";
    case "running":
    case "stopped": return "stop";
  }
}

/// Why a saved turn stopped before its reply did (`Stopped`).
export type StoppedWhy = "stopped" | "cut_off";

/// What the row under a stopped turn says, as it did live.
const stoppedSaid: Record<StoppedWhy, string | null> = { stopped: null, cut_off: "Cut off by a server restart" };

/// One message of a chat, as `open_session` lists it (`Turn`).
export type HistoryTurn =
  | { role: "user"; text: string; html: string; at: number; images: ImageRef[]; model: string; thinking: string; copied: boolean; mentions?: Mention[] }
  /// `cut_short`: it ended before its reply did, so its last call stays in view.
  /// `stopped`: the user stopped it or a restart cut it off.
  /// `copied`, here and above: it came with a chat that another person shared.
  /// `read_shared`: its turn read such a chat, or can have, so it can repeat it.
  | { role: "assistant"; at: number | null; steps: ReplyStep[]; replies: string[]; model: string; cut_short: boolean; stopped: StoppedWhy | null; copied: boolean; posted?: boolean; read_shared: boolean }
  | { role: "scheduled"; label: string }
  | ({ role: "approval" } & Asking);

/// A step of a saved turn, in the order it happened (`ReplyStep`).
export type ReplyStep = SavedStep<ToolStep>;

/// A web page a reply used (`WebSource`).
export interface WebSource {
  url: string;
  /// Empty when unknown.
  title: string;
}

/// Chats the server answered "not found" for, such as one made here for a message that never
/// reached it. They open as a new chat.
export const GONE = new Set<string>();

/// `show` puts a place in one turn on screen, and says whether the turn has it.
interface Jump { session: string; at: number; show: ((turn: Turn) => boolean) | null }

/// A moment to show when chat `session` next opens, in milliseconds, such as when a memory was
/// learned there.
let jump: Jump | null = null;

/// The next `openSession` of `session` shows the turn from `at` on, highlighted, instead of the end,
/// or what `show` finds in a turn.
export function jumpOnOpen(session: string, at: number, show: Jump["show"] = null) {
  jump = { session, at, show };
}

/// How long a turn opened at stays highlighted.
const JUMPED_MS = 2000;

/// Scrolls `b` to the turn from `at` on, drawing earlier turns until it is there, and lights it.
function showMoment(b: ChatBody, { at, show }: Jump) {
  if (isReading(b)) leaveReadMode();
  if (show) {
    b.stuck = false;
    do if (turnsOf(b).some(show)) return; while (drawEarlier(b));
  }

  const firstTime = () => turnsOf(b).map(turn => turnState(turn).messageAt).find(time => time !== null) ?? null;
  while ((firstTime() ?? -Infinity) > at && drawEarlier(b));

  const turns = turnsOf(b);
  const index = turnAt(turns.map(turn => turnState(turn).messageAt), at);
  const element = index === null ? null : turnElement(turns[index]);
  if (!element) return;
  // The reader is now back in the chat; new output must not pull them down.
  b.stuck = false;
  element.scrollIntoView({ block: "start" });
  element.classList.add("jumped");
  setTimeout(() => element.classList.remove("jumped"), JUMPED_MS);
}

/// The jump waiting for chat `id`, taken once.
function takeJump(id: string): Jump | null {
  if (jump?.session !== id) return null;
  const taken = jump;
  jump = null;
  return taken;
}

/// Opens chat `id`. False when the server does not have it, and a new chat opened instead.
export async function openSession(id: string): Promise<boolean> {
  const to = takeJump(id);
  S.session = id;
  S.botId = S.cache.find(c => c.id === id)?.bot_id ?? null;
  // A chat still answering keeps its body; anything else comes from the server.
  const running = live.get(id)?.run;
  if (!running) forgetChat(id);
  renderChat();
  markSeen(S.cache);

  if (running) {
    // renderChat put the kept body back where the reader left it.
    const b = body();
    if (b && to) showMoment(b, to);
    else if (b?.stuck !== false) scrollDown();
    invoke("open_session", { id }).catch(() => {});
    return true;
  }

  try {
    const turns = await invoke<HistoryTurn[]>("open_session", { id });
    // The user may have moved on, or started a run here, while it loaded.
    if (S.session !== id || S.view !== "chat" || live.has(id)) return true;
    drawHistory(id, turns);
    const b = body();
    if (b && to) showMoment(b, to);
    // The window's title line says when the chat started, known only now.
    changed();
    // A reply that finished while another chat was open left its queue waiting.
    const q = queued.get(id);
    if (q && !q.held) sendQueued(id);
    else watchRun(id);
    return true;
  } catch (e) {
    const here = S.session === id && S.view === "chat";

    if (chatGone(e)) {
      GONE.add(id);
      forgetDraft(id);
      // An empty new chat, not a turn that "did not finish".
      if (here) await newChat();
      return false;
    }

    if (here) failed(newTurn(""), String(e));
    return true;
  }
}

/// Redraws the open chat from the server's copy without rebuilding the bar,
/// so a draft stays and a user reading back is not sent to the bottom.
interface Refresh { id: string; dirty: boolean; pending: Promise<void> }
const refreshing = new WeakMap<ChatBody, Refresh>();

export function refreshSession(id: string): Promise<void> {
  const b = body();
  if (!b) return Promise.resolve();
  const previous = refreshing.get(b);
  if (previous?.id === id) { previous.dirty = true; return previous.pending; }

  const current: Refresh = { id, dirty: false, pending: Promise.resolve() };
  refreshing.set(b, current);
  const active = () => refreshing.get(b) === current && S.session === id && S.view === "chat" && !live.get(id)?.run && body() === b;
  current.pending = (async () => {
    do {
      current.dirty = false;
      const revision = transcriptRevision(b);
      const turns = await invoke<HistoryTurn[]>("open_session", { id }).catch(() => null);
      if (!active()) return;
      if (transcriptRevision(b) !== revision) current.dirty = true;
      // A later notification needs a fresh snapshot before this read can apply.
      if (current.dirty) continue;
      if (turns) {
        const stuck = b.stuck !== false, top = b.scrollTop;
        drawHistory(id, turns);
        if (!stuck) { b.scrollTop = top; b.stuck = false; drawLatest(); }
      }
    } while (current.dirty && active());
  })().finally(() => { if (refreshing.get(b) === current) refreshing.delete(b); });
  return current.pending;
}

/// The older messages of each chat body that are not drawn yet: a long chat
/// opens at its newest prompts, and draws earlier ones as the reader nears the top.
const undrawn = new WeakMap<ChatBody, HistoryTurn[]>();
const watching = new WeakSet<ChatBody>();
const snapshots = new WeakMap<ChatBody, { id: string; contents: string; revision: number }>();
/// How near the top, in pixels, the reader draws earlier turns.
const NEAR_TOP = 1500;

export function drawHistory(id: string, turns: HistoryTurn[]) {
  const waiting = turns.flatMap(t => t.role === "approval" ? [t.query_id] : []);
  dropAnsweredCard(id, new Set(waiting));
  // Approvals answered here stay gone until the server stops listing them.
  const asking = new Set(answeredTurns.keep(id, waiting, q => q));
  turns = turns.filter(t => t.role !== "approval" || asking.has(t.query_id));
  const b = body()!, revision = transcriptRevision(b), contents = JSON.stringify(turns);
  const previous = snapshots.get(b);
  // A full snapshot can repeat without changing any turn. Side data still
  // refreshes independently, while the existing rendered turns stay intact.
  if (previous && previous.id === id && previous.contents === contents && previous.revision === revision) {
    loadSides(id, b);
    keepWaitingQuestions(id);
    return;
  }
  // From the oldest prompt already shown, else the newest few.
  const shown = turnsOf(b).map(turnState).find(state => state.messageAt !== null)?.messageAt ?? null;
  const kept = turns.findIndex(t => t.role === "user" && t.at === shown);
  const start = kept >= 0 ? kept : windowStart(turns.map(t => t.role), HISTORY_CHUNK);
  undrawn.set(b, turns.slice(0, start));
  setSession(b, id);
  if (senders.getState()[id] || turns.some(t => "copied" in t && t.copied === true && !("posted" in t && t.posted === true))) setShared(b);

  if (!watching.has(b)) {
    watching.add(b);
    b.addEventListener("scroll", () => { if (b.scrollTop < NEAR_TOP && !isReading(b)) drawEarlier(b); }, { passive: true });
  }

  const { drawn, last } = buildTurns(id, b, turns.slice(start));
  // Only the latest reply's follow-ups still make sense.
  if (last) suggestions(last.turn, last.replies);
  const merged = mergeTurns(b, drawn);
  snapshots.set(b, { id, contents, revision: transcriptRevision(b) });
  // An approval card drawn here belongs to the turn the chat keeps.
  const e = live.get(id);

  if (e) {
    if (e.approval) e.approval.turn = merged.get(e.approval.turn) ?? e.approval.turn;
    e.body ??= b;
  }

  scrollDown();
  loadSides(id, b);
  keepWaitingQuestions(id);
}

/// Draws the next older prompts above the ones shown, keeping the reader's
/// place: nothing here anchors the scroll, so it is put back by hand.
export function drawEarlier(b: ChatBody) {
  const old = undrawn.get(b), id = S.session;
  if (!old?.length || !id || body() !== b) return false;
  const start = windowStart(old.map(t => t.role), HISTORY_CHUNK);
  undrawn.set(b, old.slice(0, start));
  const { drawn } = buildTurns(id, b, old.slice(start));
  const fromBottom = b.scrollHeight - b.scrollTop;
  prependTurns(b, drawn);
  b.scrollTop = b.scrollHeight - fromBottom;
  loadSides(id, b);
  return true;
}

/// The prompts of `b` not drawn yet, oldest first.
export const earlierPrompts = (b: ChatBody) => (undrawn.get(b) ?? []).flatMap(t => t.role === "user" ? [t.text] : []);

/// Draws earlier turns until the `n`th of `earlierPrompts` is drawn.
export function drawThrough(b: ChatBody, n: number) {
  while (earlierPrompts(b).length > n && drawEarlier(b));
}

const SESSION_UUID_RE = /^[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}$/i;

async function loadSessionImageEdits(id: string): Promise<void> {
  if (!SESSION_UUID_RE.test(id)) return;
  const edits = await invoke<StudioImageEditRecord[] | null>("session_image_edits", { id }).catch(() => null);
  if (Array.isArray(edits) && edits.length > 0) {
    setSessionStudioEdits(id, edits);
  }
}

function loadSides(id: string, b: ChatBody) {
  loadAskFiles(id, b);
  loadAgents(id, b);
  loadSources(id, b);
  void loadReplyMemories(id, b);
  void loadSessionImageEdits(id);
}

/// The turns for the server's messages `turns`, built apart from the page,
/// and the reply whose follow-ups show.
function buildTurns(id: string, b: ChatBody, turns: HistoryTurn[]) {
  const drawn: Turn[] = [];
  const drawTurn = (question: string, images?: ImageRef[], mentions?: readonly Mention[]) => {
    const turn = makeTurn(b, question, images, undefined, mentions);
    drawn.push(turn);
    return turn;
  };
  let turn: Turn | null = null, last: { turn: Turn; replies: string[] } | null = null;

  for (const t of turns) {
    if (t.role === "user") {
      turn = drawTurn(t.text, t.images, t.mentions);
      turnState(turn).user = true;
      turnState(turn).messageAt = t.at;
      setView(turn, { at: t.at, copied: t.copied === true, ...t.text && t.html ? { prompt: t.html } : {} });
    } else if (t.role === "scheduled") {
      // The server started this turn: a small line, not a message the user sent.
      turn = drawTurn("");
      setView(turn, { system: t.label || "Routine" });
      turnState(turn).user = false;
    } else if (t.role === "assistant") {
      turn ??= drawTurn("");
      const copied = t.copied === true;
      setView(turn, { copied, posted: t.posted === true, readShared: viewOf(turn).readShared || t.read_shared === true });
      // Another person's text gets its copy controls as it is drawn (`drawnHtml`).
      const steps = t.steps.map((x): ReplyStep => x.kind === "text" && !copied ? { kind: "text", html: answerHtml(x.html) } : x);
      turnState(turn).steps.push(...savedSteps(steps, savedCall));
      for (const x of t.steps) if (x.kind === "tool") for (const call of [x, ...x.agent?.steps ?? []]) toolOutput(turn, call, savedCard(call), { id: call.call_id, args: call.arguments, output: call.output });
      last = t.replies.length ? { turn, replies: t.replies } : null;
      turnState(turn).done = true;
      turnState(turn).cutShort = t.cut_short === true;

      drawWork(turn);
      replyActs(turn, t.at);
      if (t.stopped) stoppedRow(turn, stoppedSaid[t.stopped]);
    } else if (t.role === "approval") {
      turn ??= drawTurn("");
      approvalCard(id, turn, t, true);
      last = null;
    }
  }

  return { drawn, last };
}

/// Puts `drawn`, the chat's turns as the server lists them, into body `b`
/// without drawing again what it shows: a turn already there stays and
/// takes the server's copy in place.
const mergeTurns = (b: ChatBody, drawn: Turn[]) => batchViews(() => mergeInto(b, drawn));

function mergeInto(b: ChatBody, drawn: Turn[]) {
  const shown = turnsOf(b);
  const kept = new Map<Turn, Turn>(), order: Turn[] = [], used = new Set<Turn>();
  const byTime = new Map<number, Turn[]>();
  for (const turn of shown) {
    const at = turnState(turn).messageAt;
    if (at !== null) { const group = byTime.get(at) ?? []; group.push(turn); byTime.set(at, group); }
  }

  const unkeyed = shown.filter(turn => turnState(turn).messageAt === null);
  for (const fresh of drawn) {
    const at = turnState(fresh).messageAt;
    const old = (at !== null ? byTime.get(at)?.find(turn => !used.has(turn)) : null)
      ?? (at !== null ? unkeyed : shown).find(turn => !used.has(turn) && sameTurn(turn, fresh));

    if (old) {
      used.add(old);
      mergeTurn(old, fresh);
      kept.set(fresh, old);
      order.push(old);
    } else order.push(fresh);
  }

  // Keep a live turn (or a finished user prompt not yet in history) until the
  // server includes it. A finished scheduled turn absent from history was
  // silent or removed, so it is dropped.
  for (const turn of shown) {
    if (!used.has(turn) && turnState(turn).messageAt === null && (!turnState(turn).done || turnState(turn).user === true)) {
      order.push(turn);
    }
  }

  placeTurns(b, order);

  return kept;
}

/// Whether `old`, on screen, is the turn the server lists as `fresh`. One
/// drawn live has no `at` yet, so its prompt says, or the line of a turn the
/// server started.
function sameTurn(old: Turn, fresh: Turn) {
  const before = turnState(old).messageAt, next = turnState(fresh).messageAt;
  if (before !== null && next !== null) return before === next;
  const said = (t: Turn) => askText(t) || (viewOf(t).system ?? "");
  return said(old) === said(fresh);
}

/// `next` when it says something other than `was`, else `was`, so an
/// unchanged part does not draw again.
const changedPart = <T>(was: T, next: T) => JSON.stringify(was) === JSON.stringify(next) ? was : next;

function mergedPictures(was: readonly PicRef[] | null, next: readonly PicRef[] | null): readonly PicRef[] | null {
  if (!was) return next;
  if (!next || next.length !== was.length || !next.every(pic => "id" in pic)) return was;

  for (let i = 0; i < next.length; i++) {
    const local = was[i], saved = next[i];
    if ("url" in local && "id" in saved && !pictureCache.has(saved.id)) {
      pictureCache.set(saved.id, local.url);
    }
  }

  return changedPart(was, next);
}

/// Takes the server's copy of a turn, `fresh`, into `old` on screen. The
/// prompt with its pictures and files stays as it is; the reply takes the
/// server's text; follow-ups and the approval card are only what the server
/// lists now; any other part takes the server's copy when it has one.
function mergeTurn(old: Turn, fresh: Turn) {
  const at = turnState(fresh).messageAt;
  if (at !== null) { turnState(old).messageAt = at; setView(old, { at }); }
  const was = viewOf(old), next = viewOf(fresh);
  // The server's copy may not have the reply yet: what shows stays.
  if (!turnState(fresh).done && !next.approval) return;

  if (turnState(fresh).user !== null) turnState(old).user = turnState(fresh).user;
  const retryable = Boolean(turnState(old).user);
  const stopped = next.stopped
    ? (was.stopped && was.stopped.message === next.stopped.message && Boolean(was.stopped.retry) === retryable
      ? was.stopped
      : stoppedView(old, next.stopped.message))
    : was.stopped;

  setView(old, {
    copied: next.copied,
    posted: next.posted,
    readShared: turnState(old).readShared || next.readShared,
    system: next.system === null ? was.system : changedPart(was.system, next.system),
    prompt: was.prompt ?? next.prompt,
    pictures: mergedPictures(was.pictures, next.pictures),
    files: was.files ?? next.files,

    sent: next.sent ? changedPart(was.sent, next.sent) : was.sent,
    approval: next.approval,
    answered: next.answered ?? was.answered,
    error: next.error ?? was.error,
    stopped,
    replies: next.replies && was.replies && JSON.stringify(next.replies.list) === JSON.stringify(was.replies.list) ? was.replies : next.replies,
  });

  if (!turnState(fresh).done) return;
  turnState(old).done = true;
  turnState(old).steps = mergeSteps(turnState(old).steps, turnState(fresh).steps);
  drawWork(old);
  replyActs(old, next.actions?.at ?? null);
}


/// Calls `draw` with each turn of session `id` that `list` names by its
/// `at`, once the server lists them. The chat may have been left or redrawn meanwhile.
async function eachTurn<T extends { message: number }>(id: string, b: ChatBody, list: Promise<T[]>, draw: (turn: Turn, item: T) => void) {
  const items = await list.catch(() => []);
  if (S.session !== id || body() !== b) return;

  const byTime = new Map<number, Turn>();
  for (const turn of turnsOf(b)) {
    const at = turnState(turn).messageAt;
    if (at !== null && !byTime.has(at)) byTime.set(at, turn);
  }
  for (const item of items) {
    const turn = byTime.get(item.message);
    if (turn) draw(turn, item);
  }
}

/// Puts the files sent in session `id` under their prompts.
export function loadAskFiles(id: string, b: ChatBody) {
  return eachTurn(id, b, invoke<{ message: number; files: AskFile[] }[]>("session_files", { id }), (turn, { files }) => {
    if (!viewOf(turn).files && files.length) setView(turn, { files });
  });
}

/// Names the agent that answered each turn of session `id`. General and
/// turns without agents show nothing.
function loadAgents(id: string, b: ChatBody) {
  return eachTurn(id, b, invoke<TurnAgent[]>("session_agents", { id }), (turn, { agent }) => {
    if (!agent) return;
    turnState(turn).agent = agent;
    replyActs(turn);
  });
}

/// Puts the web pages each turn of session `id` used under its reply. A
/// server from before source chips lists none.
export function loadSources(id: string, b: ChatBody) {
  return eachTurn(id, b, invoke<{ message: number; sources: WebSource[] }[]>("session_sources", { id }), (turn, { sources }) => sourceRow(turn, sources));
}

/// The web pages a reply used, as chips under it: the site's initial and name.
export function sourceRow(turn: Turn, sources: WebSource[] | null | undefined) {
  const list = (sources ?? []).map(source => ({ ...source, site: sourceSite(source.url) })).filter(source => source.site);
  setView(turn, { sources: list.length ? changedPart(viewOf(turn).sources, list) : [] });
}

/// Live prompts have local times until the chat syncs. Match them in order,
/// since the same question can appear more than once.
export async function promptTimes(id: string, b: ChatBody) {
  const saved = await invoke<{ at: number; text: string }[]>("saved_prompts", { id });
  const prompts = turnsOf(b).filter(turn => turnState(turn).user);
  const times = savedTimes(saved, prompts.map(turn => ({ at: turnState(turn).messageAt, text: askText(turn) })));

  return new Map(prompts.map((turn, index) => [turn, times[index]]));
}

type TurnMemories = { message: number; memories: MemoryReference[] };
const memoryRead = latest();

/// The last row can belong to an older reply when the new one had no memories.
async function replyMemories(id: string, b: ChatBody) {
  const rows = await invoke<TurnMemories[]>("session_memories", { id });
  const byTime = new Map(rows?.map(row => [row.message, row.memories]));
  const needsTimes = byTime.size > 0 && turnsOf(b).some(turn => {
    const state = turnState(turn);
    return state.user && state.done && !state.cutShort && state.messageAt === null;
  });
  const times = needsTimes ? await promptTimes(id, b) : null;

  return { byTime, times };
}

export async function loadReplyMemories(id: string, b: ChatBody) {
  if (S.session !== id || body() !== b) return;

  const result = await memoryRead.run(replyMemories(id, b)).catch(() => null);
  if (!result || result === STALE || S.session !== id || body() !== b) return;

  batchViews(() => {
    for (const turn of turnsOf(b)) {
      const state = turnState(turn), view = viewOf(turn);
      const at = state.messageAt ?? result.times?.get(turn) ?? null;
      const complete = state.done && !state.cutShort && !view.stopped && !view.approval && !view.copied && !view.posted;
      const memories = complete && at !== null ? result.byTime.get(at) ?? [] : [];

      if (memories.length || view.memories.length) setView(turn, { memories: changedPart(view.memories, memories) });
    }
  });
}

/// The agent that answered one turn (`session_agents`).
type TurnAgent = { message: number; agent: string | null };

/// Names the agent that answered a turn that just finished live: it is the
/// newest one the server lists.
export async function loadTurnAgent(id: string | null, turn: Turn) {
  const agents = await invoke<TurnAgent[]>("session_agents", { id }).catch(() => []);
  const agent = agents.at(-1)?.agent;
  if (!agent || !shownTurn(turn) || turn !== turnsOf(turn.body).findLast(t => turnState(t).user)) return;
  turnState(turn).agent = agent;
  replyActs(turn);
}

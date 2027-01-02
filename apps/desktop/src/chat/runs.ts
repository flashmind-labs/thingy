// A chat's runs: sending a prompt, following what it streams, finishing,
// watching another device's run and stopping.
import { turnState } from "./turn-state.ts";
import { invalidateTranscript, repeatsShared, setSession, setView, shownTurn, turnsOf, viewOf, type Turn } from "./transcript.ts";
import { isHeldFile } from "../share/held-files.ts";
import { attachError, attached, drawAttached } from "./attach.ts";
import { drawChats, loadChats, touch } from "./chats.ts";
import { changed, entry, here, live, newId, queued, S, stopping } from "../bar/core.ts";
import { refreshHints } from "../bar/hints.ts";
import { agentRun, agentState, loadReplyMemories, loadTurnAgent, refreshSession, sourceRow } from "./history.ts";
import type { SpawnedAgent, WebSource } from "./history.ts";
import { heard } from "../bar/live.ts";
import { replyActs, stoppedRow } from "./rerun.ts";
import { QUIET_TOOLS, SPAWN_AGENT, stepLabel } from "./tools.ts";
import { answerHtml, replyPreview } from "./turnrows.ts";
import { paneShown } from "../ui/active.ts";
import { Channel, emit, invoke, IS_TAURI } from "../ui/tauri.ts";
import { body, drawQueue, forgetChat, keepDown, retireFinished, scrollDown } from "./chat.ts";
import { addThought, drawWork, endThought, failed, newTurn, removeChatSuggestions, setChatText, suggestions, toolOutput, turnIn, type ToolOutput } from "./turns.ts";
import { endAgent, nameAgent, endTool, findCall, giveArguments, heldUp, noHoldups, startAgentCall, startTool, stopTools, wasCutShort, type HoldupEvent } from "./turn-steps-state.ts";
import type { Step } from "../ui/turn.ts";
import { approvalCard, deniedByMessage, dropAgentCard, type Asking } from "./approval-cards.ts";
import { dropSecretCard, secretCard } from "./secret-cards.ts";
import { BROWSER_SIGN_IN, usesBrowser } from "./browser-state.ts";
import { MOBILE } from "../ui/platform.ts";
import { chatAsk } from "./chat-shell.tsx";
import { leaveReadMode } from "./read-mode.ts";
import { showBrowser, showPage } from "./panel.ts";
import { answerWithText, choiceCard, dropChoiceCard } from "./choice-cards.ts";
import type { ChoiceAsk } from "./choice-cards-state.ts";
import type { SecretAsk } from "./secret-cards-state.ts";
import { liveCard } from "./shown-state.ts";
import { refreshBots } from "../lists/bots.ts";
import { changesBots } from "../lists/bots-state.ts";
import { refreshDashboards } from "../lists/dashboards.ts";
import { changesDashboards } from "../lists/dashboards-state.ts";
import { canSteer, enqueue, releaseSending, sendQueued, setAsk, steer, steerQueued } from "./queue.ts";
import { mentionsIn } from "./mentions.tsx";
import { attachmentsWait, carries, deniesCard, route, type QueuedPrompt } from "./queue-state.ts";
import { useReconnecting } from "../ui/server-connection.tsx";
import { cancelDictation } from "./dictation.ts";
import { chatModels, modelToSend } from "./model.ts";
import { availableImageModels, availableVideoModels, prepareMediaPrompt } from "./model-state.ts";
import { beganWithPicks } from "./picks-sync.ts";
import { thinkingToSend } from "./thinking.ts";
import { VIDEO_TOOL } from "./video-state.ts";

/// What a run streams into the bar (`BarEvent`).
export type BarEvent =
  | { kind: "started"; run_id: string; session_id: string }
  /// The text of `segment` so far, as sanitized HTML. A new segment is a
  /// new piece of text, after the steps before it.
  | { kind: "text"; segment: number; html: string }
  | { kind: "reasoning"; delta: string }
  /// `parent` is the `spawn_agent` call whose agent made the call, `null`
  /// for a call of the turn itself.
  | { kind: "tool_started"; call_id: string; name: string; description: string; parent: string | null }
  /// What call `call_id` was called with, as JSON.
  | { kind: "tool_arguments"; call_id: string; arguments: string }
  /// The model and whole task of the agent of `spawn_agent` call `call_id`.
  | { kind: "agent_started"; call_id: string; model: string; task: string }
  | ({ kind: "tool_result"; call_id: string; name: string; success: boolean; parent: string | null; agent: SpawnedAgent | null; output: string } & ToolOutput)
  | { kind: "sources"; sources: WebSource[] }
  | { kind: "replies"; replies: string[] }
  | ({ kind: "approval" } & Asking)
  /// A command of the run asks for a secret, typed into it from a card.
  | ({ kind: "secret" } & SecretAsk)
  /// The run asks a question with answers to click, and waits.
  | ({ kind: "choice" } & ChoiceAsk)
  | { kind: "transcript"; text: string }
  | { kind: "error"; message: string }
  | { kind: "finished"; status: string }
  /// The server summarizes the chat's older messages before it goes on.
  | { kind: "compacting" }
  | { kind: "compacted" }
  /// The turn's reply can repeat a chat that another person shared, what it wrote already too.
  | { kind: "read_shared" }
  /// The server is out of reach while the app keeps trying it, or back.
  | { kind: "connection"; reach: "lost" | "back" };

/// How `ev` moves a turn's holdups on, `null` when it does not.
function holdupEvent(ev: BarEvent): HoldupEvent | null {
  switch (ev.kind) {
    case "compacting":
    case "compacted":
    case "connection":
      return ev;
    case "started":
      return { kind: "connection", reach: "back" };
    case "text":
    case "reasoning":
    case "tool_started":
    case "tool_result":
      return { kind: "progress" };
    default:
      return null;
  }
}

/// Turns whose browser the panel already showed, so one the user closes stays closed.
const browsed = new WeakSet<Turn>();

/// Shows the browser on a turn's first step in it, and always to sign in. On a phone
/// it covers the chat, so it leaves a message being written alone.
function browserStep(turn: Turn, name: string) {
  const signIn = name === BROWSER_SIGN_IN;
  if (!signIn && (browsed.has(turn) || (MOBILE && chatAsk.current?.value))) return;
  browsed.add(turn);
  showBrowser(signIn);
}

export function finish(id: string | null, turn: Turn) {
  // A chat with no id yet is in no list.
  if (id) touch(id);
  turnState(turn).done = true;
  turnState(turn).ended = Date.now();
  turnState(turn).holdups = noHoldups();
  endThought(turn);
  stopTools(turnState(turn).steps);

  // A call shown before a prompt sent into the run that never ended does not finish either.
  for (const earlier of runTurns.get(turn) ?? []) {
    if (earlier === turn) continue;
    stopTools(turnState(earlier).steps);
    drawWork(earlier);
  }

  turnState(turn).cutShort = wasCutShort(turnState(turn));
  drawWork(turn);
  replyActs(turn, turnState(turn).ended);
  if (turnState(turn).user) loadTurnAgent(id, turn);
  if (id) void loadArguments(id, turn);
  const e = live.get(id);
  const shouldRefresh = !!e?.refreshAfter;
  // A card an agent of the turn showed goes with the turn.
  if (e) dropAgentCard(id, e);

  if (e?.run?.turn === turn) {
    e.run = null;
    e.refreshAfter = false;
    if (!e.approval) forgetChat(id);
  }
  retireFinished(turn.body);

  // The window's sidebar stops its spinner.
  changed();
  if (id === S.session) refreshHints();
  else if (S.view === "chats") S.chats.mode === "list" ? loadChats(S.chats.query) : drawChats();
  if (shouldRefresh && id && id === S.session && S.view === "chat" && !live.get(id)?.approval && !turnState(turn).stopped) {
    void refreshSession(id).then(() => watchRun(id));
  } else if (id && turnState(turn).status === "completed" && turnState(turn).user) {
    void loadReplyMemories(id, turn.body);
  }
  const q = queued.get(id);

  if (q) {
    const data = turnState(turn);
    // Stopping by hand sends the queue at once, as one message; a reply that failed holds it.
    q.held ||= !data.stopped && !!(data.failed || (data.status && !["completed", "waiting"].includes(data.status)));

    // An approval still waiting keeps the queue until it is answered.
    if (!q.held && !live.get(id)?.approval && id === S.session && S.view === "chat") setTimeout(() => sendQueued(id));
    else if (id === S.session) { drawQueue(); refreshHints(); }
  }
}

/// Whether `turn` is on screen, so its chat follows it down.
const followed = (turn: Turn) => turn.body.isConnected && turn.body === body() && shownTurn(turn);

/// What moves a following run on to a new turn for a prompt the user sent
/// into it, by the turn the run draws into now.
const steerers = new WeakMap<Turn, (prompt: QueuedPrompt) => void>();
/// The turn a run moved on to from each turn it drew into before.
const movedTo = new WeakMap<Turn, Turn>();
/// Every turn a run drew into, oldest first, by each of them.
const runTurns = new WeakMap<Turn, Turn[]>();

/// The turn run `runId` of chat `id` draws into now, ended where it stands,
/// and a new turn for `prompt`, sent into it, that the rest of the run draws
/// into. False when the run is no longer followed here.
export function steered(id: string | null, runId: string, prompt: QueuedPrompt) {
  const run = live.get(id)?.run, move = run?.id === runId ? steerers.get(run.turn) : null;
  if (!move) return false;
  move(prompt);
  return true;
}

/// The turn a run started in `turn` draws into now.
export function latest(turn: Turn): Turn {
  let current = turn;
  for (let next = movedTo.get(current); next; next = movedTo.get(current)) current = next;
  return current;
}

/// A channel that draws one run's events into `turn`, which stays in its
/// chat's body while the bar shows another chat. A prompt sent into the run
/// moves it on to a new turn after it.
export function follow(id: string | null, first: Turn) {
  const channel = new Channel<BarEvent>();
  let turn = first;
  const turns = [first];
  runTurns.set(first, turns);
  // A call ends, or its agent calls, in the turn that shows it: the server
  // takes a prompt sent into the run once its calls end, but the answer can
  // come before their results.
  const holding = (call: string) => turns.findLast(at => findCall(turnState(at).steps, call) !== null) ?? turn;
  // The text so far, and where the run moved on: a piece of text that goes
  // on past that point draws only what came after.
  let written: { segment: number; html: string } | null = null, cut: { segment: number; html: string } | null = null;
  // Text and thoughts arrive many times a frame: the newest text and the
  // work are drawn once per frame, and before any other event.
  let text: { segment: number; html: string } | null = null, work = false, frame = 0;
  const flush = () => {
    cancelAnimationFrame(frame);
    frame = 0;
    if (text) { setChatText(turn, text.segment, answerHtml(text.html)); text = null; work = true; }
    if (work) { work = false; drawWork(turn); }
    if (followed(turn)) keepDown();
  };
  const holdReply = (at: Turn) => {
    turnState(at).readShared = true;
    setView(at, { readShared: true });
  };
  const later = () => { frame ||= requestAnimationFrame(flush); };
  const moveOn = (prompt: QueuedPrompt) => {
    flush();
    const was = turn, next = turnIn(was.body, prompt.text, prompt.pics.map(url => ({ url })), [...prompt.files], mentionsIn(prompt.text));
    turnState(was).done = true;
    turnState(was).ended = Date.now();
    endThought(was);
    // Cut short by the message sent into it.
    turnState(was).cutShort = true;
    drawWork(was);
    replyActs(was, turnState(was).ended);

    turnState(next).user = true;
    turnState(next).begun = Date.now();
    setView(next, { steered: true });
    if (viewOf(was).readShared) holdReply(next);
    drawWork(next);
    cut = written;
    turn = next;
    turns.push(next);
    runTurns.set(next, turns);
    movedTo.set(was, next);
    steerers.delete(was);
    steerers.set(next, moveOn);
    const run = live.get(id)?.run;
    if (run?.turn === was) run.turn = next;
    invalidateTranscript(next.body);
    if (followed(next)) keepDown();
  };
  steerers.set(turn, moveOn);
  channel.onmessage = ev => {
    // Before anything draws, text that waits for the next frame too.
    if (ev.kind === "read_shared") return turns.forEach(holdReply);
    // A stopped turn only needs its run's id, to stop it.
    if (turnState(turn).stopped) return ev.kind === "started" && turnState(turn).started?.(ev.run_id);
    // Whatever the server says, it has the prompt; `connection` comes from the app itself.
    if (ev.kind !== "connection") turnState(turn).unsent = false;
    // Batched text goes first when anything else comes, so steps keep
    // their order; thoughts batch with each other.
    if (frame && (ev.kind === "text" ? text !== null && text.segment !== ev.segment : ev.kind !== "reasoning" || text !== null)) flush();
    const holdup = holdupEvent(ev), before = turnState(turn).holdups;
    const after = holdup ? heldUp(before, holdup, Date.now()) : before;
    const holdupsMoved = after.compacting !== before.compacting || after.unreachable !== before.unreachable;
    turnState(turn).holdups = after;

    switch (ev.kind) {
      case "started":
        entry(id).run = { id: ev.run_id, turn };
        steerQueued(id, ev.run_id);
        if (id === S.session) refreshHints();
        break;
      case "text": {
        written = { segment: ev.segment, html: ev.html };
        const before = cut?.segment === ev.segment && ev.html.startsWith(cut.html) ? cut.html.length : 0;
        text = { segment: ev.segment, html: ev.html.slice(before) };
        later();
        return;
      }
      case "reasoning":
        addThought(turn, ev.delta);
        work = true;
        later();
        return;
      case "tool_started": {
        if (QUIET_TOOLS.has(ev.name)) break;
        if (usesBrowser(ev.name) && id !== null && id === S.session) browserStep(turn, ev.name);
        const agent = ev.name === SPAWN_AGENT && ev.parent === null ? { title: ev.description, task: ev.description, model: null, ms: null, began: Date.now(), summary: null, steps: [], dropped: 0 } : null;
        const step: Step = { id: ev.call_id, name: ev.name, label: stepLabel(ev.name, ev.description), state: "run", agent, args: null, output: { kind: "none" }, choice: null };
        // An allowed call starts again, so its clock leaves out the wait.
        if (ev.name === VIDEO_TOOL) turnState(turn).videos.set(ev.call_id, { asked: turnState(turn).videos.get(ev.call_id)?.asked ?? null, since: Date.now(), tookMs: null });
        if (ev.parent === null) startTool(turnState(turn).steps, step, Date.now());
        else {
          const at = holding(ev.parent);
          startAgentCall(turnState(at).steps, ev.parent, step, Date.now());
          if (at !== turn) drawWork(at);
        }
        drawWork(turn);
        break;
      }
      case "tool_arguments": {
        const at = holding(ev.call_id);
        if (giveArguments(turnState(at).steps, new Map([[ev.call_id, ev.arguments]]))) drawWork(at);
        break;
      }
      case "agent_started": {
        const at = holding(ev.call_id);
        nameAgent(turnState(at).steps, ev.call_id, ev.model, ev.task);
        drawWork(at);
        break;
      }
      case "tool_result": {
        const at = holding(ev.call_id);
        const seen = turnState(at).videos.get(ev.call_id);
        if (seen?.since != null) seen.tookMs = Date.now() - seen.since;
        endTool(turnState(at).steps, ev.call_id, ev.success, ev.output, ev.choice);
        if (ev.agent) endAgent(turnState(at).steps, ev.call_id, agentRun(ev.agent), agentState(ev.agent));
        drawWork(at);
        if ((ev.name === "ask_user" || ev.name === BROWSER_SIGN_IN) && ev.parent === null) dropChoiceCard(at);
        if (id && ev.parent === null && (ev.name === "ask_user" || ev.name === "ask_secret" || ev.name === BROWSER_SIGN_IN)) {
          void emit("chat-waiting-cleared", { id }).catch(e => console.warn("clearing waiting chat:", e));
        }
        if (changesDashboards(ev.name, ev.success)) void refreshDashboards();
        if (changesBots(ev.name, ev.success)) void refreshBots();
        // A page that can hold another person's text waits for a press.
        if (ev.success && ev.file?.opens && !MOBILE && id !== null && id === S.session && !repeatsShared(at) && !isHeldFile(ev.file.id)) showPage(ev.file);
        toolOutput(at, ev, liveCard(ev.name, ev.call_id, ev.success), { id: ev.call_id, args: findCall(turnState(at).steps, ev.call_id)?.args ?? null, output: ev.output });
        break;
      }
      case "sources": sourceRow(turn, ev.sources); break;
      case "replies": suggestions(turn, ev.replies); break;
      case "transcript": heard(turn, ev.text); break;
      case "approval":
        approvalCard(id, turn, ev);
        notifyWaiting(id, "approval");
        break;
      case "secret":
        secretCard(turn, ev);
        notifyWaiting(id, "secret");
        break;
      case "choice":
        choiceCard(turn, ev);
        notifyWaiting(id, "input");
        break;
      case "error": failed(turn, ev.message); break;
      case "finished":
        turnState(turn).status = ev.status;
        if (id && ev.status === "completed" && !chatFocused(id)) {
          const title = chatTitle(id);
          void emit("chat-completed", { id, title }).catch(e => console.warn("notifying chat completion:", e));
          tellReplyReady(id, title, first, turn);
        } else if (id && ev.status !== "waiting") {
          void emit("chat-waiting-cleared", { id }).catch(e => console.warn("clearing waiting chat:", e));
        }
        if (ev.status === "cancelled") stoppedRow(turn);
        if (ev.status === "interrupted") stoppedRow(turn, "Cut off by a server restart");
        dropSecretCard(turn);
        dropChoiceCard(turn);
        finish(id, turn);
        break;
      case "compacting":
      case "compacted":
      case "connection":
        break;
    }

    if (holdupsMoved && !turnState(turn).done) drawWork(turn);

    if (followed(turn)) keepDown();
  };
  return channel;
}

const chatTitle = (id: string) => S.cache.find(row => row.id === id)?.title || "Chat";
const chatFocused = (id: string) => S.view === "chat" && S.session === id && paneShown() && document.hasFocus();

/// Shows the system notification for the run that began in `first` and ended in `last`, with
/// the start of its closing text. A routine's run has the server's notice instead, and the
/// phone gets its own.
function tellReplyReady(session: string, title: string, first: Turn, last: Turn) {
  const runId = live.get(session)?.run?.id ?? null;
  if (!IS_TAURI || MOBILE || runId === null || viewOf(first).system !== null) return;
  const closing = turnState(last).steps.findLast(step => step.kind === "text");
  const body = (closing && replyPreview(closing.html)) || "Reply ready";
  void invoke("reply_ready", { session, runId, title, body }).catch(e => console.warn("showing that a reply is ready:", e));
}

function notifyWaiting(id: string | null, reason: "approval" | "input" | "secret") {
  if (!id || chatFocused(id)) return;
  void emit("chat-waiting", { id, title: chatTitle(id), reason }).catch(e => console.warn("notifying waiting chat:", e));
}

/// What the finished `turn` of chat `id` called its tools with, which the
/// server lists once it saved the turn: its rows then say what each did.
async function loadArguments(id: string, turn: Turn) {
  const steps = turnState(turn).steps;
  if (!steps.some(step => step.kind === "tool")) return;
  const listed = await invoke<Record<string, string>>("session_tool_arguments", { id }).catch(() => null);
  if (listed && giveArguments(turnState(turn).steps, new Map(Object.entries(listed)))) drawWork(turn);
}

/// Makes `turn` chat `id`'s running reply, thinking until something comes.
export function startRun(id: string | null, turn: Turn, runId: string | null) {
  invalidateTranscript(turn.body);
  if (id) setSession(turn.body, id);
  turnState(turn).begun = Date.now();
  turnState(turn).done = false;
  drawWork(turn);
  const e = entry(id);
  e.body = body();
  e.run = { id: runId, turn };
  if (runId) steerQueued(id, runId);
  // The window's sidebar shows the chat answering.
  changed();
}

/// Waits out the command streaming `turn`'s run, then finishes the turn.
/// A failure shows unless the turn was stopped.
export async function runTurn(id: string | null, first: Turn, run: Promise<unknown>) {
  let failure: string | null = null;

  try {
    await run;
  } catch (err) {
    failure = String(err);
  }

  turnState(first).started?.(null);
  const turn = latest(first);
  if (failure !== null && !turnState(turn).stopped) failed(turn, failure);
  if (!turnState(turn).done) finish(id, turn);
}

/// Sends `message` with what is attached, as Return does: into the running
/// reply, in the queue, or as the chat's next message. What Talk heard is
/// `spoken`: what is typed stays in the prompt.
export async function send(message: string, spoken = false) {
  const clear = () => { if (!spoken) setAsk(""); };
  const prompt: QueuedPrompt = { text: message.trim(), pics: attached.pics.slice(), files: attached.files.slice() };
  if (!spoken) {
    const { mediaPick, providerAuth, serverKeys, mediaModels } = chatModels.getState();
    // A model picked with `@` counts over the composer's pick.
    if (mediaPick && !mentionsIn(prompt.text).some(mention => mention.kind === "model") && (prompt.text || carries(prompt))) {
      const prepared = prepareMediaPrompt({
        text: prompt.text,
        attachedPictures: prompt.pics.length,
        pick: mediaPick,
        imageModels: availableImageModels(providerAuth, serverKeys, mediaModels),
        videoModels: availableVideoModels(providerAuth, serverKeys, mediaModels),
      });
      if (!prepared.ok) {
        attachError(prepared.error);
        return;
      }
      prompt.text = prepared.prompt;
    }
  }
  const withAttachments = carries(prompt);
  if (!prompt.text && !withAttachments) return;
  // Sent as it is: words still coming would put it back in the prompt.
  cancelDictation();
  const busy = here();
  // "go on" while the reply waits for the user on the Mac lets it go on, rather than queueing.
  if (busy?.run && !withAttachments && await invoke<boolean>("desktop_go_on_said", { text: message }).catch(() => false)) return clear();
  // Words sent while the reply waits on a question answer it.
  if (busy?.run && !withAttachments && answerWithText(message)) return clear();
  const approval = !!busy?.approval;
  // Words that deny a card do not wait behind queued pictures.
  const behind = !approval && attachmentsWait(queued.get(S.session), canSteer());
  const typed = { running: !!busy?.run, runId: !!busy?.run?.id, approval, attached: withAttachments || behind, steerable: canSteer() };

  const to = route(typed);
  // Sent instead of answering the card, it denies it; the server denies its calls as it takes it.
  if (deniesCard(typed, to)) deniedByMessage(S.session);

  attached.pics = [];
  attached.files = [];
  if (to === "steer") return steer(prompt, spoken);
  if (to === "queue") return enqueue(prompt, spoken);

  clear();
  await sendPrompt(prompt);
}

/// Sends `prompt` as the open chat's next message, or a new chat's first.
export async function sendPrompt(prompt: QueuedPrompt) {
  const { text: message, pics, files } = prompt;
  // The chat has begun: the prompt asks for a follow-up.
  const began = S.session === null;
  const id = S.session ??= newId();
  const thinking = thinkingToSend(id, began);
  const model = modelToSend(id, began);
  if (began) beganWithPicks(id);
  drawAttached();
  removeChatSuggestions(body()!);
  leaveReadMode();

  const mentions = mentionsIn(message);
  const turn = newTurn(message, pics.map(url => ({ url })), [...files], mentions);
  turnState(turn).user = true;
  turnState(turn).unsent = true;
  if (useReconnecting.getState()) turnState(turn).holdups = heldUp(noHoldups(), { kind: "connection", reach: "lost" }, Date.now());
  startRun(id, turn, null);
  touch(id, message || "New chat");
  refreshHints();
  scrollDown();
  await stopping.get(id);
  const uploads = files.map(({ name, mime, data }) => ({ name, mime, data }));
  await runTurn(id, turn, invoke("send_prompt", { session: id, message, images: pics, files: uploads, mentions, thinking, model, botId: S.botId ?? null, onEvent: follow(id, turn) }));
}

// Chats whose run, started on another device, the bar is looking up or following.
export const watching = new Set<string>();

/// Active run info returned by the desktop `active_run` command.
export interface ActiveRunInfo {
  id: string;
  scheduled: string | null;
}

/// Follows the open chat's run when another device or a routine started it,
/// drawing it as it streams like one sent from here.
export async function watchRun(id: string | null, scheduledHint: string | null = null) {
  if (!id || live.has(id) || watching.has(id)) return;
  watching.add(id);

  try {
    const active = await invoke<ActiveRunInfo | null>("active_run", { session: id }).catch(() => null);
    if (!active || live.has(id) || S.session !== id || S.view !== "chat") return;
    const runId = active.id;
    const scheduled = active.scheduled ?? scheduledHint;
    // The prompt or a turn's line is already drawn from the server's copy, waiting for its reply.
    const last = turnsOf(body()!).at(-1);
    const reuse = last && !turnState(last).done && (turnState(last).user || viewOf(last).system !== null);
    const turn = reuse ? last : newTurn("");
    if (scheduled !== null && viewOf(turn).system === null) {
      setView(turn, { system: scheduled || "Routine" });
      turnState(turn).user = false;
    }
    startRun(id, turn, runId);
    refreshHints();
    scrollDown();
    await followAnswered(id, turn, runId);
  } finally {
    watching.delete(id);
  }
}

// Every running turn says when the server is lost, before its own stream notices.
useReconnecting.subscribe(lost => {
  for (const { run } of live.values()) {
    if (!run) continue;
    const data = turnState(run.turn);
    data.holdups = heldUp(data.holdups, { kind: "connection", reach: lost ? "lost" : "back" }, Date.now());
    drawWork(run.turn);
  }
});

/// Follows run `runId` into `turn`: one an answer given in the orb resumed,
/// or one another device started.
export function followAnswered(id: string | null, turn: Turn, runId: string) {
  return runTurn(id, turn, invoke("follow_run", { runId, onEvent: follow(id, turn) }));
}

/// Stops agent `agent` of the run drawing into `turn`; the turn goes on.
export function stopAgent(turn: Turn, agent: string) {
  for (const e of live.values()) {
    const runId = e.run?.turn === turn ? e.run.id : null;
    if (runId) void invoke("stop_agent", { runId, agent }).catch(() => {});
  }
}

/// Stops the run at once: the chat lets go of it and takes the next prompt
/// while the server is told to stop it.
export function stop() {
  const id = S.session, run = here()?.run;
  if (!run) return;
  const turn = run.turn;
  turnState(turn).stopped = true;
  // A run not started yet is stopped once it says its id.
  const runId = run.id ? Promise.resolve(run.id) : new Promise<string | null>(resolve => { turnState(turn).started = resolve; });
  const stopped: Promise<unknown> = runId
    .then(runId => runId && invoke("cancel_run", { runId }))
    .catch(() => {})
    .finally(() => { if (stopping.get(id) === stopped) stopping.delete(id); });
  stopping.set(id, stopped);
  releaseSending(id, run.id);
  stoppedRow(turn);
  finish(id, turn);
}

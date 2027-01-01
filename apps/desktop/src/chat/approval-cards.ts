// Approval cards in a chat's turns, and answering them.
import { turnState } from "./turn-state.ts";
import { setView, viewOf, type Turn } from "./transcript.ts";
import { entry, live, S, stopping } from "../bar/core.ts";
import { cardSettles, focusUnseen, shownWhole } from "./whole-fields.tsx";
import { AnsweredIds, forRoutine, onlyOnce, showsAll, type Asking, type Decision } from "./approvals.ts";
import type { LiveEntry, PendingApproval } from "../bar/core.ts";
import { refreshHints } from "../bar/hints.ts";
import { invoke } from "../ui/tauri.ts";
import { follow, runTurn } from "./runs.ts";
import { DENIED_BY_MESSAGE } from "./queue-state.ts";
import { VIDEO_ACTION } from "./video-state.ts";

/// Whether card `queryId`, which has to show `whole`, did not yet, so nothing may allow it.
export const unseen = (queryId: string, whole: boolean) => whole && !shownWhole.getState().has(queryId);
shownWhole.subscribe(refreshHints);

export { forRoutine, onlyOnce, showsAll, type ApprovalField, type Asking, type Decision } from "./approvals.ts";

/// Turn approvals answered in this window.
export const answeredTurns = new AnsweredIds();

/// Draws a waiting question into `turn`. `listed` says that it came with the
/// server's copy of the chat, rather than from a run followed here.
export function approvalCard(id: string | null, turn: Turn, { query_id, app, action, fields, arguments: args }: Asking, listed = false) {
  if (answeredTurns.has(query_id)) return;
  const grant = forRoutine(action), once = onlyOnce(action);
  setView(turn, { approval: { queryId: query_id, app, action, fields, arguments: args ?? "", once, answer: decision => void answer(decision) }, answered: null });
  const e = entry(id);
  e.approval = { queryId: query_id, turn, grant, once, whole: showsAll(action), listed };
  e.body ??= turn.body;
  if (id === S.session) refreshHints();
}

/// Takes away the card of call `queryId` in `turn`, saying how it was
/// answered: in the card's place, then on the call's row as the turn goes on.
export function approvalNotice(turn: Turn, queryId: string, message: string) {
  turnState(turn).approvals.set(queryId, message);
  const card = viewOf(turn).approval;
  const cost = card?.action === VIDEO_ACTION ? card.fields.find(field => field.label === "Cost")?.value : null;
  if (cost?.startsWith("About")) turnState(turn).videos.set(queryId, { since: null, tookMs: null, asked: cost });
  setView(turn, { approval: null, answered: { call: queryId, said: message } });
}

export function settle(id: string | null, e: LiveEntry, pending: PendingApproval, decision: Decision) {
  e.approval = null;
  answeredTurns.mark(pending.queryId, id);
  const said = pending.once
    ? { allow: pending.grant ? "Allowed for this routine" : "Allowed once", deny: "Denied" }[decision as "allow" | "deny"]
    : { allow: "Allowed once", session: "Allowed for the rest of this chat", always: "Allowed, and always allowed from now on", deny: "Denied" }[decision];
  const turn = pending.turn;
  approvalNotice(turn, pending.queryId, String(said));
  turnState(turn).done = false;
  turnState(turn).ended = null;
  e.run = { id: null, turn };
  if (id === S.session) refreshHints();
  return turn;
}

/// Takes chat `id`'s waiting card away as denied by the prompt the user sent
/// instead. No answer goes out: the server denies the card's calls, and any
/// other card waiting with them, as it takes the prompt.
export function deniedByMessage(id: string | null) {
  const e = live.get(id), pending = e?.approval;
  if (!e || !pending) return;
  e.approval = null;
  answeredTurns.mark(pending.queryId, id);
  approvalNotice(pending.turn, pending.queryId, DENIED_BY_MESSAGE);
  if (id === S.session) refreshHints();
}

/// Takes chat `id`'s card away when `waiting`, the questions the server now
/// lists there, no longer holds it: another device answered it, or its work
/// stopped. The turn is ready for the run the answer let go on.
export function dropAnsweredCard(id: string, waiting: ReadonlySet<string>) {
  const e = live.get(id), pending = e?.approval;
  if (!e || !pending?.listed || waiting.has(pending.queryId)) return;
  e.approval = null;
  answeredTurns.mark(pending.queryId, id);
  approvalNotice(pending.turn, pending.queryId, "Answered on another device");
  turnState(pending.turn).done = false;
  if (!e.run) live.delete(id);
  if (id === S.session) refreshHints();
}

/// Whether `queryId` is a call of an agent a running turn spawned: its answer
/// lets the agent go on in the turn, with no run to resume.
export const isAgentCall = (queryId: string) => queryId.includes("::");

/// Takes away the card of an agent's call that chat `id` shows, as its turn ended.
export function dropAgentCard(id: string | null, e: LiveEntry) {
  if (!e.approval || !isAgentCall(e.approval.queryId)) return;
  setView(e.approval.turn, { approval: null, answered: null });
  e.approval = null;
  if (id === S.session) refreshHints();
}

export async function answer(decision: Decision, by: "button" | "shortcut" = "button") {
  const id = S.session, e = live.get(id), pending = e?.approval;
  if (!e || !pending) return;
  if (decision !== "deny" && unseen(pending.queryId, pending.whole)) return focusUnseen(pending.queryId);
  if (decision !== "deny" && by === "shortcut" && pending.whole && cardSettles(pending.queryId)) return;
  if (pending.once && (decision === "always" || decision === "session")) decision = "allow";
  if (isAgentCall(pending.queryId)) return answerAgentCall(id, e, pending, decision);
  const turn = settle(id, e, pending, decision);
  await stopping.get(id);
  const answered = invoke("answer_approval", { session: id, queryId: pending.queryId, decision, onEvent: follow(id, turn) })
    // Not answered after all: the card may come back with the chat.
    .catch(err => { answeredTurns.forget(pending.queryId); throw err; });
  await runTurn(id, turn, answered);
}

/// Answers a call of an agent the running turn spawned; the turn the bar
/// follows goes on with it.
async function answerAgentCall(id: string | null, e: LiveEntry, pending: PendingApproval, decision: Decision) {
  e.approval = null;
  answeredTurns.mark(pending.queryId, id);
  const said = { allow: "Allowed once", session: "Allowed for the rest of this chat", always: "Allowed, and always allowed from now on", deny: "Denied" }[decision];
  approvalNotice(pending.turn, pending.queryId, said);
  if (id === S.session) refreshHints();

  try {
    await invoke("answer_agent_approval", { session: id, queryId: pending.queryId, decision });
  } catch (err) {
    answeredTurns.forget(pending.queryId);
    turnState(pending.turn).approvals.delete(pending.queryId);
    setView(pending.turn, { answered: { call: null, said: `The answer did not go through: ${String(err)}` } });
  }
}

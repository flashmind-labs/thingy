// Approval cards in a chat's turns, and answering them.
import { turnState } from "./turn-state.ts";
import { setView, type Turn } from "./transcript.ts";
import { entry, live, S, stopping } from "../bar/core.ts";
import { AnsweredIds } from "./approvals.ts";
import type { LiveEntry, PendingApproval } from "../bar/core.ts";
import { refreshHints } from "../bar/hints.ts";
import { invoke } from "../ui/tauri.ts";
import { follow, runTurn } from "./runs.ts";
import type { EmailRef } from "./reader-state.ts";
import { DENIED_BY_MESSAGE } from "./queue-state.ts";

/// One line of an approval card. `item` is which of the action's items it
/// describes, from 1, or `null` for the card as a whole; `email` the email
/// that item is, which the reader opens, or `null`.
export interface ApprovalField {
  label: string;
  value: string;
  item: number | null;
  email: EmailRef | null;
}

/// An action waiting for the user's OK (`Asking`).
export interface Asking {
  query_id: string;
  app: string;
  action: string;
  fields: ApprovalField[];
  /// Every argument the call sends, as JSON with secrets masked; empty when
  /// the server sent none.
  arguments: string;
}

/// The user's answer to an approval card.
export type Decision = "allow" | "session" | "always" | "deny";

/// A routine asking for a grant (`request_grant`). A grant always ends, so
/// its card has no Always, and the Always key allows it.
export const forRoutine = (action: string | null | undefined) => /for a routine$/.test(action ?? "");

/// A card the user can only allow once: a routine's grant, installing a
/// program, a skill or an MCP server, or removing an MCP server, which ask
/// every time. Always and the session key allow it.
export const onlyOnce = (action: string | null | undefined) => forRoutine(action) || ONCE.test(action ?? "");
const ONCE = /^install |^remove an MCP server$|^change an MCP proxy$/;

/// Turn approvals answered in this window.
export const answeredTurns = new AnsweredIds();

export function approvalCard(id: string | null, turn: Turn, { query_id, app, action, fields, arguments: args }: Asking) {
  if (answeredTurns.has(query_id)) return;
  const grant = forRoutine(action), once = onlyOnce(action);
  setView(turn, { approval: { app, action, fields, arguments: args ?? "", once, answer: decision => void answer(decision) }, answered: null });
  const e = entry(id);
  e.approval = { queryId: query_id, turn, grant, once };
  e.body ??= turn.body;
  if (id === S.session) refreshHints();
}

/// Takes chat `id`'s approval card away, saying how it was answered, and
/// readies its turn for the run the answer resumes.
export function approvalNotice(turn: Turn, message: string) {
  setView(turn, { approval: null, answered: message });
}

export function settle(id: string | null, e: LiveEntry, pending: PendingApproval, decision: Decision) {
  e.approval = null;
  answeredTurns.mark(pending.queryId, id);
  const said = pending.once
    ? { allow: pending.grant ? "Allowed for this routine" : "Allowed once", deny: "Denied" }[decision as "allow" | "deny"]
    : { allow: "Allowed once", session: "Allowed for the rest of this chat", always: "Allowed, and always allowed from now on", deny: "Denied" }[decision];
  const turn = pending.turn;
  approvalNotice(turn, String(said));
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
  approvalNotice(pending.turn, DENIED_BY_MESSAGE);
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

export async function answer(decision: Decision) {
  const id = S.session, e = live.get(id), pending = e?.approval;
  if (!e || !pending) return;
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
  approvalNotice(pending.turn, said);
  if (id === S.session) refreshHints();

  try {
    await invoke("answer_agent_approval", { session: id, queryId: pending.queryId, decision });
  } catch (err) {
    answeredTurns.forget(pending.queryId);
    approvalNotice(pending.turn, `The answer did not go through: ${String(err)}`);
  }
}

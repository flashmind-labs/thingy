// Prompts typed while the open chat's reply runs: each goes into the reply at
// once, which reads it after the tool calls running now. One typed while an
// approval waits, or before the run says its id, waits in the queue and goes
// into the run as soon as it starts; one the server does not take waits for
// the next run, and the queue goes out as one message once the reply ends.
import { chatAsk } from "./chat-shell.tsx";
import { here, live, queued, S } from "../bar/core.ts";
import { refreshHints } from "../bar/hints.ts";
import { drawQueue } from "./chat.ts";
import { grow } from "./ask-height.ts";
import { send, steered, stop } from "./runs.ts";
import { invoke, listen } from "../ui/tauri.ts";
import { drain, joinQueued, requeued, type ChatQueue, type SteerOutcome } from "./queue-state.ts";

/// Whether the server takes prompts sent into a reply; an older one does not,
/// and then prompts wait in the queue for the reply to end. Asked again once
/// the app links to a server again, which may be another one.
let steerable = true;
export const canSteer = () => steerable;
for (const name of ["link-state", "reconnected"]) void listen(name, () => { steerable = true; });

/// Empties the prompt, or sets it to `text`, and sizes it to match.
export function setAsk(text: string) {
  const ask = chatAsk.current;
  if (!ask) return;
  ask.value = text;
  grow(ask);
}

/// The queue of chat `id`, made when it has none.
function queueOf(id: string | null): ChatQueue {
  let q = queued.get(id);
  if (!q) queued.set(id, q = { list: [], sending: [], held: false });
  return q;
}

/// Forgets chat `id`'s queue once nothing waits in it.
function tidy(id: string | null) {
  const q = queued.get(id);
  if (q && !q.list.length && !q.sending.length) queued.delete(id);
}

/// Holds a prompt typed while the open chat's reply runs.
export function enqueue(text: string) {
  const id = S.session;
  if (!id) return;
  queueOf(id).list.push(text);
  setAsk("");
  drawQueue();
  refreshHints();
}

/// Sends `text` into the open chat's running reply. It shows as sending
/// until the reply takes it, then as the user's message before the rest of
/// the reply. One the reply does not take goes in the queue.
export async function steer(text: string) {
  const id = S.session, runId = here()?.run?.id;
  if (!id || !runId || !steerable) return enqueue(text);
  setAsk("");
  await steerInto(id, runId, text);
}

/// Sends what waits in chat `id`'s queue into its run `runId`, which just
/// started: the run an answered approval resumed, or one whose id was not
/// known yet. Each run start is one more try for prompts an earlier run did
/// not take; a held queue waits for the user.
export function steerQueued(id: string | null, runId: string) {
  const q = queued.get(id);
  if (!id || !q || drain(q, { running: true, runId: true, approval: false, steerable }) !== "steer") return;
  const text = joinQueued(q.list);
  q.list = [];
  void steerInto(id, runId, text);
}

async function steerInto(id: string, runId: string, text: string) {
  queueOf(id).sending.push(text);
  if (id === S.session) { drawQueue(); refreshHints(); }

  const answer: unknown = await invoke("steer_run", { runId, message: text }).catch(() => "failed");
  const outcome: SteerOutcome = answer === "taken" || answer === "ended" || answer === "unsupported" ? answer : "failed";
  const q = queueOf(id), at = q.sending.indexOf(text);
  if (at >= 0) q.sending.splice(at, 1);
  if (outcome === "unsupported") steerable = false;
  // A reply that took it shows it in the transcript, or the chat's history
  // does once the reply is no longer drawn here; one that did not leaves it
  // to go into the next run or out with the queue.
  if (requeued(outcome)) q.list.push(text);
  else steered(id, runId, text);
  tidy(id);
  if (id === S.session) { drawQueue(); refreshHints(); }
  // The reply ended while this waited: the queue goes now.
  if (!q.held) sendQueued(id);
}

/// Sends everything queued in chat `id` as one message, once no reply runs
/// or waits there.
export function sendQueued(id: string | null) {
  const q = queued.get(id);
  if (!q?.list.length || q.sending.length) return;
  if (id !== S.session || S.view !== "chat" || live.get(id)?.run || live.get(id)?.approval) return;
  const text = joinQueued(q.list);
  q.list = [];
  q.held = false;
  tidy(id);
  drawQueue();
  void send(text);
}

/// Sends the queued prompt at `index` now: into the running reply, else
/// with the rest of the queue as one message. A server that cannot take it
/// into the reply stops the reply first.
export function sendNow(index: number) {
  const id = S.session, q = queued.get(id);
  const [text] = q?.list.splice(index, 1) ?? [];
  if (!q || text == null) return;
  tidy(id);

  if (here()?.run?.id && steerable) {
    void steer(text);
    return;
  }

  q.list.unshift(text);
  q.held = false;
  stop();
  sendQueued(id);
}

/// Sends the whole queue now, as one message: into the running reply, or as a
/// prompt once nothing runs.
export function sendAllNow() {
  const id = S.session, q = queued.get(id);
  if (!q?.list.length) return;

  if (here()?.run?.id && steerable) {
    const text = joinQueued(q.list);
    q.list = [];
    tidy(id);
    void steer(text);
    return;
  }

  q.held = false;
  stop();
  sendQueued(id);
}

/// Takes the open chat's last queued prompt back into the empty field to
/// edit. False when nothing is queued.
export function popQueued() {
  const q = queued.get(S.session);
  const text = q?.list.pop();
  if (text == null) return false;
  tidy(S.session);
  setAsk(text);
  drawQueue();
  refreshHints();
  return true;
}

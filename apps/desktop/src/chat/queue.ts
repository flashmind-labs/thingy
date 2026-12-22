// Prompts typed while the open chat's reply runs: each goes into the reply at
// once, which reads it after the tool calls running now. One typed before the
// run says its id waits in the queue and goes into the run as soon as it
// starts; one the server does not take waits for the next run, and the queue
// goes out as one message once the reply ends. A prompt typed while an
// approval card waits is not queued: it denies the card and goes out. One
// queued before the card showed waits for its answer.
import { chatAsk } from "./chat-shell.tsx";
import { here, live, queued, S } from "../bar/core.ts";
import { refreshHints } from "../bar/hints.ts";
import { drawQueue } from "./chat.ts";
import { grow } from "./ask-height.ts";
import { send, steered, stop } from "./runs.ts";
import { invoke, listen } from "../ui/tauri.ts";
import { notice } from "./media.ts";
import { drain, joinQueued, settle, stillTakingBack, type ChatQueue, type DropOutcome, type SteerOutcome, type TakeBack } from "./queue-state.ts";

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

/// A prompt sent into run `runId` of chat `id` that the server has not
/// answered yet, as `sending` lists it, and what the user asked of it.
interface InFlight { id: string; runId: string; text: string; takeBack: TakeBack }
const inFlight: InFlight[] = [];

async function steerInto(id: string, runId: string, text: string) {
  const flight: InFlight = { id, runId, text, takeBack: "keep" };
  inFlight.push(flight);
  queueOf(id).sending.push(text);
  if (id === S.session) { drawQueue(); refreshHints(); }

  const answer: unknown = await invoke("steer_run", { runId, message: text }).catch(() => "failed");
  const outcome: SteerOutcome = answer === "taken" || answer === "ended" || answer === "unsupported" ? answer : "failed";
  inFlight.splice(inFlight.indexOf(flight), 1);
  const q = queueOf(id), at = q.sending.indexOf(text);
  if (at >= 0) q.sending.splice(at, 1);
  if (outcome === "unsupported") steerable = false;

  // A reply that took it shows it in the transcript, or the chat's history
  // does once the reply is no longer drawn here; one that did not leaves it
  // to go into the next run or out with the queue, unless the user took it
  // back.
  const settled = settle(outcome, flight.takeBack);
  if (settled === "shown") steered(id, runId, text);
  if (settled === "shown" && flight.takeBack !== "keep") notice("It already went into the reply");
  if (settled === "requeued") q.list.push(text);
  if (settled === "edited" && id === S.session) editText(text);
  // The chat is no longer open: it waits in its queue, held, for the user to edit.
  if (settled === "edited" && id !== S.session) { q.list.push(text); q.held = true; }
  tidy(id);
  if (id === S.session) { drawQueue(); refreshHints(); }
  // The reply ended while this waited: the queue goes now.
  if (!q.held) sendQueued(id);
}

/// Releases prompts sent into run `runId` that the reply has not taken yet,
/// when the user stops it. Unlike `takeBackSending`, they stay kept so once
/// the server answers `ended` they go out as the next message.
export function releaseSending(id: string | null, runId: string | null) {
  if (!id || !runId) return;
  for (const flight of inFlight) {
    if (flight.id !== id || flight.runId !== runId || flight.takeBack !== "keep") continue;
    void invoke("drop_steer", { runId: flight.runId, message: flight.text }).catch(() => {});
  }
}

/// Takes back the open chat's prompt at `index` of `sending`, which went into
/// the reply and waits for it; `edit` puts it back in the field. The server
/// drops it unless the reply took it already: its own answer then says what
/// became of it.
export async function takeBackSending(index: number, edit: boolean) {
  const id = S.session, text = queued.get(id)?.sending[index];
  const flight = inFlight.find(item => item.id === id && item.text === text && item.takeBack === "keep");
  if (!flight) return;
  flight.takeBack = edit ? "edit" : "remove";

  const answer: unknown = await invoke("drop_steer", { runId: flight.runId, message: flight.text }).catch(() => "failed");
  const outcome: DropOutcome = answer === "dropped" || answer === "missed" || answer === "unsupported" ? answer : "failed";
  if (stillTakingBack(outcome)) return;
  flight.takeBack = "keep";
  notice(outcome === "unsupported" ? "This server cannot take back a message sent into the reply" : "Could not take the message back", { bad: true });
}

/// Puts `text` in the field before what is typed there.
function editText(text: string) {
  setAsk([text, chatAsk.current?.value ?? ""].filter(value => value.trim()).join("\n\n"));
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
/// edit, or else the last one sent into the reply that it has not taken yet.
/// False when neither waits.
export function popQueued() {
  const q = queued.get(S.session);
  const text = q?.list.pop();

  if (text == null) {
    const flight = inFlight.findLast(item => item.id === S.session && item.takeBack === "keep");
    const at = flight ? q?.sending.lastIndexOf(flight.text) ?? -1 : -1;
    if (at < 0) return false;
    void takeBackSending(at, true);
    return true;
  }

  tidy(S.session);
  setAsk(text);
  drawQueue();
  refreshHints();
  return true;
}

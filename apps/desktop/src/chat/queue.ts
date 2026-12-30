// Prompts typed while the open chat's reply runs: each goes into the reply at
// once, which reads it after the tool calls running now. One typed before the
// run says its id waits in the queue and goes into the run as soon as it
// starts; one the server does not take waits for the next run, and the queue
// goes out as one message once the reply ends. A server that takes only words
// leaves one with pictures or files to wait for that, and the ones typed after
// it too. A prompt typed while an approval card waits is not queued: it denies the card and goes out. One
// queued before the card showed waits for its answer.
import { mentionsIn } from "./mentions.tsx";
import { chatAsk } from "./chat-shell.tsx";
import { noteDraft } from "./drafts-sync.ts";
import { here, live, queued, S } from "../bar/core.ts";
import { refreshHints } from "../bar/hints.ts";
import { drawQueue } from "./chat.ts";
import { grow } from "./ask-height.ts";
import { sendPrompt, steered, stop } from "./runs.ts";
import { MESSAGE_LIMITS, reattach } from "./attach.ts";
import { useReconnecting } from "../ui/server-connection.tsx";
import { invoke, listen } from "../ui/tauri.ts";
import { notice } from "./media.ts";
import { carries, drain, goesIn, settle, stillTakingBack, takeMessage, takeSteer, type ChatQueue, type DropOutcome, type QueuedPrompt, type Steerable, type SteerOutcome, type TakeBack } from "./queue-state.ts";

/// What the server takes into a running reply; prompts it does not take wait in
/// the queue for the reply to end. Asked again once the app links to a server
/// again, which may be another one.
let steerable: Steerable = "all";
export const canSteer = () => steerable;
for (const name of ["link-state", "reconnected"]) void listen(name, () => { steerable = "all"; });
// What was typed into running replies while the server was out of reach.
void listen("reconnected", () => {
  for (const [id, { run }] of live) if (run?.id) steerQueued(id, run.id);
});

/// Empties the prompt, or sets it to `text`, and sizes it to match.
export function setAsk(text: string) {
  const ask = chatAsk.current;
  if (!ask) return;
  ask.value = text;
  noteDraft(text, "immediate");
  ask.dispatchEvent(new Event("draft-replaced"));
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
export function enqueue(prompt: QueuedPrompt, spoken = false) {
  const id = S.session;
  if (!id) return;
  queueOf(id).list.push(prompt);
  if (!spoken) setAsk("");
  drawQueue();
  refreshHints();
}

/// Queues `prompt` in chat `id`, open or not, and sends it as soon as the
/// chat is open with no reply running.
export function queueIn(id: string, prompt: QueuedPrompt) {
  queueOf(id).list.push(prompt);
  if (id === S.session) { drawQueue(); refreshHints(); }
  sendQueued(id);
}

/// Sends `prompt` into the open chat's running reply. It shows as sending
/// until the reply takes it, then as the user's message before the rest of
/// the reply. One the reply does not take goes in the queue, as does one
/// typed while the server is out of reach.
export async function steer(prompt: QueuedPrompt, spoken = false) {
  const id = S.session, runId = here()?.run?.id;
  if (!id || !runId || useReconnecting.getState() || !goesIn(steerable, carries(prompt))) return enqueue(prompt, spoken);
  if (!spoken) setAsk("");
  await steerInto(id, runId, prompt);
}

/// Sends what waits in chat `id`'s queue into its run `runId`, which just
/// started: the run an answered approval resumed, or one whose id was not
/// known yet. Each run start is one more try for prompts an earlier run did
/// not take, one message at a time; a held queue waits for the user.
export function steerQueued(id: string | null, runId: string) {
  const q = queued.get(id);
  if (!id || !q || useReconnecting.getState() || drain(q, { running: true, runId: true, approval: false, steerable }) !== "steer") return;
  void steerInto(id, runId, takeSteer(q.list, steerable, MESSAGE_LIMITS));
}

/// A prompt sent into run `runId` of chat `id` that the server has not
/// answered yet, as `sending` lists it, and what the user asked of it.
interface InFlight { id: string; runId: string; prompt: QueuedPrompt; takeBack: TakeBack; steerId: string }
const inFlight: InFlight[] = [];

/// Asks the server to put the prompt in its reply, and answers once it is.
async function sendInto({ runId, prompt, steerId }: InFlight): Promise<SteerOutcome> {
  const message = prompt.text, mentions = mentionsIn(message);
  const files = prompt.files.map(({ name, mime, data }) => ({ name, mime, data }));
  const asked: Promise<unknown> = carries(prompt)
    ? invoke("steer_run_with", { runId, steerId, message, images: prompt.pics, files, mentions })
    : invoke("steer_run", { runId, message, mentions });
  const answer = await asked.catch(() => "failed");
  return answer === "taken" || answer === "ended" || answer === "unsupported" ? answer : "failed";
}

/// Asks the server to drop the prompt before its reply takes it.
async function dropFrom({ runId, prompt, steerId }: InFlight): Promise<DropOutcome> {
  const asked: Promise<unknown> = carries(prompt)
    ? invoke("drop_steer_with", { runId, steerId })
    : invoke("drop_steer", { runId, message: prompt.text });
  const answer = await asked.catch(() => "failed");
  return answer === "dropped" || answer === "missed" || answer === "unsupported" ? answer : "failed";
}

async function steerInto(id: string, runId: string, prompt: QueuedPrompt) {
  const flight: InFlight = { id, runId, prompt, takeBack: "keep", steerId: crypto.randomUUID() };
  inFlight.push(flight);
  queueOf(id).sending.push(prompt);
  if (id === S.session) { drawQueue(); refreshHints(); }

  const outcome = await sendInto(flight);
  inFlight.splice(inFlight.indexOf(flight), 1);
  const q = queueOf(id), at = q.sending.indexOf(prompt);
  if (at >= 0) q.sending.splice(at, 1);
  if (outcome === "unsupported") steerable = carries(prompt) && steerable !== "none" ? "text" : "none";

  // A reply that took it shows it in the transcript, or the chat's history
  // does once the reply is no longer drawn here; one that did not leaves it
  // to go into the next run or out with the queue, unless the user took it
  // back.
  const settled = settle(outcome, flight.takeBack);
  if (settled === "shown") steered(id, runId, prompt);
  if (settled === "shown" && flight.takeBack !== "keep") notice("It already went into the reply");
  if (settled === "requeued") q.list.push(prompt);

  if (settled === "edited") {
    if (id === S.session && reattach(prompt)) editText(prompt.text);
    // The chat is no longer open, or its field holds too much to add this: it
    // waits in its queue, held, for the user to edit.
    else { q.list.push(prompt); q.held = true; }
  }

  tidy(id);
  if (id === S.session) { drawQueue(); refreshHints(); }
  // What one message could not carry goes in after it.
  if (settled === "shown" && live.get(id)?.run?.id === runId) steerQueued(id, runId);
  // The reply ended while this waited: the queue goes now.
  if (!q.held) sendQueued(id);
}

/// Releases prompts sent into run `runId` that the reply has not taken yet,
/// when the user stops it. Unlike `takeBackSending`, they stay kept so once
/// the server answers `ended` they go out as the next message.
export function releaseSending(id: string | null, runId: string | null) {
  if (!id || !runId) return;
  for (const flight of inFlight) {
    if (flight.id === id && flight.runId === runId && flight.takeBack === "keep") void dropFrom(flight);
  }
}

/// Takes back the open chat's prompt at `index` of `sending`, which went into
/// the reply and waits for it; `edit` puts it back in the field. The server
/// drops it unless the reply took it already: its own answer then says what
/// became of it.
export async function takeBackSending(index: number, edit: boolean) {
  const id = S.session, prompt = queued.get(id)?.sending[index];
  const flight = inFlight.find(item => item.id === id && item.prompt === prompt && item.takeBack === "keep");
  if (!flight) return;
  flight.takeBack = edit ? "edit" : "remove";

  const outcome = await dropFrom(flight);
  if (stillTakingBack(outcome)) return;
  flight.takeBack = "keep";
  notice(outcome === "unsupported" ? "This server cannot take back a message sent into the reply" : "Could not take the message back", { bad: true });
}

/// Puts `text` in the field before what is typed there.
function editText(text: string) {
  setAsk([text, chatAsk.current?.value ?? ""].filter(value => value.trim()).join("\n\n"));
}

/// Sends everything queued in chat `id` as one message, as far as one carries
/// the attachments, once no reply runs or waits there. What is typed or
/// attached in the prompt meanwhile stays there.
export function sendQueued(id: string | null) {
  const q = queued.get(id);
  if (!q?.list.length || q.sending.length) return;
  if (id !== S.session || S.view !== "chat" || live.get(id)?.run || live.get(id)?.approval) return;
  const message = takeMessage(q.list, MESSAGE_LIMITS);
  q.held = false;
  tidy(id);
  drawQueue();
  void sendPrompt(message);
}

/// Sends the queued prompt at `index` now: into the running reply, else
/// with the rest of the queue as one message. A server that cannot take it
/// into the reply stops the reply first.
export function sendNow(index: number) {
  const id = S.session, q = queued.get(id);
  const [prompt] = q?.list.splice(index, 1) ?? [];
  if (!q || !prompt) return;

  if (here()?.run?.id && goesIn(steerable, carries(prompt))) {
    tidy(id);
    void steer(prompt);
    return;
  }

  q.list.unshift(prompt);
  q.held = false;
  stop();
  sendQueued(id);
}

/// Sends the whole queue now, as one message: into the running reply, or as a
/// prompt once nothing runs when the server cannot take all of it into one.
export function sendAllNow() {
  const id = S.session, q = queued.get(id), runId = here()?.run?.id;
  if (!q?.list.length) return;
  q.held = false;
  if (runId && goesIn(steerable, q.list.some(carries))) return steerQueued(id, runId);
  stop();
  sendQueued(id);
}

/// Takes the open chat's queued prompt at `index` back; `edit` puts its text,
/// pictures and files in the prompt, unless one message cannot carry them
/// with the ones attached there: then it stays queued. False when there is
/// none.
export function takeBackQueued(index: number, edit: boolean) {
  const q = queued.get(S.session), prompt = q?.list[index];
  if (!q || !prompt) return false;
  if (edit && !reattach(prompt)) return true;

  q.list.splice(index, 1);
  tidy(S.session);
  if (edit) editText(prompt.text);
  drawQueue();
  refreshHints();
  return true;
}

/// Takes the open chat's last queued prompt back into the empty field to
/// edit, or else the last one sent into the reply that it has not taken yet.
/// False when neither waits.
export function popQueued() {
  const q = queued.get(S.session);
  if (q?.list.length) return takeBackQueued(q.list.length - 1, true);

  const flight = inFlight.findLast(item => item.id === S.session && item.takeBack === "keep");
  const at = flight ? q?.sending.lastIndexOf(flight.prompt) ?? -1 : -1;
  if (at < 0) return false;
  void takeBackSending(at, true);
  return true;
}

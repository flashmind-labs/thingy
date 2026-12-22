// What happens to a prompt typed while a chat's reply runs, and how the
// prompts still waiting go out once it ends.

/// A file waiting to go with a prompt, its bytes in base64 (`FileUpload`, and
/// its size).
export interface Attachment {
  name: string;
  mime: string;
  size: number;
  data: string;
}

/// A prompt waiting for the reply to end, with the pictures and files it
/// carries. Its text may be empty when it carries some.
export interface QueuedPrompt {
  text: string;
  pics: readonly string[];
  files: readonly Attachment[];
}

export const textPrompt = (text: string): QueuedPrompt => ({ text, pics: [], files: [] });

/// Whether `prompt` has pictures or files.
export const carries = (prompt: QueuedPrompt) => prompt.pics.length + prompt.files.length > 0;

/// The words `prompt` is sent with: pictures or files alone ask what they are.
export function promptText({ text, pics, files }: QueuedPrompt) {
  return text || (pics.length + files.length > 1 ? "What are these?" : "What is this?");
}

/// What the server takes into a running reply: any prompt, only words from an
/// older one, or nothing from one older still.
export type Steerable = "all" | "text" | "none";

export const goesIn = (steerable: Steerable, attached: boolean) => steerable === "all" || steerable === "text" && !attached;

/// A chat's prompts typed during its reply. `sending` went into the reply
/// and wait for the server to take them; `list` waits for the reply to end.
/// `held` keeps `list` after a reply that failed, until the user sends it.
export interface ChatQueue {
  list: QueuedPrompt[];
  sending: QueuedPrompt[];
  held: boolean;
}

/// What the server said of a prompt sent into a running reply (`steer_run`),
/// or `failed` when the request itself failed.
export type SteerOutcome = "taken" | "ended" | "unsupported" | "failed";

/// Where a typed prompt goes: into the running reply, into the queue, or out
/// as a prompt of its own.
export type Route = "steer" | "queue" | "send";

/// Where a chat's reply stands.
export interface Reply {
  running: boolean;
  /// The running reply's id is known, so a prompt can go into it.
  runId: boolean;
  /// An approval card waits: the chat's, with no reply running, or that of
  /// an agent of the running reply.
  approval: boolean;
  steerable: Steerable;
}

export interface Busy extends Reply {
  /// Pictures or files go with the prompt, or with one queued before it that
  /// it must not overtake.
  attached: boolean;
}

/// A prompt typed while an approval card waits goes out at once too: with no
/// reply running it is the chat's next message, and in a running reply (an
/// agent's card) it goes into the reply. Either way it denies the card.
export function route(busy: Busy): Route {
  if (!busy.running) return "send";
  if (busy.runId && goesIn(busy.steerable, busy.attached)) return "steer";
  return "queue";
}

/// What a waiting approval card says once a prompt the user sent instead
/// denied it.
export const DENIED_BY_MESSAGE = "Denied: you sent a new message";

/// Whether a prompt that goes `to` denies the approval card waiting: one sent
/// now does, one left in the queue does not.
export const deniesCard = (busy: Busy, to: Route) => busy.approval && to !== "queue";

/// What happens to a chat's queued prompts as its reply changes: they go into
/// a reply that runs (again) with a known id, as far as it takes them, out as the next message once nothing runs or waits, or they wait.
/// A failed reply's held queue waits for the user.
export type Drain = "steer" | "send" | "wait";

export function drain(q: ChatQueue, reply: Reply): Drain {
  if (!q.list.length || q.held) return "wait";
  if (reply.running) return reply.runId && goesIn(reply.steerable, carries(q.list[0])) ? "steer" : "wait";
  if (reply.approval || q.sending.length) return "wait";
  return "send";
}

/// Whether prompts with pictures or files wait in `q` for the reply to end, as
/// the server does not take them into it, so one typed now waits behind them.
/// A held queue waits for the user.
export const attachmentsWait = (q: ChatQueue | undefined, steerable: Steerable) =>
  steerable !== "all" && !!q && !q.held && q.list.some(carries);

/// Takes what goes into the running reply next off `list`, as one message:
/// as many prompts as one carries, or those before the first with pictures or
/// files for a server that takes only words.
export function takeSteer(list: QueuedPrompt[], steerable: Steerable, limits: MessageLimits): QueuedPrompt {
  if (steerable === "all") return takeMessage(list, limits);
  const end = list.findIndex(carries);
  return joinQueued(list.splice(0, end < 0 ? list.length : end));
}

/// The most pictures and files one message carries, and the most bytes its
/// files hold together.
export interface MessageLimits { attachments: number; bytes: number }

export function fits({ pics, files }: QueuedPrompt, limits: MessageLimits) {
  return pics.length + files.length <= limits.attachments && files.reduce((sum, file) => sum + file.size, 0) <= limits.bytes;
}

/// Takes the next message off `list`: its prompts from the oldest on, as many
/// as one message carries. The rest go out after its reply.
export function takeMessage(list: QueuedPrompt[], limits: MessageLimits): QueuedPrompt {
  let end = 1;
  while (end < list.length && fits(joinQueued(list.slice(0, end + 1)), limits)) end++;
  return joinQueued(list.splice(0, end));
}

/// Queued prompts as the one message they go out as, oldest first.
export function joinQueued(list: readonly QueuedPrompt[]): QueuedPrompt {
  return {
    text: list.map(prompt => prompt.text.trim()).filter(Boolean).join("\n\n"),
    pics: list.flatMap(prompt => prompt.pics),
    files: list.flatMap(prompt => prompt.files),
  };
}

/// What the user asked of a prompt sent into the reply that the server has
/// not answered yet: to leave it, to take it back, or to take it back into
/// the field to edit.
export type TakeBack = "keep" | "remove" | "edit";

/// What the server said of `drop_steer`: it took the prompt back, it had none
/// waiting (the reply took it, or ended), or it cannot take one back.
export type DropOutcome = "dropped" | "missed" | "unsupported" | "failed";

/// What becomes of a prompt sent into the reply once the server answers: the
/// reply shows it, it goes back in the queue to send once the reply ends, or
/// the user took it back and it is gone, or back in the field.
export type Settled = "shown" | "requeued" | "removed" | "edited";

/// A prompt the reply took stays taken whatever the user asked meanwhile.
export function settle(outcome: SteerOutcome, takeBack: TakeBack): Settled {
  if (outcome === "taken") return "shown";
  switch (takeBack) {
    case "keep": return "requeued";
    case "remove": return "removed";
    case "edit": return "edited";
  }
}

/// Whether a take back still waits for the prompt's own answer: only a server
/// that cannot take prompts back, or a request that failed, leaves it to go.
export const stillTakingBack = (outcome: DropOutcome) => outcome === "dropped" || outcome === "missed";

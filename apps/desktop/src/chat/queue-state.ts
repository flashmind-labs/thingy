// What happens to a prompt typed while a chat's reply runs, and how the
// prompts still waiting go out once it ends.

/// A chat's prompts typed during its reply. `sending` went into the reply
/// and wait for the server to take them; `list` waits for the reply to end.
/// `held` keeps `list` after a reply that failed, until the user sends it.
export interface ChatQueue {
  list: string[];
  sending: string[];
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
  /// An approval waits, with no reply running.
  approval: boolean;
  /// The server takes prompts sent into a reply.
  steerable: boolean;
}

export interface Busy extends Reply {
  /// Pictures or files go with the prompt; only a prompt of its own takes them.
  attached: boolean;
}

export function route(busy: Busy): Route {
  if (!busy.running && !busy.approval) return "send";
  if (busy.running && busy.runId && busy.steerable && !busy.attached) return "steer";
  return "queue";
}

/// What happens to a chat's queued prompts as its reply changes: they go into
/// a reply that runs (again) with a known id, out as the next message once
/// nothing runs or waits, or they wait. A failed reply's held queue waits for
/// the user.
export type Drain = "steer" | "send" | "wait";

export function drain(q: ChatQueue, reply: Reply): Drain {
  if (!q.list.length || q.held) return "wait";
  if (reply.running) return reply.runId && reply.steerable ? "steer" : "wait";
  if (reply.approval || q.sending.length) return "wait";
  return "send";
}

/// The queued prompts as the one message they go out as, oldest first.
export function joinQueued(list: readonly string[]) {
  return list.map(text => text.trim()).filter(Boolean).join("\n\n");
}

/// Whether a prompt the server did not take goes back in the queue to send
/// once the reply ends.
export const requeued = (outcome: SteerOutcome) => outcome !== "taken";

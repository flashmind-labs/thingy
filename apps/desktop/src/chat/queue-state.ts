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

export interface Busy {
  running: boolean;
  /// The running reply's id is known, so a prompt can go into it.
  runId: boolean;
  /// An approval waits, with no reply running.
  approval: boolean;
  /// Pictures or files go with the prompt; only a prompt of its own takes them.
  attached: boolean;
  /// The server takes prompts sent into a reply.
  steerable: boolean;
}

export function route(busy: Busy): Route {
  if (!busy.running && !busy.approval) return "send";
  if (busy.running && busy.runId && busy.steerable && !busy.attached) return "steer";
  return "queue";
}

/// The queued prompts as the one message they go out as, oldest first.
export function joinQueued(list: readonly string[]) {
  return list.map(text => text.trim()).filter(Boolean).join("\n\n");
}

/// Whether a prompt the server did not take goes back in the queue to send
/// once the reply ends.
export const requeued = (outcome: SteerOutcome) => outcome !== "taken";

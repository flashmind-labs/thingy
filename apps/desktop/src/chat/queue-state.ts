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
  /// An approval card waits: the chat's, with no reply running, or that of
  /// an agent of the running reply.
  approval: boolean;
  /// The server takes prompts sent into a reply.
  steerable: boolean;
}

export interface Busy extends Reply {
  /// Pictures or files go with the prompt; only a prompt of its own takes them.
  attached: boolean;
}

/// A prompt typed while an approval card waits goes out at once too: with no
/// reply running it is the chat's next message, and in a running reply (an
/// agent's card) it goes into the reply. Either way it denies the card.
export function route(busy: Busy): Route {
  if (!busy.running) return "send";
  if (busy.runId && busy.steerable && !busy.attached) return "steer";
  return "queue";
}

/// What a waiting approval card says once a prompt the user sent instead
/// denied it.
export const DENIED_BY_MESSAGE = "Denied: you sent a new message";

/// Whether a prompt that goes `to` denies the approval card waiting: one sent
/// now does, one left in the queue does not.
export const deniesCard = (busy: Busy, to: Route) => busy.approval && to !== "queue";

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

// Secret cards: a running command asks for a password, a code or a key,
// and the user types it straight into the command. The assistant never
// sees it, and nothing here keeps it: it goes from the field to `answer_secret`.

/// Where a command session runs.
export type SessionHost = "mac" | "server";

/// A command asking for a secret (`BarEvent::Secret`). `cwd` is empty when
/// the command did not say.
export interface SecretAsk {
  run_id: string;
  query_id: string;
  prompt: string;
  session: string;
  host: SessionHost;
  command: string;
  cwd: string;
}

/// Where a secret card is: waiting for the secret, with the error of the
/// last try or `null`; sending it; or answered.
export type SecretPhase =
  | { kind: "asking"; error: string | null }
  | { kind: "sending" }
  | { kind: "sent" }
  | { kind: "gone" }
  | { kind: "cancelled" };

/// What the user did with a secret card: the secret, or cancel.
export type SecretAnswer = { kind: "send"; secret: string } | { kind: "cancel" };

/// The arguments of `answer_secret`: `secret` is `null` to cancel.
export interface AnswerSecretArgs {
  runId: string;
  queryId: string;
  session: string;
  secret: string | null;
}

const PLACES: Record<SessionHost, string> = { mac: "on your Mac", server: "on the server" };

/// The line saying which command the secret goes to, and where.
export function destination(ask: SecretAsk): string {
  const where = `Goes to: ${ask.command}, ${PLACES[ask.host]}`;
  return ask.cwd ? `${where}, in ${ask.cwd}` : where;
}

export function answerArgs(ask: SecretAsk, answer: SecretAnswer): AnswerSecretArgs {
  return { runId: ask.run_id, queryId: ask.query_id, session: ask.session, secret: answer.kind === "send" ? answer.secret : null };
}

/// The card once `answer_secret` returned `waiting`: whether the command
/// was still waiting for it.
export function answered(answer: SecretAnswer, waiting: boolean): SecretPhase {
  if (answer.kind === "cancel") return { kind: "cancelled" };
  return waiting ? { kind: "sent" } : { kind: "gone" };
}

/// The card once `answer_secret` failed with `error`: usable again.
export function failed(error: unknown): SecretPhase {
  return { kind: "asking", error: `It did not go through: ${String(error)}` };
}

/// What an answered card says in its place, `null` while it still asks.
export function phaseNotice(phase: SecretPhase): string | null {
  switch (phase.kind) {
    case "asking":
    case "sending":
      return null;
    case "sent":
      return "Sent";
    case "gone":
      return "The command was no longer waiting for it";
    case "cancelled":
      return "Cancelled";
  }
}

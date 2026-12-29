// The commands of sharing (570 to 580) as the server reads them. Its named
// msgpack carries a UUID as 16 bytes, and the page has it as text.

type Args = Record<string, unknown>;
interface Request { op: string; payload: Record<string, unknown> }

export function uuidBytes(id: unknown): Uint8Array {
  const hex = typeof id === "string" ? id.replaceAll("-", "") : "";
  if (!/^[0-9a-f]{32}$/i.test(hex)) throw new Error("Not an ID.");
  return Uint8Array.from({ length: 16 }, (_, at) => Number.parseInt(hex.slice(at * 2, at * 2 + 2), 16));
}
const optional = (id: unknown) => id === null || id === undefined ? null : uuidBytes(id);

function uuidText(bytes: Uint8Array): string {
  const hex = Array.from(bytes, byte => byte.toString(16).padStart(2, "0")).join("");
  return [hex.slice(0, 8), hex.slice(8, 12), hex.slice(12, 16), hex.slice(16, 20), hex.slice(20)].join("-");
}

/// The request a sharing command sends, `null` for any other command.
export function shareRequest(command: string, args: Args): Request | null {
  switch (command) {
    case "preview_share": return { op: "PreviewShare", payload: { session_id: uuidBytes(args.session) } };
    case "make_share": return { op: "MakeShare", payload: { session_id: uuidBytes(args.session), person: optional(args.person), digest: typeof args.digest === "string" ? args.digest : "" } };
    case "list_shares": return { op: "ListShares", payload: {} };
    case "cancel_share": return { op: "CancelShare", payload: { id: uuidBytes(args.id) } };
    case "list_share_requests": return { op: "ListShareRequests", payload: {} };
    case "answer_share_request": return { op: "AnswerShareRequest", payload: { id: uuidBytes(args.id), approve: args.approve === true, save_as: typeof args.saveAs === "string" ? args.saveAs : null } };
    case "list_share_people": return { op: "ListSharePeople", payload: {} };
    case "remove_share_person": return { op: "RemoveSharePerson", payload: { id: uuidBytes(args.id) } };
    case "open_share": return { op: "OpenShare", payload: { link: typeof args.link === "string" ? args.link : "" } };
    case "list_incoming_shares": return { op: "ListIncomingShares", payload: { copy_of: optional(args.copyOf) } };
    case "answer_incoming_share": return { op: "AnswerIncomingShare", payload: { id: uuidBytes(args.id), add: args.add === true } };
    default: return null;
  }
}

const IDS = ["id", "session_id", "share_id"];

/// What the server answers, with its IDs as text.
export function shareAnswer(answer: unknown): unknown {
  if (Array.isArray(answer)) return answer.map(shareAnswer);
  if (typeof answer !== "object" || answer === null) return answer;
  return Object.fromEntries(Object.entries(answer).map(([key, value]) => [key, IDS.includes(key) && value instanceof Uint8Array ? uuidText(value) : value]));
}

/// How a command reads a server from before sharing: a list is empty, and the rest say what to do.
export function shareFailure(command: string, error: unknown): unknown {
  const message = error instanceof Error ? error.message : String(error);
  if (!/^unknown op| is not a request$/.test(message)) throw error;
  if (command.startsWith("list_")) return [];
  throw new Error("Update your Thingy server to share chats.");
}

// ---------- Which messages of a chat are another person's ----------

/// A page of `SyncSession`, as far as this reads it.
interface Page { turns: { revision: { id: number }; entries: unknown[] | null; copied?: boolean }[]; more: boolean }

/// The time of the last message in chat `id` that came with a shared chat, `null` when none
/// did. `GetSession` does not say. Copied messages come first, so this goes back from the
/// newest page to the first copied turn.
export async function copiedUntil(id: string, call: (op: string, payload: Record<string, unknown>) => Promise<Page>): Promise<number | null> {
  let before: number | null = null;

  while (true) {
    const page: Page = await call("SyncSession", { id: uuidBytes(id), before, known: [], turns: null });
    // The time is the third part of the user's, the assistant's and a routine's entry.
    const times = page.turns.filter(turn => turn.copied === true).flatMap(turn => turn.entries ?? []).flatMap(entry => Array.isArray(entry) && typeof entry[2] === "number" ? [entry[2]] : []);
    if (times.length) return times.reduce((last, at) => Math.max(last, at));
    if (!page.more) return null;
    if (!page.turns.length) throw new Error("The server did not say who wrote this chat.");
    // A page that goes no further back would be asked for again without end.
    const next = page.turns[0].revision.id;
    if (before !== null && next >= before) throw new Error("The server did not say who wrote this chat.");
    before = next;
  }
}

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

export function uuidText(bytes: Uint8Array): string {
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

const messageOf = (error: unknown) => error instanceof Error ? error.message : String(error);
/// Whether the server is from before the request that failed with `error`.
const unknownRequest = (error: unknown) => /^unknown op| is not a request$/.test(messageOf(error));

/// How a command reads a server from before sharing: a list is empty, and the rest say what to do.
export function shareFailure(command: string, error: unknown): unknown {
  if (!unknownRequest(error)) throw error;
  if (command.startsWith("list_")) return [];
  throw new Error("Update your Thingy server to share chats.");
}

// ---------- Whose text a chat holds ----------

/// A page of `SyncSession`, as far as this reads it.
interface Page { turns: { revision: { id: number }; entries: unknown[] | null; copied?: boolean; read_shared?: boolean }[]; more: boolean }
type Call = (op: string, payload: Record<string, unknown>) => Promise<Page>;

/// The turns of chat `id`, a page at a time, from the newest page back.
async function* pagesBack(id: string, call: Call): AsyncGenerator<Page["turns"]> {
  let before: number | null = null;

  while (true) {
    const page: Page = await call("SyncSession", { id: uuidBytes(id), before, known: [], turns: null });
    yield page.turns;
    if (!page.more) return;
    // A page that goes no further back would be asked for again without end.
    const next: number | undefined = page.turns[0]?.revision.id;
    if (next === undefined || (before !== null && next >= before)) throw new Error("The server did not say who wrote this chat.");
    before = next;
  }
}

/// When the entries of a turn were sent: the third part of the user's, the assistant's and a routine's.
const timesOf = (entries: readonly unknown[] | null) => (entries ?? []).flatMap(entry => Array.isArray(entry) && typeof entry[2] === "number" ? [entry[2]] : []);

/// The time of the last message in chat `id` that came with a shared chat, `null` when none
/// did. `GetSession` does not say. Copied messages come first, so this goes back from the
/// newest page to the first copied turn.
export async function copiedUntil(id: string, call: Call): Promise<number | null> {
  for await (const turns of pagesBack(id, call)) {
    const times = turns.filter(turn => turn.copied === true).flatMap(turn => timesOf(turn.entries));
    if (times.length) return times.reduce((last, at) => Math.max(last, at));
  }
  return null;
}

/// Whether `entries` are of a turn that a run answered: an opener, of the user or a routine, and a reply.
const answered = (entries: readonly unknown[] | null) => {
  const tags = (entries ?? []).map(entry => Array.isArray(entry) ? entry[0] : null);
  return tags.includes(1) && (tags.includes(0) || tags.includes(2));
};

/// Tells which replies of chat `id`, one of the user's own, are of a turn that read a chat another
/// person shared, by when they were sent. `GetSession` does not say. The server marks each turn
/// that follows a marked one, so this goes back from the newest page only to an answered turn with
/// no mark. A reply that nothing says it of can be one.
export async function readShared(id: string, call: Call): Promise<(at: number | null) => boolean> {
  const known: { began: number; read: boolean }[] = [];
  let newest = -Infinity;

  try {
    for await (const turns of pagesBack(id, call)) {
      for (const turn of turns) {
        const times = timesOf(turn.entries);
        if (!times.length) continue;
        known.push({ began: Math.min(...times), read: turn.read_shared === true });
        newest = Math.max(newest, ...times);
      }
      if (turns.some(turn => turn.read_shared !== true && answered(turn.entries))) break;
    }
  } catch (error) {
    // A server from before this request has no shared chats.
    if (unknownRequest(error)) return () => false;
    console.warn("a chat's replies are held, as nothing says what they hold:", error);
    return () => true;
  }

  known.sort((a, b) => a.began - b.began);
  return at => at === null || at > newest || known.findLast(turn => turn.began <= at)?.read === true;
}

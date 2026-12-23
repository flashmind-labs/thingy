import { invoke } from "@tauri-apps/api/core";
import { createStore, promisifyRequest } from "idb-keyval";
import { z } from "zod";
import type { Chat } from "./navigation";
import type { History } from "./threads";

const maxItems = 100;
/// The turns a chat opens on, and those each older page adds.
const PAGE_TURNS = 10;
/// A chat is read whole when it opens, so one stays small.
const maxChatBytes = 8 * 1024 * 1024;
/// All chats together. The ones opened longest ago go first.
const maxBytes = 256 * 1024 * 1024;
const store = createStore("chat-history-v1", "snapshots");
const revision = z.object({ id: z.int(), update_id: z.int(), count: z.int() });
const savedHistory = z.object({
  messages: z.array(
    z.tuple([
      z.boolean(),
      z.string(),
      z.int().nullable(),
      z.array(
        z.object({
          name: z.string(),
          call_id: z.string(),
          output: z.string(),
          success: z.boolean(),
        }),
      ),
    ]),
  ),
  scheduled: z.array(z.int()),
  pending: z.null(),
});
const chatRow = z.object({
  id: z.string(),
  title: z.string(),
  pinned: z.boolean(),
  updated_at: z.number(),
  bot_id: z.string().nullable(),
  archived: z.boolean().default(false),
  unread: z.boolean().default(false),
});
const snapshotRow = z.object({
  chat: chatRow,
  turns: z.array(z.object({ revision, history: savedHistory })),
  legacy: savedHistory.nullable(),
  more: z.boolean(),
});
// The chat list, the snapshots' sizes newest first, and one snapshot per key.
const savedList = z.object({ scope: z.string(), chats: z.array(chatRow) });
const savedIndex = z.object({
  scope: z.string(),
  rows: z.array(z.object({ id: z.string(), size: z.int() })),
});
/// Every snapshot under one key, as versions before kept them.
const legacyCache = z.object({ scope: z.string(), rows: z.array(snapshotRow) });
const chatKey = (id: string) => "chat/" + id;
type Snapshot = z.infer<typeof snapshotRow>;
type Revision = z.infer<typeof revision>;
type Turn = { revision: Revision; history: History };
export type Page = { turns: Turn[]; more: boolean; legacy: History | null };
type Reply = {
  turns: { revision: Revision; history: History | null }[];
  more: boolean;
};

export function flatten(page: Page): History {
  if (page.legacy) return page.legacy;
  return {
    messages: page.turns.flatMap((t) => t.history.messages),
    scheduled: page.turns.flatMap((t) => t.history.scheduled),
    pending:
      page.turns
        .slice()
        .reverse()
        .find((t) => t.history.pending)?.history.pending ?? null,
  };
}

export async function fetchPage(
  id: string,
  current: Page | null,
  older = false,
): Promise<Page> {
  const known = older ? [] : (current?.turns.slice(-50) ?? []);
  const before = older ? (current?.turns[0]?.revision.id ?? null) : null;
  const reply = await invoke<Reply | History>("history", {
    id,
    before,
    known: known.map((t) => t.revision),
    turns: PAGE_TURNS,
  });
  if ("messages" in reply) return { turns: [], legacy: reply, more: false };
  let turns: Turn[] = [];
  for (const { revision: r, history } of reply.turns) {
    const previous = known.find(
      (t) =>
        t.revision.id === r.id &&
        t.revision.update_id === r.update_id &&
        t.revision.count === r.count,
    );
    const body = history ?? previous?.history;
    if (
      !body ||
      r.id <= (turns.at(-1)?.revision.id ?? 0) ||
      (before !== null && r.id >= before)
    ) {
      if (known.length) return fetchPage(id, null);
      throw Error("Invalid chat page");
    }
    turns.push({ revision: r, history: body });
  }
  let more = reply.more;
  if (older && current) turns = turns.concat(current.turns);
  else if (current && reply.more) {
    // The server sends its newest turns. Older ones loaded before stay when
    // the two overlap; with no overlap there is a gap, so they go.
    const at = current.turns.findIndex(
      (t) => t.revision.id === turns[0]?.revision.id,
    );
    if (at > 0) {
      turns = current.turns.slice(0, at).concat(turns);
      more = current.more;
    }
  }
  return { turns, more, legacy: null };
}

const bytes = (value: unknown) =>
  new TextEncoder().encode(JSON.stringify(value)).length;
function recent(chat: Chat, page: Page): Snapshot | null {
  const row: Snapshot = { chat, turns: [], legacy: null, more: page.more };
  if (page.legacy) {
    const messages = page.legacy.messages.slice(-maxItems);
    const dates = new Set(messages.map((m) => m[2]));
    row.legacy = {
      messages,
      pending: null,
      scheduled: page.legacy.scheduled.filter((at) => dates.has(at)),
    };
    return messages.length && bytes(row) < maxChatBytes ? row : null;
  }
  let count = 0;
  let size = bytes(row);
  for (let i = page.turns.length - 1; i >= 0; i--) {
    const { history, revision } = page.turns[i];
    // A waiting approval is not kept. Its turn takes a revision no server
    // turn has, so the next refresh reads it again.
    const turn = {
      revision: history.pending ? { ...revision, update_id: -1 } : revision,
      history: { ...history, pending: null },
    };
    count += history.messages.length;
    size += bytes(turn) + 1;
    if (count > maxItems || size >= maxChatBytes || row.turns.length >= 50) {
      row.more = true;
      break;
    }
    row.turns.unshift(turn);
  }
  return row.turns.length ? row : null;
}

type Entry = z.infer<typeof savedIndex>["rows"][number];
/// The snapshots kept for `scope`, or null when the store is another
/// account's. Moves what an earlier version kept into one key per chat.
async function entriesOf(
  os: IDBObjectStore,
  scope: string,
): Promise<Entry[] | null> {
  const index = savedIndex.safeParse(await promisifyRequest(os.get("index")));
  if (index.success) return index.data.scope === scope ? index.data.rows : null;

  const legacy = legacyCache.safeParse(
    await promisifyRequest(os.get("recent")),
  );
  if (!legacy.success) return [];
  const rows = legacy.data.rows.map((row) => {
    os.put(row, chatKey(row.chat.id));
    return { id: row.chat.id, size: bytes(row) };
  });
  os.put({ scope: legacy.data.scope, rows }, "index");
  os.delete("recent");
  return legacy.data.scope === scope ? rows : null;
}

/// Runs `work` in one transaction, so writes that overlap do not lose rows.
function transaction<T>(
  work: (os: IDBObjectStore) => Promise<T>,
): Promise<T | null> {
  return store("readwrite", work).catch(() => null);
}

/// `entriesOf` for a write: another account's chats go first.
async function claim(os: IDBObjectStore, scope: string): Promise<Entry[]> {
  const rows = await entriesOf(os, scope);
  if (rows) return rows;
  await promisifyRequest(os.clear());
  return [];
}

export async function snapshot(
  scope: string,
  id: string,
): Promise<Snapshot | null> {
  if (!scope) return null;
  return transaction(async (os) => {
    if (!(await entriesOf(os, scope))) return null;
    const row = snapshotRow.safeParse(
      await promisifyRequest(os.get(chatKey(id))),
    );
    return row.success ? row.data : null;
  });
}

/// The ids of the chats that have a snapshot.
export async function snapshotIds(scope: string): Promise<string[]> {
  if (!scope) return [];
  const rows = await transaction((os) => entriesOf(os, scope));
  return rows?.map((row) => row.id) ?? [];
}

/// The chat list as last read, or the chats with snapshots before one was.
export async function savedChats(scope: string): Promise<Chat[]> {
  if (!scope) return [];
  const chats = await transaction(async (os) => {
    const rows = await entriesOf(os, scope);
    const list = savedList.safeParse(await promisifyRequest(os.get("list")));
    if (list.success) return list.data.scope === scope ? list.data.chats : null;

    const found: Chat[] = [];
    for (const { id } of rows ?? []) {
      const row = snapshotRow.safeParse(
        await promisifyRequest(os.get(chatKey(id))),
      );
      if (row.success) found.push(row.data.chat);
    }
    return found;
  });
  return chats ?? [];
}

export function saveChats(scope: string, chats: Chat[]) {
  if (!scope) return;
  void transaction(async (os) => {
    await claim(os, scope);
    os.put({ scope, chats }, "list");
  });
}

export function savePage(scope: string, chat: Chat, page: Page) {
  if (scope) writeSnapshot(scope, chat.id, recent(chat, page));
}

export function writeSnapshot(scope: string, id: string, row: Snapshot | null) {
  if (!scope) return;
  void transaction(async (os) => {
    const rows = (await claim(os, scope)).filter((r) => r.id !== id);
    if (row) {
      os.put(row, chatKey(id));
      rows.unshift({ id, size: bytes(row) });
    } else os.delete(chatKey(id));

    let size = 0;
    const end = rows.findIndex((r) => (size += r.size) > maxBytes);
    if (end >= 0)
      for (const gone of rows.splice(end)) os.delete(chatKey(gone.id));
    os.put({ scope, rows }, "index");
  });
}

/// Takes a deleted chat out of the list and drops its snapshot.
export function dropChat(scope: string, id: string) {
  if (!scope) return;
  writeSnapshot(scope, id, null);
  void transaction(async (os) => {
    const list = savedList.safeParse(await promisifyRequest(os.get("list")));
    if (list.success && list.data.scope === scope)
      os.put(
        { scope, chats: list.data.chats.filter((c) => c.id !== id) },
        "list",
      );
  });
}

/// Drops every chat kept here, as when this device leaves the account.
export async function clearCache() {
  await transaction((os) => promisifyRequest(os.clear()));
}

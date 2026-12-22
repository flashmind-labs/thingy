import { invoke } from "@tauri-apps/api/core";
import { createStore, get, update } from "idb-keyval";
import { z } from "zod";
import type { Chat } from "./navigation";
import type { History } from "./threads";

const maxItems = 100;
const maxChats = 8;
const maxBytes = 8 * 1024 * 1024;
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
const snapshot = z.object({
  chat: z.object({
    id: z.string(),
    title: z.string(),
    pinned: z.boolean(),
    updated_at: z.number(),
    bot_id: z.string().nullable(),
  }),
  turns: z.array(z.object({ revision, history: savedHistory })),
  legacy: savedHistory.nullable(),
  more: z.boolean(),
});
const cache = z.object({
  scope: z.string(),
  rows: z.array(snapshot).max(maxChats),
});
type Snapshot = z.infer<typeof snapshot>;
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
  });
  if ("messages" in reply) return { turns: [], legacy: reply, more: false };
  const turns: Turn[] = [];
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
  return {
    turns: older && current ? turns.concat(current.turns) : turns,
    more: reply.more,
    legacy: null,
  };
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
    return messages.length && bytes(row) < maxBytes ? row : null;
  }
  let count = 0;
  let size = bytes(row);
  for (let i = page.turns.length - 1; i >= 0; i--) {
    const { history, revision } = page.turns[i];
    count += history.messages.length;
    size += bytes(page.turns[i]) + 1;
    if (
      history.pending ||
      count > maxItems ||
      size >= maxBytes ||
      row.turns.length >= 50
    ) {
      row.more = true;
      break;
    }
    row.turns.unshift({ revision, history: { ...history, pending: null } });
  }
  return row.turns.length ? row : null;
}

export async function snapshots(scope: string): Promise<Snapshot[]> {
  if (!scope) return [];
  const parsed = cache.safeParse(
    await get<unknown>("recent", store).catch(() => null),
  );
  return parsed.success && parsed.data.scope === scope ? parsed.data.rows : [];
}

export function savePage(scope: string, chat: Chat, page: Page) {
  if (scope) writeSnapshot(scope, chat.id, recent(chat, page));
}

export function writeSnapshot(scope: string, id: string, row: Snapshot | null) {
  if (!scope) return;
  void update<unknown>(
    "recent",
    (value) => {
      const parsed = cache.safeParse(value);
      const rows =
        parsed.success && parsed.data.scope === scope
          ? parsed.data.rows.filter((r) => r.chat.id !== id)
          : [];
      if (row) rows.unshift(row);
      rows.splice(maxChats);
      let size = bytes({ scope, rows: [] });
      const end = rows.findIndex((r) => (size += bytes(r) + 1) > maxBytes);
      if (end >= 0) rows.splice(end);
      return { scope, rows };
    },
    store,
  ).catch(() => {});
}

// Where a memory came from, as its row links it: the chat it was learned
// in, a chat since deleted, or nothing to open.

/// A memory's link back to its chat.
export type MemoryOrigin =
  | { kind: "chat"; chat: string; at: number | null }
  | { kind: "deleted" }
  | { kind: "none" };

export interface OriginFields {
  chat: string | null;
  chat_deleted: boolean;
  at: string | null;
}

export function memoryOrigin(m: OriginFields): MemoryOrigin {
  if (m.chat) {
    const at = m.at === null ? NaN : Date.parse(m.at);
    return { kind: "chat", chat: m.chat, at: Number.isNaN(at) ? null : at };
  }

  return m.chat_deleted ? { kind: "deleted" } : { kind: "none" };
}

/// What the row says of a chat that was deleted.
export const DELETED_CHAT = "chat deleted";

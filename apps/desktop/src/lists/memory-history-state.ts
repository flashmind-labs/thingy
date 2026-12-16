// The history of memories: earlier versions kept when a memory changed, and
// memories marked no longer true, as `list_memory_history` sends them.

/// What a memory records, as the server names it.
export type MemoryKind = "fact" | "preference" | "person" | "plan" | "event" | "action" | "decision";

const KINDS: readonly MemoryKind[] = ["fact", "preference", "person", "plan", "event", "action", "decision"];
const MONTHS = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];

/// The kind the server sent, null for one this app does not know.
export function memoryKind(kind: string | null): MemoryKind | null {
  return KINDS.find(k => k === kind) ?? null;
}

/// An earlier version of a memory, or a forgotten memory.
export interface MemoryVersion {
  id: string;
  /// The memory that replaced it, or its own id when it was forgotten.
  memory_id: string;
  content: string;
  /// RFC 3339 of when it happened or was said.
  at: string | null;
  kind: MemoryKind | null;
  /// RFC 3339 of when it was replaced or forgotten.
  replaced_at: string | null;
  reason: string | null;
  forgotten: boolean;
}

/// A forgotten memory with the versions it had before.
export interface ForgottenMemory {
  memory: MemoryVersion;
  earlier: MemoryVersion[];
}

/// The history grouped for the Memories page: under each memory, and the
/// forgotten ones on their own.
export interface MemoryHistory {
  /// Earlier versions of each memory, newest first, by memory id.
  byMemory: Map<string, MemoryVersion[]>;
  forgotten: ForgottenMemory[];
}

export const NO_HISTORY: MemoryHistory = { byMemory: new Map(), forgotten: [] };

/// A version as the server sent it, checked; null for one that is not.
export function parseVersion(value: unknown): MemoryVersion | null {
  if (typeof value !== "object" || value === null) return null;
  const v: Record<string, unknown> = Object.fromEntries(Object.entries(value));
  const text = (key: string) => { const x = v[key]; return typeof x === "string" ? x : null; };
  const id = text("id"), memory_id = text("memory_id"), content = text("content");
  if (id === null || memory_id === null || content === null) return null;
  return { id, memory_id, content, at: text("at"), kind: memoryKind(text("kind")), replaced_at: text("replaced_at"), reason: text("reason"), forgotten: v.forgotten === true };
}

/// Groups `versions`, newest first as the server lists them.
export function groupHistory(versions: MemoryVersion[]): MemoryHistory {
  const forgotten = new Map<string, ForgottenMemory>();

  for (const v of versions) {
    if (v.forgotten && v.id === v.memory_id) forgotten.set(v.id, { memory: v, earlier: [] });
  }

  const byMemory = new Map<string, MemoryVersion[]>();

  for (const v of versions) {
    if (forgotten.has(v.id)) continue;
    const gone = forgotten.get(v.memory_id);

    if (gone) {
      gone.earlier.push(v);
      continue;
    }

    const list = byMemory.get(v.memory_id);
    if (list) list.push(v); else byMemory.set(v.memory_id, [v]);
  }

  return { byMemory, forgotten: [...forgotten.values()] };
}

/// "2 Sep, 15:00" in local time, or "" for no time.
export function shortTime(rfc3339: string | null): string {
  const at = rfc3339 ? new Date(rfc3339) : null;
  if (!at || Number.isNaN(at.getTime())) return "";
  return `${at.getDate()} ${MONTHS[at.getMonth()]}, ${at.getHours()}:${String(at.getMinutes()).padStart(2, "0")}`;
}

/// "Replaced 2 Sep, 15:00: Ana moved" or "Forgotten 2 Sep, 15:00: no longer true".
export function versionNote(v: MemoryVersion): string {
  const what = v.forgotten ? "Forgotten" : "Replaced";
  const when = shortTime(v.replaced_at);
  const head = when ? `${what} ${when}` : what;
  return v.reason ? `${head}: ${v.reason}` : head;
}

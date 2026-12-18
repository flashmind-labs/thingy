// The order of the Memories list: by topic, newest first or oldest first,
// with the section each row sits under.
import { dayDiff } from "../ui/format.ts";

export const MONTHS = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];

/// How the Memories list is ordered.
export type MemorySort = "topic" | "newest" | "oldest";

export const MEMORY_SORTS: readonly { sort: MemorySort; label: string }[] = [
  { sort: "topic", label: "By topic" },
  { sort: "newest", label: "Newest first" },
  { sort: "oldest", label: "Oldest first" },
];

/// Where the choice is kept between launches.
export const MEMORY_SORT_KEY = "thingy.memorySort";

/// What sorting needs of a memory.
export interface SortedMemory {
  category: string;
  /// `YYYY-MM-DD`.
  updated: string;
  /// RFC 3339, or null from servers before it.
  at: string | null;
}

/// A stored choice, by topic when there is none or it is not one this app knows.
export function parseMemorySort(value: string | null): MemorySort {
  return MEMORY_SORTS.find(s => s.sort === value)?.sort ?? "topic";
}

/// "28 Oct".
export const dayMonth = (at: Date) => `${at.getDate()} ${MONTHS[at.getMonth()]}`;

/// "today", "yesterday" or "28 Oct".
export function readDay(at: Date, now = new Date()) {
  const ago = dayDiff(at, now);
  return ago === 0 ? "today" : ago === 1 ? "yesterday" : dayMonth(at);
}

/// When a memory happened or was said, falling back to the local start of
/// the day it was last updated; null when it has neither.
export function memoryTime(m: SortedMemory): Date | null {
  const at = m.at ? new Date(m.at) : null;
  if (at && !Number.isNaN(at.getTime())) return at;

  const [y, mo, d] = m.updated.split("-").map(Number);
  return y && mo && d ? new Date(y, mo - 1, d) : null;
}

/// The list in `sort` order. By topic groups by category in the order each
/// first appears, keeping the server's order within a group; by time, memories
/// with no time go last and ties keep the server's order.
export function sortMemories<T extends SortedMemory>(list: readonly T[], sort: MemorySort): T[] {
  if (sort === "topic") {
    const byCategory = new Map<string, T[]>();

    for (const m of list) {
      const cat = m.category || "Other";
      const group = byCategory.get(cat);
      if (group) group.push(m); else byCategory.set(cat, [m]);
    }

    return [...byCategory.values()].flat();
  }

  const sign = sort === "newest" ? -1 : 1;
  const timed = list.map(m => ({ m, t: memoryTime(m)?.getTime() ?? null }));
  timed.sort((a, b) => a.t === null ? (b.t === null ? 0 : 1) : b.t === null ? -1 : sign * (a.t - b.t));
  return timed.map(x => x.m);
}

/// The header a row sits under: its category by topic, else its day
/// ("Today", "Yesterday", "12 Dec", with the year when it is not this year's).
export function memorySection(m: SortedMemory, sort: MemorySort, now = new Date()): string {
  if (sort === "topic") return m.category || "Other";

  const at = memoryTime(m);
  if (!at) return "Undated";

  const day = readDay(at, now);
  if (day !== dayMonth(at)) return day[0].toUpperCase() + day.slice(1);
  return at.getFullYear() === now.getFullYear() ? day : `${day} ${at.getFullYear()}`;
}

// Ranks what was typed against the palette's index, in memory: a tier per
// match, the best few of each group, chats newest first, and one top hit. The index is
// in the window (palette-index.ts), so a keystroke never leaves it.

export type HitKind = "action" | "setting" | "bot" | "dashboard" | "app" | "chat" | "memory" | "routine" | "skill" | "webhook" | "secret";

/// One thing the palette can find (Entry).
export interface Entry {
  kind: HitKind;
  id: string;
  title: string;
  detail: string;
  snippet?: string;
  /// When a chat was last active, in ms since the epoch; null for the rest.
  updated_at: number | null;
  /// An archived chat: found, and left out of the recent ones.
  archived: boolean;
  /// The lowercase texts it is found by.
  keys: string[];
}

/// An entry that was found; `top` marks the one best hit, listed first under Top hit.
export type Hit<T extends Entry = Entry> = T & { top?: boolean };

/// Names a hit among the others.
export function hitKey(hit: Entry): string { return `${hit.kind}:${hit.id}`; }

/// What the app's own index holds, a list per group (Index).
export interface PaletteIndex {
  /// Newest first.
  chats: Entry[];
  memories: Entry[];
  routines: Entry[];
}

/// Most hits of one group.
const PER_GROUP = 8;
/// Chats listed before anything is typed.
const RECENT_CHATS = 5;

/// How well a text matches, best first.
const PREFIX = 0, WORD_START = 1, SUBSTRING = 2, TEXT = 3, TIERS = 4;
const NO_MATCH = TIERS;

/// Which group's best hit becomes the top hit on a tie: the things a search
/// most often means first.
const TOP_ORDER: HitKind[] = ["action", "setting", "bot", "dashboard", "app", "chat", "routine", "skill", "webhook", "secret", "memory"];

const WORD_CHAR = /[\p{L}\p{N}]/u;

/// `query` and `text` are lowercase.
function tier(query: string, text: string): number {
  let at = text.indexOf(query);
  if (at < 0) return NO_MATCH;
  if (at === 0) return PREFIX;

  for (; at >= 0; at = text.indexOf(query, at + 1)) {
    if (!WORD_CHAR.test(text[at - 1])) return WORD_START;
  }

  return SUBSTRING;
}

/// One group's matches by tier, ties in the group's order. Several words that
/// are not together in a text still match when each is somewhere.
function matches<T extends Entry>(query: string, group: readonly T[]): Hit<T>[][] {
  const words = query.split(/\s+/u);
  const tiers: Hit<T>[][] = Array.from({ length: TIERS }, () => []);

  for (const entry of group) {
    let best = NO_MATCH;
    for (const key of entry.keys) best = Math.min(best, tier(query, key));
    if (best === NO_MATCH && words.length > 1 && words.every(word => entry.keys.some(key => key.includes(word)))) best = SUBSTRING;
    if (best !== NO_MATCH) tiers[best].push(entry);
  }

  return tiers;
}

/// A chat found by title and text is one hit, with its matching excerpt.
function withText<T extends Entry>(tiers: Hit<T>[][], text: T[]) {
  for (const found of text) {
    let known = false;

    for (const hits of tiers) {
      const at = hits.findIndex(hit => hit.id === found.id);
      if (at < 0) continue;
      known = true;
      if (!hits[at].detail) hits[at] = { ...hits[at], detail: found.detail, snippet: found.snippet };
    }

    if (!known) tiers[TEXT].push(found);
  }
}

/// What `rank` searches: the pages, which show before anything is typed, the
/// commands beside them, the chats, and the groups listed above and below them.
export interface Searched<T extends Entry> { pages: readonly T[]; commands: readonly T[]; above: readonly (readonly T[])[]; chats: readonly T[]; below: readonly (readonly T[])[] }

/// The hits for `query`, a group at a time; `text` holds the chats whose
/// messages hold it, when they are known. Nothing typed lists every page
/// and the newest chats.
export function rank<T extends Entry>(rawQuery: string, { pages, commands, above, chats, below }: Searched<T>, text: T[] = []): Hit<T>[] {
  const query = rawQuery.trim().toLowerCase();
  if (!query) return [...pages, ...chats.filter(chat => !chat.archived).slice(0, RECENT_CHATS)];

  const find = (group: readonly T[]) => matches(query, group);
  const talks = find(chats);
  withText(talks, text);
  const found = [find([...pages, ...commands]), ...above.map(find), talks, ...below.map(find)];
  const top = topHit(found);
  const shown = found.map(tiers => newestFirst(tiers.map(hits => hits.filter(hit => hit !== top))));
  return [...top ? [{ ...top, top: true }] : [], ...shown.flat()];
}

/// The hits a group shows. Chats go newest first, however they matched; the
/// ones found by title are still the last to be left out of a long list.
/// The rest have no time and stay by tier.
function newestFirst<T extends Entry>(tiers: Hit<T>[][]): Hit<T>[] {
  const byTime = (a: Entry, b: Entry) => (b.updated_at ?? 0) - (a.updated_at ?? 0);
  const titled = tiers.slice(0, TEXT).flat(), text = [...tiers[TEXT]].sort(byTime);
  return [...titled, ...text].slice(0, PER_GROUP).sort(byTime);
}

/// The best hit that starts with what was typed, when hits come from more
/// than one group; the newest of the chats that do.
function topHit<T extends Entry>(groups: Hit<T>[][][]): Hit<T> | null {
  if (groups.filter(tiers => tiers.some(hits => hits.length)).length < 2) return null;

  for (const kind of TOP_ORDER) {
    const best = groups.map(tiers => tiers[PREFIX][0]).find(hit => hit?.kind === kind);
    if (best) return best;
  }

  return null;
}

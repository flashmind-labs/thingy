// Ranks what was typed against the palette's index, in memory: a tier per
// match, the best few of each group, and one top hit. The app builds the
// index (palette/index.rs), so a keystroke never leaves this window.

export type HitKind = "action" | "setting" | "chat" | "memory" | "routine";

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

/// An entry that was found.
export interface Hit extends Entry {
  /// The one best hit, listed first under Top hit.
  top?: boolean;
}

/// Everything the palette finds, a list per group (Index).
export interface PaletteIndex {
  actions: Entry[];
  settings: Entry[];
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
const TOP_ORDER: HitKind[] = ["setting", "chat", "routine", "memory", "action"];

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

/// One group's matches by tier, ties in the group's order.
function matches(query: string, group: Entry[]): Hit[][] {
  const tiers: Hit[][] = Array.from({ length: TIERS }, () => []);

  for (const entry of group) {
    let best = NO_MATCH;
    for (const key of entry.keys) best = Math.min(best, tier(query, key));
    if (best !== NO_MATCH) tiers[best].push(entry);
  }

  return tiers;
}

/// A chat found by title and text is one hit, with its matching excerpt.
function withText(tiers: Hit[][], text: Entry[]) {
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

/// The hits for `query`, a group at a time; `text` holds the chats whose
/// messages hold it, when they are known. Nothing typed lists every action
/// and the newest chats.
export function rank(rawQuery: string, index: PaletteIndex, text: Entry[] = []): Hit[] {
  const query = rawQuery.trim().toLowerCase();
  if (!query) return [...index.actions, ...index.chats.filter(chat => !chat.archived).slice(0, RECENT_CHATS)];
  const chats = matches(query, index.chats);
  withText(chats, text.filter(entry => entry.kind === "chat"));
  const find = (group: Entry[]) => matches(query, group);
  const groups = [find(index.actions), find(index.settings), chats, find(index.memories), find(index.routines)];
  const shown = groups.map(tiers => tiers.flat().slice(0, PER_GROUP));
  const top = topGroup(groups, shown);
  const out: Hit[] = top < 0 ? [] : [{ ...shown[top][0], top: true }];
  shown.forEach((hits, i) => out.push(...(i === top ? hits.slice(1) : hits)));
  return out;
}

/// The group of the top hit, -1 for none: the best hit that starts with what
/// was typed, when hits come from more than one group.
function topGroup(groups: Hit[][][], shown: Hit[][]): number {
  if (shown.filter(hits => hits.length).length < 2) return -1;

  for (const kind of TOP_ORDER) {
    const at = groups.findIndex((tiers, i) => tiers[PREFIX].length && shown[i][0].kind === kind);
    if (at >= 0) return at;
  }

  return -1;
}

// What the `@` menu of the chat's prompt finds, and which picks a message holds.

export const MENTION_KINDS = ["person", "app", "chat", "routine", "skill", "picture", "model"] as const;
export type MentionKind = (typeof MENTION_KINDS)[number];

/// A pick as the server takes it (`Mention`).
export interface Mention { kind: MentionKind; id: string; name: string }

/// A picked `@Name` in a prompt's text, `start` to `end`.
export interface MentionSpan { start: number; end: number; mention: Mention }

/// A saved `@Name` matched inside a text fragment, with its index in the message's `mentions`.
export interface MentionMatch extends MentionSpan { index: number }

/// Every `@Name` from `mentions` that appears in `text`, in order, longest name first.
export function mentionSpansIn(text: string, mentions: readonly Mention[]): MentionMatch[] {
  const named = mentions.map((mention, index) => ({ mention, index })).filter(entry => entry.mention.name.length > 0)
    .sort((a, b) => b.mention.name.length - a.mention.name.length);
  if (!named.length) return [];

  const matches: MentionMatch[] = [];

  for (let at = text.indexOf("@"); at >= 0; at = text.indexOf("@", at + 1)) {
    if (at > 0 && !/[\s([{"'“‘]/.test(text[at - 1])) continue;
    const rest = text.slice(at + 1);
    const hit = named.find(({ mention }) => rest.startsWith(mention.name) && !/^[\p{L}\p{N}]/u.test(rest.slice(mention.name.length)));
    if (hit) {
      matches.push({ start: at, end: at + 1 + hit.mention.name.length, index: hit.index, mention: hit.mention });
      at += hit.mention.name.length;
    }
  }

  return matches;
}

/// Something the menu lists: `note` tells it from others of its name.
export interface MentionItem extends Mention { name: string; note: string }

/// The `@` being typed: where it is in the text, and what follows it up to the caret.
export interface Typed { at: number; query: string }

/// The `@` before `caret` that asks for the menu: one that starts a word, so an email address
/// does not, with something other than a space after it.
export function typedMention(text: string, caret: number): Typed | null {
  const before = text.slice(0, caret), at = before.lastIndexOf("@");
  if (at < 0 || at > 0 && !/[\s([{"'“‘]/.test(before[at - 1])) return null;

  const query = before.slice(at + 1);
  return /^\s|\n/.test(query) ? null : { at, query: query.toLowerCase() };
}

/// How many of each kind show before anything is typed.
const FIRST = 2;

/// A picture or video model as the menu lists it.
export interface MentionModel { id: string; label: string; service: string; takesReferences: boolean }

/// The menu's items for the models, one each, also for one that makes both. Pictures and video
/// take turns, so both show before anything is typed. The service is part of the name where two
/// of them list the same label.
export function modelItems(images: readonly MentionModel[], videos: readonly MentionModel[]): MentionItem[] {
  const turns = Array.from({ length: Math.max(images.length, videos.length) }, (_, at) => [
    ...images.slice(at, at + 1).map(model => ({ ...model, makes: "image" })),
    ...videos.slice(at, at + 1).map(model => ({ ...model, makes: "video" })),
  ]).flat();

  const models = new Map<string, MentionModel & { makes: string }>();
  for (const model of turns) {
    const listed = models.get(model.id);
    models.set(model.id, listed && listed.makes !== model.makes
      ? { ...listed, makes: "image and video", takesReferences: listed.takesReferences || model.takesReferences }
      : model);
  }

  const all = [...models.values()];
  return all.map(({ id, label, service, makes, takesReferences }) => ({
    kind: "model", id, note: [service, makes, takesReferences && "refs"].filter(Boolean).join(", "),
    name: all.some(other => other.label === label && other.service !== service) ? `${label} (${service})` : label,
  }));
}

/// Where in `name` a word starts with `query`, or -1.
export function matchAt(name: string, query: string): number {
  const text = name.toLowerCase();
  let at = text.indexOf(query);
  while (at > 0 && /[\p{L}\p{N}]/u.test(text[at - 1])) at = text.indexOf(query, at + 1);
  return at;
}

/// What the menu lists for `query`, grouped by kind: the first few of each while it is empty.
export function found<T extends MentionItem>(items: readonly T[], query: string): T[] {
  return MENTION_KINDS.flatMap(kind => {
    const all = items.filter(item => item.kind === kind);
    return query ? all.filter(item => matchAt(item.name, query) >= 0) : all.slice(0, FIRST);
  });
}

/// The picks made in this window by the name each has in the text, so a prompt keeps its picks
/// wherever its text goes: into the queue, back in the field to edit, or out again on a retry.
export class Picks {
  private readonly byName = new Map<string, Mention>();

  /// Keeps `item` and answers the name it goes in the text by. Another one already picked by
  /// that name keeps it, and this one gets a number.
  add({ kind, id, name }: MentionItem): string {
    for (let count = 1; ; count++) {
      const label = count === 1 ? name : `${name} (${count})`;
      const taken = this.byName.get(label);
      if (taken && (taken.kind !== kind || taken.id !== id)) continue;
      this.byName.set(label, { kind, id, name: label });
      return label;
    }
  }

  /// Every picked `@Name` in `text`, in order, with its range in `text`. The longest name counts,
  /// so "@Ana Example" is not also "@Ana".
  spans(text: string): MentionSpan[] {
    const names = [...this.byName.keys()].sort((a, b) => b.length - a.length);
    const spans: MentionSpan[] = [];

    for (let at = text.indexOf("@"); at >= 0; at = text.indexOf("@", at + 1)) {
      if (at > 0 && !/[\s([{"'“‘]/.test(text[at - 1])) continue;
      const rest = text.slice(at + 1);
      const name = names.find(name => rest.startsWith(name) && !/^[\p{L}\p{N}]/u.test(rest.slice(name.length)));
      const mention = name === undefined ? undefined : this.byName.get(name);
      if (name !== undefined && mention) {
        spans.push({ start: at, end: at + 1 + name.length, mention });
        at += name.length;
      }
    }

    return spans;
  }

  /// The picks `text` names, each once, in order.
  in(text: string): Mention[] {
    const picked = new Map<string, Mention>();
    for (const { start, end, mention } of this.spans(text)) picked.set(text.slice(start, end), mention);
    return [...picked.values()];
  }
}

// What the `@` menu of the chat's prompt finds, and which picks a message holds.

export const MENTION_KINDS = ["person", "app", "chat", "routine", "skill"] as const;
export type MentionKind = (typeof MENTION_KINDS)[number];

/// A pick as the server takes it (`Mention`).
export interface Mention { kind: MentionKind; id: string }

/// A picked `@Name` in a prompt's text, `start` to `end`.
export interface MentionSpan { start: number; end: number; mention: Mention }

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
      this.byName.set(label, { kind, id });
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

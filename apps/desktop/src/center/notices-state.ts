// The bell's logic, with no page behind it: what the assistant told the user
// on its own (alerts, from the server), which are read, and what the bell shows.

/// What the assistant told the user, as `alerts_list` gives it.
export interface Alert {
  session_id: string;
  title: string;
  source: string;
  text: string;
  read: boolean;
  /// Milliseconds since the Unix epoch.
  at: number;
}

/// `null` when there are no alerts to have.
export type Alerts = Alert[] | null;

/// Why a chat waits on the user in the notifications bell.
export type WaitingReason = "approval" | "input" | "secret";

const WAITING_SOURCE: Record<WaitingReason, string> = {
  approval: "Approval needed",
  input: "Input needed",
  secret: "Secret needed",
};

/// One row of the pane.
export interface Item {
  kind: "chat" | "waiting" | "alert";
  id: string;
  title: string;
  text: string;
  source: string;
  at: number;
  read: boolean;
}

export const fromAlert = (a: Alert): Item => ({ kind: "alert", id: a.session_id, title: a.title, text: a.text, source: a.source, at: a.at, read: a.read });

/// The alerts as rows, newest first; none before the server answers.
export function rows(alerts: Alerts, current: Item[] = []): Item[] {
  const fresh = (alerts ?? []).map(fromAlert);
  const local = current.filter(i => i.kind !== "alert" && !find(fresh, i.id));
  return [...fresh, ...local].sort((a, b) => b.at - a.at);
}

/// The most the badge counts to.
const BADGE_MAX = 9;

/// How many rows are not read yet.
export function unreadCount(items: Item[]): number {
  return items.filter(i => !i.read).length;
}

/// The badge's text, empty when everything is read and none of `waiting`, the shares that ask for the user.
export function badge(items: Item[], waiting: number): string {
  const n = unreadCount(items) + waiting;
  if (!n) return "";
  return n > BADGE_MAX ? `${BADGE_MAX}+` : String(n);
}

/// The bell's spoken name.
export function bellLabel(items: Item[], waiting: number): string {
  const n = unreadCount(items) + waiting;
  return n ? `Notifications, ${n} unread` : "Notifications";
}

/// The ids of the rows not read yet.
export function unreadIds(items: Item[]): string[] {
  return items.filter(i => !i.read).map(i => i.id);
}

/// `list` with those in `ids` read.
export function markRead(list: Item[], ids: string[]): Item[] {
  return list.map(i => (ids.includes(i.id) ? { ...i, read: true } : i));
}

/// `list` without those in `ids`, dismissed.
export function without(list: Item[], ids: string[]): Item[] {
  return list.filter(i => !ids.includes(i.id));
}

/// The row `id` names, if the list still has it.
export function find(items: Item[], id: string | null): Item | null {
  return (id && items.find(i => i.id === id)) || null;
}

/// The sub line of a row: where it came from and when.
export function subLine(i: Item, ago: string): string {
  return `${i.source} · ${ago}`;
}

export type Completion = Pick<Item, "id" | "title">;

export interface WaitingPrompt {
  id: string;
  title: string;
  reason: WaitingReason;
}

export function completed(items: Item[], chat: Completion, foreground: string | null): Item[] {
  if (chat.id === foreground || find(items, chat.id)?.kind === "alert") return items;

  const item: Item = { ...chat, kind: "chat", source: "Reply ready", text: "", at: Date.now(), read: false };
  return [item, ...without(items, [chat.id])];
}

export function waiting(items: Item[], prompt: WaitingPrompt, foreground: string | null): Item[] {
  if (prompt.id === foreground || find(items, prompt.id)?.kind === "alert") return items;

  const item: Item = {
    id: prompt.id,
    title: prompt.title,
    kind: "waiting",
    source: WAITING_SOURCE[prompt.reason],
    text: "",
    at: Date.now(),
    read: false,
  };
  return [item, ...without(items, [prompt.id])];
}

export function resolved(items: Item[], id: string): Item[] {
  return find(items, id)?.kind === "waiting" ? without(items, [id]) : items;
}

export function alertIds(items: Item[], ids: string[]): string[] {
  return ids.filter(id => find(items, id)?.kind === "alert");
}

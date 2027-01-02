// What approval cards show, kept apart from the DOM so it can be tested:
// which approvals still wait, and the logo of the app that asks.

import type { EmailRef } from "./reader-state.ts";

/// One line of an approval card. `item` is which of the action's items it
/// describes, from 1, or `null` for the card as a whole; `email` the email
/// that item is, which the reader opens, or `null`.
export interface ApprovalField {
  label: string;
  value: string;
  item: number | null;
  email: EmailRef | null;
}

/// An action waiting for the user's OK (`Asking`).
export interface Asking {
  query_id: string;
  app: string;
  action: string;
  fields: ApprovalField[];
  /// Every argument the call sends, as JSON with secrets masked; empty when
  /// the server sent none.
  arguments: string;
}

/// The user's answer to an approval card.
export type Decision = "allow" | "session" | "always" | "deny";

/// What `AnswerApproval` takes for each: `ApprovalDecision` in crates/proto, by its numbers, and
/// whether the answer covers the rest of the chat.
interface DecisionWire { decision: [number]; for_session: boolean }
const DECISIONS: Record<Decision, DecisionWire> = {
  deny: { decision: [0], for_session: false },
  allow: { decision: [1], for_session: false },
  session: { decision: [1], for_session: true },
  always: { decision: [2], for_session: false },
};

/// `said` as the server reads it. What is no decision denies.
export const decisionWire = (said: unknown): DecisionWire =>
  DECISIONS[typeof said === "string" && Object.hasOwn(DECISIONS, said) ? said as Decision : "deny"];

/// A routine asking for a grant (`request_grant`). A grant always ends, so
/// its card has no Always, and the Always key allows it.
export const forRoutine = (action: string | null | undefined) => /for a routine$/.test(action ?? "");

/// How the server ends the action of a card whose text can be someone else's: from a chat another
/// person shared, or from what started the run, such as a mail.
const FROM_OTHERS = / from (a shared chat|an outside event)$/;

/// A card that would keep something of someone else's. It is allowed only where all of it shows.
export const showsAll = (action: string | null | undefined) => FROM_OTHERS.test(action ?? "");

/// A card the user can only allow once: a routine's grant, installing a
/// program, a skill or an MCP server, removing an MCP server, a picture, a sound, a video, a 3D model, or anything with
/// text of someone else, which ask every time. Always and the session key allow it.
export const onlyOnce = (action: string | null | undefined) => forRoutine(action) || showsAll(action) || ONCE.test(action ?? "");
const ONCE = /^install |^remove an MCP server$|^change an MCP proxy$|^make a (video|picture)$|^edit a picture$|^make audio$| with Meshy$/;

/// Approvals answered here that the server may still list, by the chat they are
/// in.
export class AnsweredIds {
  /// Query id to chat.
  private ids = new Map<string, string>();

  mark(queryId: string, chat: string | null) { this.ids.set(queryId, chat ?? ""); }
  /// The answer did not go through: the card may show again.
  forget(queryId: string) { this.ids.delete(queryId); }
  has(queryId: string) { return this.ids.has(queryId); }

  /// What of `listed`, chat `chat`'s whole list, still waits, by `idOf`.
  keep<T>(chat: string | null, listed: T[], idOf: (item: T) => string): T[] {
    const present = new Set(listed.map(idOf));
    for (const [id, of] of this.ids) if (of === (chat ?? "") && !present.has(id)) this.ids.delete(id);
    return listed.filter(item => !this.ids.has(idOf(item)));
  }
}

/// An approval the orb can show (Rust's `Waiting`).
export interface Asked {
  session: string;
  approval: { query_id: string };
}

/// The approvals the orb shows while live mode is on, oldest first; the first
/// is on the card.
export class OrbAsks<W extends Asked> {
  private list: W[] = [];
  private answered = new AnsweredIds();

  get shown(): W | null { return this.list[0] ?? null; }
  get count() { return this.list.length; }

  /// Adds `w` unless it is there already or was answered. True when it
  /// was added.
  add(w: W): boolean {
    const id = w.approval.query_id;
    if (this.answered.has(id) || this.list.some(x => x.approval.query_id === id)) return false;
    this.list.push(w);
    return true;
  }

  /// Takes `queryId` away, answered or withdrawn elsewhere. True when it
  /// was there.
  remove(queryId: string): boolean {
    const at = this.list.findIndex(x => x.approval.query_id === queryId);
    if (at < 0) return false;
    this.list.splice(at, 1);
    return true;
  }

  /// The card's approval, taken away as answered here.
  answer(): W | null {
    const w = this.list.shift() ?? null;
    if (w) this.answered.mark(w.approval.query_id, w.session);
    return w;
  }

  /// The answer to `w` failed: it is back on the card.
  failed(w: W) {
    this.answered.forget(w.approval.query_id);
    if (!this.list.some(x => x.approval.query_id === w.approval.query_id)) this.list.unshift(w);
  }

  /// Live mode ended: nothing waits here any more.
  clear() {
    this.list = [];
    this.answered = new AnsweredIds();
  }
}

/// An app as `list_apps` names it, as far as its logo goes.
export interface AppLogo {
  slug: string;
  name: string;
  logo_url: string | null;
}

/// Logos the app ships for apps whose own logo is missing or unreadable on a dark background.
const BUNDLED_LOGOS: Readonly<Record<string, string>> = { fastmail: "fastmail.svg", github: "github.svg", telegram: "telegram.svg" };

/// The logo to show for an app: a bundled one when the app ships it, else the app's own.
export function appLogo(app: Pick<AppLogo, "slug" | "logo_url">): string | null {
  return BUNDLED_LOGOS[app.slug.toLowerCase()] ?? app.logo_url;
}

/// The logo of the app an approval names, by name or slug, ignoring case.
/// Null when the app has none.
export function logoFor(apps: AppLogo[], app: string): string | null {
  const found = appFor(apps, app);
  return found ? appLogo(found) || null : null;
}

/// The app `app` names, by name or slug, ignoring case and spacing, or null.
export function appFor(apps: AppLogo[], app: string): AppLogo | null {
  const norm = (s: string) => s.toLowerCase().replace(/[\s_-]+/g, "");
  const key = norm(app);
  if (!key) return null;
  return apps.find(a => norm(a.name) === key) ?? apps.find(a => norm(a.slug) === key) ?? null;
}

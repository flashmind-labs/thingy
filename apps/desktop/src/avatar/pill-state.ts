// Live mode at the top of the screen: a black capsule, the notch grown sideways. Left of the notch it says that it is
// starting until the microphone sends its first sound, then what the user says as they say it (words still being
// heard greyed), what Thingy is doing, or its reply; right of it the
// voice's level, or how far a task got. Words too long for that line show whole under it, and a reply with results
// grows it downward with compact rows. Drawn from the native `live` view.

import { FRONT, withPlace, type Place } from "../overlay/overlay-state.ts";

/// What live mode is doing, as the native side names it.
export type Phase = "listening" | "holding" | "thinking" | "speaking" | "waiting";

/// What a row is, which picks its detail view.
export type RowKind = "event" | "mail" | "place" | "product" | "other";

/// One thing a tool step found: a calendar event, an email, a place, a product or a card.
export interface Row {
  kind: RowKind;
  title: string;
  /// The muted line, without the time, which `rowLine` adds from `start`.
  subtitle: string | null;
  /// RFC 3339, or a date for a whole day.
  start: string | null;
  end: string | null;
  /// The app it came from, as its tool names it, such as `googlecalendar`.
  app: string | null;
  url: string | null;
  image: string | null;
  /// Guests, or who an email is from.
  people: string[];
  facts: string[];
}

/// What the capsule and the card draw from a `view` event.
export interface PanelView {
  phase: Phase;
  /// What the user said so far this turn, settled.
  words: string;
  /// The words after `words` that may still change.
  partial: string;
  /// The start of `partial` that stayed the same as it grew: shown like settled words.
  steady: string;
  /// Thingy's line: its reply as it is written or read out.
  line: string | null;
  /// The step Thingy is on while it acts.
  step: string | null;
  /// The connected app that step uses, for its logo.
  step_app: string | null;
  /// The reply's whole text so far, when it comes as a message; `line` otherwise.
  reply: string;
  /// The reply can hold another person's text, so its cards load no picture and open no page here.
  held: boolean;
  /// What the reply's steps found.
  rows: Row[];
  /// How far a task with a checklist got.
  progress: { done: number; total: number } | null;
  /// Live mode plays its short sounds.
  sounds: boolean;
  /// The microphone sent its first sound: live mode hears from now on.
  ready: boolean;
  speaking: boolean;
  /// Push to talk: nothing listens between holds.
  hold_only: boolean;
  /// Option came up and the last words are on their way.
  finishing: boolean;
  /// A voice note's title, when one is read out.
  title: string | null;
}

/// The user's line.
export type YouLine =
  /// Nothing said yet: what to do.
  | { kind: "hint"; text: string }
  /// Words being heard: `partial` may still change and shows muted.
  | { kind: "hearing"; words: string; partial: string }
  /// The last thing the user said, sent.
  | { kind: "said"; text: string }
  /// A voice note is only read out.
  | { kind: "none" };

/// Thingy's line.
export type ThingyLine =
  | { kind: "none" }
  | { kind: "thinking" }
  /// A small status while Thingy acts.
  | { kind: "step"; text: string }
  /// The reply; `streaming` while it is still written or read out.
  | { kind: "reply"; text: string; streaming: boolean }
  | { kind: "waiting" };

/// How the pill's dot looks.
export type Mode = "idle" | "listen" | "hold" | "think" | "speak" | "wait";

export interface PanelLines {
  mode: Mode;
  you: YouLine;
  thingy: ThingyLine;
}

const PHASES: readonly Phase[] = ["listening", "holding", "thinking", "speaking", "waiting"];

/// The user's line before anything is said.
const START_HINT = "Listening";

/// The longest line kept; past it the start goes, since the newest words matter. The pill shows the last three
/// lines of it.
const MAX_LINE = 400;

/// The two lines for `view`, with `said`, the last message live mode sent ("" for none).
export function panelLines(view: PanelView, said: string): PanelLines {
  return { mode: modeOf(view), you: you(view, said), thingy: thingy(view) };
}

/// Whether live mode hears the user now: all the time it is on, while Thingy works and speaks too, so they can talk
/// over it. Push to talk hears only while Option is held, and a voice note never.
export function hears(view: PanelView): boolean {
  if (view.title !== null) return false;
  return !view.hold_only || view.phase === "holding";
}

function modeOf(view: PanelView): Mode {
  switch (view.phase) {
    case "holding": return "hold";
    case "waiting": return "wait";
    case "speaking": return "speak";
    case "thinking": return view.speaking ? "speak" : "think";
    case "listening":
      if (view.speaking) return "speak";
      return view.hold_only ? "idle" : "listen";
  }
}

function you(view: PanelView, said: string): YouLine {
  if (view.title !== null) return { kind: "none" };
  // Words the guess kept as it grew read as settled; only its unconfirmed tail is muted.
  const steady = view.partial.startsWith(view.steady) ? view.steady : "";
  const rest = view.partial.slice(steady.length);
  const words = flat(view.words + steady);
  // The words still changing carry their own leading space, as they follow the settled ones.
  const coming = /\s$/.test(steady) && rest ? ` ${rest}` : rest;
  const partial = (words ? coming.replace(/\s+/g, " ") : flat(coming)).trimEnd();

  if (words || partial.trim()) {
    // Clipped together, from the start.
    const both = tail(words + partial);
    const cut = Math.max(0, both.length - partial.length);
    return { kind: "hearing", words: both.slice(0, cut), partial: both.slice(cut) };
  }

  if (view.finishing) return { kind: "hint", text: "Sending…" };
  if (flat(said)) return { kind: "said", text: tail(flat(said)) };
  return { kind: "hint", text: view.hold_only && view.phase !== "holding" ? "Hold Option to talk" : START_HINT };
}

function thingy(view: PanelView): ThingyLine {
  const line = view.line ? tail(flat(view.line)) : "";
  const step = view.step ? tail(flat(view.step)) : "";
  if (view.phase === "waiting") return { kind: "waiting" };
  // Reading a reply out, its words show over any step.
  if (step && view.phase !== "speaking") return { kind: "step", text: step };
  if (line) return { kind: "reply", text: line, streaming: view.phase === "thinking" || view.phase === "speaking" };
  if (step) return { kind: "step", text: step };
  return view.phase === "thinking" ? { kind: "thinking" } : { kind: "none" };
}

/// How long a toast stands in for Thingy's line: a failure says why, which takes longer to read.
export function toastMs(bad: boolean): number {
  return bad ? 7000 : 1600;
}

/// A toast in the capsule; `bad` when it says why something failed.
export interface PillToast { text: string; bad: boolean }

/// The toasts that say live mode stopped what it did: the capsule greys out for them.
const STOPPED = new Set(["Stopped", "Cancelled"]);

/// What the capsule says left of the notch.
export type Lead =
  /// Live mode started and its microphone has sent nothing yet.
  | { kind: "starting" }
  /// Nothing said yet: the robot, with a dot lit while live mode hears.
  | { kind: "ready"; on: boolean }
  /// The user talking: `partial` may still change and shows greyed.
  | { kind: "hearing"; words: string; partial: string }
  /// What Thingy is doing, with the logo of the app it uses.
  | { kind: "working"; text: string; app: string | null }
  | { kind: "waiting" }
  | { kind: "toast"; text: string; bad: boolean }
  /// Live mode stopped what it did: greyed.
  | { kind: "stopped"; text: string }
  /// Thingy's reply, whole; `streaming` while it is still written or read out.
  | { kind: "reply"; text: string; streaming: boolean };

/// The words the capsule shows for `lead`, or null for one with none.
export function leadText(lead: Lead): string | null {
  switch (lead.kind) {
    case "ready": return null;
    case "starting": return STARTING;
    case "hearing": return lead.words + lead.partial;
    case "waiting": return WAITING;
    case "working":
    case "toast":
    case "stopped":
    case "reply": return lead.text;
  }
}

/// What the capsule says until the microphone sends its first sound.
export const STARTING = "Starting…";

/// What the capsule says while an action waits for the user's OK.
export const WAITING = "Waiting for your OK";

/// The widest the lead's words may be, in CSS pixels, and still sit on the line left of the notch.
export const ROW_TEXT_MAX = 260;

/// About how many characters fit in `ROW_TEXT_MAX`, for words the page has not measured yet.
const ROW_TEXT_CHARS = 42;

/// Where the lead's words show: on the line beside the notch, or whole under it, wrapping, the capsule grown down.
export type LeadFit = "row" | "below";

/// Where `text` shows, given its width on one line in CSS pixels, or null when it is not measured.
export function leadFit(text: string, width: number | null): LeadFit {
  if (width !== null) return width <= ROW_TEXT_MAX ? "row" : "below";
  return text.length <= ROW_TEXT_CHARS ? "row" : "below";
}

/// What the capsule shows right of the notch: the voice's level, or how far a task with a checklist got.
export type Trail = { kind: "bars"; on: boolean } | { kind: "progress"; done: number; total: number } | { kind: "none" };

/// The capsule: one line around the notch, and the rows a reply found, which grow it downward.
export interface Island { lead: Lead; trail: Trail; rows: Row[]; reply: string | null }

/// What the capsule shows for `lines` of `view`: the user's words while they talk, else a toast, else what Thingy
/// is doing (`doing`, its goal on the Mac, when it has no step of its own), else its reply and the rows it found
/// until `gone`, the reply dismissed, names it, else that it listens.
export function island(lines: PanelLines, view: PanelView, toast: PillToast | null, doing: string | null = null, gone: string | null = null, place: Place = FRONT): Island {
  const lead = placed(leadOf(lines, view, toast, doing, gone), place);
  const reply = lead.kind === "reply" ? replyKey(view) : null;
  return { lead, trail: trailOf(lead, view), rows: lead.kind === "reply" ? view.rows : [], reply };
}

/// `lead` saying where Thingy works when it works in the background.
function placed(lead: Lead, place: Place): Lead {
  return lead.kind === "working" ? { ...lead, text: withPlace(lead.text, place) } : lead;
}

function leadOf({ you, thingy }: PanelLines, view: PanelView, toast: PillToast | null, doing: string | null, gone: string | null): Lead {
  // A lone word still being heard may be a cough or a false start: it waits for more.
  if (you.kind === "hearing" && (you.words.trim() || you.partial.trim().split(/\s+/).length > 1)) return you;
  if (toast) return STOPPED.has(toast.text) ? { kind: "stopped", text: toast.text } : { kind: "toast", text: toast.text, bad: toast.bad };

  switch (thingy.kind) {
    case "waiting": return thingy;
    case "step": return { kind: "working", text: thingy.text, app: view.step_app };
    case "thinking": return { kind: "working", text: doing ? tail(flat(doing)) : "Thinking", app: null };
    case "reply":
    case "none": break;
  }

  const text = replyText(view);
  const streaming = view.title === null && (view.phase === "thinking" || view.phase === "speaking");
  if ((text || view.rows.length > 0) && replyKey(view) !== gone) return { kind: "reply", text, streaming };
  if (hears(view) && !view.ready) return { kind: "starting" };
  return { kind: "ready", on: hears(view) && view.ready };
}

function trailOf(lead: Lead, view: PanelView): Trail {
  if (lead.kind === "stopped") return { kind: "none" };
  const working = lead.kind === "working" || lead.kind === "waiting";
  if (working && view.progress && view.progress.total > 0) return { kind: "progress", done: view.progress.done, total: view.progress.total };
  return { kind: "bars", on: hears(view) && view.ready };
}

/// The reply's words: the whole message when it came as one, else the line on screen.
function replyText(view: PanelView): string {
  return plain(view.reply) || (view.line ? plain(view.line) : "");
}

/// The reply as one string, so a dismissed reply stays gone and a new one, or new rows, come back.
export function replyKey(view: PanelView): string {
  return `${replyText(view)}|${view.rows.length}`;
}

/// A fenced block in a reply: drawn in the chat, not words to show here. One still being written has no end.
const BLOCKS = /^\s*```(\w*)[^\n]*\n([\s\S]*?)(?:^\s*```\s*$|$(?![\s\S]))/gm;

/// The finished OpenUI blocks of `reply`.
export function openUiBlocks(reply: string): string[] {
  return [...reply.matchAll(BLOCKS)].filter(([block, language]) => language === "openui" && block.trimEnd().endsWith("```")).map(([, , source]) => source ?? "");
}

/// `markdown` read as plain words: no fenced blocks, emphasis marks, code ticks, heading marks or link targets.
export function plain(markdown: string): string {
  return flat(markdown
    .replace(BLOCKS, "")
    .replace(/!\[[^\]]*\]\((?:\([^()]*\)|[^()])*(?:\)|$)/g, "")
    .replace(/\[([^\]]+)\]\((?:\([^()]*\)|[^()])*(?:\)|$)/g, "$1")
    .replace(/(\*\*|__|`)/g, "")
    .replace(/^\s{0,3}(#{1,6}|[-*+]|\d+\.)\s+/gm, ""));
}

/// The muted line under a row's title: when it is, and what else it says.
export function rowLine(row: Row, format: TimeFormat = LOCAL): string {
  const when = row.start ? whenText(row.start, row.end, format) : null;
  const guests = row.kind === "event" && row.people.length > 0 ? `${row.people.length} ${row.people.length === 1 ? "guest" : "guests"}` : null;
  const parts = row.kind === "mail" ? [row.subtitle, when] : [when, row.subtitle, guests];
  return parts.filter((part): part is string => !!part).join(" · ");
}

/// How the page writes times: in the user's own language and time zone, or fixed ones in tests.
export interface TimeFormat { locale: string | undefined; timeZone: string | undefined; now: Date | null }
const LOCAL: TimeFormat = { locale: undefined, timeZone: undefined, now: null };

/// The detail view's lines for a row's time: the time itself, big, and the day with how long it lasts.
export interface RowTime { time: string; day: string }

/// When a row is, for its detail view, or null for one with no time.
export function rowTime(row: Row, format: TimeFormat = LOCAL): RowTime | null {
  if (!row.start) return null;
  const start = new Date(row.start);
  if (Number.isNaN(start.getTime())) return null;
  const { locale, timeZone } = format;
  const day = new Intl.DateTimeFormat(locale, { weekday: "long", month: "short", day: "numeric", timeZone });

  if (wholeDay(row.start)) return { time: "All day", day: day.format(dateOnly(row.start)) };
  const end = row.end ? new Date(row.end) : null;
  const clock = new Intl.DateTimeFormat(locale, { hour: "numeric", minute: "2-digit", timeZone });
  if (!end || Number.isNaN(end.getTime()) || end <= start) return { time: clock.format(start), day: day.format(start) };
  return { time: clock.formatRange(start, end), day: `${day.format(start)} · ${duration(end.getTime() - start.getTime())}` };
}

function whenText(start: string, end: string | null, { locale, timeZone, now }: TimeFormat): string | null {
  const day = new Intl.DateTimeFormat(locale, { weekday: "short", month: "short", day: "numeric", timeZone });
  if (wholeDay(start)) return day.format(dateOnly(start));
  const from = new Date(start);
  if (Number.isNaN(from.getTime())) return null;
  const clock = new Intl.DateTimeFormat(locale, { hour: "numeric", minute: "2-digit", timeZone });
  const to = end ? new Date(end) : null;
  const time = to && !Number.isNaN(to.getTime()) && to > from ? clock.formatRange(from, to) : clock.format(from);
  // Today goes without saying.
  return day.format(from) === day.format(now ?? new Date()) ? time : `${day.format(from)} · ${time}`;
}

const wholeDay = (at: string) => /^\d{4}-\d{2}-\d{2}$/.test(at);
/// A whole day's date at noon UTC, so no time zone moves it to another day.
const dateOnly = (at: string) => new Date(`${at}T12:00:00Z`);

function duration(ms: number): string {
  const minutes = Math.round(ms / 60000);
  const hours = Math.floor(minutes / 60), rest = minutes % 60;
  if (hours === 0) return `${rest}m`;
  return rest === 0 ? `${hours}h` : `${hours}h ${rest}m`;
}

/// The detail view's heading for a row.
export function rowHeading(kind: RowKind): string {
  switch (kind) {
    case "event": return "Event details";
    case "mail": return "Email";
    case "place": return "Place";
    case "product": return "Product";
    case "other": return "Details";
  }
}

/// How long a finished reply stays: longer when it has rows to look at.
export function replyShownMs(rows: number): number {
  return rows > 0 ? 20000 : 9000;
}

/// How the user replies, for the grown capsule's footer.
export function replyHint(holdOnly: boolean): string {
  return holdOnly ? "Hold Option to reply" : "Talk to reply";
}

/// `payload` as a `PanelView`, or null when it is not one.
export function readPanelView(payload: unknown): PanelView | null {
  if (typeof payload !== "object" || payload === null) return null;
  const record: Record<string, unknown> = { ...payload };
  const phase = PHASES.find(p => p === record.phase);
  if (!phase || typeof record.words !== "string") return null;
  const text = (value: unknown) => typeof value === "string" ? value : null;
  return {
    phase,
    words: record.words,
    partial: text(record.partial) ?? "",
    steady: text(record.steady) ?? "",
    line: text(record.line),
    step: text(record.step),
    step_app: text(record.step_app),
    reply: text(record.reply) ?? "",
    held: record.held === true,
    progress: readProgress(record.progress),
    sounds: record.sounds !== false,
    ready: record.ready !== false,
    rows: Array.isArray(record.rows) ? record.rows.flatMap(row => { const read = readRow(row); return read ? [read] : []; }) : [],
    speaking: record.speaking === true,
    hold_only: record.hold_only === true,
    finishing: record.finishing === true,
    title: text(record.title),
  };
}

/// `value` as a task's progress, or null.
function readProgress(value: unknown): { done: number; total: number } | null {
  if (typeof value !== "object" || value === null) return null;
  const record: Record<string, unknown> = { ...value };
  const { done, total } = record;
  return typeof done === "number" && typeof total === "number" && total > 0 ? { done, total } : null;
}

const ROW_KINDS: readonly RowKind[] = ["event", "mail", "place", "product", "other"];

/// `value` as a `Row`, or null when it is not one.
function readRow(value: unknown): Row | null {
  if (typeof value !== "object" || value === null) return null;
  const record: Record<string, unknown> = { ...value };
  const kind = ROW_KINDS.find(k => k === record.kind);
  if (!kind || typeof record.title !== "string" || !record.title.trim()) return null;
  const text = (field: unknown) => typeof field === "string" && field.trim() ? field : null;
  const texts = (field: unknown) => Array.isArray(field) ? field.filter((item): item is string => typeof item === "string" && !!item.trim()) : [];
  return {
    kind, title: record.title, subtitle: text(record.subtitle), start: text(record.start), end: text(record.end), app: text(record.app),
    url: text(record.url), image: text(record.image), people: texts(record.people), facts: texts(record.facts),
  };
}

function flat(text: string): string {
  return text.replace(/\s+/g, " ").trim();
}

function tail(text: string, max = MAX_LINE): string {
  return text.length > max ? `…${text.slice(text.length - max + 1).trimStart()}` : text;
}

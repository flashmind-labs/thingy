// What a `show` call put in the chat: emails that open in the reader and
// files kept with the chat, fetched by the call's id (`GetShownCard`).
import type { SentFile } from "./media.ts";
import { readerDate, type EmailRef, type MailApp } from "./reader-state.ts";

/// One email of a shown card (`ShownEmail`).
export interface ShownEmail {
  email: EmailRef;
  from: string;
  subject: string;
  /// RFC 3339, when known.
  date: string | null;
  snippet: string;
}

/// What a `show` call put in the chat (`ShownCard`).
export interface ShownCard {
  emails: ShownEmail[];
  files: SentFile[];
}

/// A place an `open_maps` result puts on the map (`PlacePin`).
export interface PlacePin {
  label: string;
  latitude: number;
  longitude: number;
  address: string | null;
  /// From the user, or from the middle of the search.
  distance_m: number | null;
}

/// The places an `open_maps` result puts on a map (`MapCard`).
export interface MapCard {
  title: string;
  pins: PlacePin[];
}

/// A card a tool call names by its id and the app fetches.
export type CalledCard = { kind: "route"; callId: string } | { kind: "shown"; callId: string };

/// One row of a shown card, as it draws.
export type ShownRow =
  | { kind: "email"; key: string; email: EmailRef; subject: string; from: string; when: string; snippet: string }
  | { kind: "file"; key: string; file: SentFile };

/// The card a saved step names: its route or its shown card.
export function savedCard(step: { route: string | null; shown: string | null }): CalledCard | null {
  if (step.route) return { kind: "route", callId: step.route };
  if (step.shown) return { kind: "shown", callId: step.shown };
  return null;
}

/// The card a call that just ended names, read from its tool's name.
export function liveCard(name: string, callId: string | null, success: boolean): CalledCard | null {
  if (!success || !callId) return null;
  if (name === "get_route") return { kind: "route", callId };
  if (name === "show") return { kind: "shown", callId };
  return null;
}

/// `value` as a shown card, or null when it is not one. Rows that do not
/// parse are left out, so one odd row does not hide the rest.
export function parseShownCard(value: unknown): ShownCard | null {
  if (!isRecord(value) || !Array.isArray(value.emails) || !Array.isArray(value.files)) return null;
  const emails = value.emails.flatMap(item => {
    const email = parseEmail(item);
    return email ? [email] : [];
  });
  const files = value.files.flatMap(item => {
    const file = parseFile(item);
    return file ? [file] : [];
  });
  return { emails, files };
}

/// How many emails, and how many files, a card draws before "Show all".
export const SHOWN_FIRST = 10;

/// What a list of `rows` draws: all of them once the reader asked, else
/// the first `SHOWN_FIRST`, with how many wait behind "Show all".
export function firstShown<T>(rows: readonly T[], all: boolean): { shown: readonly T[]; hidden: number } {
  if (all || rows.length <= SHOWN_FIRST) return { shown: rows, hidden: 0 };
  return { shown: rows.slice(0, SHOWN_FIRST), hidden: rows.length - SHOWN_FIRST };
}

/// The rows `card` draws: its emails, then its files.
export function shownRows(card: ShownCard, locale?: string): ShownRow[] {
  const emails = card.emails.map((shown, index): ShownRow => ({
    kind: "email",
    key: `email:${index}:${shown.email.id}`,
    email: shown.email,
    subject: shown.subject || "(no subject)",
    from: shown.from,
    when: readerDate(shown.date, locale),
    snippet: shown.snippet,
  }));
  const files = card.files.map((file, index): ShownRow => ({ kind: "file", key: `file:${index}:${file.id}`, file }));
  return [...emails, ...files];
}

function parseEmail(value: unknown): ShownEmail | null {
  if (!isRecord(value) || !isRecord(value.email)) return null;
  const { app, id, account } = value.email;
  if (!isMailApp(app) || typeof id !== "string" || !id) return null;
  return {
    email: { app, id, account: typeof account === "string" ? account : null },
    from: text(value.from),
    subject: text(value.subject),
    date: typeof value.date === "string" ? value.date : null,
    snippet: text(value.snippet),
  };
}

function parseFile(value: unknown): SentFile | null {
  if (!isRecord(value)) return null;
  const { id, name, mime, size } = value;
  if (typeof id !== "string" || !id || typeof name !== "string") return null;
  return { id, name, mime: text(mime), size: typeof size === "number" ? size : 0 };
}

/// The map in the `output` of an `open_maps` call, or null when it names no
/// places, as those from before the server looked them up.
export function parseMapCard(name: string, success: boolean, output: string): MapCard | null {
  if (name !== "open_maps" || !success) return null;
  let value: unknown;

  try {
    value = JSON.parse(output);
  } catch {
    return null;
  }

  if (!isRecord(value) || !Array.isArray(value.pins)) return null;
  const pins = value.pins.flatMap((item): PlacePin[] => {
    if (!isRecord(item)) return [];
    const { label, latitude, longitude, address, distance_m } = item;
    if (typeof label !== "string" || typeof latitude !== "number" || typeof longitude !== "number") return [];
    return [{ label, latitude, longitude, address: typeof address === "string" ? address : null, distance_m: typeof distance_m === "number" ? distance_m : null }];
  });
  return pins.length ? { title: text(value.title), pins } : null;
}

/// What a pin says under its name: its address and how far it is.
export function pinDetail(pin: PlacePin): string | null {
  const away = pin.distance_m === null ? null
    : pin.distance_m < 1000 ? `${Math.round(pin.distance_m / 10) * 10} m` : `${(pin.distance_m / 1000).toFixed(1)} km`;
  return [pin.address, away].filter(part => part !== null).join(" · ") || null;
}

/// Whether the result of a call says it lacked the phone's location, if the
/// phone does not share it.
export function wantsLocation(name: string, success: boolean): boolean {
  return name === "get_location" || (!success && (name === "open_maps" || name === "place_save"));
}

const MAIL_APPS: readonly MailApp[] = ["gmail", "outlook", "fastmail"];

function isMailApp(value: unknown): value is MailApp {
  return MAIL_APPS.some(app => app === value);
}

function isRecord(value: unknown): value is Record<string, unknown> {
  return typeof value === "object" && value !== null && !Array.isArray(value);
}

function text(value: unknown): string {
  return typeof value === "string" ? value : "";
}

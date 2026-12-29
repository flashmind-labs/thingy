// What the cards of an OpenUI `Cards` say, worked out from what the assistant wrote.

/// The way a picture sits on a card.
export type Look = "product" | "wide" | "poster";

/// A card, ready to draw. Lines the assistant gave nothing for are null.
export interface Pick {
  kind: "product" | "place" | "media" | "event";
  title: string;
  image: string | null;
  /// The muted line under the title; a product's shop, over it.
  subtitle: string | null;
  facts: string[];
  /// A line of its own: a price, today's hours, or when it is.
  status: { text: string; was: string | null; tone: "plain" | "strong" | "open" } | null;
  /// The rating, reviews and why to pick it.
  meta: string | null;
  /// Its day, on the picture.
  day: { name: string; number: string } | null;
  at: { lat: number; lng: number } | null;
  /// Where a click goes instead of the page.
  opens: string | null;
  /// The button under it.
  action: { label: string; url: string } | null;
}

interface Written<Details> { title: string; url: string; details?: Details }
interface Rated { image?: string; rating?: number; reviews?: number; note?: string }
interface Described extends Rated { subtitle?: string; facts?: string[] }

const MAX_FACTS = 3;

const said = (text: string | undefined): string | null => text?.trim() || null;

function meta({ rating, reviews, note }: Rated): string | null {
  const rated = rating !== undefined && rating >= 0 && rating <= 5
    ? `${rating.toFixed(1)} \u2605${reviews ? ` (${new Intl.NumberFormat("en-US").format(reviews)})` : ""}`
    : null;
  return [rated, said(note)].filter(part => part !== null).join(" \u00b7 ") || null;
}

function described(title: string, details: Described) {
  return {
    title,
    image: said(details.image),
    subtitle: said(details.subtitle),
    facts: (details.facts ?? []).map(fact => fact.trim()).filter(Boolean).slice(0, MAX_FACTS),
    meta: meta(details),
  };
}

const PLAIN = { status: null, day: null, at: null, opens: null, action: null } as const;

/// `amount` as money, or null without a currency to read it in.
function money(amount: number | undefined, currency: string | undefined): string | null {
  const code = currency?.trim().toUpperCase() ?? "";
  if (amount === undefined || !(amount > 0) || !/^[A-Z]{3}$/.test(code)) return null;
  const whole = Number.isInteger(amount) ? { minimumFractionDigits: 0 } : {};
  return new Intl.NumberFormat("en-US", { style: "currency", currency: code, ...whole }).format(amount);
}

export function productPick({ title, url, details = {} }: Written<Rated & { store?: string; price?: number; was?: number; currency?: string }>): Pick {
  const price = money(details.price, details.currency);
  const was = price && details.was !== undefined && details.price !== undefined && details.was > details.price ? money(details.was, details.currency) : null;
  return {
    ...PLAIN,
    ...described(title, details),
    kind: "product",
    subtitle: said(details.store) ?? site(url),
    status: price ? { text: price, was, tone: "strong" } : { text: "See price on the site", was: null, tone: "plain" },
  };
}

function site(url: string): string | null {
  try { return new URL(url).hostname.replace(/^www\./, ""); } catch { return null; }
}

export function placePick({ title, details = {} }: Written<Described & { address?: string; lat?: number; lng?: number; hours?: string; open?: boolean; booking?: string }>): Pick {
  const { lat, lng, open } = details;
  const address = said(details.address), booking = said(details.booking);
  const at = lat !== undefined && lng !== undefined ? { lat, lng } : null;
  const hours = said(details.hours) ?? (open === undefined ? null : open ? "Open now" : "Closed now");
  const maps = new URLSearchParams({ q: address ? `${title}, ${address}` : title, ...(at ? { ll: `${at.lat},${at.lng}` } : {}) });
  const base = described(title, details);

  return {
    ...PLAIN,
    ...base,
    kind: "place",
    subtitle: base.subtitle ?? address,
    status: hours ? { text: hours, was: null, tone: open ? "open" : "plain" } : null,
    at,
    opens: `https://maps.apple.com/?${maps}`,
    action: booking ? { label: "Book", url: booking } : null,
  };
}

export function mediaPick({ title, details = {} }: Written<Described & { year?: number; creator?: string; watch?: string; watchUrl?: string }>): Pick {
  const base = described(title, details);
  const watch = said(details.watch), watchUrl = said(details.watchUrl);

  return {
    ...PLAIN,
    ...base,
    kind: "media",
    subtitle: base.subtitle ?? ([details.year?.toString() ?? null, said(details.creator)].filter(part => part !== null).join(" \u00b7 ") || null),
    status: watch && !watchUrl ? { text: `On ${watch}`, was: null, tone: "plain" } : null,
    action: watchUrl ? { label: watch ? `Open ${watch}` : "Watch", url: watchUrl } : null,
  };
}

export function eventPick({ title, details = {} }: Written<Described & { start?: string; venue?: string; tickets?: string }>): Pick {
  const base = described(title, details);
  const when = eventTime(details.start), tickets = said(details.tickets);

  return {
    ...PLAIN,
    ...base,
    kind: "event",
    subtitle: base.subtitle ?? said(details.venue),
    status: when ? { text: when.text, was: null, tone: "plain" } : null,
    day: when?.day ?? null,
    action: tickets ? { label: "Tickets", url: tickets } : null,
  };
}

/// When an event starts, in its own time whatever the reader's: the clock where it takes place.
function eventTime(start: string | undefined): { text: string; day: { name: string; number: string } } | null {
  const parts = /^(\d{4})-(\d{2})-(\d{2})(?:T(\d{2}):(\d{2}))?/.exec(start ?? "");
  if (!parts) return null;
  const [year, month, day] = [Number(parts[1]), Number(parts[2]), Number(parts[3])];
  const date = new Date(Date.UTC(year, month - 1, day));
  if (date.getUTCMonth() !== month - 1 || date.getUTCDate() !== day) return null;
  const write = (options: Intl.DateTimeFormatOptions) => date.toLocaleDateString("en-GB", { ...options, timeZone: "UTC" });
  const text = write({ weekday: "short", day: "numeric", month: "short" });
  return { text: parts[4] ? `${text}, ${parts[4]}:${parts[5]}` : text, day: { name: write({ weekday: "short" }), number: String(day) } };
}

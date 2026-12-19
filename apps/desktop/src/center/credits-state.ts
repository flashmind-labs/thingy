// What the header's balance pill shows of the assistant's OpenRouter credits
// (GetCredits), written as Beep writes them: whole dollars in the pill, cents
// in its popover.

/// The server's answer: each amount in USD, null when it cannot say.
export interface Credits {
  remaining: number | null;
  used: number | null;
  total: number | null;
}

/// The pill hides without a balance: no key on the server, a server too old
/// to answer, or a failed read.
export type Balance =
  | { kind: "hidden" }
  | { kind: "shown"; short: string; remaining: string; used: string | null; total: string | null };

export const HIDDEN: Balance = { kind: "hidden" };

/// How often the pill reads again while the window shows, besides after each turn.
export const REFRESH_MS = 5 * 60_000;
/// How long after a chat changes the pill reads again, so OpenRouter has
/// counted the turn that just ended.
export const AFTER_TURN_MS = 5000;

export function balance(credits: Credits | null): Balance {
  const remaining = amount(credits?.remaining ?? null);
  if (!credits || remaining === null) return HIDDEN;
  const used = amount(credits.used), total = amount(credits.total);
  return { kind: "shown", short: dollars(remaining, 0), remaining: dollars(remaining, 2), used: used === null ? null : dollars(used, 2), total: total === null ? null : dollars(total, 2) };
}

/// "$622" or "$622.32", rounded half away from zero; never "-$0".
export function dollars(usd: number, places: 0 | 2) {
  const scale = 10 ** places;
  const rounded = Math.sign(usd) * Math.round(Math.abs(usd) * scale) / scale;
  const sign = rounded < 0 ? "-" : "";
  return `${sign}$${Math.abs(rounded).toFixed(places)}`;
}

/// "OpenRouter credits: $622.32 left", for the pill's label.
export function pillLabel(shown: Extract<Balance, { kind: "shown" }>) {
  return `OpenRouter credits: ${shown.remaining} left`;
}

/// "$377.68 used · $1000.00 total", or the part the server knows.
export function spentLine(shown: Extract<Balance, { kind: "shown" }>) {
  return [shown.used && `${shown.used} used`, shown.total && `${shown.total} total`].filter(Boolean).join(" · ");
}

/// "as of 4 min ago".
export function asOf(at: number, now: number) {
  const min = Math.max(0, Math.floor((now - at) / 60_000));
  if (min < 1) return "as of just now";
  if (min < 60) return `as of ${min} min ago`;
  const hours = Math.floor(min / 60);
  return hours < 24 ? `as of ${hours} h ago` : `as of ${Math.floor(hours / 24)} d ago`;
}

function amount(value: number | null) {
  return typeof value === "number" && Number.isFinite(value) ? value : null;
}

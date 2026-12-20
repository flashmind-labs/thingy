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

/// Where the popover's shortcut goes: OpenRouter's page to add credits.
export const CREDITS_PAGE = "https://openrouter.ai/settings/credits";

/// The server's GetUsageDetails answer: what its key spent and what the open
/// chat cost. Null from a server too old to say.
export interface UsageDetails {
  account: AccountSpend;
  chat: UsageTotals | null;
  background: UsageTotals | null;
  last_reply: UsageTotals | null;
  /// The providers OpenRouter sent the last reply's calls to; empty when none was recorded.
  served_by: string[];
  /// The providers that served the chat's background work; empty when none was recorded.
  background_served_by: string[];
  /// The user's calls over the last 24 hours by model, live, background and memory
  /// search included.
  served_last_day: ModelServed[];
}

/// Who served one model's calls (ModelServed).
export interface ModelServed {
  model: string;
  /// Most calls first.
  hosts: { provider: string; calls: number }[];
  calls: number;
  last: string | null;
}

/// How many models the last 24 hours list before folding the rest into one line.
const SERVED_SHOWN = 5;

/// USD the server's OpenRouter key spent, each null when OpenRouter does not say.
export interface AccountSpend {
  today: number | null;
  week: number | null;
  month: number | null;
  total: number | null;
}

export interface UsageTotals {
  calls: number;
  input_tokens: number;
  output_tokens: number;
  cached_tokens: number;
  cache_write_tokens: number;
  /// Null when the provider did not report reasoning.
  reasoning_tokens: number | null;
  cost: number;
}

/// One line of the popover: a label and its value, with an aside in grey.
export interface UsageRow {
  label: string;
  value: string;
  aside: string | null;
}

/// A titled group of rows: Account, This chat or Last reply.
export interface UsageSection {
  title: "Account" | "This chat" | "Last reply" | "Last 24 hours";
  rows: UsageRow[];
}

/// The popover's sections, leaving out those with nothing known.
export function usageSections(details: UsageDetails | null): UsageSection[] {
  if (!details) return [];
  const sections: UsageSection[] = [];
  const account = accountRows(details.account);
  if (account.length) sections.push({ title: "Account", rows: account });

  if (details.chat) {
    const rows = totalsRows(details.chat);
    const upkeep = details.background;
    if (upkeep) rows.push({ label: "Background", value: cost(upkeep.cost), aside: `${calls(upkeep.calls)}, ${tokens(upkeep.input_tokens + upkeep.output_tokens)} tokens` });
    const upkeepHosts = details.background_served_by;
    if (upkeep && upkeepHosts.length) rows.push({ label: "Background served by", value: upkeepHosts.join(", "), aside: null });
    sections.push({ title: "This chat", rows });
  }

  if (details.last_reply) {
    const rows = totalsRows(details.last_reply);
    const served = details.served_by;
    if (served.length) rows.push({ label: "Served by", value: served.join(", "), aside: null });
    sections.push({ title: "Last reply", rows });
  }

  const served = servedRows(details.served_last_day);
  if (served.length) sections.push({ title: "Last 24 hours", rows: served });
  return sections;
}

/// One row per model with its hosts, the busiest models first, the rest folded into one row.
function servedRows(served: readonly ModelServed[]): UsageRow[] {
  const rows = served.slice(0, SERVED_SHOWN).map((model): UsageRow => ({
    label: model.model,
    value: model.hosts.map(host => `${host.provider} ${host.calls}`).join(", "),
    aside: calls(model.calls),
  }));
  const rest = served.slice(SERVED_SHOWN);
  if (rest.length) rows.push({ label: `${rest.length} more ${rest.length === 1 ? "model" : "models"}`, value: calls(rest.reduce((n, model) => n + model.calls, 0)), aside: null });
  return rows;
}

function accountRows(spend: AccountSpend): UsageRow[] {
  const rows: Array<[string, number | null]> = [["Today", spend.today], ["This week", spend.week], ["This month", spend.month], ["Total spent", spend.total]];
  return rows.flatMap(([label, usd]) => {
    const known = amount(usd);
    return known === null ? [] : [{ label, value: cost(known), aside: null }];
  });
}

function totalsRows(totals: UsageTotals): UsageRow[] {
  const reasoning = totals.reasoning_tokens;
  return [
    { label: "Cost", value: cost(totals.cost), aside: calls(totals.calls) },
    { label: "Input", value: tokens(totals.input_tokens), aside: totals.cached_tokens > 0 ? `${tokens(totals.cached_tokens)} cached` : null },
    { label: "Output", value: tokens(totals.output_tokens), aside: reasoning !== null && reasoning > 0 ? `${tokens(reasoning)} reasoning` : null },
  ];
}

/// "1 call", "12 calls".
export function calls(n: number) {
  return n === 1 ? "1 call" : `${n} calls`;
}

/// "950", "12.3k", "123k", "1.2M": one decimal below a hundred of a unit.
export function tokens(n: number) {
  const units: Array<[number, string]> = [[1e9, "B"], [1e6, "M"], [1e3, "k"]];
  for (const [size, unit] of units) {
    if (Math.abs(n) < size) continue;
    const scaled = n / size;
    const shown = Math.abs(scaled) < 100 ? (Math.round(scaled * 10) / 10).toString() : Math.round(scaled).toString();
    return `${shown}${unit}`;
  }
  return Math.round(n).toString();
}

/// "$0.042", "$1.23", "$0.0004": cents from ten cents up, two significant
/// digits below; "$0" for nothing.
export function cost(usd: number) {
  if (!Number.isFinite(usd) || usd === 0) return "$0";
  if (Math.abs(usd) >= 0.1) return dollars(usd, 2);
  const places = Math.min(6, Math.max(2, 1 - Math.floor(Math.log10(Math.abs(usd)))));
  const sign = usd < 0 ? "-" : "";
  return `${sign}$${Number(Math.abs(usd).toFixed(places)).toString()}`;
}

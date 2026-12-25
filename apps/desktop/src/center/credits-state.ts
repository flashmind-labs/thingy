// What the header's balance pill shows of the assistant's OpenRouter credits,
// ElevenLabs character quota, and connected ChatGPT plan (GetCredits), written
// as Beep writes them: whole dollars and compact counts in the pill, full
// details in its popover.

/// ElevenLabs subscription character quota.
export interface ElevenLabsCredits {
  used: number;
  limit: number;
  resets_at: number | null;
  tier: string | null;
}

/// Connected ChatGPT plan and Thingy-tracked token usage.
export interface ChatGptPlanSummary {
  connected?: boolean;
  plan: string | null;
  email: string | null;
  tokens_today: number;
  tokens_week: number;
  calls_today: number;
  calls_week: number;
  usage_url: string;
}

/// The server's answer: each amount in USD, null when it cannot say.
export interface Credits {
  remaining: number | null;
  used: number | null;
  total: number | null;
  elevenlabs?: ElevenLabsCredits | null;
  chatgpt?: ChatGptPlanSummary | null;
  google_usage_url?: string | null;
}

/// The pill hides without a balance: no key on the server, a server too old
/// to answer, or a failed read.
export type Balance =
  | { kind: "hidden" }
  | { kind: "shown"; short: string; remaining: string; used: string | null; total: string | null };

export type ShownBalance = Extract<Balance, { kind: "shown" }>;

/// Combined top-bar usage state across OpenRouter, ElevenLabs, and ChatGPT.
export interface UsagePillState {
  openrouter: ShownBalance | null;
  elevenlabs: ElevenLabsCredits | null;
  chatgpt: ChatGptPlanSummary | null;
  googleUsageUrl: string | null;
  visible: boolean;
  ariaLabel: string;
  dialogLabel: string;
}

export const HIDDEN: Balance = { kind: "hidden" };
export const EMPTY_PILL: UsagePillState = {
  openrouter: null,
  elevenlabs: null,
  chatgpt: null,
  googleUsageUrl: null,
  visible: false,
  ariaLabel: "",
  dialogLabel: "Usage and credits",
};

/// Above this much used, a quota bar turns amber (matching Beep).
export const WARN_USED = 70;

const HOUR_MIN = 60;
const DAY_MIN = 24 * HOUR_MIN;
const COMPACT = new Intl.NumberFormat("en", { notation: "compact", maximumSignificantDigits: 3 });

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

/// Normalizes a server `Credits` response into the header pill's view state.
export function usagePillState(credits: Credits | null): UsagePillState {
  if (!credits) return EMPTY_PILL;
  const shown = balance(credits);
  const openrouter = shown.kind === "shown" ? shown : null;
  const elevenlabs = validElevenLabs(credits.elevenlabs ?? null);
  const chatgpt = credits.chatgpt ?? null;
  const googleUsageUrl = credits.google_usage_url?.trim() || null;
  const visible = openrouter !== null || elevenlabs !== null || chatgpt !== null || googleUsageUrl !== null;
  if (!visible) return EMPTY_PILL;

  const parts: string[] = [];
  if (openrouter) parts.push(pillLabel(openrouter));
  if (elevenlabs) parts.push(`ElevenLabs: ${charactersLeft(elevenlabs)} left`);
  if (!openrouter && !elevenlabs && chatgpt) parts.push(chatGptPlanLabel(chatgpt.plan));
  if (!openrouter && !elevenlabs && !chatgpt && googleUsageUrl) parts.push("Google AI");

  const dialogLabel = openrouter && !elevenlabs && !chatgpt && !googleUsageUrl ? "OpenRouter credits" : "Usage and credits";
  return { openrouter, elevenlabs, chatgpt, googleUsageUrl, visible, ariaLabel: parts.join(" · "), dialogLabel };
}

function validElevenLabs(value: ElevenLabsCredits | null): ElevenLabsCredits | null {
  if (!value) return null;
  if (!Number.isFinite(value.used) || !Number.isFinite(value.limit)) return null;
  if (value.limit <= 0) return null;
  return value;
}

/// Share of ElevenLabs characters used, 0 to 100, rounded.
export function charactersUsed(el: ElevenLabsCredits): number {
  return el.limit > 0
    ? Math.round(Math.min(100, Math.max(0, (el.used / el.limit) * 100)))
    : 0;
}

/// ElevenLabs characters left, compact like Beep: "33.7K".
export function charactersLeft(el: ElevenLabsCredits): string {
  return COMPACT.format(Math.max(0, el.limit - el.used));
}

/// "in 12d 3h" or "in 45m", from Unix seconds.
export function resetName(atUnixSec: number, nowMs: number): string {
  const min = Math.max(1, Math.ceil((atUnixSec * 1000 - nowMs) / 60_000));
  const days = Math.floor(min / DAY_MIN);
  const hours = Math.floor((min % DAY_MIN) / HOUR_MIN);
  const mins = min % HOUR_MIN;
  const parts: [number, string][] = days > 0 ? [[days, "d"], [hours, "h"]] : hours > 0 ? [[hours, "h"], [mins, "m"]] : [[mins, "m"]];
  return `in ${parts.filter(([n]) => n > 0).map(([n, unit]) => `${n}${unit}`).join(" ")}`;
}

/// "ElevenLabs: 33,700 of 100,000 characters left · resets in 12d".
export function elevenLabsTitle(el: ElevenLabsCredits, nowMs: number): string {
  const left = Math.max(0, el.limit - el.used).toLocaleString("en");
  const reset = el.resets_at !== null ? ` · resets ${resetName(el.resets_at, nowMs)}` : "";
  return `ElevenLabs: ${left} of ${el.limit.toLocaleString("en")} characters left${reset}`;
}

/// "ChatGPT Pro" for `pro`, "ChatGPT" when plan is unknown.
export function chatGptPlanLabel(plan: string | null): string {
  if (!plan) return "ChatGPT";
  const word = plan.replace(/[_-]+/g, " ").replace(/\b\w/g, c => c.toUpperCase());
  return `ChatGPT ${word}`;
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

/// One row per model with its calls, the busiest models first, the rest folded into one row.
function servedRows(served: readonly ModelServed[]): UsageRow[] {
  const rows = served.slice(0, SERVED_SHOWN).map((model): UsageRow => ({ label: model.model, value: calls(model.calls), aside: null }));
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

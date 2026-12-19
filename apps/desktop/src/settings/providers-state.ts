// Settings > Models > Providers (GetProviderRouting): how calls to the chat
// model pick among OpenRouter's providers. The options follow Beep's flsh
// routing settings, with provider lists added.

export const QUANTIZATIONS = ["int4", "int8", "fp4", "fp6", "fp8", "fp16", "bf16", "fp32", "unknown"] as const;
export type Quantization = (typeof QUANTIZATIONS)[number];
export const SORTS = ["price", "throughput", "latency"] as const;
export type Sort = (typeof SORTS)[number];

/// What SetProviderRouting takes (ProviderRouting). Null or empty is OpenRouter's own default.
export interface ProviderRouting {
  zdr: boolean | null;
  quantizations: Quantization[];
  sort: Sort | null;
  allow_fallbacks: boolean | null;
  /// Tried first, in this order.
  order: string[];
  /// The only ones allowed; empty means any.
  only: string[];
  ignore: string[];
}

/// What GetProviderRouting answers (ProviderRoutingSettings).
export interface ProviderRoutingSettings {
  /// The chat model's OpenRouter id.
  model: string;
  routing: ProviderRouting;
  /// The server's routing, which `routing` is until the user saves their own.
  server: ProviderRouting;
  saved: boolean;
}

/// One OpenRouter endpoint of the chat model (ModelEndpoint).
export interface ModelEndpoint {
  provider: string;
  tag: string;
  /// As OpenRouter writes it, such as fp8, mxfp4 or unknown.
  quantization: string;
  tools: boolean;
  /// Null when OpenRouter's zero data retention list could not be read.
  zdr: boolean | null;
  input_price: number | null;
  output_price: number | null;
  uptime: number | null;
  context_length: number | null;
}

/// How one provider stands in the routing.
export type ProviderRole = "any" | "preferred" | "only" | "ignored";

/// One provider of the chat model with its endpoints taken together.
export interface ProviderRow {
  provider: string;
  /// The precisions its endpoints serve at, in OpenRouter's words.
  quantizations: string[];
  /// Its cheapest endpoint, USD per million tokens.
  input_price: number | null;
  output_price: number | null;
  /// Its best endpoint's uptime over the last day, in percent.
  uptime: number | null;
  /// Some endpoint keeps no prompts; null when unknown.
  zdr: boolean | null;
  /// Endpoints the routing lets calls go to, of all of them.
  passing: number;
  total: number;
  /// Why none passes; null when one does.
  blocked: string | null;
}

/// Why calls to the chat model never reach `endpoint` under `routing`; null when they can.
export function blockedBy(endpoint: ModelEndpoint, routing: ProviderRouting): string | null {
  if (routing.ignore.includes(endpoint.provider)) return "Ignored";
  if (routing.only.length && !routing.only.includes(endpoint.provider)) return "Not allowed";
  if (!endpoint.tools) return "No tool calls";
  if (routing.zdr === true && endpoint.zdr === false) return "Keeps prompts";
  if (routing.quantizations.length && !routing.quantizations.some(q => q === endpoint.quantization)) return `${endpoint.quantization} not allowed`;
  return null;
}

/// The endpoints grouped by provider: the preferred ones first in their order, then by name.
export function providerRows(endpoints: readonly ModelEndpoint[], routing: ProviderRouting): ProviderRow[] {
  const groups = new Map<string, ModelEndpoint[]>();
  for (const endpoint of endpoints) groups.set(endpoint.provider, [...(groups.get(endpoint.provider) ?? []), endpoint]);

  const rows = [...groups].map(([provider, list]): ProviderRow => {
    const reasons = list.map(endpoint => blockedBy(endpoint, routing));
    const passing = reasons.filter(reason => reason === null).length;
    const zdr = list.some(e => e.zdr === true) ? true : list.every(e => e.zdr === false) ? false : null;
    return {
      provider,
      quantizations: [...new Set(list.map(e => e.quantization))],
      input_price: least(list.map(e => e.input_price)),
      output_price: least(list.map(e => e.output_price)),
      uptime: most(list.map(e => e.uptime)),
      zdr,
      passing,
      total: list.length,
      blocked: passing ? null : reasons.find(reason => reason !== null) ?? null,
    };
  });

  const rank = (row: ProviderRow) => {
    const at = routing.order.indexOf(row.provider);
    return at < 0 ? routing.order.length : at;
  };
  return rows.sort((a, b) => rank(a) - rank(b) || a.provider.localeCompare(b.provider));
}

/// How `provider` stands in `routing`.
export function roleOf(routing: ProviderRouting, provider: string): ProviderRole {
  if (routing.ignore.includes(provider)) return "ignored";
  if (routing.only.includes(provider)) return "only";
  if (routing.order.includes(provider)) return "preferred";
  return "any";
}

/// `routing` with `provider` put in `role`, out of the lists of the others.
/// Allowed providers are also tried first, so `only` keeps it in the order.
export function withRole(routing: ProviderRouting, provider: string, role: ProviderRole): ProviderRouting {
  const without = (list: string[]) => list.filter(p => p !== provider);
  const order = role === "preferred" || role === "only" ? (routing.order.includes(provider) ? routing.order : [...routing.order, provider]) : without(routing.order);
  return {
    ...routing,
    order,
    only: role === "only" ? [...without(routing.only), provider] : without(routing.only),
    ignore: role === "ignored" ? [...without(routing.ignore), provider] : without(routing.ignore),
  };
}

/// `routing` with `provider` moved one place earlier (-1) or later (1) in the order.
export function moved(routing: ProviderRouting, provider: string, by: -1 | 1): ProviderRouting {
  const order = [...routing.order];
  const at = order.indexOf(provider);
  const to = at + by;
  if (at < 0 || to < 0 || to >= order.length) return routing;
  [order[at], order[to]] = [order[to] as string, order[at] as string];
  return { ...routing, order };
}

/// The quantizations with `q` turned on or off, in Beep's order.
export function toggleQuantization(routing: ProviderRouting, q: Quantization): Quantization[] {
  return routing.quantizations.includes(q) ? routing.quantizations.filter(x => x !== q) : QUANTIZATIONS.filter(x => x === q || routing.quantizations.includes(x));
}

/// Why `routing` cannot be saved; "" when it can. The server checks the same.
export function routingProblem(routing: ProviderRouting): string {
  const both = routing.only.find(p => routing.ignore.includes(p));
  if (both) return `${both} cannot be both allowed and ignored.`;
  if (routing.only.length && !routing.only.some(p => !routing.ignore.includes(p))) return "Allow at least one provider.";
  return "";
}

/// Whether `draft` differs from `saved`, list order of quantizations aside.
export function routingChanged(saved: ProviderRouting, draft: ProviderRouting): boolean {
  return JSON.stringify(normal(saved)) !== JSON.stringify(normal(draft));
}

/// "3 of 12 endpoints can serve the chat model".
export function passingLine(rows: readonly ProviderRow[]): string {
  const total = rows.reduce((n, row) => n + row.total, 0);
  const passing = rows.reduce((n, row) => n + row.passing, 0);
  if (!total) return "OpenRouter lists no endpoint for this model.";
  if (!passing) return `None of ${total} endpoints passes these filters: calls to the chat model would fail.`;
  return `${passing} of ${total} endpoints pass these filters.`;
}

function normal(routing: ProviderRouting): ProviderRouting {
  return { ...routing, quantizations: QUANTIZATIONS.filter(q => routing.quantizations.includes(q)) };
}

function least(values: (number | null)[]): number | null {
  const known = values.filter((v): v is number => v !== null);
  return known.length ? Math.min(...known) : null;
}

function most(values: (number | null)[]): number | null {
  const known = values.filter((v): v is number => v !== null);
  return known.length ? Math.max(...known) : null;
}

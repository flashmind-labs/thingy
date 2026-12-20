// Settings > Models: which model each job uses (ListRoutedModels) and, per
// model, which OpenRouter hosts may run it (GetProviderRouting). Routing
// belongs to the model, so jobs on one model share it.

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
  /// The model's OpenRouter id.
  model: string;
  routing: ProviderRouting;
  /// The server's routing, which `routing` is until the user saves their own.
  server: ProviderRouting;
  saved: boolean;
}

/// One OpenRouter endpoint of a model (ModelEndpoint).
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

/// What a job is (ModelPurpose).
export type ModelPurpose = "chat" | "live" | "background" | "embeddings" | "unknown";

/// One job and the model it runs on (RoutedModel).
export interface RoutedModel {
  purpose: ModelPurpose;
  /// Such as "Chat" or "Memory keeper".
  label: string;
  model: string;
  /// The model's name; its id when the server knows none.
  name: string;
  /// Its calls send tools, so only endpoints that take them serve it.
  tools: boolean;
}

/// Calls one host served (HostCalls).
export interface HostCalls {
  provider: string;
  calls: number;
}

/// Who served a model's calls over the last 24 hours (ModelServed).
export interface ModelServed {
  model: string;
  /// Most calls first.
  hosts: HostCalls[];
  calls: number;
  /// Who served the latest call.
  last: string | null;
}

/// What ListRoutedModels answers (RoutedModels).
export interface RoutedModels {
  uses: RoutedModel[];
  served: ModelServed[];
}

/// One model's card: its jobs, as tags, and whether any of them sends tools.
export interface ModelCard {
  model: string;
  name: string;
  tags: string[];
  tools: boolean;
}

/// How one host stands in the routing.
export type HostRole = "any" | "preferred" | "only" | "ignored";

/// One endpoint of a model as its card lists it.
export interface HostRow {
  endpoint: ModelEndpoint;
  /// The host's name, with the endpoint's tag when the host has several.
  label: string;
  /// Why the routing keeps calls from it; empty when it passes.
  reasons: string[];
}

/// A card's rows in its three groups.
export interface HostGroups {
  /// Preferred hosts, in the routing's order, passing or not.
  preferred: HostRow[];
  /// Hosts that pass and are not preferred, used only when fallbacks are on.
  passing: HostRow[];
  /// Hosts that do not pass, each with its reasons.
  out: HostRow[];
}

/// The cards, one per model in the order jobs list them. A job's tag is its
/// purpose; background jobs on the background model share one "Background" tag.
export function modelCards(routed: RoutedModels): ModelCard[] {
  const cards = new Map<string, ModelCard>();
  const background = routed.uses.find(use => use.label === "Memory keeper")?.model ?? null;
  for (const use of routed.uses) {
    const tag = tagOf(use, background);
    const card = cards.get(use.model);
    if (!card) cards.set(use.model, { model: use.model, name: use.name, tags: [tag], tools: use.tools });
    else cards.set(use.model, { ...card, tags: card.tags.includes(tag) ? card.tags : [...card.tags, tag], tools: card.tools || use.tools });
  }
  return [...cards.values()];
}

function tagOf(use: RoutedModel, background: string | null): string {
  switch (use.purpose) {
    case "chat": return "Chat";
    case "live": return "Live voice";
    case "embeddings": return "Memory search";
    case "background": return use.model === background ? "Background" : use.label;
    case "unknown": return use.label;
  }
}

/// Who served `model` last over the last 24 hours, or null.
export function lastHost(routed: RoutedModels | null, model: string): string | null {
  return routed?.served.find(served => served.model === model)?.last ?? null;
}

/// Why calls to a model never reach `endpoint` under `routing`; empty when they can.
/// `tools` is whether the model's jobs send tools.
export function whyOut(endpoint: ModelEndpoint, routing: ProviderRouting, tools: boolean): string[] {
  const reasons: string[] = [];
  if (routing.ignore.includes(endpoint.provider)) reasons.push("Skipped");
  if (routing.only.length && !routing.only.includes(endpoint.provider)) reasons.push("Not in Only");
  if (tools && !endpoint.tools) reasons.push("No tool calls");
  if (routing.quantizations.length && !routing.quantizations.some(q => q === endpoint.quantization)) {
    reasons.push(endpoint.quantization === "unknown" ? "precision unknown" : endpoint.quantization);
  }
  if (routing.zdr === true && endpoint.zdr === false) reasons.push("keeps data");
  return reasons;
}

/// The reasons as one line, such as "fp4, keeps data" or "Precision unknown".
export function reasonLine(reasons: readonly string[]): string {
  const line = reasons.join(", ");
  return /^[a-z]+\d/.test(line) ? line : line.charAt(0).toUpperCase() + line.slice(1);
}

/// The endpoints in their groups. Preferred ones keep the routing's order; the
/// others are sorted by price, uptime or name as the routing sorts.
export function hostGroups(endpoints: readonly ModelEndpoint[], routing: ProviderRouting, tools: boolean): HostGroups {
  const perHost = new Map<string, number>();
  for (const e of endpoints) perHost.set(e.provider, (perHost.get(e.provider) ?? 0) + 1);
  const rows = endpoints.map((endpoint): HostRow => ({
    endpoint,
    label: (perHost.get(endpoint.provider) ?? 0) > 1 ? `${endpoint.provider} (${endpoint.tag})` : endpoint.provider,
    reasons: whyOut(endpoint, routing, tools),
  }));

  const rank = (row: HostRow) => routing.order.indexOf(row.endpoint.provider);
  const preferred = rows.filter(row => rank(row) >= 0).sort((a, b) => rank(a) - rank(b) || a.label.localeCompare(b.label));
  const rest = rows.filter(row => rank(row) < 0).sort(byRoutingSort(routing.sort));
  return {
    preferred,
    passing: rest.filter(row => !row.reasons.length),
    out: rest.filter(row => row.reasons.length > 0),
  };
}

function byRoutingSort(sort: Sort | null): (a: HostRow, b: HostRow) => number {
  const name = (a: HostRow, b: HostRow) => a.label.localeCompare(b.label);
  const price = (row: HostRow) => row.endpoint.input_price ?? Number.POSITIVE_INFINITY;
  const uptime = (row: HostRow) => row.endpoint.uptime ?? -1;
  if (sort === "price") return (a, b) => price(a) - price(b) || name(a, b);
  if (sort === "throughput" || sort === "latency") return (a, b) => uptime(b) - uptime(a) || name(a, b);
  return name;
}

/// How `provider` stands in `routing`.
export function roleOf(routing: ProviderRouting, provider: string): HostRole {
  if (routing.ignore.includes(provider)) return "ignored";
  if (routing.only.includes(provider)) return "only";
  if (routing.order.includes(provider)) return "preferred";
  return "any";
}

/// `routing` with `provider` put in `role`: Prefer adds it to the order, Only to
/// `only` (and the order, so it is tried first), Skip to `ignore`, Any to none.
export function withRole(routing: ProviderRouting, provider: string, role: HostRole): ProviderRouting {
  const without = (list: string[]) => list.filter(p => p !== provider);
  const order = role === "preferred" || role === "only" ? (routing.order.includes(provider) ? routing.order : [...routing.order, provider]) : without(routing.order);
  return {
    ...routing,
    order,
    only: role === "only" ? [...without(routing.only), provider] : without(routing.only),
    ignore: role === "ignored" ? [...without(routing.ignore), provider] : without(routing.ignore),
  };
}

/// `routing` with `provider` moved to place `to` in the order, as a drag drops it.
export function reordered(routing: ProviderRouting, provider: string, to: number): ProviderRouting {
  const order = routing.order.filter(p => p !== provider);
  if (order.length === routing.order.length) return routing;
  order.splice(Math.max(0, Math.min(to, order.length)), 0, provider);
  return { ...routing, order };
}

/// The quantizations with `q` turned on or off, in Beep's order.
export function toggleQuantization(routing: ProviderRouting, q: Quantization): Quantization[] {
  return routing.quantizations.includes(q) ? routing.quantizations.filter(x => x !== q) : QUANTIZATIONS.filter(x => x === q || routing.quantizations.includes(x));
}

/// Why `routing` cannot be saved; "" when it can. The server checks the same.
export function routingProblem(routing: ProviderRouting): string {
  const both = routing.only.find(p => routing.ignore.includes(p));
  if (both) return `${both} cannot be both in Only and skipped.`;
  return "";
}

/// The card header: how many hosts pass, and the routing in a few words, such as
/// "fp8 or better · zero retention · Cohere, then Parasail · fallbacks off".
export function summary(groups: HostGroups, routing: ProviderRouting): { count: string; detail: string } {
  const total = groups.preferred.length + groups.passing.length + groups.out.length;
  const passing = groups.preferred.filter(row => !row.reasons.length).length + groups.passing.length;
  const count = total === 0 ? "No hosts listed" : `${passing} of ${total} ${total === 1 ? "host passes" : "hosts pass"}`;
  const parts = [precisionLine(routing.quantizations)];
  if (routing.zdr === true) parts.push("zero retention");
  if (routing.only.length) parts.push(`only ${listLine(routing.only, "or")}`);
  if (routing.order.length) parts.push(routing.order.join(", then "));
  if (routing.sort) parts.push(`by ${routing.sort === "throughput" ? "speed" : routing.sort}`);
  if (routing.allow_fallbacks === false) parts.push("fallbacks off");
  if (routing.ignore.length) parts.push(`skips ${listLine(routing.ignore, "and")}`);
  return { count, detail: parts.join(" · ") };
}

/// The allowed precisions in words: "any precision", "fp8 or better", or a list.
export function precisionLine(quantizations: readonly Quantization[]): string {
  if (!quantizations.length) return "any precision";
  const floats: readonly Quantization[] = ["fp4", "fp6", "fp8", "fp16", "bf16", "fp32"];
  const known = QUANTIZATIONS.filter(q => q !== "unknown" && quantizations.includes(q));
  const first = known[0];
  const better = first === undefined ? [] : floats.slice(floats.indexOf(first));
  if (first !== undefined && floats.includes(first) && better.length > 1 && better.join() === known.join()) return quantizations.includes("unknown") ? `${first} or better, or unknown` : `${first} or better`;
  return quantizations.join(", ");
}

function listLine(names: readonly string[], joiner: "and" | "or"): string {
  if (names.length <= 2) return names.join(` ${joiner} `);
  return `${names.slice(0, -1).join(", ")} ${joiner} ${names[names.length - 1]}`;
}

/// The card footer: "Last 24 h: Cohere 212 calls · Parasail 37 calls · nothing else".
export function servedLine(served: ModelServed | null): string {
  if (!served || !served.hosts.length) return "Last 24 h: no calls.";
  const hosts = served.hosts.map(host => `${host.provider} ${host.calls === 1 ? "1 call" : `${host.calls} calls`}`);
  return `Last 24 h: ${hosts.join(" · ")} · nothing else`;
}

/// The note under a card's header when several jobs share the model.
export function sharedNote(card: ModelCard): string | null {
  if (card.tags.length < 2) return null;
  const jobs = card.tags.length === 2 ? "both jobs" : `all ${card.tags.length} jobs`;
  return `These settings belong to the model, so ${jobs} above share them.`;
}

/// Rows whose host or tag holds `query`, case aside.
export function matching(rows: readonly HostRow[], query: string): HostRow[] {
  const q = query.trim().toLowerCase();
  if (!q) return [...rows];
  return rows.filter(row => row.endpoint.provider.toLowerCase().includes(q) || row.endpoint.tag.toLowerCase().includes(q));
}

/// A price per million tokens, such as "$0.10".
export function perMillion(price: number | null): string {
  if (price === null) return "?";
  if (price === 0) return "free";
  return `$${price < 0.01 ? price.toPrecision(2) : price.toFixed(2)}`;
}

/// An endpoint's retention, as the table shows it.
export function retention(endpoint: ModelEndpoint): string {
  if (endpoint.zdr === null) return "?";
  return endpoint.zdr ? "None" : "Kept";
}

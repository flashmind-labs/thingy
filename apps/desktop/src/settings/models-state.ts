// The models the assistant runs on (GetOwnerModels): what each kind of turn
// runs on, the OpenRouter models Settings lists and searches, and checking an
// id typed in.

/// The turns a model runs (ModelUse).
export type ModelUse = "chat" | "voice";

/// The model one kind of turn runs on (ModelSetting).
export interface ModelSetting {
  /// The OpenRouter id it runs on now.
  model: string;
  /// The server's own pick, used when the owner picked none.
  default: string;
  picked: boolean;
}

/// The assistant's models, and whether this account owns it (OwnerModels).
export interface OwnerModels {
  can_change: boolean;
  chat: ModelSetting;
  voice: ModelSetting;
  /// OpenRouter ids worth trying, fastest first.
  suggested: string[];
}

export const MODEL_USES: readonly { use: ModelUse; title: string; about: string }[] = [
  { use: "chat", title: "Chat model", about: "Typed messages, routines and events" },
  { use: "voice", title: "Live and voice model", about: "Live mode and voice drive, where speed matters most" },
];

/// A row of a model picker: the server's own pick, or an OpenRouter model.
export type ModelChoice =
  | { kind: "default"; model: string }
  | { kind: "model"; model: string };

/// What the picker's select sends for the server's own pick.
export const DEFAULT_CHOICE = "";

/// The rows of `use`'s picker: the server's own first, then the suggested
/// models and a model picked by hand that is not among them.
export function modelChoices(models: OwnerModels, use: ModelUse): ModelChoice[] {
  const setting = models[use];
  const ids = [...models.suggested];
  if (setting.picked && !ids.includes(setting.model)) ids.push(setting.model);
  return [{ kind: "default", model: setting.default }, ...ids.map(model => ({ kind: "model" as const, model }))];
}

/// The select's value for `use`: the picked model, or the server's own.
export function chosen(models: OwnerModels, use: ModelUse): string {
  const setting = models[use];
  return setting.picked ? setting.model : DEFAULT_CHOICE;
}

export function choiceValue(choice: ModelChoice): string {
  return choice.kind === "default" ? DEFAULT_CHOICE : choice.model;
}

export function choiceLabel(choice: ModelChoice): string {
  return choice.kind === "default" ? `Server default (${choice.model})` : choice.model;
}

/// A model id typed in: a `vendor/model` OpenRouter id, or why it is not one.
export type TypedModel = { ok: true; id: string } | { ok: false; error: string };

export function typedModel(text: string): TypedModel {
  const id = text.trim().replace(/^openrouter:/, "");
  if (!id) return { ok: false, error: "Type an OpenRouter model id." };
  if (/\s/.test(id) || !/^[^/]+\/[^/].*$/.test(id)) return { ok: false, error: `"${id}" is not an OpenRouter id, such as vendor/model.` };
  return { ok: true, id };
}

/// One OpenRouter model the owner may pick (ModelChoiceInfo): it writes text and calls tools.
export interface ListedModel {
  id: string;
  name: string;
  context_length: number | null;
  /// USD per million input tokens.
  input_price: number | null;
  /// USD per million output tokens.
  output_price: number | null;
  images: boolean;
  audio: boolean;
  suggested: boolean;
}

/// What ListOwnerModelChoices answers (OwnerModelChoices).
export interface OwnerModelChoices {
  models: ListedModel[];
}

/// The suggested models first, in `suggested`'s order (fastest first), then the rest by name.
export function sortModels(models: readonly ListedModel[], suggested: readonly string[]): ListedModel[] {
  const rank = (model: ListedModel) => {
    const at = suggested.indexOf(model.id);
    return at < 0 ? suggested.length : at;
  };
  return [...models].sort((a, b) => rank(a) - rank(b) || a.name.localeCompare(b.name, "en", { sensitivity: "base" }) || a.id.localeCompare(b.id));
}

/// The models whose id or name holds every word of `query`, in their order.
export function searchModels(models: readonly ListedModel[], query: string): ListedModel[] {
  const words = query.toLowerCase().split(/\s+/).filter(Boolean);
  if (!words.length) return [...models];
  return models.filter(model => {
    const text = `${model.id} ${model.name}`.toLowerCase();
    return words.every(word => text.includes(word));
  });
}

/// A price per million tokens, such as "$0.25" or "free"; "?" when OpenRouter lists none.
export function formatPrice(price: number | null): string {
  if (price === null) return "?";
  if (price === 0) return "free";
  return `$${price < 0.1 ? price.toPrecision(2) : price.toFixed(2)}`;
}

/// A context window, such as "128K" or "1M" tokens.
export function formatContext(tokens: number | null): string {
  if (tokens === null) return "";
  if (tokens >= 1_000_000) return `${Number((tokens / 1_000_000).toFixed(1))}M`;
  return `${Math.round(tokens / 1000)}K`;
}

/// A listed model's details line: price in and out per million, context and what else it reads.
export function modelDetails(model: ListedModel): string {
  const parts = [`${formatPrice(model.input_price)} in, ${formatPrice(model.output_price)} out per M`];
  const context = formatContext(model.context_length);
  if (context) parts.push(`${context} context`);
  const reads = [model.images && "images", model.audio && "audio"].filter((part): part is string => typeof part === "string");
  if (reads.length) parts.push(`reads ${reads.join(" and ")}`);
  return parts.join(" · ");
}

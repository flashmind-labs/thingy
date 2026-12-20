// The models the assistant runs on (GetOwnerModels): what each kind of turn
// runs on, and the options of its searchable picker: the server's own,
// OpenRouter's models that call tools, and an id typed in.

/// The work a model runs (ModelUse): typed chats, spoken turns, or work
/// beside the chats such as the memory keeper.
export type ModelUse = "chat" | "voice" | "background";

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
  /// Null from a server too old to pick it, which Settings then leaves out.
  background: ModelSetting | null;
  /// OpenRouter ids worth trying, fastest first.
  suggested: string[];
}

export const MODEL_USES: readonly { use: ModelUse; title: string; about: string }[] = [
  { use: "chat", title: "Chat", about: "Typed messages, routines and events" },
  { use: "voice", title: "Live voice", about: "Live mode and voice drive, where speed matters most" },
  { use: "background", title: "Background", about: "Memory keeper, event triage and chat reviews" },
];

/// The uses the server lets Settings pick: a server too old for the background pick
/// leaves it out.
export function pickableUses(models: OwnerModels): typeof MODEL_USES {
  return MODEL_USES.filter(({ use }) => use !== "background" || models.background !== null);
}

/// What `use` runs on. Background is only asked for once `pickableUses` lists it; a
/// server without it falls back to the chat's.
export function settingOf(models: OwnerModels, use: ModelUse): ModelSetting {
  return use === "background" ? models.background ?? models.chat : models[use];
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
  /// Among the recommended ones.
  suggested: boolean;
  /// How soon a recommended model starts answering, as measured, in milliseconds.
  first_token_ms: number | null;
}

/// What ListOwnerModelChoices answers (OwnerModelChoices).
export interface OwnerModelChoices {
  models: ListedModel[];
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

/// How many matches a picker lists before asking for more words.
export const SHOWN = 80;

/// An option of a model picker: the server's own model, a listed one, or an id typed in.
export type PickerOption =
  | { kind: "default"; model: string }
  | { kind: "listed"; model: ListedModel }
  | { kind: "typed"; id: string };

/// What a picker's search lists: the options shown, and how many more match.
export interface PickerList {
  options: PickerOption[];
  more: number;
}

/// The options of `use`'s picker for `query`. With no query: the server's own first,
/// then every listed model (the suggested ones first, as the server sorts them). A
/// query lists the matches, and an OpenRouter id that matches none exactly last.
/// `listed` is null when the server does not list models: the suggested ids stand in.
export function pickerOptions(models: OwnerModels, use: ModelUse, listed: readonly ListedModel[] | null, query: string): PickerList {
  const all = listed ?? models.suggested.map(bareModel);
  const found = searchModels(all, query);
  const shown = found.slice(0, SHOWN);
  const options: PickerOption[] = shown.map(model => ({ kind: "listed", model }));
  const setting = settingOf(models, use);
  const words = query.trim().toLowerCase();

  if (!words || `server default ${setting.default}`.includes(words)) options.unshift({ kind: "default", model: setting.default });

  const typed = typedModel(query);
  if (typed.ok && !all.some(model => model.id === typed.id)) options.push({ kind: "typed", id: typed.id });

  return { options, more: found.length - shown.length };
}

/// A model known only by its id.
function bareModel(id: string): ListedModel {
  return { id, name: id, context_length: null, input_price: null, output_price: null, images: false, audio: false, suggested: true, first_token_ms: null };
}

/// The model `use` runs on, as listed when it is.
export function currentModel(models: OwnerModels, use: ModelUse, listed: readonly ListedModel[] | null): ListedModel {
  const id = settingOf(models, use).model;
  return listed?.find(model => model.id === id) ?? { ...bareModel(id), suggested: false };
}

/// Whether `option` is what `use` runs on now.
export function isCurrent(models: OwnerModels, use: ModelUse, option: PickerOption): boolean {
  const setting = settingOf(models, use);
  switch (option.kind) {
    case "default": return !setting.picked;
    case "listed": return setting.picked && setting.model === option.model.id;
    case "typed": return setting.picked && setting.model === option.id;
  }
}

/// What picking `option` sends: an OpenRouter id, or null for the server's own.
export function optionModel(option: PickerOption): string | null {
  switch (option.kind) {
    case "default": return null;
    case "listed": return option.model.id;
    case "typed": return option.id;
  }
}

/// A stable key for `option`, also its element id's tail.
export function optionKey(option: PickerOption): string {
  switch (option.kind) {
    case "default": return "default";
    case "listed": return `m-${option.model.id}`;
    case "typed": return `t-${option.id}`;
  }
}

/// A row's prices per million tokens: "in $0.25 · out $1.00"; empty when neither is listed.
export function pricePair(model: ListedModel): string {
  if (model.input_price === null && model.output_price === null) return "";
  return `in ${formatPrice(model.input_price)} · out ${formatPrice(model.output_price)}`;
}

/// The heading over `options[index]` when the list is not searched: "Recommended" over
/// the first recommended model, "All models" over the first other one.
export function groupHeading(options: readonly PickerOption[], index: number, query: string): "Recommended" | "All models" | null {
  const option = options[index];
  if (query.trim() || option?.kind !== "listed") return null;
  const before = options[index - 1];
  const group = option.model.suggested;
  if (before?.kind === "listed" && before.model.suggested === group) return null;
  return group ? "Recommended" : "All models";
}

/// Who makes `id`, from its `vendor/` part: "openai/gpt-6" is OpenAI's.
export function vendorOf(id: string): string {
  return id.replace(/^~/, "").split("/")[0] ?? id;
}

/// A maker's logo, named for its file in `src/ui/brands/`.
export type MakerLogo =
  | "ai2" | "ai21" | "aionlabs" | "arcee" | "baidu" | "bytedance" | "claude" | "cohere" | "deepseek" | "gemini" | "gemma"
  | "hunyuan" | "ibm" | "inception" | "kimi" | "ling" | "liquid" | "longcat" | "meta" | "microsoft" | "minimax" | "mistral"
  | "morph" | "nousresearch" | "nova" | "nvidia" | "openai" | "openrouter" | "perplexity" | "qwen" | "reka" | "relace"
  | "sakana" | "stepfun" | "upstage" | "xai" | "xiaomimimo" | "zai";

/// The logo for each OpenRouter vendor prefix that has one.
const MAKER_LOGOS: Readonly<Record<string, MakerLogo>> = {
  "ai21": "ai21", "aion-labs": "aionlabs", "allenai": "ai2", "amazon": "nova", "anthropic": "claude", "arcee-ai": "arcee",
  "baidu": "baidu", "bytedance": "bytedance", "bytedance-seed": "bytedance", "cohere": "cohere", "deepseek": "deepseek",
  "google": "gemini", "ibm-granite": "ibm", "inception": "inception", "inclusionai": "ling", "liquid": "liquid",
  "meituan": "longcat", "meta": "meta", "meta-llama": "meta", "microsoft": "microsoft", "minimax": "minimax",
  "mistralai": "mistral", "moonshotai": "kimi", "morph": "morph", "nousresearch": "nousresearch", "nvidia": "nvidia",
  "openai": "openai", "openrouter": "openrouter", "perplexity": "perplexity", "qwen": "qwen", "rekaai": "reka",
  "relace": "relace", "sakana": "sakana", "stepfun": "stepfun", "stepfun-ai": "stepfun", "tencent": "hunyuan",
  "upstage": "upstage", "x-ai": "xai", "xiaomi": "xiaomimimo", "z-ai": "zai",
};

/// The logo of the maker of `id`, by its vendor prefix; Google's Gemma models have their own.
/// Null for a vendor without one.
export function makerLogo(id: string): MakerLogo | null {
  const vendor = vendorOf(id).toLowerCase();
  if (vendor === "google" && /\/gemma/i.test(id)) return "gemma";
  return Object.hasOwn(MAKER_LOGOS, vendor) ? MAKER_LOGOS[vendor] : null;
}

/// Seconds, such as "0.35 s".
export function seconds(ms: number): string {
  return `${(ms / 1000).toFixed(ms < 1000 ? 2 : 1)} s`;
}

/// How a one-token test of a model went (ModelTest).
export interface ModelTest {
  ok: boolean;
  first_token_ms: number | null;
  total_ms: number;
  error: string | null;
}

/// A test's result in a line.
export function testLine(test: ModelTest): string {
  if (!test.ok) return test.error ?? "The model did not answer.";
  const first = test.first_token_ms === null ? "" : `, first words after ${seconds(test.first_token_ms)}`;
  return `Works: answered in ${seconds(test.total_ms)}${first}.`;
}

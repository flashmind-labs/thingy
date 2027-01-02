// The models the assistant runs on (GetOwnerModels): what each kind of turn
// runs on, and the options of its searchable picker: the server's own,
// OpenRouter's models that call tools, and an id typed in. Each job also
// has a thinking level.

import { pickLabel, THINKING_PICKS, type ThinkingLevel } from "../chat/thinking-state.ts";

/// The job a model does (ModelUse): typed chats, spoken turns, or work beside
/// the chats. "background" is the memory keeper.
export type ModelUse =
  | "chat" | "sub_agents" | "routines" | "voice" | "background"
  | "skill_reviewer" | "improvement_reviewer" | "event_triage" | "helpers" | "decisions";

/// The model one kind of turn runs on (ModelSetting).
export interface ModelSetting {
  /// The OpenRouter id it runs on now.
  model: string;
  /// The server's own pick, used when the owner picked none.
  default: string;
  picked: boolean;
  /// The thinking level the owner picked; null runs at `default_thinking`.
  thinking: ThinkingLevel | null;
  /// The level it thinks at with no pick; null from a server without thinking picks.
  default_thinking: ThinkingLevel | null;
}

/// The model one job runs on, and the job it follows with no pick (JobModel).
export interface JobModel {
  job: ModelUse;
  /// Null for a job that runs on the server's own model with no pick.
  follows: ModelUse | null;
  setting: ModelSetting;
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
  /// Every job with its own pick; empty from a server from before them.
  jobs: JobModel[];
}

/// One job as Settings lists it.
export interface ModelJob {
  use: ModelUse;
  title: string;
  /// A few words where the title does not say enough; null where it does.
  about: string | null;
  /// What it does, shown when its title is pointed at.
  explained: string;
}

export const MODEL_USES: readonly ModelJob[] = [
  { use: "chat", title: "Chat", about: null, explained: "Answers what you type in chats, and runs routines in their chat." },
  { use: "sub_agents", title: "Sub-agents", about: null, explained: "Helpers Thingy starts during a turn to work on part of a task." },
  { use: "voice", title: "Live voice", about: null, explained: "Answers when you talk in live mode." },
  { use: "background", title: "Memory keeper", about: null, explained: "Reads each chat after a turn and saves what is worth remembering. Its model also tidies memories and keeps your profile up to date." },
  { use: "skill_reviewer", title: "Skill reviewer", about: null, explained: "Reads a finished chat for tasks worth keeping as a skill, and updates the skills you have." },
  { use: "improvement_reviewer", title: "Improvement reviewer", about: null, explained: "Read finished chats for what Thingy could do better. It no longer runs, so this model is not used." },
  { use: "event_triage", title: "Event triage", about: null, explained: "Decides which new events from your connected apps are worth telling you about, and runs the turn when one wakes Thingy." },
  { use: "helpers", title: "Small helpers", about: "Titles, suggestions, summaries", explained: "Names chats, suggests what to ask, and summarizes long chats so they still fit the model." },
  { use: "decisions", title: "Decisions", about: "Sorting and filtering", explained: "A fast model for yes-or-no and sorting choices, such as which category a memory belongs to." },
];

/// What older servers let Settings pick: the chat, live voice and, once it has it,
/// the background pick, which did all the work beside the chats.
const OLDER_USES: readonly ModelJob[] = [
  { use: "chat", title: "Chat", about: "And routines and events", explained: "Answers what you type in chats, and runs routines and events." },
  { use: "voice", title: "Live voice", about: null, explained: "Answers when you talk in live mode." },
  { use: "background", title: "Background", about: "Memory, events and reviews", explained: "Keeps memories, sorts events and reviews finished chats." },
];

/// The jobs the server lets Settings pick, in Settings' order.
export function pickableUses(models: OwnerModels): readonly ModelJob[] {
  if (models.jobs.length) return MODEL_USES.filter(({ use }) => models.jobs.some(job => job.job === use));
  return OLDER_USES.filter(({ use }) => use !== "background" || models.background !== null);
}

/// The job `use` as Settings names it.
export function jobTitle(use: ModelUse): string {
  return MODEL_USES.find(job => job.use === use)?.title ?? use;
}

/// What `use` runs on. A job the server does not list falls back to the chat's.
export function settingOf(models: OwnerModels, use: ModelUse): ModelSetting {
  const job = models.jobs.find(job => job.job === use);
  if (job) return job.setting;
  switch (use) {
    case "voice": return models.voice;
    case "background": return models.background ?? models.chat;
    default: return models.chat;
  }
}

/// What the picker calls running with no pick: "Same as Chat" for a job that
/// follows the chat's, else "Server default".
export function defaultLabel(models: OwnerModels, use: ModelUse): string {
  const follows = models.jobs.find(job => job.job === use)?.follows ?? null;
  return follows ? `Same as ${jobTitle(follows)}` : "Server default";
}

/// Every model the jobs run on, to read the hosts again when one changes.
export function jobModelsKey(models: OwnerModels): string {
  const all = [models.chat.model, models.voice.model, models.background?.model ?? "", ...models.jobs.map(job => `${job.job}=${job.setting.model}`)];
  return all.join("|");
}

/// Which OAuth model provider to connect or disconnect (ModelProviderAuth).
export type ModelProviderAuth = "chat_gpt" | "grok" | "open_router";

/// Where the server's OpenRouter API key came from (OpenRouterAuthSource).
export type OpenRouterAuthSource = "none" | "oauth" | "config" | "unknown";

/// Connected status of ChatGPT plan usage and OpenRouter on the server (ProviderAuthStatus).
export interface ProviderAuthStatus {
  can_change: boolean;
  needs_setup: boolean;
  chatgpt_connected: boolean;
  chatgpt_email: string | null;
  chatgpt_plan: string | null;
  chatgpt_usage_url: string;
  openrouter_connected: boolean;
  openrouter_source: OpenRouterAuthSource;
  embeddings_enabled: boolean;
  /// Whether chat and the other jobs on a chat model may run on OpenRouter; null from an older server.
  openrouter_chat: boolean | null;
  /// The services whose chat models the user may run on the server's own key; null from
  /// an older server, which has none.
  direct_chat: readonly DirectChatService[] | null;
  /// The services the owner keeps chats off; null from a server that cannot switch them.
  direct_chat_off: readonly DirectChatService[] | null;
  /// Whether image generation and editing may run on OpenRouter; null from an older server.
  openrouter_images?: boolean | null;
  /// Whether video generation may run on OpenRouter; null from an older server.
  openrouter_video?: boolean | null;
  /// The services the owner keeps image generation and editing off; null from an older server.
  images_off?: readonly ServerServiceKey[] | null;
  /// The services the owner keeps video generation off; null from an older server.
  video_off?: readonly ServerServiceKey[] | null;
  /// Whether the user may connect their own ChatGPT; false from an older server, where only
  /// `can_change` says it.
  can_connect_chatgpt: boolean;
  /// Whether the user's Grok subscription is connected; null from an older server, which
  /// has none.
  grok_connected: boolean | null;
  grok_email: string | null;
}

/// The services chat runs on with the server's own key, without OpenRouter. Their model
/// ids are `<service>:<model>`.
export const DIRECT_CHAT_SERVICES = [
  { service: "mistral", name: "Mistral", about: "Chat models, voice note transcription and fallback live dictation" },
  { service: "venice", name: "Venice", about: "Private chat models, and pictures and videos" },
  { service: "zai", name: "Z.ai", about: "Chat models and pictures" },
  { service: "xai", name: "xAI", about: "Grok chat models, pictures, videos and speech, on an API key" },
] as const;

export type DirectChatService = (typeof DIRECT_CHAT_SERVICES)[number]["service"];

/// The direct service that serves `id`, if one does.
export function directServiceOf(id: string): (typeof DIRECT_CHAT_SERVICES)[number] | null {
  return DIRECT_CHAT_SERVICES.find(direct => id.startsWith(`${direct.service}:`)) ?? null;
}

export function directChats(status: ProviderAuthStatus): readonly DirectChatService[] {
  return status.direct_chat ?? [];
}

/// Everyone connects their own plans; OpenRouter is the server's.
export const canConnect = (status: ProviderAuthStatus, provider: ModelProviderAuth) =>
  status.can_change || (provider !== "open_router" && status.can_connect_chatgpt);

/// Optional server API key managed from Settings > Thingy server (ServerServiceKey).
export type ServerServiceKey = "firecrawl" | "eleven_labs" | "mistral" | "open_ai" | "google" | "fal" | "venice" | "kling" | "zai" | "meshy" | "xai";

/// Where an active server API key came from (ServerKeySource).
export type ServerKeySource = "none" | "saved" | "config" | "unknown";

/// Status of one server API key (ServerServiceKeyStatus).
export interface ServerServiceKeyStatus {
  service: ServerServiceKey;
  configured: boolean;
  source: ServerKeySource;
  last4: string | null;
}

/// Where a server key stands, as its row says it.
export function serverKeyLine(entry: ServerServiceKeyStatus | null): string {
  if (!entry?.configured) return "Not configured";
  const suffix = entry.last4 ? ` · ••••${entry.last4}` : "";
  return `${entry.source === "config" ? "Connected via server config" : "Saved on server"}${suffix}`;
}

/// Configurable server API keys and whether the caller owns the server (ServerKeysStatus).
export interface ServerKeysStatus {
  can_use_kling: boolean;
  can_change: boolean;
  keys: ServerServiceKeyStatus[];
}

/// Whose Firecrawl key the user's chats use (FirecrawlIntegration).
export interface FirecrawlIntegration {
  /// The user saved a key of their own, used before the server's.
  user_key: boolean;
  /// The server has a key, used for a user without one.
  server_key: boolean;
  last4: string | null;
}

/// Which Firecrawl key the user's chats use, in words.
export function firecrawlLine(info: FirecrawlIntegration): string {
  if (info.user_key) return info.last4 ? `Your key ••••${info.last4}` : "Your key";
  return info.server_key ? "Using the server's key" : "Not configured";
}

/// How to get a key: the page that makes one, and what to do there in order.
export interface KeyGuide {
  url: string;
  open: string;
  steps: readonly string[];
}

export interface ServerKeyMeta {
  service: ServerServiceKey;
  name: string;
  logo: MakerLogo;
  about: string;
  placeholder: string;
  /// Null for a key that needs no explaining.
  guide: KeyGuide | null;
}

const GOOGLE_KEY_GUIDE: KeyGuide = {
  url: "https://aistudio.google.com/apikey",
  open: "Open Google AI Studio",
  steps: [
    "Claim your monthly credits",
    "Copy your API key",
    "Paste it here",
  ],
};

export const SERVER_KEY_META: readonly ServerKeyMeta[] = [
  { service: "firecrawl", name: "Firecrawl", logo: "firecrawl", about: "Web search, page reading, and site extraction", placeholder: "fc-…", guide: null },
  { service: "eleven_labs", name: "ElevenLabs", logo: "elevenlabs", about: "Live dictation (Scribe) and spoken replies", placeholder: "sk_…", guide: null },
  { service: "mistral", name: "Mistral", logo: "mistral", about: "Chat models, voice note transcription and fallback live dictation", placeholder: "Mistral API key", guide: null },
  { service: "open_ai", name: "OpenAI", logo: "openai", about: "Memory search with OpenAI models, and pictures", placeholder: "sk-…", guide: null },
  { service: "google", name: "Google AI", logo: "gemini", about: "Decisions, memory search, pictures and videos", placeholder: "Gemini API key", guide: GOOGLE_KEY_GUIDE },
];

/// Keys that only make pictures, videos and 3D models. An older server does not list them.
export const MEDIA_KEY_META: readonly ServerKeyMeta[] = [
  { service: "fal", name: "fal", logo: "fal", about: "Pictures and videos", placeholder: "fal API key", guide: null },
  { service: "venice", name: "Venice", logo: "venice", about: "Chat models, pictures and videos", placeholder: "Venice API key", guide: null },
  { service: "kling", name: "Kling", logo: "kling", about: "Pictures and videos", placeholder: "Kling bearer token", guide: null },
  { service: "zai", name: "Z.ai", logo: "zai", about: "Chat models and pictures", placeholder: "Z.ai API key", guide: null },
  { service: "meshy", name: "Meshy", logo: "meshy", about: "3D models", placeholder: "Meshy API key", guide: null },
  { service: "xai", name: "xAI", logo: "xai", about: "Grok chat models, pictures, videos and speech", placeholder: "xAI API key", guide: null },
];

/// Every service key shown under Settings > Models > Model providers, with the
/// modalities (`chat`, `images`, `video`) it supports.
export interface ModelProviderServiceMeta {
  readonly service: ServerServiceKey;
  readonly name: string;
  readonly logo: MakerLogo;
  readonly about: string;
  readonly placeholder: string;
  readonly guide: KeyGuide | null;
  readonly chat: boolean;
  readonly images: boolean;
  readonly video: boolean;
}

export const MODEL_PROVIDER_SERVICES: readonly ModelProviderServiceMeta[] = [
  { service: "mistral", name: "Mistral", logo: "mistral", about: "Chat models, voice note transcription and fallback live dictation", placeholder: "Mistral API key", guide: null, chat: true, images: false, video: false },
  { service: "venice", name: "Venice", logo: "venice", about: "Private chat models, and pictures and videos", placeholder: "Venice API key", guide: null, chat: true, images: true, video: true },
  { service: "zai", name: "Z.ai", logo: "zai", about: "Chat models and pictures", placeholder: "Z.ai API key", guide: null, chat: true, images: true, video: false },
  { service: "xai", name: "xAI", logo: "xai", about: "Grok chat models, pictures, videos and speech", placeholder: "xAI API key", guide: null, chat: true, images: true, video: true },
  { service: "open_ai", name: "OpenAI", logo: "openai", about: "Memory search with OpenAI models, and pictures", placeholder: "sk-…", guide: null, chat: false, images: true, video: false },
  { service: "google", name: "Google AI", logo: "gemini", about: "Decisions, memory search, pictures and videos", placeholder: "Gemini API key", guide: GOOGLE_KEY_GUIDE, chat: false, images: true, video: true },
  { service: "fal", name: "fal", logo: "fal", about: "Pictures and videos", placeholder: "fal API key", guide: null, chat: false, images: true, video: true },
  { service: "kling", name: "Kling", logo: "kling", about: "Pictures and videos", placeholder: "Kling bearer token", guide: null, chat: false, images: true, video: true },
];

export function isDirectChatService(service: ServerServiceKey): service is DirectChatService {
  return service === "mistral" || service === "venice" || service === "zai" || service === "xai";
}

export function providerMediaAllowed(
  status: ProviderAuthStatus | null,
  service: ServerServiceKey | "openrouter",
  kind: "image" | "video",
): boolean {
  if (!status) return true;
  if (service === "openrouter") {
    return kind === "image" ? status.openrouter_images !== false : status.openrouter_video !== false;
  }
  const off = kind === "image" ? status.images_off : status.video_off;
  return !off || !off.includes(service);
}

/// Whether `id` is a ChatGPT plan model (`openai:<slug>`).
export function isChatGptModel(id: string): boolean {
  return id.startsWith("openai:");
}

/// Whether `id` is a Grok subscription model (`grok:<model>`).
export function isGrokModel(id: string): boolean {
  return id.startsWith("grok:");
}

/// Which of the user's own plans serves `id`, if one does.
export function planOf(id: string): "ChatGPT" | "Grok" | null {
  if (isChatGptModel(id)) return "ChatGPT";
  return isGrokModel(id) ? "Grok" : null;
}

/// Whether `id` is a decision model on the server's own Google key (`google:<model>`).
export function isGoogleKeyModel(id: string): boolean {
  return id.startsWith("google:");
}

/// Who serves `id`: the connected ChatGPT plan for `openai:` ids, the server's Google
/// key for `google:` ones, a direct service for its own, else OpenRouter.
export function providerLabel(id: string): string {
  const plan = planOf(id);
  if (plan) return plan;
  if (isGoogleKeyModel(id)) return "Google";
  return directServiceOf(id)?.name ?? "OpenRouter";
}

/// A model id typed in: an OpenRouter `vendor/model`, ChatGPT `openai:<slug>` or a direct
/// service's `<service>:<model>` id, or why it is not one.
export type TypedModel = { ok: true; id: string } | { ok: false; error: string };

export function typedModel(text: string, allowDecision = false): TypedModel {
  const raw = text.trim();
  if (!raw) return { ok: false, error: "Type a model id, such as vendor/model or openai:gpt-6.2-sol." };
  if (!allowDecision && raw.startsWith("openai:")) {
    const slug = raw.slice("openai:".length);
    if (!slug || /\s/.test(slug)) return { ok: false, error: `"${raw}" is not a valid ChatGPT model id, such as openai:gpt-6.2-sol.` };
    return { ok: true, id: raw };
  }
  if (!allowDecision && isGrokModel(raw) && /^grok:[^\s,]+$/.test(raw)) return { ok: true, id: raw };
  if (!allowDecision && directServiceOf(raw) && /^[a-z]+:[^\s,]+$/.test(raw)) return { ok: true, id: raw };
  if (allowDecision && /^google:[^\s/]+$/.test(raw)) return { ok: true, id: raw };
  const id = raw.replace(/^openrouter:/, "");
  if (allowDecision && /^jev-\S+$/.test(id)) return { ok: true, id };
  const body = allowDecision && id.startsWith("~") ? id.slice(1) : id;
  if (/\s/.test(id) || !/^[^/]+\/[^/].*$/.test(body)) return { ok: false, error: `"${id}" is not an OpenRouter or ChatGPT id, such as vendor/model.` };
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
  /// Whether it can think before answering; null when the server does not say.
  reasoning: boolean | null;
}

/// What one unit of a media model's price buys (MediaPriceUnit).
export type MediaPriceUnit = "image" | "megapixel" | "second" | "million_tokens" | "unknown";

/// Whether a listed media model produces images or videos (MediaModelKind).
export type MediaModelKind = "image" | "video" | "unknown";

/// Live price for one connected media model (`service:model`) (MediaModelPrice).
export interface MediaModelPrice {
  readonly id: string;
  readonly usd: number;
  readonly unit: MediaPriceUnit;
}

/// One connected image or video model for the composer and Image Studio pickers (ListedMediaModel).
export interface ListedMediaModel {
  readonly id: string;
  readonly label: string;
  readonly service: string;
  readonly kind: MediaModelKind;
  readonly created?: number | null;
  readonly from_text?: boolean;
  readonly from_image_id?: string | null;
  readonly reference_id?: string | null;
  readonly max_images?: number;
  readonly uses_first_frame?: boolean;
  readonly max_input_pixels?: number | null;
  readonly min_input_edge?: number | null;
  readonly input_divisor?: number | null;
  readonly resolutions?: readonly string[];
  readonly aspect_ratios?: readonly string[];
  readonly crop_tiers?: readonly number[];
}

/// What ListOwnerModelChoices answers (OwnerModelChoices).
export interface OwnerModelChoices {
  models: ListedModel[];
  decision_models?: ListedModel[];
  media_prices?: MediaModelPrice[];
  media_models?: ListedMediaModel[];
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

/// Input token price for a compact picker row, such as "$1.25/M" or "free"; empty when unlisted.
export function formatInputCost(price: number | null): string {
  if (price === null || !Number.isFinite(price) || price < 0) return "";
  if (price === 0) return "free";
  return `${formatPrice(price)}/M`;
}

/// Media unit price for a compact picker row, such as "$0.03", "$0.012/MP", "$30/M", "$0.10/s" or "free".
export function formatMediaPrice(price: MediaModelPrice | null): string {
  if (price === null || price.unit === "unknown" || !Number.isFinite(price.usd) || price.usd < 0) return "";
  if (price.usd === 0) return "free";
  if (price.unit === "million_tokens") {
    const tokensAmount = Number.isInteger(price.usd)
      ? `$${price.usd}`
      : formatPrice(price.usd);
    return `${tokensAmount}/M`;
  }
  const amount = price.usd < 0.01
    ? `$${Number(price.usd.toPrecision(2))}`
    : price.usd < 0.1
      ? `$${price.usd.toFixed(3).replace(/0$/, "")}`
      : `$${price.usd.toFixed(2)}`;
  switch (price.unit) {
    case "second": return `${amount}/s`;
    case "megapixel": return `${amount}/MP`;
    case "image": return amount;
  }
}

/// A context window, such as "128K" or "1M" tokens.
export function formatContext(tokens: number | null): string {
  if (tokens === null) return "";
  if (tokens >= 1_000_000) return `${Number((tokens / 1_000_000).toFixed(1))}M`;
  return `${Math.round(tokens / 1000)}K`;
}

/// How many matches a picker lists before asking for more words.
export const SHOWN = 80;

/// An option of a model picker: the server's own model, a listed one, or an id typed in.
export type PickerOption =
  | { kind: "default"; model: string; label: string }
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
  const isDecisions = use === "decisions";
  const all = listed ?? (isDecisions ? [] : models.suggested.map(bareModel));
  const found = searchModels(all, query);
  const shown = found.slice(0, SHOWN);
  const options: PickerOption[] = shown.map(model => ({ kind: "listed", model }));
  const setting = settingOf(models, use);
  const words = query.trim().toLowerCase();

  const label = defaultLabel(models, use);
  if (!words || `${label} ${setting.default}`.toLowerCase().includes(words)) options.unshift({ kind: "default", model: setting.default, label });

  const typed = typedModel(query, isDecisions);
  if (typed.ok && !all.some(model => model.id === typed.id)) options.push({ kind: "typed", id: typed.id });

  return { options, more: found.length - shown.length };
}

/// A model known only by its id.
function bareModel(id: string): ListedModel {
  return { id, name: id, context_length: null, input_price: null, output_price: null, images: false, audio: false, suggested: true, first_token_ms: null, reasoning: null };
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

/// A group of a picker's models.
export type ModelGroup = "ChatGPT plan" | "Grok plan" | "Google key" | "Recommended" | "All models";

/// The heading over `options[index]` when the list is not searched: "ChatGPT plan"
/// over ChatGPT models, "Google key" over those on the server's own, "Recommended" over the first recommended OpenRouter model,
/// and "All models" over the rest.
export function groupHeading(options: readonly PickerOption[], index: number, query: string): ModelGroup | null {
  const option = options[index];
  if (query.trim() || option?.kind !== "listed") return null;
  const groupOf = (m: ListedModel): ModelGroup => {
    const plan = planOf(m.id);
    if (plan) return `${plan} plan`;
    if (isGoogleKeyModel(m.id)) return "Google key";
    return m.suggested ? "Recommended" : "All models";
  };
  const group = groupOf(option.model);
  const before = options[index - 1];
  if (before?.kind === "listed" && groupOf(before.model) === group) return null;
  return group;
}

/// Who makes `id`, from its `vendor/` part or `service:` prefix.
export function vendorOf(id: string): string {
  const rest = id.startsWith("openrouter:") ? id.slice("openrouter:".length) : id;
  if (rest.startsWith("kling:")) return "kling";
  if (rest.startsWith("fal:")) return "fal";
  const direct = directServiceOf(rest);
  if (direct) return direct.service;
  if (isChatGptModel(rest)) return "openai";
  if (isGrokModel(rest)) return "xai";
  if (isGoogleKeyModel(rest)) return "google";
  return rest.replace(/^~/, "").split("/")[0] ?? rest;
}

/// A maker's or service's logo, named for its file in `src/ui/brands/`.
export type MakerLogo =
  | "ai2" | "ai21" | "aionlabs" | "arcee" | "baidu" | "bytedance" | "claude" | "cohere" | "deepseek" | "elevenlabs" | "fal" | "firecrawl" | "gemini" | "gemma"
  | "hunyuan" | "ibm" | "inception" | "kimi" | "kling" | "ling" | "liquid" | "longcat" | "meshy" | "meta" | "microsoft" | "minimax" | "mistral"
  | "morph" | "nousresearch" | "nova" | "nvidia" | "openai" | "openrouter" | "perplexity" | "qwen" | "reka" | "relace"
  | "sakana" | "stepfun" | "upstage" | "venice" | "xai" | "xiaomimimo" | "zai";

/// The logo for each OpenRouter vendor prefix that has one.
const MAKER_LOGOS: Readonly<Record<string, MakerLogo>> = {
  "ai21": "ai21", "aion-labs": "aionlabs", "allenai": "ai2", "amazon": "nova", "anthropic": "claude", "arcee-ai": "arcee",
  "baidu": "baidu", "bytedance": "bytedance", "bytedance-seed": "bytedance", "cohere": "cohere", "deepseek": "deepseek",
  "elevenlabs": "elevenlabs", "fal": "fal", "google": "gemini", "ibm-granite": "ibm", "inception": "inception", "inclusionai": "ling", "kling": "kling", "liquid": "liquid",
  "meituan": "longcat", "meta": "meta", "meta-llama": "meta", "microsoft": "microsoft", "minimax": "minimax",
  "mistralai": "mistral", "moonshotai": "kimi", "morph": "morph", "nousresearch": "nousresearch", "nvidia": "nvidia",
  "openai": "openai", "openrouter": "openrouter", "perplexity": "perplexity", "qwen": "qwen", "rekaai": "reka",
  "relace": "relace", "sakana": "sakana", "stepfun": "stepfun", "stepfun-ai": "stepfun", "tencent": "hunyuan",
  "upstage": "upstage", "venice": "venice", "x-ai": "xai", "xai": "xai", "xiaomi": "xiaomimimo", "z-ai": "zai", "zai": "zai",
};

/// The logo of the maker of `id`, by its vendor prefix; Google's Gemma models have their own.
/// Null for a vendor without one.
export function makerLogo(id: string): MakerLogo | null {
  // Most fal ids name the maker first, such as `fal:meta/muse-image-2`.
  if (id.startsWith("fal:")) {
    const [maker = "", model = ""] = id.slice("fal:".length).split("/");
    if (maker === "alibaba" && model.startsWith("qwen")) return "qwen";
    if (Object.hasOwn(MAKER_LOGOS, maker)) return MAKER_LOGOS[maker];
  }

  const vendor = vendorOf(id).toLowerCase();
  if (vendor === "google" && /\/gemma/i.test(id)) return "gemma";
  if (Object.hasOwn(MAKER_LOGOS, vendor)) return MAKER_LOGOS[vendor];
  return id.startsWith("openrouter:") ? "openrouter" : null;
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

/// A job's thinking pick: a level, or the level it has with no pick of its own.
export type JobThinking = "default" | ThinkingLevel;

/// Whether the server takes a thinking level for `use`.
export function picksThinking(models: OwnerModels, use: ModelUse): boolean {
  return settingOf(models, use).default_thinking !== null;
}

/// The thinking pick `use` shows.
export function jobThinking(models: OwnerModels, use: ModelUse): JobThinking {
  return settingOf(models, use).thinking ?? "default";
}

/// Whether `model` can think at `level`. Low is the least a ChatGPT plan model thinks.
export function takesThinking(model: ListedModel, level: ThinkingLevel): boolean {
  if (level === "off") return true;
  if (model.reasoning === false) return false;
  return level !== "minimal" || planOf(model.id) === null;
}

/// The label of `use`'s thinking button: the picked level, or the one it runs at with none.
export function thinkingLabel(models: OwnerModels, use: ModelUse): string {
  const setting = settingOf(models, use);
  if (setting.thinking) return pickLabel(setting.thinking);
  return setting.default_thinking ? `${pickLabel(setting.default_thinking)} (default)` : "Default";
}

/// The thinking choices for `use`: "Same as default", with the level that means, then
/// the levels the job's model supports. A model listed as unable to think offers only
/// Off; the level picked now stays listed either way.
export function thinkingChoices(models: OwnerModels, use: ModelUse, listed: readonly ListedModel[] | null): { pick: JobThinking; label: string; hint: string }[] {
  const setting = settingOf(models, use);
  const follows = models.jobs.find(job => job.job === use)?.follows ?? null;
  const level = setting.default_thinking ? pickLabel(setting.default_thinking) : "The server's level";
  const hint = follows ? `${level}, as ${jobTitle(follows)} thinks` : `${level}, the server's level`;
  const model = currentModel(models, use, listed);
  const levels = THINKING_PICKS
    .filter(choice => takesThinking(model, choice.pick) || choice.pick === setting.thinking);
  return [{ pick: "default", label: "Same as default", hint }, ...levels];
}

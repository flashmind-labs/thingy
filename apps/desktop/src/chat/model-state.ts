// Per-chat model overrides and pure view-model helpers for the Beep-style
// combined model and thinking picker in the composer.

import { formatContext, formatInputCost, formatMediaPrice, DIRECT_CHAT_SERVICES, directChats, directServiceOf, isChatGptModel, isGrokModel, planOf, pricePair, providerMediaAllowed, seconds, SHOWN, takesThinking, typedModel, vendorOf, type DirectChatService, type ListedMediaModel, type ListedModel, type MediaModelPrice, type ProviderAuthStatus, type ServerKeysStatus } from "../settings/models-state.ts";
import { pickLabel, THINKING_PICKS, type ThinkingLevel } from "./thinking-state.ts";

export const MAX_KLING_REFERENCES = 10;
export const MAX_VIDEO_GEN_REFERENCES = 4;
export const MAX_IMAGE_GEN_REFERENCES = 4;

/// Video model selectable directly from the chat composer.
export type VideoPromptModel = string;

/// Image or video generation model selected directly in the chat composer.
export type MediaPromptPick =
  | { readonly kind: "image"; readonly id: string; readonly label: string }
  | { readonly kind: "video"; readonly id: VideoPromptModel; readonly label: string };

/// Curated text-to-image model option backed by a connected service key.
export interface ImagePromptModelOption {
  readonly id: string;
  readonly editId: string | null;
  readonly label: string;
  readonly service: string;
}

/// Curated text-to-video model option backed by a connected service key.
export interface VideoPromptModelOption {
  readonly id: string;
  readonly fromImageId: string | null;
  /// What to call with reference pictures, `null` where the model is not known to take them.
  readonly referenceId: string | null;
  readonly maxImages: number;
  readonly usesFirstFrame: boolean;
  readonly label: string;
  readonly service: string;
}

const CURATED_IMAGE_MODELS: readonly {
  readonly serviceKey: "openrouter" | "google" | "open_ai" | "fal" | "venice" | "kling" | "zai" | "xai" | "grok";
  readonly id: string;
  readonly editId: string | null;
  readonly label: string;
  readonly service: string;
}[] = [
  { serviceKey: "openrouter", id: "openrouter:google/gemini-nano-banana-3", editId: "openrouter:google/gemini-nano-banana-3", label: "Nano Banana 3", service: "OpenRouter" },
  { serviceKey: "google", id: "google:gemini-nano-banana-3", editId: "google:gemini-nano-banana-3", label: "Nano Banana 3", service: "Google AI" },
  { serviceKey: "open_ai", id: "openai:gpt-image-2.6-flare", editId: "openai:gpt-image-2.6-flare", label: "GPT-Image 2.6", service: "OpenAI" },
  { serviceKey: "openrouter", id: "openrouter:openai/gpt-image-2.5-flare", editId: "openrouter:openai/gpt-image-2.5-flare", label: "GPT-Image 2.5", service: "OpenRouter" },
  { serviceKey: "openrouter", id: "openrouter:qwen/qwen-image-3-pro", editId: "openrouter:qwen/qwen-image-3-pro", label: "Qwen-Image-3 Pro", service: "OpenRouter" },
  { serviceKey: "openrouter", id: "openrouter:qwen/qwen-image-3", editId: "openrouter:qwen/qwen-image-3", label: "Qwen-Image-3", service: "OpenRouter" },
  { serviceKey: "fal", id: "fal:fal-ai/flux-2", editId: "fal:fal-ai/flux-2/edit", label: "FLUX.2", service: "fal" },
  { serviceKey: "venice", id: "venice:flux-3-1-image-fast", editId: "venice:flux-3-1-image-fast-edit", label: "FLUX 3.1 Fast", service: "Venice" },
  { serviceKey: "openrouter", id: "openrouter:black-forest-labs/flux-3-1-image", editId: "openrouter:black-forest-labs/flux-3-1-image", label: "FLUX 3.1", service: "OpenRouter" },
  { serviceKey: "kling", id: "kling:kling-4.0", editId: "kling:kling-4.0", label: "Kling 4.0", service: "Kling" },
  { serviceKey: "zai", id: "zai:glm-image", editId: null, label: "GLM Image", service: "Z.ai" },
  { serviceKey: "xai", id: "xai:grok-imagine-image-2.0", editId: "xai:grok-imagine-image-2.0", label: "Grok Imagine 2.0", service: "xAI" },
  { serviceKey: "grok", id: "grok:grok-imagine-image-2.0", editId: "grok:grok-imagine-image-2.0", label: "Grok Imagine 2.0", service: "Grok plan" },
];

const CURATED_VIDEO_MODELS: readonly {
  readonly serviceKey: "openrouter" | "google" | "fal" | "venice" | "kling" | "xai";
  readonly id: string;
  readonly fromImageId: string | null;
  readonly referenceId: string | null;
  readonly maxImages: number;
  readonly usesFirstFrame: boolean;
  readonly label: string;
  readonly service: string;
}[] = [
  { serviceKey: "kling", id: "kling:kling-4.0", fromImageId: "kling:kling-4.0", referenceId: null, maxImages: MAX_KLING_REFERENCES, usesFirstFrame: false, label: "Kling 4.0", service: "Kling" },
  { serviceKey: "kling", id: "kling:kling-4.0-flash", fromImageId: "kling:kling-4.0-flash", referenceId: null, maxImages: MAX_KLING_REFERENCES, usesFirstFrame: false, label: "Kling 4.0 Flash", service: "Kling" },
  { serviceKey: "openrouter", id: "openrouter:google/veo-3.1-fast", fromImageId: "openrouter:google/veo-3.1-fast", referenceId: null, maxImages: MAX_VIDEO_GEN_REFERENCES, usesFirstFrame: true, label: "Veo 3.1 Fast", service: "OpenRouter" },
  { serviceKey: "openrouter", id: "openrouter:google/veo-3.1-lite", fromImageId: "openrouter:google/veo-3.1-lite", referenceId: null, maxImages: MAX_VIDEO_GEN_REFERENCES, usesFirstFrame: true, label: "Veo 3.1 Lite", service: "OpenRouter" },
  { serviceKey: "google", id: "google:gemini-omni-1.2-flash", fromImageId: "google:gemini-omni-1.2-flash", referenceId: "google:gemini-omni-1.2-flash", maxImages: MAX_VIDEO_GEN_REFERENCES, usesFirstFrame: true, label: "Gemini Omni 1.2 Flash", service: "Google AI" },
  { serviceKey: "fal", id: "fal:fal-ai/veo3.1/lite", fromImageId: "fal:fal-ai/veo3.1/lite/image-to-video", referenceId: null, maxImages: 1, usesFirstFrame: true, label: "Veo 3.1 Lite", service: "fal" },
  { serviceKey: "xai", id: "xai:grok-imagine-video", fromImageId: "xai:grok-imagine-video", referenceId: "xai:grok-imagine-video", maxImages: 1, usesFirstFrame: true, label: "Grok Imagine Video", service: "xAI" },
  { serviceKey: "venice", id: "venice:wan-3-0-text-to-video", fromImageId: "venice:wan-3-0-image-to-video", referenceId: null, maxImages: 1, usesFirstFrame: true, label: "Wan 3.0", service: "Venice" },
];

/// One-based attached image reference passed to `image_gen` or `video_gen`.
export interface MediaReference {
  readonly attached: number;
}

/// Model provider or media mode shown in the model picker's left rail.
export type ModelPickerProvider = "chat_gpt" | "grok" | "open_router" | DirectChatService | "images" | "video";

/// One entry in the model picker's left provider rail.
export interface ProviderRailItem {
  readonly id: ModelPickerProvider;
  readonly label: string;
  readonly enabled: boolean;
  readonly section: "chat" | "media";
}

/// Whether Kling generation is available from `server_keys`.
export function klingAvailable(serverKeys: ServerKeysStatus | null): boolean {
  if (!serverKeys) return false;
  if (serverKeys.can_change) {
    return serverKeys.keys.some(entry => entry.service === "kling" && entry.configured);
  }
  return serverKeys.can_use_kling === true;
}

type MediaServiceKey = "openrouter" | "google" | "open_ai" | "fal" | "venice" | "kling" | "zai" | "xai" | "grok";

export function mediaServiceKeyForId(id: string): MediaServiceKey | null {
  const colon = id.indexOf(":");
  const prefix = (colon > 0 ? id.slice(0, colon) : "").toLowerCase();
  switch (prefix) {
    case "openrouter": return "openrouter";
    case "google": return "google";
    case "openai":
    case "open_ai": return "open_ai";
    case "fal": return "fal";
    case "venice": return "venice";
    case "kling": return "kling";
    case "zai": return "zai";
    case "xai": return "xai";
    case "grok": return "grok";
    default: return null;
  }
}

function serviceConnected(
  serviceKey: MediaServiceKey,
  kind: "image" | "video",
  providerAuth: ProviderAuthStatus | null,
  serverKeys: ServerKeysStatus | null,
): boolean {
  // The plan is the person's own, a member's too, and has no switch in Settings.
  if (serviceKey === "grok") return kind === "image" && providerAuth?.grok_connected === true;
  if (!providerMediaAllowed(providerAuth, serviceKey, kind)) return false;
  if (serviceKey === "kling") return klingAvailable(serverKeys);
  const isMember = providerAuth?.can_change === false || serverKeys?.can_change === false;
  if (isMember) return false;
  if (serviceKey === "openrouter") return providerAuth?.openrouter_connected === true;
  if (!serverKeys?.can_change) return false;
  return serverKeys.keys.some(entry => entry.service === serviceKey && entry.configured);
}

/// Connected text-to-image models available in the chat composer, newest release first.
export function availableImageModels(
  providerAuth: ProviderAuthStatus | null,
  serverKeys: ServerKeysStatus | null,
  mediaModels: readonly ListedMediaModel[] = [],
): readonly ImagePromptModelOption[] {
  const liveServices = new Set<MediaServiceKey>();
  const live: { item: ImagePromptModelOption; created: number }[] = [];

  for (const entry of mediaModels) {
    if (entry.kind !== "image") continue;
    const serviceKey = mediaServiceKeyForId(entry.id);
    if (!serviceKey) continue;
    liveServices.add(serviceKey);
    if (entry.from_text === false || !serviceConnected(serviceKey, "image", providerAuth, serverKeys)) continue;
    live.push({
      created: entry.created ?? 0,
      item: {
        id: entry.id,
        editId: entry.from_image_id ?? null,
        label: entry.label,
        service: entry.service,
      },
    });
  }

  live.sort((a, b) => b.created - a.created);

  const fallbacks = CURATED_IMAGE_MODELS
    .filter(item => !liveServices.has(item.serviceKey) && serviceConnected(item.serviceKey, "image", providerAuth, serverKeys))
    .map(({ id, editId, label, service }) => ({ id, editId, label, service }));

  return [...live.map(entry => entry.item), ...fallbacks];
}

/// Connected text-to-video models available in the chat composer, newest release first.
export function availableVideoModels(
  providerAuth: ProviderAuthStatus | null,
  serverKeys: ServerKeysStatus | null,
  mediaModels: readonly ListedMediaModel[] = [],
): readonly VideoPromptModelOption[] {
  const liveServices = new Set<MediaServiceKey>();
  const live: { item: VideoPromptModelOption; created: number }[] = [];

  for (const entry of mediaModels) {
    if (entry.kind !== "video") continue;
    const serviceKey = mediaServiceKeyForId(entry.id);
    if (!serviceKey) continue;
    liveServices.add(serviceKey);
    if (entry.from_text === false || !serviceConnected(serviceKey, "video", providerAuth, serverKeys)) continue;
    live.push({
      created: entry.created ?? 0,
      item: {
        id: entry.id,
        fromImageId: entry.from_image_id ?? null,
        referenceId: entry.reference_id ?? null,
        maxImages: entry.max_images ?? 0,
        usesFirstFrame: entry.uses_first_frame === true,
        label: entry.label,
        service: entry.service,
      },
    });
  }

  live.sort((a, b) => b.created - a.created);

  const fallbacks = CURATED_VIDEO_MODELS
    .filter(item => !liveServices.has(item.serviceKey) && serviceConnected(item.serviceKey, "video", providerAuth, serverKeys))
    .map(({ id, fromImageId, referenceId, maxImages, usesFirstFrame, label, service }) => ({
      id,
      fromImageId,
      referenceId,
      maxImages,
      usesFirstFrame,
      label,
      service,
    }));

  return [...live.map(entry => entry.item), ...fallbacks];
}

/// Which provider serves `id`.
export function providerOfModel(id: string): "chat_gpt" | "grok" | "open_router" | DirectChatService {
  if (isChatGptModel(id)) return "chat_gpt";
  if (isGrokModel(id)) return "grok";
  return directServiceOf(id)?.service ?? "open_router";
}

/// Providers and media modes shown in the model picker's left rail.
export function providerRailItems(
  providerAuth: ProviderAuthStatus | null,
  models: readonly ListedModel[],
  serverKeys: ServerKeysStatus | null = null,
  mediaPick: MediaPromptPick | null = null,
  allowMedia = true,
  mediaModels: readonly ListedMediaModel[] = [],
): readonly ProviderRailItem[] {
  const hasChatGpt = providerAuth ? providerAuth.chatgpt_connected : models.some(model => isChatGptModel(model.id));
  const hasGrok = providerAuth ? providerAuth.grok_connected === true : models.some(model => isGrokModel(model.id));
  const hasOpenRouter = providerAuth ? providerAuth.openrouter_connected && providerAuth.openrouter_chat !== false : models.some(model => providerOfModel(model.id) === "open_router");
  const connected = providerAuth ? directChats(providerAuth) : models.map(model => directServiceOf(model.id)?.service);
  const direct = DIRECT_CHAT_SERVICES.filter(({ service }) => connected.includes(service));
  const hasImages = allowMedia && (mediaPick?.kind === "image" || availableImageModels(providerAuth, serverKeys, mediaModels).length > 0);
  const hasVideo = allowMedia && (mediaPick?.kind === "video" || availableVideoModels(providerAuth, serverKeys, mediaModels).length > 0);
  const showMedia = allowMedia && (providerAuth !== null || serverKeys !== null);
  return [
    { id: "chat_gpt", label: "ChatGPT", enabled: hasChatGpt, section: "chat" },
    ...(hasGrok ? [{ id: "grok" as const, label: "Grok", enabled: true, section: "chat" as const }] : []),
    { id: "open_router", label: "OpenRouter", enabled: hasOpenRouter, section: "chat" },
    ...direct.map(({ service, name }) => ({ id: service, label: name, enabled: true, section: "chat" as const })),
    ...(hasImages || showMedia ? [{ id: "images" as const, label: "Images", enabled: hasImages, section: "media" as const }] : []),
    ...(hasVideo || showMedia ? [{ id: "video" as const, label: "Video", enabled: hasVideo, section: "media" as const }] : []),
  ];
}

/// Picks which provider rail tab to highlight when opening the model picker.
export function initialPickerProvider(
  activeId: string,
  rail: readonly ProviderRailItem[],
  mediaPick: MediaPromptPick | null = null,
): ModelPickerProvider {
  if (mediaPick?.kind === "image" && rail.some(item => item.id === "images" && item.enabled)) return "images";
  if (mediaPick?.kind === "video" && rail.some(item => item.id === "video" && item.enabled)) return "video";
  const active = providerOfModel(activeId);
  if (rail.some(item => item.id === active && item.enabled)) return active;
  return rail.find(item => item.enabled)?.id ?? active;
}

/// Known model brand and acronym spellings, matching Beep's `display_name`.
const KNOWN_WORDS: Readonly<Record<string, string>> = {
  claude: "Claude",
  cli: "CLI",
  codestral: "Codestral",
  deepseek: "DeepSeek",
  fim: "FIM",
  gemini: "Gemini",
  glm: "GLM",
  gpt: "GPT",
  grok: "Grok",
  kimi: "Kimi",
  kling: "Kling",
  llama: "Llama",
  minimax: "MiniMax",
  mistral: "Mistral",
  ocr: "OCR",
  openai: "OpenAI",
  oss: "OSS",
  qwen: "Qwen",
  tts: "TTS",
  vl: "VL",
  zai: "Z.ai",
  xai: "xAI",
};

const BRAND_ENTRIES = Object.entries(KNOWN_WORDS);

type JoinKind = "nothing" | "version" | "date";

function joinAfter(part: string): JoinKind {
  let digits = 0;
  for (let i = part.length - 1; i >= 0 && part[i] >= "0" && part[i] <= "9"; i--) digits++;
  if (digits === part.length && (digits >= 4 || part.startsWith("0"))) return "date";
  if (digits >= 1 && digits <= 2 && !part.slice(0, part.length - digits).endsWith(".")) return "version";
  return "nothing";
}

function isSizeToken(lower: string): boolean {
  const body = lower.startsWith("a") ? lower.slice(1) : lower;
  if (!/[bmk]$/.test(body)) return false;
  const num = body.slice(0, -1);
  return /^[0-9][0-9.]*$/.test(num);
}

function letterVersionChar(lower: string): string | null {
  if (lower.length < 2 || !/^[a-z][0-9][0-9.]*$/.test(lower)) return null;
  return lower[0];
}

function formatWord(part: string): string {
  const lower = part.toLowerCase();
  if (Object.hasOwn(KNOWN_WORDS, lower)) return KNOWN_WORDS[lower];

  for (const [brand, known] of BRAND_ENTRIES) {
    if (lower.startsWith(brand) && /^[0-9]/.test(lower.slice(brand.length))) {
      return `${known}${part.slice(brand.length)}`;
    }
  }

  if (isSizeToken(lower)) return lower.toUpperCase();

  const letter = letterVersionChar(lower);
  if (letter !== null) return letter === "o" ? lower : lower.toUpperCase();

  return part.length ? `${part[0].toUpperCase()}${part.slice(1)}` : "";
}

/// Beep-style human-readable model name: splits `-`/`_`/spaces, joins numeric
/// versions (`v4-1` -> `V4.1`), keeps dates, and applies brand casing.
function formatReadableName(raw: string): string {
  const trimmed = raw.trim();
  if (!trimmed) return raw;

  const parenMatch = trimmed.match(/^(.*?)(\s+\([^()]+\))$/);
  const parenSuffix = parenMatch ? parenMatch[2] : "";
  const withoutParen = parenMatch ? parenMatch[1].trim() : trimmed;

  const colon = withoutParen.lastIndexOf(":");
  const variant = colon > 0 && colon < withoutParen.length - 1 ? withoutParen.slice(colon + 1) : null;
  const base = variant === null ? withoutParen : withoutParen.slice(0, colon);

  const parts = base.split(/[-_\s]+/).filter(Boolean);
  if (!parts.length) return trimmed;

  const words: string[] = [];
  let joins: JoinKind = "nothing";

  for (const part of parts) {
    const shortNumber = part.length <= 2 && /^[0-9]+$/.test(part);
    if (shortNumber && joins !== "nothing" && words.length > 0) {
      const sep = joins === "date" ? "-" : ".";
      words[words.length - 1] = `${words[words.length - 1]}${sep}${part}`;
      continue;
    }
    joins = joinAfter(part);
    words.push(formatWord(part));
  }

  const variantSuffix = variant === null ? "" : ` (${formatWord(variant)})`;
  return `${words.join(" ")}${variantSuffix}${parenSuffix}`;
}

const shortNameCache = new Map<string, string>();

/// Short human-readable display name for the compact composer chip and picker rows:
/// "OpenAI: GPT-6.3 Astra" -> "GPT 6.3 Astra", "ChatGPT: GPT-6.3-Astra" -> "GPT 6.3 Astra".
export function shortModelName(name: string): string {
  const cached = shortNameCache.get(name);
  if (cached !== undefined) return cached;

  const colon = name.indexOf(": ");
  const stripped = colon >= 0
    ? name.slice(colon + 2)
    : name.startsWith("openai:")
      ? name.slice("openai:".length)
      : name.includes("/")
        ? name.slice(name.indexOf("/") + 1)
        : name;
  const formatted = formatReadableName(stripped);
  if (shortNameCache.size >= 4096) shortNameCache.clear();
  shortNameCache.set(name, formatted);
  return formatted;
}

/// Human-readable vendor label from `model.name`'s `"Vendor: "` prefix, else its id vendor.
function vendorLabel(model: ListedModel): string {
  const colon = model.name.indexOf(": ");
  if (colon > 0) return model.name.slice(0, colon).trim();
  return formatWord(vendorOf(model.id));
}

/// One row of the composer model picker's left column.
export type ChatModelRow =
  | { kind: "default"; model: string; label: string; note: string; thinking: ThinkingLevel | null }
  | { kind: "normal_chat"; model: string; label: string; note: string; thinking: null }
  | { kind: "listed"; model: ListedModel; label: string; note: string; thinking: ThinkingLevel | null }
  | { kind: "typed"; id: string; label: string; note: string; thinking: ThinkingLevel | null }
  | { kind: "image"; id: string; label: string; note: string; thinking: null }
  | { kind: "video"; id: VideoPromptModel; label: string; note: string; thinking: null };

/// Search results for the left column: rows to display and how many extra matched.
export interface ChatModelSearch {
  readonly rows: readonly ChatModelRow[];
  readonly more: number;
}

/// Lowercase text with `-` and `_` normalized to `.`, so `5.5` matches `claude-opus-5-5`.
const normalizeSearch = (text: string) => text.toLowerCase().replace(/[-_]/g, ".");

const wordsOf = (text: string) => normalizeSearch(text).split(/\s+/).filter(Boolean);

/// Whether `word` starts the level's value or label: `high` is High, not Extra high.
const startsThinking = (word: string, level: { pick: ThinkingLevel; label: string }) =>
  level.pick.startsWith(word) || level.label.toLowerCase().startsWith(word);

/// Whether the search names thinking levels and no model.
export function onlyThinking(query: string): boolean {
  const words = wordsOf(query);
  return words.length > 0 && words.every(word => THINKING_PICKS.some(level => startsThinking(word, level)));
}

/// Matches `models` against normalized search `words`.
function filterModels(models: readonly ListedModel[], words: readonly string[]): ListedModel[] {
  if (!words.length) return [...models];
  return models.filter(model => {
    const haystack = normalizeSearch(`${model.id} ${model.name} ${shortModelName(model.name)}`);
    return words.every(word => haystack.includes(word));
  });
}

/// Groups models sharing a short name so duplicates can be disambiguated cleanly.
function shortNameGroups(models: readonly ListedModel[]): ReadonlyMap<string, readonly ListedModel[]> {
  const groups = new Map<string, ListedModel[]>();
  for (const model of models) {
    const key = shortModelName(model.name).toLowerCase();
    const list = groups.get(key);
    if (list) list.push(model);
    else groups.set(key, [model]);
  }
  return groups;
}

/// Disambiguation note for `model`: when unsearched, headings already separate a
/// plan's models from OpenRouter's, so only same-source name collisions show a vendor;
/// when searching (no headings), cross-source collisions label the plan vs "OpenRouter".
function duplicateNote(model: ListedModel, peers: readonly ListedModel[], searching: boolean): string {
  const mine = planOf(model.id);
  const relevant = searching ? peers : peers.filter(peer => planOf(peer.id) === mine);
  if (relevant.length <= 1) return "";
  const direct = directServiceOf(model.id);
  if (direct) return direct.name;

  const hasPlan = relevant.some(peer => planOf(peer.id) !== null);
  const hasOpenRouter = relevant.some(peer => planOf(peer.id) === null);

  if (hasPlan && hasOpenRouter) {
    if (mine) return `${mine} plan`;
    const openRouterVendors = new Set(relevant.filter(peer => planOf(peer.id) === null).map(vendorLabel));
    return openRouterVendors.size > 1 ? `${vendorLabel(model)} · OpenRouter` : "OpenRouter";
  }

  return vendorLabel(model);
}

/// Builds the Beep-style single-line rows for `query`: `Default` with the Settings
/// model right-aligned, then listed models (suggested first), plus a thinking-level
/// reading (e.g. `sonnet high`) when a search word names a thinking level, and a typed
/// `vendor/model` or `openai:<model>` fallback when not listed. When `provider` is set,
/// rows are scoped to that provider.
const TYPED_IMAGE_MODEL = /^(?:openrouter|openai|google|fal|venice|kling|zai|xai|grok):[a-z0-9][a-z0-9._/-]{0,190}$/i;
const TYPED_VIDEO_MODEL = /^(?:openrouter|google|fal|venice|kling|xai):[a-z0-9][a-z0-9._/-]{0,190}$/i;

/// Looks up the reported unit price of `id` (`service:model`) for `kind`.
export function findMediaPrice(
  mediaPrices: readonly MediaModelPrice[],
  id: string,
  kind: "image" | "video",
): MediaModelPrice | null {
  const lower = id.toLowerCase();
  for (const entry of mediaPrices) {
    if (entry.id.toLowerCase() !== lower) continue;
    if (kind === "video" && entry.unit === "second") return entry;
    if (kind === "image" && (entry.unit === "image" || entry.unit === "megapixel" || entry.unit === "million_tokens")) return entry;
  }
  return null;
}

export function chatModelRows(
  models: readonly ListedModel[],
  defaultModel: ListedModel,
  query: string,
  provider?: ModelPickerProvider,
  options?: {
    readonly imageModels?: readonly ImagePromptModelOption[];
    readonly videoModels?: readonly VideoPromptModelOption[];
    readonly mediaPrices?: readonly MediaModelPrice[];
    readonly activeChatLabel?: string;
    /// The chat's model when it is not the default.
    readonly activeModel?: ListedModel;
  },
): ChatModelSearch {
  const trimmed = query.trim();
  const words = wordsOf(trimmed);
  const chatNote = options?.activeChatLabel || (defaultModel.id ? shortModelName(defaultModel.name) : "Chat");
  const backHaystack = normalizeSearch(`normal chat default ${chatNote}`);
  const imageModels = options?.imageModels ?? [];
  const videoModels = options?.videoModels ?? [];
  const mediaPrices = options?.mediaPrices ?? [];

  if (provider === "images") {
    const rows: ChatModelRow[] = [];
    if (!words.length || words.every(word => backHaystack.includes(word))) {
      rows.push({ kind: "normal_chat", model: defaultModel.id, label: "Normal chat", note: chatNote, thinking: null });
    }
    for (const item of imageModels) {
      const haystack = normalizeSearch(`${item.label} ${item.service} ${item.id} image`);
      if (!words.length || words.every(word => haystack.includes(word))) {
        const cost = formatMediaPrice(findMediaPrice(mediaPrices, item.id, "image"));
        const note = [cost, item.service, item.editId && "refs"].filter(Boolean).join(" · ");
        rows.push({ kind: "image", id: item.id, label: item.label, note, thinking: null });
      }
    }
    if (TYPED_IMAGE_MODEL.test(trimmed) && !imageModels.some(item => item.id.toLowerCase() === trimmed.toLowerCase())) {
      rows.push({ kind: "image", id: trimmed, label: `Use ${trimmed}`, note: "Custom image model", thinking: null });
    }
    return { rows, more: 0 };
  }

  if (provider === "video") {
    const rows: ChatModelRow[] = [];
    if (!words.length || words.every(word => backHaystack.includes(word))) {
      rows.push({ kind: "normal_chat", model: defaultModel.id, label: "Normal chat", note: chatNote, thinking: null });
    }
    for (const item of videoModels) {
      const haystack = normalizeSearch(`${item.label} ${item.service} ${item.id} video`);
      if (!words.length || words.every(word => haystack.includes(word))) {
        const cost = formatMediaPrice(findMediaPrice(mediaPrices, item.id, "video"));
        const note = [cost, item.service, item.referenceId && "refs"].filter(Boolean).join(" · ");
        rows.push({ kind: "video", id: item.id, label: item.label, note, thinking: null });
      }
    }
    if (TYPED_VIDEO_MODEL.test(trimmed) && !videoModels.some(item => item.id.toLowerCase() === trimmed.toLowerCase())) {
      rows.push({ kind: "video", id: trimmed, label: `Use ${trimmed}`, note: "Custom video model", thinking: null });
    }
    return { rows, more: 0 };
  }

  const scoped = provider ? models.filter(model => providerOfModel(model.id) === provider) : models;
  const includeDefault = Boolean(defaultModel.id) && (!provider || providerOfModel(defaultModel.id) === provider);
  const searching = words.length > 0;
  const groups = shortNameGroups(scoped);
  const defaultShort = shortModelName(defaultModel.name);
  const defaultText = normalizeSearch(`default ${defaultShort} ${defaultModel.name} ${defaultModel.id}`);

  const makeListed = (model: ListedModel, thinking: ThinkingLevel | null): ChatModelRow => {
    const short = shortModelName(model.name);
    const label = thinking ? `${short} · ${pickLabel(thinking)}` : short;
    const peers = groups.get(short.toLowerCase()) ?? [];
    const dup = duplicateNote(model, peers, searching);
    const cost = formatInputCost(model.input_price);
    const note = [dup, cost].filter(Boolean).join(" · ");
    return { kind: "listed", model, label, note, thinking };
  };

  const exactFound = filterModels(scoped, words);
  const exactShown = exactFound.slice(0, SHOWN);
  const rows: ChatModelRow[] = exactShown.map(model => makeListed(model, null));

  if (searching && !provider) {
    for (const item of imageModels) {
      const haystack = normalizeSearch(`${item.label} ${item.service} ${item.id} image`);
      if (words.every(word => haystack.includes(word))) {
        const cost = formatMediaPrice(findMediaPrice(mediaPrices, item.id, "image"));
        const note = ["Image", cost, item.service, item.editId && "refs"].filter(Boolean).join(" · ");
        rows.push({ kind: "image", id: item.id, label: item.label, note, thinking: null });
      }
    }
    for (const item of videoModels) {
      const haystack = normalizeSearch(`${item.label} ${item.service} ${item.id} video`);
      if (words.every(word => haystack.includes(word))) {
        const cost = formatMediaPrice(findMediaPrice(mediaPrices, item.id, "video"));
        const note = ["Video", cost, item.service, item.referenceId && "refs"].filter(Boolean).join(" · ");
        rows.push({ kind: "video", id: item.id, label: item.label, note, thinking: null });
      }
    }
  }

  const defaultMatches = includeDefault && (!words.length || words.every(word => defaultText.includes(word)));
  if (defaultMatches) {
    const defaultRow: ChatModelRow = { kind: "default", model: defaultModel.id, label: "Default", note: defaultShort, thinking: null };
    if (words.length && rows.length) rows.push(defaultRow);
    else rows.unshift(defaultRow);
  }

  let extraMore = exactFound.length - exactShown.length;

  // Support Beep-style combined search such as "sonnet high" or "high".
  if (words.length > 0) {
    for (const choice of THINKING_PICKS) {
      if (!words.some(word => startsThinking(word, choice))) continue;

      // The other words of a label, such as the `high` of `extra high`, name the level too.
      const parts = choice.label.toLowerCase().split(" ");
      const rest = words.filter(word => !startsThinking(word, choice) && !parts.some(part => part.startsWith(word)));
      let restMatches = filterModels(scoped, rest).filter(model => takesThinking(model, choice.pick));

      // A level alone keeps the chat's model: it comes first, then the others.
      if (rest.length === 0) {
        const active = options?.activeModel;
        if (active && takesThinking(active, choice.pick)) rows.push(makeListed(active, choice.pick));
        // With no override the default is the chat's model, whatever the provider shown.
        if (defaultModel.id && (includeDefault || !active) && takesThinking(defaultModel, choice.pick)) {
          rows.push({ kind: "default", model: defaultModel.id, label: `Default · ${choice.label}`, note: defaultShort, thinking: choice.pick });
        }
        restMatches = restMatches.filter(model => model.id !== active?.id);
      }

      const cap = Math.max(0, SHOWN - rows.length);
      const shown = restMatches.slice(0, cap);
      for (const model of shown) rows.push(makeListed(model, choice.pick));
      extraMore += Math.max(0, restMatches.length - shown.length);
    }
  }

  const typed = typedModel(trimmed);
  if (typed.ok && (!provider || providerOfModel(typed.id) === provider) && !scoped.some(model => model.id === typed.id)) {
    rows.push({ kind: "typed", id: typed.id, label: `Use ${typed.id}`, note: "not listed", thinking: null });
  }

  return { rows, more: extraMore };
}

/// Stable key for a picker row.
export function chatModelRowKey(row: ChatModelRow): string {
  const tail = row.thinking ? `:${row.thinking}` : "";
  switch (row.kind) {
    case "default": return `default${tail}`;
    case "normal_chat": return "normal-chat";
    case "listed": return `m-${row.model.id}${tail}`;
    case "typed": return `t-${row.id}${tail}`;
    case "image": return `i-${row.id}`;
    case "video": return `v-${row.id}`;
  }
}

/// The model id picking `row` sets (null clears the override back to Settings' default).
export function chatModelRowValue(row: Exclude<ChatModelRow, { kind: "image" | "video" | "normal_chat" }>): string | null {
  switch (row.kind) {
    case "default": return null;
    case "listed": return row.model.id;
    case "typed": return row.id;
  }
}

/// Subtle section heading over `rows[index]` when not searching.
export function chatModelHeading(
  rows: readonly ChatModelRow[],
  index: number,
  query: string,
  provider?: ModelPickerProvider,
): "ChatGPT plan" | "Grok plan" | "Recommended" | "All models" | "Images" | "Video" | null {
  const row = rows[index];
  if (query.trim()) return null;
  if (row?.kind === "image") return rows[index - 1]?.kind === "image" ? null : "Images";
  if (row?.kind === "video") return rows[index - 1]?.kind === "video" ? null : "Video";
  if (row?.kind !== "listed") return null;
  if (provider && provider !== "open_router") return null;
  const groupOf = (model: ListedModel) => {
    const plan = planOf(model.id);
    if (plan) return `${plan} plan` as const;
    return model.suggested ? "Recommended" : "All models";
  };
  const group = groupOf(row.model);
  const before = rows[index - 1];
  const prev = before?.kind === "listed" ? groupOf(before.model) : null;
  return prev === group ? null : group;
}

/// Hover tooltip for a model row: full id, price, context and speed without cluttering the row.
export function chatModelTooltip(row: ChatModelRow): string {
  switch (row.kind) {
    case "default": return `Settings default (${row.model})`;
    case "normal_chat": return "Return to normal chat";
    case "image": return `Generate image with ${row.label} (${row.id})`;
    case "video": return `Generate video with ${row.label} (${row.id})`;
    case "typed":
      if (planOf(row.id)) return `Use ${planOf(row.id)} model ${row.id}`;
      return directServiceOf(row.id) ? `Use ${directServiceOf(row.id)?.name} model ${row.id}` : `Use custom OpenRouter id ${row.id}`;
    case "listed": {
      const details = [
        row.model.id,
        pricePair(row.model),
        formatContext(row.model.context_length),
        row.model.first_token_ms ? `~${seconds(row.model.first_token_ms)}` : "",
      ].filter(Boolean);
      return details.join(" · ");
    }
  }
}

/// Display model for the combined composer pill.
export interface ModelPillView {
  readonly modelText: string;
  readonly modelPicked: boolean;
  readonly thinkingText: string | null;
  readonly thinkingPicked: boolean;
  readonly ariaLabel: string;
  readonly title: string;
}

/// Builds the combined pill text and accessible label for the active model and thinking level.
export function modelPillView(
  shortName: string,
  modelOverridden: boolean,
  thinking: ThinkingLevel,
  thinkingOverridden: boolean,
  reasons: boolean,
): ModelPillView {
  const showThinking = reasons || thinkingOverridden;
  const thinkingLabel = pickLabel(thinking);
  const modelPart = modelOverridden ? `Model: ${shortName}` : `Model: ${shortName} (default)`;
  const thinkingPart = thinkingOverridden ? `Thinking: ${thinkingLabel}` : `Thinking: ${thinkingLabel} (default)`;
  return {
    modelText: shortName,
    modelPicked: modelOverridden,
    thinkingText: showThinking ? thinkingLabel : null,
    thinkingPicked: thinkingOverridden,
    ariaLabel: showThinking ? `${modelPart}, ${thinkingPart}` : modelPart,
    title: "Switch model or thinking level for this chat",
  };
}

/// A box on screen, in CSS pixels.
export interface PickerRect {
  readonly top: number;
  readonly left: number;
  readonly width: number;
  readonly height: number;
}

/// Computed popover coordinates; `maxHeight` is set when clamped to available viewport space.
export interface PickerPlacement {
  readonly top: number;
  readonly left: number;
  readonly width: number;
  readonly maxHeight: number | null;
}

/// The popover's full size, in the window and floating over the quick bar, and its space from the
/// view's edges and from the pill.
export const PICKER_SIZE = { width: 680, height: 360 } as const;
export const BAR_PICKER_SIZE = { width: 560, height: 340 } as const;
const PICKER_MARGIN = 8;
/// Leaves its shadow room in the bar's window.
export const BAR_PICKER_MARGIN = 20;
const PICKER_GAP = 6;

/// How tall the bar's window must be to show the whole popover below a pill that ends at `bottom`.
export const heightBelowPill = (bottom: number): number => bottom + PICKER_GAP + BAR_PICKER_SIZE.height + BAR_PICKER_MARGIN;

/// Whether two computed placements have identical coordinates and height clamp.
export function samePickerPlacement(a: PickerPlacement | null, b: PickerPlacement): boolean {
  return a !== null && a.top === b.top && a.left === b.left && a.width === b.width && a.maxHeight === b.maxHeight;
}

/// Places the popover above `anchor` with left edges aligned, moved left as far as the view
/// needs, when it fits there; else below, else on the roomier side cut to fit.
export function placeModelPicker(
  anchor: PickerRect,
  size: { readonly width: number; readonly height: number },
  view: { readonly width: number; readonly height: number },
  margin: number = PICKER_MARGIN,
  gap = PICKER_GAP,
): PickerPlacement {
  const width = Math.min(size.width, Math.max(0, view.width - 2 * margin));
  const left = Math.max(margin, Math.min(anchor.left, view.width - margin - width));
  const above = anchor.top - gap - margin;
  const below = view.height - (anchor.top + anchor.height) - gap - margin;
  const under = Math.min(view.height - margin, anchor.top + anchor.height + gap);
  const over = (h: number) => Math.max(margin, anchor.top - gap - h);

  if (size.height <= above) return { top: over(size.height), left, width, maxHeight: null };
  if (size.height <= below) return { top: under, left, width, maxHeight: null };

  if (above >= below) {
    const h = Math.max(120, above);
    return { top: over(h), left, width, maxHeight: h };
  }

  return { top: under, left, width, maxHeight: Math.max(120, below) };
}

// ---------- Image & video composer prompt helpers ----------

export type PreparedMediaPrompt =
  | { readonly ok: true; readonly prompt: string }
  | { readonly ok: false; readonly error: string };

/// Prompt placeholder shown while an image or video generator is active in the composer.
export function mediaAskPlaceholder(mediaPick: MediaPromptPick, attachedPictures: number): string {
  if (mediaPick.kind === "image") {
    if (attachedPictures === 1) return "Describe the image using this reference image…";
    if (attachedPictures > 1) return "Describe the image using these reference images…";
    return `Describe the image to make with ${mediaPick.label}…`;
  }
  if (attachedPictures === 1) return "Describe the video using this reference image…";
  if (attachedPictures > 1) return "Describe the video using these reference images…";
  return `Describe the video to make with ${mediaPick.label}…`;
}

/// Builds 1-based `[{"attached": 1}, ...]` references, or `null` past `max`.
export function buildMediaReferences(attachedPictures: number, max: number): readonly MediaReference[] | null {
  if (!Number.isInteger(attachedPictures) || attachedPictures < 0 || attachedPictures > max) {
    return null;
  }
  return Array.from({ length: attachedPictures }, (_, index) => ({ attached: index + 1 }));
}

const MEDIA_DIRECTIVE_TEXT_TAIL =
  /\n\n\[Thingy (?:image: use image_gen|video: use video_gen) with model [a-z0-9]+:[a-z0-9._/-]+(?: and (?:first_frame \{"attached":\d+\}|(?:images|references) \[\{"attached":\d+\}(?:,\{"attached":\d+\})*\]))?\]$/i;

const MEDIA_DIRECTIVE_HTML_TAIL =
  /(?:\s*<p>\[Thingy (?:image: use image_gen|video: use video_gen) with model [a-z0-9]+:[a-z0-9._/-]+(?: and (?:first_frame \{(?:"|&quot;)attached(?:"|&quot;):\d+\}|(?:images|references) \[\{(?:"|&quot;)attached(?:"|&quot;):\d+\}(?:,\{(?:"|&quot;)attached(?:"|&quot;):\d+\})*\]))?\]<\/p>|(?:<br\s*\/?>){2}\[Thingy (?:image: use image_gen|video: use video_gen) with model [a-z0-9]+:[a-z0-9._/-]+(?: and (?:first_frame \{(?:"|&quot;)attached(?:"|&quot;):\d+\}|(?:images|references) \[\{(?:"|&quot;)attached(?:"|&quot;):\d+\}(?:,\{(?:"|&quot;)attached(?:"|&quot;):\d+\})*\]))?\])\s*$/i;

/// Removes an earlier trailing media directive so re-editing a queued prompt stays clean.
export function stripMediaDirective(text: string): string {
  return text.replace(MEDIA_DIRECTIVE_TEXT_TAIL, "");
}

/// Removes the trailing composer `image_gen` or `video_gen` directive from rendered user bubble HTML without touching user text.
export function cleanMediaDirectiveHtml(html: string): string {
  if (!html.includes("[Thingy image: use image_gen") && !html.includes("[Thingy video: use video_gen")) return html;
  return html.replace(MEDIA_DIRECTIVE_HTML_TAIL, "");
}

/// What `id` does with attached pictures, as listed.
function videoImageSpec(id: string, listed: readonly VideoPromptModelOption[]): {
  readonly fromImageId: string | null;
  readonly referenceId: string | null;
  readonly maxImages: number;
  readonly usesFirstFrame: boolean;
} {
  // A typed id has no row: the server and the provider say what it takes.
  return listed.find(item => item.id === id)
    ?? { fromImageId: id, referenceId: null, maxImages: MAX_VIDEO_GEN_REFERENCES, usesFirstFrame: true };
}

/// Formats an outgoing chat message so `image_gen` or `video_gen` receives the chosen model
/// and any 1-based attached reference images, rejecting invalid reference counts visibly.
export function prepareMediaPrompt(input: {
  readonly text: string;
  readonly attachedPictures: number;
  readonly pick: MediaPromptPick;
  readonly imageModels: readonly ImagePromptModelOption[];
  readonly videoModels: readonly VideoPromptModelOption[];
}): PreparedMediaPrompt {
  const { pick } = input;
  const videoSpec = pick.kind === "video" ? videoImageSpec(pick.id, input.videoModels) : null;
  const maxRefs = videoSpec ? videoSpec.maxImages : MAX_IMAGE_GEN_REFERENCES;
  if (maxRefs === 0 && input.attachedPictures > 0) {
    return { ok: false, error: `${pick.label} makes videos from text only` };
  }
  const references = buildMediaReferences(input.attachedPictures, maxRefs);
  if (references === null) {
    return {
      ok: false,
      error: pick.kind === "video"
        ? `${pick.label} takes up to ${maxRefs} reference ${maxRefs === 1 ? "image" : "images"} in one message`
        : `Image generation takes up to ${MAX_IMAGE_GEN_REFERENCES} reference images in one message`,
    };
  }

  const summary = stripMediaDirective(input.text).trim();
  if (!summary && references.length === 0) {
    return {
      ok: false,
      error: pick.kind === "video"
        ? `Describe the video to make with ${pick.label}`
        : `Describe the image to make with ${pick.label}`,
    };
  }

  if (pick.kind === "image") {
    const curated = CURATED_IMAGE_MODELS.find(item => item.id === pick.id);
    if (references.length > 0 && curated && curated.editId === null) {
      return { ok: false, error: `${pick.label} only makes new images from text` };
    }
    const editId = input.imageModels.find(item => item.id === pick.id)?.editId ?? curated?.editId;
    const modelId = references.length > 0 && editId ? editId : pick.id;
    const visible = summary || `Make an image from the attached reference ${references.length === 1 ? "image" : "images"}.`;
    const directive = references.length > 0
      ? `[Thingy image: use image_gen with model ${modelId} and images ${JSON.stringify(references)}]`
      : `[Thingy image: use image_gen with model ${modelId}]`;
    return { ok: true, prompt: `${visible}\n\n${directive}` };
  }

  const visible = summary || `Make a video from the attached reference ${references.length === 1 ? "image" : "images"}.`;
  let directive: string;
  if (references.length === 0) {
    directive = `[Thingy video: use video_gen with model ${pick.id}]`;
  } else if (videoSpec?.usesFirstFrame && videoSpec.fromImageId && references.length === 1) {
    directive = `[Thingy video: use video_gen with model ${videoSpec.fromImageId} and first_frame ${JSON.stringify(references[0])}]`;
  } else {
    directive = `[Thingy video: use video_gen with model ${videoSpec?.referenceId ?? pick.id} and references ${JSON.stringify(references)}]`;
  }

  return { ok: true, prompt: `${visible}\n\n${directive}` };
}

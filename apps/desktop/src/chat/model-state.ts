// Per-chat model overrides and pure view-model helpers for the Beep-style
// combined model and thinking picker in the composer.

import { z } from "zod/v4";
import { formatContext, isChatGptModel, pricePair, seconds, SHOWN, typedModel, vendorOf, type ListedModel, type ProviderAuthStatus } from "../settings/models-state.ts";
import { pickLabel, THINKING_PICKS, type ThinkingLevel } from "./thinking-state.ts";

/// Model provider shown in the model picker's left rail.
export type ModelPickerProvider = "chat_gpt" | "open_router";

/// One entry in the model picker's left provider rail.
export interface ProviderRailItem {
  readonly id: ModelPickerProvider;
  readonly label: string;
  readonly enabled: boolean;
}

/// Which provider serves `id`.
export function providerOfModel(id: string): ModelPickerProvider {
  return isChatGptModel(id) ? "chat_gpt" : "open_router";
}

/// Providers shown in the model picker's left rail, enabled when chats can run on them or present in `models`.
export function providerRailItems(providerAuth: ProviderAuthStatus | null, models: readonly ListedModel[]): readonly ProviderRailItem[] {
  const hasChatGpt = providerAuth ? providerAuth.chatgpt_connected : models.some(model => isChatGptModel(model.id));
  const hasOpenRouter = providerAuth ? providerAuth.openrouter_connected && providerAuth.openrouter_chat !== false : models.some(model => !isChatGptModel(model.id));
  return [
    { id: "chat_gpt", label: "ChatGPT", enabled: hasChatGpt },
    { id: "open_router", label: "OpenRouter", enabled: hasOpenRouter },
  ];
}

/// Picks which provider rail tab to highlight when opening the model picker.
export function initialPickerProvider(activeId: string, rail: readonly ProviderRailItem[]): ModelPickerProvider {
  const active = providerOfModel(activeId);
  if (rail.some(item => item.id === active && item.enabled)) return active;
  return rail.find(item => item.enabled)?.id ?? active;
}

/// Per-chat model overrides, and the one picked for a new chat before its first turn.
export interface ModelPicks {
  readonly chats: Readonly<Record<string, string>>;
  readonly fresh: string | null;
}

export const NO_MODEL_PICKS: ModelPicks = { chats: {}, fresh: null };

const MODEL_ID = z.string().min(1).max(200);
const STORED = z.object({ chats: z.record(z.string(), MODEL_ID), fresh: MODEL_ID.nullable() });

/// Explicit model override for chat `session` (or a new chat when null); null follows Settings.
export function modelOverrideOf(picks: ModelPicks, session: string | null): string | null {
  return session === null ? picks.fresh : picks.chats[session] ?? null;
}

/// `picks` with chat `session` set to `model`; null or matching `settingsDefault` clears the override.
export function chooseModel(picks: ModelPicks, session: string | null, model: string | null, settingsDefault: string | null): ModelPicks {
  const next = model === null || model === settingsDefault ? null : model;

  if (session === null) return { ...picks, fresh: next };

  const { [session]: _, ...others } = picks.chats;
  return { ...picks, chats: next === null ? others : { ...others, [session]: next } };
}

/// A new chat began as `session`: it keeps the model picked for it, and the next new chat starts on Settings' default.
export function adoptModel(picks: ModelPicks, session: string): ModelPicks {
  if (picks.fresh === null) return picks;
  return { chats: { ...picks.chats, [session]: picks.fresh }, fresh: null };
}

/// Model picks as kept in storage; anything unreadable is none.
export function parseModelPicks(raw: string | null): ModelPicks {
  if (raw === null) return NO_MODEL_PICKS;

  try {
    const parsed = STORED.safeParse(JSON.parse(raw));
    return parsed.success ? parsed.data : NO_MODEL_PICKS;
  } catch {
    return NO_MODEL_PICKS;
  }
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
  | { kind: "listed"; model: ListedModel; label: string; note: string; thinking: ThinkingLevel | null }
  | { kind: "typed"; id: string; label: string; note: string; thinking: ThinkingLevel | null };

/// Search results for the left column: rows to display and how many extra matched.
export interface ChatModelSearch {
  readonly rows: readonly ChatModelRow[];
  readonly more: number;
}

/// Lowercase text with `-` and `_` normalized to `.`, so `5.5` matches `claude-opus-5-5`.
const normalizeSearch = (text: string) => text.toLowerCase().replace(/[-_]/g, ".");

const wordsOf = (text: string) => normalizeSearch(text).split(/\s+/).filter(Boolean);

const startsThinking = (word: string, level: { pick: ThinkingLevel; label: string }) =>
  level.pick.startsWith(word) || level.label.toLowerCase().startsWith(word);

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

/// Disambiguation note for `model`: when unsearched, headings already separate
/// ChatGPT plan from OpenRouter, so only same-source name collisions show a vendor;
/// when searching (no headings), cross-source collisions label "ChatGPT plan" vs "OpenRouter".
function duplicateNote(model: ListedModel, peers: readonly ListedModel[], searching: boolean): string {
  const mineIsChatGpt = isChatGptModel(model.id);
  const relevant = searching ? peers : peers.filter(peer => isChatGptModel(peer.id) === mineIsChatGpt);
  if (relevant.length <= 1) return "";

  const hasChatGpt = relevant.some(peer => isChatGptModel(peer.id));
  const hasOpenRouter = relevant.some(peer => !isChatGptModel(peer.id));

  if (hasChatGpt && hasOpenRouter) {
    if (mineIsChatGpt) return "ChatGPT plan";
    const openRouterVendors = new Set(relevant.filter(peer => !isChatGptModel(peer.id)).map(vendorLabel));
    return openRouterVendors.size > 1 ? `${vendorLabel(model)} · OpenRouter` : "OpenRouter";
  }

  return vendorLabel(model);
}

/// Builds the Beep-style single-line rows for `query`: `Default` with the Settings
/// model right-aligned, then listed models (suggested first), plus a thinking-level
/// reading (e.g. `sonnet high`) when a search word names a thinking level, and a typed
/// `vendor/model` or `openai:<model>` fallback when not listed. When `provider` is set,
/// rows are scoped to that provider.
export function chatModelRows(
  models: readonly ListedModel[],
  defaultModel: ListedModel,
  query: string,
  provider?: ModelPickerProvider,
): ChatModelSearch {
  const scoped = provider ? models.filter(model => providerOfModel(model.id) === provider) : models;
  const includeDefault = !provider || providerOfModel(defaultModel.id) === provider;
  const trimmed = query.trim();
  const words = wordsOf(trimmed);
  const searching = words.length > 0;
  const groups = shortNameGroups(scoped);
  const defaultShort = shortModelName(defaultModel.name);
  const defaultText = normalizeSearch(`default ${defaultShort} ${defaultModel.name} ${defaultModel.id}`);

  const makeListed = (model: ListedModel, thinking: ThinkingLevel | null): ChatModelRow => {
    const short = shortModelName(model.name);
    const label = thinking ? `${short} · ${pickLabel(thinking)}` : short;
    const peers = groups.get(short.toLowerCase()) ?? [];
    const note = duplicateNote(model, peers, searching);
    return { kind: "listed", model, label, note, thinking };
  };

  const exactFound = filterModels(scoped, words);
  const exactShown = exactFound.slice(0, SHOWN);
  const rows: ChatModelRow[] = exactShown.map(model => makeListed(model, null));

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
      const rest = words.filter(word => !startsThinking(word, choice));
      if (rest.length === words.length) continue;

      const restMatches = filterModels(scoped, rest).filter(model => model.reasoning !== false || choice.pick === "off");
      if (rest.length === 0) {
        if (includeDefault && (defaultModel.reasoning !== false || choice.pick === "off")) {
          rows.push({ kind: "default", model: defaultModel.id, label: `Default · ${choice.label}`, note: defaultShort, thinking: choice.pick });
        }
        continue;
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
    case "listed": return `m-${row.model.id}${tail}`;
    case "typed": return `t-${row.id}${tail}`;
  }
}

/// The model id picking `row` sets (null clears the override back to Settings' default).
export function chatModelRowValue(row: ChatModelRow): string | null {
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
): "ChatGPT plan" | "Recommended" | "All models" | null {
  const row = rows[index];
  if (query.trim() || row?.kind !== "listed") return null;
  if (provider === "chat_gpt") return null;
  const group = isChatGptModel(row.model.id) ? "ChatGPT plan" : row.model.suggested ? "Recommended" : "All models";
  const before = rows[index - 1];
  const prev = before?.kind === "listed"
    ? (isChatGptModel(before.model.id) ? "ChatGPT plan" : before.model.suggested ? "Recommended" : "All models")
    : null;
  return prev === group ? null : group;
}

/// Hover tooltip for a model row: full id, price, context and speed without cluttering the row.
export function chatModelTooltip(row: ChatModelRow): string {
  switch (row.kind) {
    case "default": return `Settings default (${row.model})`;
    case "typed": return isChatGptModel(row.id) ? `Use ChatGPT model ${row.id}` : `Use custom OpenRouter id ${row.id}`;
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
  margin = 8,
  gap = 6,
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

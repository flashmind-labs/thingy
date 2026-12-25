// The embedding model the user's memories are in (GetEmbeddingSettings): the
// choices Settings lists, and what a move to another model shows while it runs.

/// One model the server embeds with (EmbeddingModelChoice).
export interface EmbeddingModelChoice {
  id: string;
  label: string;
  dimensions: number;
  /// USD per million input tokens.
  usd_per_million: number;
  /// The server calls its maker with the maker's own key, not OpenRouter.
  direct: boolean;
}

/// Memories moving to another model, or stopped by an error (EmbeddingMove).
export interface EmbeddingMove {
  to: string;
  done: number;
  total: number;
  error: string | null;
}

/// The server's answer (EmbeddingSettings).
export interface EmbeddingSettings {
  /// The server's default first.
  models: EmbeddingModelChoice[];
  default: string;
  /// The user's pick; null follows the default.
  picked: string | null;
  /// The model recall reads now.
  current: string;
  moving: EmbeddingMove | null;
}

/// What the section shows: settled, a move under way, or a move that stopped.
export type MoveView =
  | { kind: "settled" }
  | { kind: "moving"; line: string }
  | { kind: "failed"; line: string; error: string; back: string };

/// How often Settings asks again while memories move, in milliseconds.
export const MOVE_POLL_MS = 2_000;

/// The model's name, or its id when the server does not list it.
export function modelLabel(settings: EmbeddingSettings, id: string): string {
  return settings.models.find(model => model.id === id)?.label ?? id;
}

/// Who serves the model `id`: its maker, on the maker's own key, else OpenRouter.
export function embeddingProvider(settings: EmbeddingSettings, id: string): "Google" | "OpenAI" | "OpenRouter" {
  if (!settings.models.find(model => model.id === id)?.direct) return "OpenRouter";
  return id.startsWith("google/") ? "Google" : "OpenAI";
}

/// A model's price, such as "$0.20 per 1M tokens".
export function modelPrice(model: EmbeddingModelChoice): string {
  return model.usd_per_million === 0 ? "Free" : `$${model.usd_per_million.toFixed(2)} per 1M tokens`;
}

/// A model's width, such as "3,072 dimensions".
export function modelDimensions(model: EmbeddingModelChoice): string {
  return `${model.dimensions.toLocaleString("en-US")} dimensions`;
}

/// The models whose name or id holds every word of `query`, in the server's order.
export function searchModels(settings: EmbeddingSettings, query: string): EmbeddingModelChoice[] {
  const words = query.toLowerCase().split(/\s+/).filter(Boolean);
  return settings.models.filter(model => words.every(word => `${model.label} ${model.id}`.toLowerCase().includes(word)));
}

/// The model a row stands for as the server takes it: null for the default.
export function pickFor(settings: EmbeddingSettings, id: string): string | null {
  return id === settings.default ? null : id;
}

/// The row lit: the pick, the model a failed move goes to, or the default.
export function litModel(settings: EmbeddingSettings): string {
  return settings.moving?.to ?? settings.picked ?? settings.default;
}

/// What a move shows: how far it got, or why it stopped and where it can go back to.
export function moveView(settings: EmbeddingSettings): MoveView {
  const move = settings.moving;
  if (!move) return { kind: "settled" };

  const count = `${move.done.toLocaleString("en-US")} of ${move.total.toLocaleString("en-US")} memories`;
  const to = modelLabel(settings, move.to);
  const line = move.to === settings.current ? `Embedding ${count} again with ${to}` : `Moving ${count} to ${to}`;
  if (move.error === null) return { kind: "moving", line };
  return { kind: "failed", line: `${line} stopped.`, error: move.error, back: modelLabel(settings, settings.current) };
}

/// Picks are refused while a move runs; a failed one may switch back or elsewhere.
export function pickerLocked(settings: EmbeddingSettings): boolean {
  return moveView(settings).kind === "moving";
}

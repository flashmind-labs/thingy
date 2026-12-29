// When the server compacts the user's chats on its own (GetCompactionSettings):
// the choices Settings offers and the prompt size they give on a model, by
// the same rule the server compacts by (agent/compaction.rs).
import { formatContext as tokens } from "./models-state.ts";

/// The server's answer (CompactionSettings).
export interface CompactionSettings {
  enabled: boolean;
  /// Percent of the model's context window.
  percent: number;
  /// The most tokens a prompt may reach, whatever the window.
  cap_tokens: number;
}

/// The shares of the window Settings offers.
export const PERCENT_CHOICES: readonly number[] = [50, 65, 80, 95];
/// The highest cap the server takes. It is past every window, so it is no cap.
export const NO_CAP = 10_000_000;
/// The caps Settings offers, in tokens.
export const CAP_CHOICES: readonly number[] = [NO_CAP, 100_000, 250_000, 500_000];

/// The shares of the window a user may type, as the server accepts.
export const PERCENT_RANGE = { min: 10, max: 100 } as const;
/// The caps a user may type, in tokens, as the server accepts.
export const CAP_RANGE = { min: 8_000, max: NO_CAP } as const;

/// A typed value read: the number to save, or why it cannot be saved.
export type Parsed = { ok: true; value: number } | { ok: false; error: string };

/// Reads a typed share of the window, such as "65" or "65%".
export function parsePercent(text: string): Parsed {
  const match = /^(\d+)\s*%?$/.exec(text.trim());
  if (!match) return { ok: false, error: `Type a whole percent from ${PERCENT_RANGE.min} to ${PERCENT_RANGE.max}.` };
  const value = Number(match[1]);
  if (value < PERCENT_RANGE.min || value > PERCENT_RANGE.max) return { ok: false, error: `${value}% is out of range: pick ${PERCENT_RANGE.min}% to ${PERCENT_RANGE.max}%.` };
  return { ok: true, value };
}

/// Reads a typed cap in tokens, such as "180000", "180k" or "1.5M".
export function parseCap(text: string): Parsed {
  const match = /^(\d+(?:\.\d+)?)\s*([km])?$/i.exec(text.trim().replace(/[,_\s](?=\d)/g, ""));
  const range = `${tokens(CAP_RANGE.min)} to ${tokens(CAP_RANGE.max)}`;
  if (!match) return { ok: false, error: `Type a number of tokens, such as 180K or 1.5M, from ${range}.` };
  const unit = match[2]?.toLowerCase() ?? "";
  const scale = unit === "k" ? 1_000 : unit === "m" ? 1_000_000 : 1;
  const value = Math.round(Number(match[1]) * scale);
  if (value < CAP_RANGE.min || value > CAP_RANGE.max) return { ok: false, error: `${tokens(value)} tokens is out of range: pick ${range}.` };
  return { ok: true, value };
}

/// The room the agent keeps for the model's reply; it never compacts later than that.
const REPLY_RESERVE = 16_384;

/// The prompt size at which a chat on a model with `window` compacts on its own; null when off.
export function compactsAt(settings: CompactionSettings, window: number): number | null {
  if (!settings.enabled) return null;
  const share = Math.floor(window * settings.percent / 100);
  const replyRoom = Math.max(window - REPLY_RESERVE, Math.floor(window / 5) * 4);
  return Math.min(settings.cap_tokens, share, replyRoom);
}

/// A cap as Settings names it.
export function capLabel(cap: number): string {
  return cap >= NO_CAP ? "No cap" : tokens(cap);
}

/// What the setting means for the chat model, whose window is `window` (null when unknown).
export function compactionNote(settings: CompactionSettings, model: string, window: number | null): string {
  if (!settings.enabled) return "Off: a chat is summarized only when it no longer fits the model's window.";
  const share = `${settings.percent}% of the model's window`;
  const rule = settings.cap_tokens >= NO_CAP ? share : `${share}, at most ${tokens(settings.cap_tokens)} tokens`;
  if (window === null) return `Chats compact at ${rule}.`;
  const at = compactsAt(settings, window) ?? 0;
  return `Chats on ${model} (${tokens(window)} window) compact at ${tokens(at)} tokens: ${rule}.`;
}

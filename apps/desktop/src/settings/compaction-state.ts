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
/// The caps Settings offers, in tokens.
export const CAP_CHOICES: readonly number[] = [100_000, 250_000, 500_000, 1_000_000];

/// The room the agent keeps for the model's reply; it never compacts later than that.
const REPLY_RESERVE = 16_384;

/// The prompt size at which a chat on a model with `window` compacts on its own; null when off.
export function compactsAt(settings: CompactionSettings, window: number): number | null {
  if (!settings.enabled) return null;
  const share = Math.floor(window * settings.percent / 100);
  const replyRoom = Math.max(window - REPLY_RESERVE, Math.floor(window / 5) * 4);
  return Math.min(settings.cap_tokens, share, replyRoom);
}

/// What the setting means for the chat model, whose window is `window` (null when unknown).
export function compactionNote(settings: CompactionSettings, model: string, window: number | null): string {
  if (!settings.enabled) return "Off: a chat is summarized only when it no longer fits the model's window.";
  const rule = `${settings.percent}% of the model's window, at most ${tokens(settings.cap_tokens)} tokens`;
  if (window === null) return `Chats compact at ${rule}.`;
  const at = compactsAt(settings, window) ?? 0;
  return `Chats on ${model} (${tokens(window)} window) compact at ${tokens(at)} tokens: ${rule}.`;
}

/// The settings shown with one part changed.
export function withChoice(settings: CompactionSettings, change: Partial<CompactionSettings>): CompactionSettings {
  return { ...settings, ...change };
}

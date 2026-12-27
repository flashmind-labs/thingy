// How long Thingy thinks in a chat: the Settings > Models > Chat level by
// default, or a level the user fixed for that chat until they change it.

import { z } from "zod/v4";

/// A thinking level the composer picks, as `ReasoningLevel` names it.
export type ThinkingLevel = "off" | "low" | "medium" | "high";

/// Fallback thinking level before Settings > Models has loaded, matching the server default.
export const DEFAULT_THINKING: ThinkingLevel = "low";

/// The picker's choices, in order, with their labels.
export const THINKING_PICKS: readonly { pick: ThinkingLevel; label: string; hint: string }[] = [
  { pick: "off", label: "Off", hint: "Answers straight away" },
  { pick: "low", label: "Low", hint: "Thinks briefly" },
  { pick: "medium", label: "Medium", hint: "Thinks it through" },
  { pick: "high", label: "High", hint: "Thinks longest" },
];

/// The per-chat overrides, and the one a new chat takes when it begins.
/// Absence means the chat follows Settings > Models > Chat.
export interface Picks<T extends string> {
  readonly chats: Readonly<Record<string, T>>;
  readonly fresh: T | null;
}

const NO_PICKS: Picks<never> = { chats: {}, fresh: null };

/// How picks of `value` are kept in storage.
export const picksOf = <T extends string>(value: z.ZodType<T>): z.ZodType<Picks<T>> =>
  z.object({ chats: z.record(z.string(), value), fresh: value.nullable() });

/// Maps any server `ReasoningLevel` (or null) onto one of the four composer levels.
export function normalizeThinking(level: string | null): ThinkingLevel {
  switch (level) {
    case "off": return "off";
    case "minimal":
    case "low": return "low";
    case "medium": return "medium";
    case "high":
    case "xhigh":
    case "max": return "high";
    default: return DEFAULT_THINKING;
  }
}

/// The explicit override for chat `session` (or a new chat when null); null follows Settings.
export function overrideOf<T extends string>(picks: Picks<T>, session: string | null): T | null {
  return session === null ? picks.fresh : picks.chats[session] ?? null;
}

/// `picks` with chat `session` (a new chat when null) set to `pick`; null or picking
/// `settingsDefault` clears the override so the chat follows Settings again.
export function choose<T extends string>(picks: Picks<T>, session: string | null, pick: T | null, settingsDefault: T | null): Picks<T> {
  const next = pick === settingsDefault ? null : pick;

  if (session === null) return { ...picks, fresh: next };

  const { [session]: _, ...others } = picks.chats;
  return { ...picks, chats: next === null ? others : { ...others, [session]: next } };
}

/// A new chat began as `session`: it keeps the pick made for it, and
/// the next new chat starts on Settings' default.
export function adopt<T extends string>(picks: Picks<T>, session: string): Picks<T> {
  if (picks.fresh === null) return picks;
  return { chats: { ...picks.chats, [session]: picks.fresh }, fresh: null };
}

/// The label of `pick`.
export function pickLabel(pick: ThinkingLevel): string {
  return THINKING_PICKS.find(choice => choice.pick === pick)?.label ?? "Low";
}

/// Picks as kept in storage under `key`; anything unreadable is none.
export function storedPicks<T extends string>(key: string, stored: z.ZodType<Picks<T>>): Picks<T> {
  try { return stored.safeParse(JSON.parse(localStorage.getItem(key) ?? "null")).data ?? NO_PICKS; } catch { return NO_PICKS; }
}

export function savePicks(key: string, picks: Picks<string>) {
  try { localStorage.setItem(key, JSON.stringify(picks)); } catch {}
}

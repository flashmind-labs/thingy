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

/// The per-chat thinking overrides, and the one a new chat takes when it begins.
/// Absence means the chat follows Settings > Models > Chat.
export interface ThinkingPicks {
  readonly chats: Readonly<Record<string, ThinkingLevel>>;
  readonly fresh: ThinkingLevel | null;
}

export const NO_PICKS: ThinkingPicks = { chats: {}, fresh: null };

const LEVEL = z.enum(["off", "low", "medium", "high"]);
const STORED = z.object({ chats: z.record(z.string(), LEVEL), fresh: LEVEL.nullable() });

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
export function overrideOf(picks: ThinkingPicks, session: string | null): ThinkingLevel | null {
  return session === null ? picks.fresh : picks.chats[session] ?? null;
}

/// The level shown for chat `session`: its override if set, else `settingsDefault`.
export function pickOf(picks: ThinkingPicks, session: string | null, settingsDefault: ThinkingLevel = DEFAULT_THINKING): ThinkingLevel {
  return overrideOf(picks, session) ?? settingsDefault;
}

/// `picks` with chat `session` (a new chat when null) set to `pick`; null or picking
/// `settingsDefault` clears the override so the chat follows Settings again.
export function choose(picks: ThinkingPicks, session: string | null, pick: ThinkingLevel | null, settingsDefault: ThinkingLevel = DEFAULT_THINKING): ThinkingPicks {
  const level = pick === null || pick === settingsDefault ? null : pick;

  if (session === null) return { ...picks, fresh: level };

  const { [session]: _, ...others } = picks.chats;
  return { ...picks, chats: level === null ? others : { ...others, [session]: level } };
}

/// A new chat began as `session`: it keeps the level picked for it, and
/// the next new chat starts on Settings' default.
export function adopt(picks: ThinkingPicks, session: string): ThinkingPicks {
  if (picks.fresh === null) return picks;
  return { chats: { ...picks.chats, [session]: picks.fresh }, fresh: null };
}

/// The label of `pick`.
export function pickLabel(pick: ThinkingLevel): string {
  return THINKING_PICKS.find(choice => choice.pick === pick)?.label ?? "Low";
}

/// Picks as kept in storage; anything unreadable is none.
export function parsePicks(raw: string | null): ThinkingPicks {
  if (raw === null) return NO_PICKS;

  try {
    const parsed = STORED.safeParse(JSON.parse(raw));
    return parsed.success ? parsed.data : NO_PICKS;
  } catch {
    return NO_PICKS;
  }
}

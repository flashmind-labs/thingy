// How long Thingy thinks in a chat: Auto, the server's pick for each prompt,
// or a level the user fixed for that chat until they change it.

import { z } from "zod/v4";

/// A thinking level the server takes, as `ReasoningLevel` names it.
export type ThinkingLevel = "off" | "low" | "medium" | "high";
/// What the picker shows: Auto, or a fixed level.
export type ThinkingPick = "auto" | ThinkingLevel;

/// The picker's choices, in order, with their labels.
export const THINKING_PICKS: readonly { pick: ThinkingPick; label: string; hint: string }[] = [
  { pick: "auto", label: "Auto", hint: "Thingy picks for each prompt" },
  { pick: "off", label: "Off", hint: "Answers straight away" },
  { pick: "low", label: "Low", hint: "Thinks briefly" },
  { pick: "medium", label: "Medium", hint: "Thinks it through" },
  { pick: "high", label: "High", hint: "Thinks longest" },
];

/// The fixed levels, by chat id, and the one a new chat takes when it begins.
export interface ThinkingPicks {
  readonly chats: Readonly<Record<string, ThinkingLevel>>;
  readonly fresh: ThinkingLevel | null;
}

export const NO_PICKS: ThinkingPicks = { chats: {}, fresh: null };

const LEVEL = z.enum(["off", "low", "medium", "high"]);
const STORED = z.object({ chats: z.record(z.string(), LEVEL), fresh: LEVEL.nullable() });

/// The pick shown for chat `session`, or for a new chat when it is null.
export function pickOf(picks: ThinkingPicks, session: string | null): ThinkingPick {
  const level = session === null ? picks.fresh : picks.chats[session];
  return level ?? "auto";
}

/// `picks` with chat `session` (a new chat when null) set to `pick`; Auto
/// forgets the chat's level.
export function choose(picks: ThinkingPicks, session: string | null, pick: ThinkingPick): ThinkingPicks {
  const level = pick === "auto" ? null : pick;

  if (session === null) return { ...picks, fresh: level };

  const { [session]: _, ...others } = picks.chats;
  return { ...picks, chats: level === null ? others : { ...others, [session]: level } };
}

/// A new chat began as `session`: it keeps the level picked for it, and
/// the next new chat starts on Auto.
export function adopt(picks: ThinkingPicks, session: string): ThinkingPicks {
  if (picks.fresh === null) return picks;
  return { chats: { ...picks.chats, [session]: picks.fresh }, fresh: null };
}

/// The level a message sends: null leaves it to Auto.
export function levelOf(pick: ThinkingPick): ThinkingLevel | null {
  return pick === "auto" ? null : pick;
}

/// The label of `pick`.
export function pickLabel(pick: ThinkingPick): string {
  return THINKING_PICKS.find(choice => choice.pick === pick)?.label ?? "Auto";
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

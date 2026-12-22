// Per-chat model overrides: a chat follows Settings > Models > Chat by default,
// or switches to any OpenRouter model across turns.

import { z } from "zod/v4";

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

/// Short display name for the compact composer chip: "OpenAI: GPT-6.3 Astra" -> "GPT-6.3 Astra".
export function shortModelName(name: string): string {
  const colon = name.indexOf(": ");
  if (colon >= 0) return name.slice(colon + 2);
  const slash = name.indexOf("/");
  if (slash >= 0) return name.slice(slash + 1);
  return name;
}

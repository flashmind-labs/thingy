// The thinking level each message sends: Settings > Models > Chat by default,
// or one fixed for its chat, kept across launches and shared by the bar and the window.

import { z } from "zod/v4";
import { createStore } from "zustand";
import { changeListeners, PANE, S } from "../bar/core.ts";
import { onShownChange } from "../ui/active.ts";
import { chatModels, defaultChatThinking } from "./model.ts";
import { adopt, choose, overrideOf, picksOf, savePicks, storedPicks, THINKING_LEVELS, type Picks, type ThinkingLevel } from "./thinking-state.ts";

const STORE_KEY = "chat.thinking";
const STORED = picksOf(z.enum(THINKING_LEVELS));

interface PicksState { picks: Picks<ThinkingLevel>; session: string | null }

/// The per-chat overrides, and the open chat they are shown for.
export const picks = createStore<PicksState>(() => ({ picks: storedPicks(STORE_KEY, STORED), session: S.session }));
changeListeners.push(now => picks.setState({ session: now.session }));
// The window may have changed them while the bar was hidden.
if (!PANE) onShownChange(shown => { if (shown) picks.setState({ picks: storedPicks(STORE_KEY, STORED) }); });

/// The thinking override a message to chat `session` sends; a chat that has just begun
/// takes the level picked for the new chat. Null uses Settings > Models > Chat.
export function thinkingToSend(session: string | null, began: boolean): ThinkingLevel | null {
  // The other window may have changed it since this one read it.
  let now = storedPicks(STORE_KEY, STORED);
  if (began && session !== null) savePicks(STORE_KEY, now = adopt(now, session));
  picks.setState({ picks: now });
  const override = overrideOf(now, session);
  const def = defaultChatThinking(chatModels.getState().owner);
  return override !== null && override === def ? null : override;
}

/// Fixes `pick` for the open chat, or for the new chat about to begin; null follows Settings.
export function setPick(pick: ThinkingLevel | null) {
  const def = defaultChatThinking(chatModels.getState().owner);
  const now = choose(storedPicks(STORE_KEY, STORED), S.session, pick, def);
  savePicks(STORE_KEY, now);
  picks.setState({ picks: now });
}

/// The level picked for chat `session` on this device; null follows Settings.
export const thinkingPickOf = (session: string): ThinkingLevel | null => overrideOf(storedPicks(STORE_KEY, STORED), session);

/// Takes what the server keeps for chat `session`.
export function putThinkingPick(session: string, level: ThinkingLevel | null) {
  const now = choose(storedPicks(STORE_KEY, STORED), session, level, null);
  savePicks(STORE_KEY, now);
  picks.setState({ picks: now });
}

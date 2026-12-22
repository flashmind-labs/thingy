// The thinking level each message sends: Settings > Models > Chat by default,
// or one fixed for its chat, kept across launches and shared by the bar and the window.

import { createStore } from "zustand";
import { changeListeners, S } from "../bar/core.ts";
import { chatModels, defaultChatThinking } from "./model.ts";
import { adopt, choose, overrideOf, parsePicks, pickOf, type ThinkingLevel, type ThinkingPicks } from "./thinking-state.ts";

const STORE_KEY = "chat.thinking";

interface PicksState { picks: ThinkingPicks; session: string | null }

/// The per-chat overrides, and the open chat they are shown for.
export const picks = createStore<PicksState>(() => ({ picks: stored(), session: S.session }));
changeListeners.push(now => picks.setState({ session: now.session }));

/// The level the composer shows for the open chat, falling back to `settingsDefault`.
export const shownPick = (state: PicksState, settingsDefault: ThinkingLevel): ThinkingLevel =>
  pickOf(state.picks, state.session, settingsDefault);

/// The thinking override a message to chat `session` sends; a chat that has just begun
/// takes the level picked for the new chat. Null uses Settings > Models > Chat.
export function thinkingToSend(session: string | null, began: boolean): ThinkingLevel | null {
  // The other window may have changed it since this one read it.
  let now = stored();
  if (began && session !== null) save(now = adopt(now, session));
  picks.setState({ picks: now });
  const override = overrideOf(now, session);
  const def = defaultChatThinking(chatModels.getState().owner);
  return override !== null && override === def ? null : override;
}

/// Fixes `pick` for the open chat, or for the new chat about to begin; null follows Settings.
export function setPick(pick: ThinkingLevel | null) {
  const def = defaultChatThinking(chatModels.getState().owner);
  const now = choose(stored(), S.session, pick, def);
  save(now);
  picks.setState({ picks: now });
}

function stored(): ThinkingPicks {
  try { return parsePicks(localStorage.getItem(STORE_KEY)); } catch { return parsePicks(null); }
}

function save(now: ThinkingPicks) {
  try { localStorage.setItem(STORE_KEY, JSON.stringify(now)); } catch {}
}

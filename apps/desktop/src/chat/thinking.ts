// The thinking level each message sends: Auto, or one fixed for its chat,
// kept across launches and shared by the bar and the window.

import { createStore } from "zustand";
import { changeListeners, S } from "../bar/core.ts";
import { adopt, choose, levelOf, parsePicks, pickOf, type ThinkingLevel, type ThinkingPick, type ThinkingPicks } from "./thinking-state.ts";

const STORE_KEY = "chat.thinking";

interface PicksState { picks: ThinkingPicks; session: string | null }

/// The picks, and the open chat they are shown for.
export const picks = createStore<PicksState>(() => ({ picks: stored(), session: S.session }));
changeListeners.push(now => picks.setState({ session: now.session }));

/// The pick the composer shows for the open chat.
export const shownPick = (state: PicksState): ThinkingPick => pickOf(state.picks, state.session);

/// The level a message to chat `session` sends; a chat that has just begun
/// takes the level picked for the new chat. Null leaves it to Auto.
export function thinkingToSend(session: string, began: boolean): ThinkingLevel | null {
  // The other window may have changed it since this one read it.
  let now = stored();
  if (began) save(now = adopt(now, session));
  picks.setState({ picks: now });
  return levelOf(pickOf(now, session));
}

/// Fixes `pick` for the open chat, or for the new chat about to begin.
export function setPick(pick: ThinkingPick) {
  const now = choose(stored(), S.session, pick);
  save(now);
  picks.setState({ picks: now });
}

function stored(): ThinkingPicks {
  try { return parsePicks(localStorage.getItem(STORE_KEY)); } catch { return parsePicks(null); }
}

function save(now: ThinkingPicks) {
  try { localStorage.setItem(STORE_KEY, JSON.stringify(now)); } catch {}
}

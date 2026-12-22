// Which turns of a long chat are drawn: the newest few, with the rest
// drawn as the reader scrolls up.

/// How many prompts a chat draws when it opens, and each time it draws earlier ones.
export const HISTORY_CHUNK = 40;

/// Where the last `count` prompts begin in a chat's messages, by role: the
/// index to draw from. 0 when the chat has no more prompts than that.
export function windowStart(roles: readonly string[], count: number) {
  let seen = 0;

  for (let i = roles.length - 1; i >= 0; i--) {
    if (roles[i] !== "user" && roles[i] !== "scheduled") continue;
    if (++seen === count) return i;
  }

  return 0;
}

/// A prompt of a chat: its words, and the server's time for it once known.
export interface TimedPrompt { at: number | null; text: string }

/// The server's time for the prompt at `index` of `shown`, the prompts on
/// screen, in `saved`, the ones the server has. One sent just now has no time
/// here yet, so it is matched by its words, after the prompts before it.
/// `null` when the server never kept it.
export function savedAt(saved: readonly { at: number; text: string }[], shown: readonly TimedPrompt[], index: number): number | null {
  const taken = new Set(shown.map(prompt => prompt.at));
  let after = -Infinity;

  for (const [i, { at, text }] of shown.entries()) {
    const time = at ?? saved.find(prompt => prompt.at > after && !taken.has(prompt.at) && prompt.text.trim() === text.trim())?.at ?? null;
    if (i === index) return time;
    if (time !== null) after = time;
  }

  return null;
}

/// Whether opening a chat failed because the server does not have it (`ApiError::NotFound`).
export function chatGone(error: unknown): boolean {
  return String(error).trim() === "not found";
}

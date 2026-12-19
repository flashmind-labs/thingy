// What the header's context gauge shows of the open chat (GetContextUsage):
// how much room its last prompt left before the server compacts the chat on
// its own, by the same count compaction goes by.

/// The server's answer, in tokens; each null when it cannot say.
export interface ContextUsage {
  used: number | null;
  window: number | null;
  compacts_at: number | null;
  /// The user turned auto-compact off.
  auto_compact_off: boolean;
}

/// The gauge hides when the chat or its window is not measured yet.
export type Gauge =
  | { kind: "hidden" }
  | { kind: "shown"; left: string; title: string; label: string; fraction: number; near: boolean };

export const HIDDEN: Gauge = { kind: "hidden" };

/// How long after a chat changes the gauge reads again, so the turn that
/// just ended has been saved.
export const AFTER_TURN_MS = 1500;

export function gauge(usage: ContextUsage | null): Gauge {
  const used = count(usage?.used ?? null), window = count(usage?.window ?? null);
  if (!usage || used === null || window === null || window <= 0) return HIDDEN;
  // The chat compacts on its own at `compacts`, so that is the room that counts.
  const compacts = count(usage.compacts_at);
  const limit = compacts !== null && compacts > 0 ? Math.min(compacts, window) : window;
  const left = Math.max(0, limit - used);
  const off = usage.auto_compact_off;
  const title = compacts === null
    ? `${tokens(used)} of ${tokens(window)} used` + (off ? "; auto-compact off" : "")
    : `${tokens(used)} used; compacts automatically at ${tokens(compacts)} (model window ${tokens(window)})`;
  return {
    kind: "shown",
    left: compacts === null ? `${tokens(left)} left` : `${tokens(left)} to compact`,
    title,
    label: `Context: ${tokens(left)} tokens ${compacts === null ? "left" : "until it compacts"}. ${title}`,
    fraction: Math.min(1, used / limit),
    near: used >= limit * 0.9,
  };
}

/// "850", "58k", "1.2M": a token count where space is short.
export function tokens(n: number) {
  if (n < 1000) return String(Math.round(n));
  if (n < 1_000_000) return `${Math.round(n / 1000)}k`;
  const millions = n / 1_000_000;
  return `${millions < 10 ? Number(millions.toFixed(1)) : Math.round(millions)}M`;
}

function count(value: number | null) {
  return typeof value === "number" && Number.isFinite(value) && value >= 0 ? value : null;
}

// How fast a reply types out the text that arrived: text comes in bursts,
// and shows at an even pace a moment behind them.

/// How long, in milliseconds, most of the waiting text takes to show.
const CATCH_UP_MS = 150;
/// The slowest it types, in characters per millisecond, so the last of a burst does not crawl.
const SLOWEST = 0.08;
/// The most characters that wait. Text further behind, as in a run joined midway, shows at once.
const MOST_WAITING = 240;

/// How many of `total` characters show `ms` after `shown` did.
export function typeOn(shown: number, total: number, ms: number): number {
  if (shown >= total) return total;

  const from = Math.max(shown, total - MOST_WAITING);
  const step = Math.max(SLOWEST * ms, (total - from) * (1 - Math.exp(-ms / CATCH_UP_MS)));
  return Math.min(total, from + step);
}

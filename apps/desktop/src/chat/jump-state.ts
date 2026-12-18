// Which turn a moment lands on when a chat opens at it, such as the time a
// memory was learned. Memories keep their time to the hour, so the turn is
// the first one sent from that hour on.

/// The index of the first turn sent at or after `at` (milliseconds), else
/// the last one sent before it. `null` when no turn has a time.
export function turnAt(times: readonly (number | null)[], at: number): number | null {
  let last: number | null = null;

  for (const [index, time] of times.entries()) {
    if (time === null) continue;
    if (time >= at) return index;
    last = index;
  }

  return last;
}

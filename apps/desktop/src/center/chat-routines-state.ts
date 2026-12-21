// What the chat header's routine pill shows for routines attached to the open chat.
import { describeDay, routineWhen, type Cron } from "../lists/routines.ts";

/// How soon after a finished turn we re-read routines, in case the assistant created,
/// edited, or deleted one during the turn.
export const AFTER_TURN_MS = 400;

/// What the chat header's routine pill displays.
export type ChatRoutinesPill =
  | { kind: "hidden" }
  | {
      kind: "shown";
      text: string;
      title: string;
      active: boolean;
      count: number;
    };

export const HIDDEN: ChatRoutinesPill = { kind: "hidden" };

/// Routines attached to `session`, enabled ones first, then newest first.
export function routinesForChat(list: readonly Cron[], session: string | null): Cron[] {
  if (session === null) return [];
  return list
    .filter(c => c.chat_id === session)
    .sort((a, b) => Number(b.enabled) - Number(a.enabled) || b.created_at.localeCompare(a.created_at));
}

/// What the header pill shows for the routines attached to the open chat.
export function pillForRoutines(routines: readonly Cron[]): ChatRoutinesPill {
  if (routines.length === 0) return HIDDEN;

  if (routines.length === 1) {
    const [only] = routines;
    const when = routineWhen(only.schedule);
    return {
      kind: "shown",
      text: only.enabled ? when : `${when} · Paused`,
      title: `${only.label}: ${when}${only.enabled ? "" : " (paused)"}`,
      active: only.enabled,
      count: 1,
    };
  }

  const activeCount = routines.filter(r => r.enabled).length;
  const text = activeCount === 0
    ? `${routines.length} paused`
    : activeCount === routines.length
      ? `${routines.length} routines`
      : `${activeCount} of ${routines.length} routines`;

  return {
    kind: "shown",
    text,
    title: `${routines.length} routines in this chat`,
    active: activeCount > 0,
    count: routines.length,
  };
}

/// Human-readable next-run text for one routine inside the popover.
export function nextRunText(routine: Pick<Cron, "enabled" | "next_run_at">): string | null {
  if (!routine.enabled) return "Paused";
  if (!routine.next_run_at) return null;
  const at = new Date(routine.next_run_at);
  if (isNaN(at.getTime())) return null;
  return `Next: ${describeDay(at)}`;
}

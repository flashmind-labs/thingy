/// Whether a scrollable list is scrolled away from its top and whether more rows sit below.
export interface ScrollEdges {
  awayFromTop: boolean;
  moreBelow: boolean;
}

const EDGE_EPSILON_PX = 2;

export function scrollEdges(box: { scrollTop: number; clientHeight: number; scrollHeight: number }): ScrollEdges {
  const awayFromTop = box.scrollTop > EDGE_EPSILON_PX;
  const moreBelow = box.scrollTop + box.clientHeight < box.scrollHeight - EDGE_EPSILON_PX;
  return { awayFromTop, moreBelow };
}

/// Compact relative age for sidebar chat rows: "now", "5m ago", "2h ago", "3d ago", else short date.
export function formatSidebarAge(ms: number, now = Date.now()): string {
  if (ms <= 0) return "";
  const secs = Math.max(0, Math.round((now - ms) / 1000));
  if (secs < 60) return "now";
  const mins = Math.round(secs / 60);
  if (mins < 60) return `${mins}m ago`;
  const hours = Math.round(secs / 3600);
  if (hours < 24) return `${hours}h ago`;
  const days = Math.round(secs / 86400);
  if (days < 7) return `${days}d ago`;
  return new Date(ms).toLocaleDateString(undefined, { day: "numeric", month: "short" });
}

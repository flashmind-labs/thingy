// Pure types and helpers for persistent OpenUI dashboards.

export interface Dashboard {
  id: string;
  title: string;
  description: string;
  source: string;
  chat_id: string | null;
  created_at: string;
  updated_at: string;
}

/// One message shown inside the dashboard's collapsible linked-chat drawer.
export interface DashboardChatTurn {
  id: string;
  role: "user" | "assistant";
  text: string;
}

/// Parses an RFC 3339 timestamp to epoch milliseconds, or null when invalid.
export function dashboardUpdatedMs(dashboard: Pick<Dashboard, "updated_at">): number | null {
  const ms = Date.parse(dashboard.updated_at);
  return Number.isFinite(ms) ? ms : null;
}

/// Builds the prompt sent from a dashboard action or inline composer so the
/// assistant knows which saved dashboard id to update in place.
export function dashboardUpdatePrompt(dashboard: Pick<Dashboard, "id" | "title">, userText: string): string {
  const trimmed = userText.trim();
  if (!trimmed) return "";
  return `[Dashboard "${dashboard.title}" (id: ${dashboard.id})]\n${trimmed}`;
}

/// Replaces or inserts `next` in `list`, keeping newest `updated_at` first.
export function upsertDashboard(list: readonly Dashboard[], next: Dashboard): Dashboard[] {
  const filtered = list.filter(item => item.id !== next.id);
  return [next, ...filtered].sort((a, b) => (dashboardUpdatedMs(b) ?? 0) - (dashboardUpdatedMs(a) ?? 0));
}

/// Removes dashboard `id` from `list`.
export function removeDashboard(list: readonly Dashboard[], id: string): Dashboard[] {
  return list.filter(item => item.id !== id);
}

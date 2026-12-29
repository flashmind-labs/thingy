// Pure types and helpers for persistent dashboards.

import type { TextOrigin } from "../share/other-text.ts";

export interface Dashboard {
  id: string;
  title: string;
  description: string;
  /// OpenUI Lang. For another format, a notice in it.
  source: string;
  format: "openui" | "html" | "unknown";
  chat_id: string | null;
  created_at: string;
  updated_at: string;
}

/// One message shown inside the dashboard's collapsible linked-chat drawer.
export type DashboardChatTurn =
  | { id: string; role: "user"; text: string }
  | { id: string; role: "assistant"; html: string; origin: TextOrigin };

/// Minimal shape of a saved chat turn returned by `open_session`.
export type LinkedHistoryTurn =
  | { role: "user"; text: string }
  | { role: "assistant"; steps: readonly { kind: string; html?: string }[]; copied: boolean; read_shared: boolean }
  | { role: "scheduled" | "approval" };

const DASHBOARD_PREFIX = /^\[Dashboard "[^"]*" \(id: [^\)]+\)\]\s*/;
const MAX_DRAWER_TURNS = 20;

/// Removes the internal `[Dashboard "..." (id: ...)]` prefix from a user message.
export function stripDashboardPrefix(text: string): string {
  return text.replace(DASHBOARD_PREFIX, "").trim();
}

/// Converts a linked chat's saved `open_session` turns into drawer messages. `shared`: another
/// person shared the chat.
export function turnsFromHistory(history: readonly LinkedHistoryTurn[], shared: boolean): DashboardChatTurn[] {
  const turns: DashboardChatTurn[] = [];
  for (let i = 0; i < history.length; i++) {
    const item = history[i];
    if (item.role === "user") {
      const text = stripDashboardPrefix(item.text);
      if (text) turns.push({ id: `h-u-${i}`, role: "user", text });
    } else if (item.role === "assistant") {
      const html = item.steps
        .filter((step): step is { kind: "text"; html: string } => step.kind === "text" && typeof step.html === "string" && step.html.trim().length > 0)
        .map(step => step.html)
        .join("");
      if (html) turns.push({ id: `h-a-${i}`, role: "assistant", html, origin: item.copied ? "shared" : shared || item.read_shared ? "beside_shared" : "own" });
    }
  }
  return turns.slice(-MAX_DRAWER_TURNS);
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

/// Whether tool `name` saved a dashboard, by the name servers send now or did before.
export function savesDashboard(name: string, success: boolean): boolean {
  return success && (name === "dashboard_save" || name === "save_dashboard");
}

/// Whether tool `name` saved or deleted a dashboard.
export function changesDashboards(name: string, success: boolean): boolean {
  return savesDashboard(name, success) || (success && (name === "dashboard_delete" || name === "delete_dashboard"));
}

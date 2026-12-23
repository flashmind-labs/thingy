// What the server says each agent used and changed, and how Settings words it.

import type { ModelUse } from "./models-state.ts";

export type AgentName =
  | "chat_turn" | "sub_agent" | "memory_keeper" | "memory_watcher" | "skill_watcher" | "improvement_watcher"
  | "skill_review" | "feed_learner" | "event_triage" | "chat_titler" | "compaction" | "relation_indexer"
  | "category_filer" | "log_merger" | "memory_curation" | "profile_curator" | "other" | "unknown";

export type AgentAction =
  | "memory_added" | "memory_updated" | "memory_forgotten" | "skill_created" | "skill_updated" | "finding_recorded"
  | "logs_merged" | "memories_curated" | "memories_filed" | "relations_indexed" | "profile_updated"
  | "event_informed" | "event_ignored" | "triage_failed" | "chat_compacted" | "chat_titled" | "routine_named" | "unknown";

export interface UsageTotals {
  calls: number;
  /// Prompt tokens, cached ones included.
  input_tokens: number;
  output_tokens: number;
  cached_tokens: number;
  cost: number;
}

/// One agent's use; calls from before agents were recorded have only a job.
export interface AgentUsage {
  agent: AgentName | null;
  job: ModelUse | "decisions" | "unknown" | null;
  totals: UsageTotals;
}

export interface AgentMetrics {
  day: AgentUsage[];
  week: AgentUsage[];
  month: AgentUsage[];
}

export interface AgentLogEntry {
  id: number;
  at_ms: number;
  agent: AgentName;
  action: AgentAction;
  /// Null when the change had no chat, or its chat is deleted.
  chat_id: string | null;
  chat_title: string | null;
  chat_deleted: boolean;
  detail: string | null;
}

export interface AgentLogPage {
  entries: AgentLogEntry[];
  /// What asks for older entries; null at the end.
  next: number | null;
}

export type Loaded<T> =
  | { kind: "loading" }
  /// The server is from before this page.
  | { kind: "old-server" }
  | { kind: "failed"; error: string }
  | { kind: "ready"; value: T };

export interface UsageState {
  period: Period;
  metrics: Loaded<AgentMetrics>;
  log: Loaded<AgentLogPage>;
  /// Older entries are on their way.
  more: boolean;
}

export type Period = keyof AgentMetrics;

export const PERIODS: ReadonlyArray<[Period, string]> = [["day", "24 hours"], ["week", "7 days"], ["month", "30 days"]];

export const NEW_USAGE: UsageState = { period: "day", metrics: { kind: "loading" }, log: { kind: "loading" }, more: false };

/// `page` with the older entries of `older` after it.
export function withOlder(page: AgentLogPage, older: AgentLogPage): AgentLogPage {
  return { entries: [...page.entries, ...older.entries], next: older.next };
}

const AGENTS: Record<AgentName, string> = {
  chat_turn: "Chat turns",
  sub_agent: "Sub-agents",
  memory_keeper: "Memory keeper",
  memory_watcher: "Memory watcher",
  skill_watcher: "Skill watcher",
  improvement_watcher: "Improvement watcher",
  skill_review: "Skill review",
  feed_learner: "Mail and Slack learner",
  event_triage: "Event triage",
  chat_titler: "Chat titler",
  compaction: "Compaction",
  relation_indexer: "Relation indexer",
  category_filer: "Category filer",
  log_merger: "Log merger",
  memory_curation: "Memory curation",
  profile_curator: "Profile curator",
  other: "Other",
  unknown: "Another agent",
};

const JOBS: Record<NonNullable<AgentUsage["job"]>, string> = {
  chat: "Chat",
  voice: "Voice",
  background: "Background",
  sub_agents: "Sub-agents",
  routines: "Routines",
  event_triage: "Event triage",
  skill_reviewer: "Skill reviews",
  improvement_reviewer: "Improvement reviews",
  helpers: "Helpers",
  decisions: "Decisions",
  unknown: "Another job",
};

export const agentName = (agent: AgentName) => AGENTS[agent] ?? AGENTS.unknown;

export function usageName(row: AgentUsage): string {
  if (row.agent !== null) return agentName(row.agent);
  return row.job === null ? "Earlier calls" : `Earlier: ${JOBS[row.job] ?? JOBS.unknown}`;
}

/// What each action did. `about` is how its chat follows the words.
const ACTIONS: Record<AgentAction, { did: string; about: "after" | "object" }> = {
  memory_added: { did: "added a memory", about: "after" },
  memory_updated: { did: "updated a memory", about: "after" },
  memory_forgotten: { did: "forgot a memory", about: "after" },
  skill_created: { did: "created a skill", about: "after" },
  skill_updated: { did: "updated a skill", about: "after" },
  finding_recorded: { did: "recorded a finding", about: "after" },
  logs_merged: { did: "merged memory logs", about: "after" },
  memories_curated: { did: "tidied memories", about: "after" },
  memories_filed: { did: "filed memories", about: "after" },
  relations_indexed: { did: "indexed memory relations", about: "after" },
  profile_updated: { did: "updated your profile", about: "after" },
  event_informed: { did: "passed on an event", about: "after" },
  event_ignored: { did: "ignored an event", about: "after" },
  triage_failed: { did: "could not triage an event", about: "after" },
  chat_compacted: { did: "compacted", about: "object" },
  chat_titled: { did: "titled", about: "object" },
  routine_named: { did: "named a routine", about: "after" },
  unknown: { did: "changed something", about: "after" },
};

/// The chat a line names: one to open, a deleted one, or none.
export type LineChat = { kind: "open"; id: string; title: string } | { kind: "deleted" } | { kind: "none" };

/// "Memory keeper added a memory after chat", and the chat that ends the line.
export function logLine(entry: AgentLogEntry): { text: string; chat: LineChat } {
  const { did, about } = ACTIONS[entry.action] ?? ACTIONS.unknown;
  const said = `${agentName(entry.agent)} ${did}`;
  const after = about === "after" ? " after" : "";

  if (entry.chat_id !== null) {
    return { text: `${said}${after} chat`, chat: { kind: "open", id: entry.chat_id, title: entry.chat_title ?? "Conversation" } };
  }
  if (entry.chat_deleted) return { text: `${said}${after} a deleted chat`, chat: { kind: "deleted" } };
  return { text: about === "object" ? `${said} a chat` : said, chat: { kind: "none" } };
}

const COMPACT = new Intl.NumberFormat("en", { notation: "compact", maximumFractionDigits: 1 });
const CENTS = new Intl.NumberFormat("en", { style: "currency", currency: "USD" });
const SMALL = new Intl.NumberFormat("en", { style: "currency", currency: "USD", maximumSignificantDigits: 2 });

/// "950", "12.3K", "1.2M".
export const tokens = (count: number) => COMPACT.format(count);

/// "$1.23"; two significant digits under ten cents, "$0.00" for nothing.
export const cost = (usd: number) => usd > 0 && usd < 0.1 ? SMALL.format(usd) : CENTS.format(usd);

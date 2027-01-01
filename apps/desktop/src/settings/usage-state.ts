// What the server says each agent used and changed, and how Settings words it.

import { shortModelName } from "../chat/model-state.ts";
import type { ModelUse } from "./models-state.ts";

export type AgentName =
  | "chat_turn" | "sub_agent" | "memory_keeper" | "memory_watcher" | "skill_watcher" | "improvement_watcher"
  | "skill_review" | "feed_learner" | "event_triage" | "chat_titler" | "compaction" | "relation_indexer"
  | "category_filer" | "log_merger" | "memory_curation" | "profile_curator" | "embeddings" | "other" | "unknown";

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

export type UsageGroup = "agent" | "model" | "provider" | "chat";

/// What one row is about.
export type UsageSubject =
  | { kind: "agent"; agent: AgentName | null; job: AgentUsage["job"] }
  | { kind: "model"; model: string }
  | { kind: "provider"; provider: string | null }
  /// A null id is work outside the user's chats.
  | { kind: "chat"; id: string | null; title: string | null }
  /// The `count` smallest rows, summed.
  | { kind: "rest"; count: number };

export interface UsageRow {
  subject: UsageSubject;
  totals: UsageTotals;
  /// Input and output tokens in each time span; empty from a server that only has sums.
  tokens: number[];
}

export interface UsageBreakdown {
  /// The most tokens first.
  rows: UsageRow[];
  agents: AgentName[];
  models: string[];
  /// Where the counting ends; null for now. A server that cannot zoom does not say.
  until?: number | null;
}

/// Times in milliseconds, `from` counted and `to` not.
export interface TimeRange { from: number; to: number }

/// What the page asks for.
export interface UsageAsk {
  period: Period;
  by: UsageGroup;
  /// Only this agent's calls; null for all.
  agent: AgentName | null;
  model: string | null;
  /// The part of the period zoomed in on; null for all of it.
  zoom: TimeRange | null;
}

/// An answer, with what it answers.
export type UsageShown =
  | { kind: "spans"; ask: UsageAsk; starts: number[]; use: UsageBreakdown }
  /// From a server that cannot group, filter or say when.
  | { kind: "sums"; metrics: AgentMetrics };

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
  ask: UsageAsk;
  use: Loaded<UsageShown>;
  /// The answer to `ask` is on its way, and `use` still shows the one before.
  waiting: boolean;
  log: Loaded<AgentLogPage>;
  /// Older entries are on their way.
  more: boolean;
}

export type Period = keyof AgentMetrics;

export const PERIODS: ReadonlyArray<[Period, string]> = [["day", "24 hours"], ["week", "7 days"], ["month", "30 days"]];

export const NEW_USAGE: UsageState = { ask: { period: "day", by: "agent", agent: null, model: null, zoom: null }, use: { kind: "loading" }, waiting: false, log: { kind: "loading" }, more: false };

export const GROUPS: ReadonlyArray<[UsageGroup, string]> = [["agent", "Agent"], ["model", "Model"], ["provider", "Provider"], ["chat", "Chat"]];

const HALF_HOUR_MS = 1_800_000;
const DAY_HOURS = Array.from({ length: 24 }, (_, hour) => hour);
const THREE_HOURS = [0, 3, 6, 9, 12, 15, 18, 21];

/// When the time spans of `period` begin, up to `now`: every 30 minutes for 24 hours,
/// each hour for 7 days, or every 3 hours for 30 days, on the user's own clock.
export function spanStarts(period: Period, now: number): number[] {
  const at = new Date(now);

  if (period === "day") {
    at.setMinutes(at.getMinutes() < 30 ? 0 : 30, 0, 0);
    const slot = at.getTime();
    return Array.from({ length: 48 }, (_, i) => slot - (47 - i) * HALF_HOUR_MS);
  }

  const [days, hours] = period === "week" ? [7, DAY_HOURS] : [30, THREE_HOURS];
  const starts: number[] = [];

  for (let i = 0; i < days; i++) {
    const day = at.getDate() - (days - 1 - i);
    for (const hour of hours) {
      const start = new Date(at.getFullYear(), at.getMonth(), day, hour).getTime();
      if (start > now) break;
      // Keep strictly rising across DST spring-forward boundaries.
      if (starts.length === 0 || start > (starts[starts.length - 1] ?? 0)) starts.push(start);
    }
  }

  return starts;
}

/// Minutes one fetched span of `period` covers.
export function spanMinutes(period: Period): number {
  switch (period) {
    case "day": return 30;
    case "week": return 60;
    case "month": return 180;
  }
}

/// The span lengths a zoomed range is read in, and the times its axis can name, in minutes.
export const ZOOM_MINUTES = [1, 2, 5, 10, 15, 30, 60, 180, 360, 720, 1440];
const ZOOM_SPANS = 96;

/// Minutes one fetched span of a zoomed `range` covers: the fewest that need at most `ZOOM_SPANS`.
export function zoomMinutes({ from, to }: TimeRange): number {
  return ZOOM_MINUTES.find(minutes => (to - from) / (minutes * 60_000) <= ZOOM_SPANS) ?? 1440;
}

export function zoomStarts(range: TimeRange): number[] {
  const step = zoomMinutes(range) * 60_000;
  return Array.from({ length: Math.ceil((range.to - range.from) / step) }, (_, i) => range.from + i * step);
}

/// The time the points `first` to `last` cover, the last one ending at `end`. Null when that
/// is one point, which has no line to draw, or all of them.
export function zoomRange(starts: number[], first: number, last: number, end: number): TimeRange | null {
  const low = Math.min(first, last), high = Math.max(first, last);
  if (low === high || (low === 0 && high === starts.length - 1)) return null;
  const from = starts[low] ?? 0;
  return { from, to: starts[high + 1] ?? end };
}

/// How many fetched spans one drawn point combines so `count` spans fit in `most` points.
export function spanGroup(period: Period, count: number, most: number): number {
  const choices = period === "day" ? [1, 2, 4] : period === "week" ? [1, 2, 3, 6, 12, 24] : [1, 2, 4, 8];
  return choices.find(group => Math.ceil(count / group) <= most) ?? choices[choices.length - 1] ?? 1;
}

/// Combines every `group` adjacent spans into one point for the chart.
export function groupSpans(starts: number[], lines: UsageLine[], group: number): { starts: number[]; lines: UsageLine[] } {
  if (group <= 1 || starts.length <= 1) return { starts, lines };

  const groupedStarts: number[] = [];
  for (let i = 0; i < starts.length; i += group) groupedStarts.push(starts[i] ?? 0);

  const groupedLines = lines.map(line => {
    const grouped: number[] = [];
    for (let i = 0; i < starts.length; i += group) {
      let sum = 0;
      for (let j = i; j < Math.min(i + group, starts.length); j++) sum += line.tokens[j] ?? 0;
      grouped.push(sum);
    }
    return { ...line, tokens: grouped };
  });

  return { starts: groupedStarts, lines: groupedLines };
}

/// "Tokens every 30 minutes", "Tokens an hour", "Tokens every 3 hours" or "Tokens a day".
export function chartTitle(minutes: number): string {
  if (minutes === 1) return "Tokens a minute";
  if (minutes < 60) return `Tokens every ${minutes} minutes`;
  if (minutes === 60) return "Tokens an hour";
  if (minutes === 24 * 60) return "Tokens a day";
  return `Tokens every ${minutes / 60} hours`;
}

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
  embeddings: "Embeddings",
  other: "Other",
  unknown: "Another agent",
};

/// What each agent does, as its name explains it when pointed at.
const AGENT_ABOUT: Record<AgentName, string> = {
  chat_turn: "Thingy itself, answering you in chats and running your routines.",
  sub_agent: "Helpers Thingy starts during a turn to work on part of a task.",
  memory_keeper: "Reads the new part of a chat after each turn and saves the facts, preferences, plans and events worth remembering. It also corrects or forgets outdated ones.",
  memory_watcher: "Reads a finished chat again for memories the memory keeper missed.",
  skill_watcher: "Reads a finished chat for tasks worth keeping as a skill, and updates the skills you have.",
  improvement_watcher: "Read finished chats for what Thingy could do better. It no longer runs.",
  skill_review: "Checks a chat between turns for steps worth saving as a skill.",
  feed_learner: "Reads new mail and Slack messages once a day for facts about you worth remembering.",
  event_triage: "Decides which new events from your connected apps are worth telling you about.",
  chat_titler: "Names your chats and routines.",
  compaction: "Summarizes the older part of a long chat so it still fits the model.",
  relation_indexer: "Links memories to the people, places and things they mention.",
  category_filer: "Files each memory under a category.",
  log_merger: "Merges the log of what Thingy did in one task into a single summary.",
  memory_curation: "Tidies saved memories: merges duplicates and removes outdated ones.",
  profile_curator: "Keeps your profile, and those of the people in your life, up to date from memories.",
  embeddings: "Turns text into numbers so memories can be found by meaning.",
  other: "Small model calls that belong to no agent above.",
  unknown: "An agent this version of the app does not know. Update the app to see its name.",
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

/// What the agent of a row does; null for a row that is not an agent.
export function subjectAbout(subject: UsageSubject): string | null {
  if (subject.kind !== "agent" || subject.agent === null) return null;
  return AGENT_ABOUT[subject.agent] ?? AGENT_ABOUT.unknown;
}

export function subjectName(subject: UsageSubject): string {
  switch (subject.kind) {
    case "agent":
      if (subject.agent !== null) return agentName(subject.agent);
      return subject.job === null ? "Earlier calls" : `Earlier: ${JOBS[subject.job] ?? JOBS.unknown}`;
    case "model": return shortModelName(subject.model);
    case "provider": return subject.provider ?? "Provider not reported";
    case "chat": return subject.id === null ? "Outside your chats" : subject.title ?? "Conversation";
    case "rest": return `${subject.count} more`;
  }
}

export function subjectKey(subject: UsageSubject): string {
  switch (subject.kind) {
    case "agent": return `agent:${subject.agent}:${subject.job}`;
    case "model": return `model:${subject.model}`;
    case "provider": return `provider:${subject.provider}`;
    case "chat": return `chat:${subject.id}`;
    case "rest": return "rest";
  }
}

/// What a click on a row asks for: an agent by model, or a model by agent.
export function within(ask: UsageAsk, subject: UsageSubject): UsageAsk | null {
  if (subject.kind === "agent" && subject.agent !== null && subject.agent !== "unknown") return { ...ask, by: "model", agent: subject.agent };
  if (subject.kind === "model") return { ...ask, by: "agent", model: subject.model };
  return null;
}

/// Input holds the cached tokens already.
export const allTokens = (totals: UsageTotals) => totals.input_tokens + totals.output_tokens;

export function sumTotals(rows: UsageRow[]): UsageTotals {
  const sum: UsageTotals = { calls: 0, input_tokens: 0, output_tokens: 0, cached_tokens: 0, cost: 0 };

  for (const { totals } of rows) {
    sum.calls += totals.calls;
    sum.input_tokens += totals.input_tokens;
    sum.output_tokens += totals.output_tokens;
    sum.cached_tokens += totals.cached_tokens;
    sum.cost += totals.cost;
  }

  return sum;
}

/// The rows of a server that only has sums, the most tokens first.
export function sumRows(uses: AgentUsage[]): UsageRow[] {
  return uses
    .map(({ agent, job, totals }): UsageRow => ({ subject: { kind: "agent", agent, job }, totals, tokens: [] }))
    .sort((a, b) => allTokens(b.totals) - allTokens(a.totals));
}

/// Rows with a line and a color of their own; the chart sums the others.
export const COLORED = 5;

export interface UsageLine {
  name: string;
  /// The place of its color, or null for the sum of the smaller rows.
  color: number | null;
  tokens: number[];
}

export function usageLines(rows: UsageRow[]): UsageLine[] {
  const lines = rows.slice(0, COLORED).map((row, i): UsageLine => ({ name: subjectName(row.subject), color: i, tokens: row.tokens }));
  const others = rows.slice(COLORED), first = others[0];
  if (!first) return lines;

  const count = others.reduce((sum, { subject }) => sum + (subject.kind === "rest" ? subject.count : 1), 0);
  return [...lines, { name: `${count} more`, color: null, tokens: first.tokens.map((_, i) => others.reduce((sum, row) => sum + (row.tokens[i] ?? 0), 0)) }];
}

/// A round step that takes at most four to reach `top`.
export function axisStep(top: number): number {
  const rough = Math.max(1, top / 4), unit = 10 ** Math.floor(Math.log10(rough));
  return unit * ([1, 2, 2.5, 5].find(factor => unit * factor >= rough) ?? 10);
}

/// "50%", and "<1%" for a little.
export function share(part: number, whole: number): string {
  if (part === 0 || whole === 0) return "0%";
  const percent = part / whole * 100;
  return percent < 1 ? "<1%" : `${Math.round(percent)}%`;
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

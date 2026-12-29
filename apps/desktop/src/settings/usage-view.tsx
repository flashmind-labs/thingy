import { lazy, Suspense } from "react";
import { formatAgo } from "../ui/format.ts";
import { Spinner } from "../ui/kit.tsx";
import { usageColor, UsageChart } from "./usage-chart.tsx";
import {
  agentName, allTokens, COLORED, cost, GROUPS, logLine, PERIODS, share, subjectAbout, subjectKey, subjectName, sumRows, sumTotals, tokens, usageLines, within,
  type AgentLogEntry, type Loaded, type Period, type UsageAsk, type UsageGroup, type UsageRow, type UsageShown, type UsageState, type UsageSubject,
} from "./usage-state.ts";
import { shortModelName } from "../chat/model-state.ts";

const Explained = lazy(() => import("./explained.tsx"));

export interface UsageProps {
  state: UsageState;
  pick(ask: UsageAsk): void;
  openChat(id: string): void;
  older(): void;
}

export function UsageView({ state, pick, openChat, older }: UsageProps) {
  const { ask, use, log, waiting } = state;

  if (use.kind === "old-server" || log.kind === "old-server") {
    return <div className="dmuted">Your Thingy server is too old to report usage. Update the server to see it here.</div>;
  }

  return <>
    <div className="us" aria-busy={waiting}>
      <Filters ask={ask} shown={use.kind === "ready" ? use.value : null} pick={pick} />
      <Part part={use}>{shown => <Use shown={shown} ask={ask} pick={pick} openChat={openChat} />}</Part>
    </div>
    <h3 className="dsec-title">Activity, last 7 days</h3>
    <Part part={log}>{page => page.entries.length === 0
      ? <div className="dmuted">No changes by background agents yet.</div>
      : <>
        <ul className="dlog" aria-label="Activity">
          {page.entries.map(entry => <Line key={entry.id} entry={entry} openChat={openChat} />)}
        </ul>
        {page.next !== null && <div className="dline">
          <button className="dbtn quiet" disabled={state.more} onClick={older}>{state.more ? "Loading…" : "Show older"}</button>
        </div>}
      </>}</Part>
  </>;
}

function Part<T>({ part, children }: { part: Exclude<Loaded<T>, { kind: "old-server" }>; children: (value: T) => React.ReactNode }) {
  switch (part.kind) {
    case "loading": return <div className="dmuted"><Spinner /> Loading…</div>;
    case "failed": return <div className="derr" role="alert">{part.error}</div>;
    case "ready": return <>{children(part.value)}</>;
  }
}

function Choices<T extends string>({ label, choices, chosen, pick }: { label: string; choices: ReadonlyArray<[T, string]>; chosen: T; pick(choice: T): void }) {
  return <div className="dsegs" role="radiogroup" aria-label={label}>
    {choices.map(([key, name]) => <button key={key} type="button" role="radio" aria-checked={chosen === key} onClick={() => pick(key)}>{name}</button>)}
  </div>;
}

/// The period and, from a server that can, the filters and what the rows are.
function Filters({ ask, shown, pick }: { ask: UsageAsk; shown: UsageShown | null; pick(ask: UsageAsk): void }) {
  const period = <Choices label="Period" choices={PERIODS} chosen={ask.period} pick={period => pick({ ...ask, period })} />;
  if (shown?.kind !== "spans") return <div className="us-bar">{period}</div>;

  // A picked one stays listed in a period without its calls.
  const { agents, models } = shown.use;
  const agentChoices = ask.agent !== null && !agents.includes(ask.agent) ? [ask.agent, ...agents] : agents;
  const modelChoices = ask.model !== null && !models.includes(ask.model) ? [ask.model, ...models] : models;

  return <div className="us-bar">
    {period}
    <Choices label="Group by" choices={GROUPS} chosen={ask.by} pick={by => pick({ ...ask, by })} />
    <span className="us-gap" />
    <span className="dfilter"><select aria-label="Agent" value={ask.agent ?? ""} onChange={e => pick({ ...ask, agent: agentChoices.find(agent => agent === e.currentTarget.value) ?? null })}>
      <option value="">All agents</option>
      {agentChoices.map(agent => <option key={agent} value={agent}>{agentName(agent)}</option>)}
    </select></span>
    <span className="dfilter"><select aria-label="Model" value={ask.model ?? ""} onChange={e => pick({ ...ask, model: e.currentTarget.value || null })}>
      <option value="">All models</option>
      {modelChoices.map(model => <option key={model} value={model}>{shortModelName(model)}</option>)}
    </select></span>
  </div>;
}

const CHART_TITLES: Record<Period, string> = { day: "Tokens an hour", week: "Tokens every 3 hours", month: "Tokens a day" };

function Use({ shown, ask, pick, openChat }: { shown: UsageShown; ask: UsageAsk; pick(ask: UsageAsk): void; openChat(id: string): void }) {
  const rows = shown.kind === "spans" ? shown.use.rows : sumRows(shown.metrics[ask.period]);
  if (rows.length === 0) return <div className="dmuted">No model calls in this period.</div>;

  // The answer on screen may be to the question before.
  const by = shown.kind === "spans" ? shown.ask.by : "agent";
  const open = (subject: UsageSubject): (() => void) | null => {
    if (subject.kind === "chat") {
      const id = subject.id;
      return id === null ? null : () => openChat(id);
    }
    const inside = shown.kind === "spans" ? within(ask, subject) : null;
    return inside && (() => pick(inside));
  };

  return <>
    <Tiles rows={rows} />
    {shown.kind === "spans"
      ? <OverTime period={shown.ask.period} starts={shown.starts} rows={rows} />
      : <p className="dmuted">Update the Thingy server to see tokens over time, and by model, provider and chat.</p>}
    <UsageTable by={by} rows={rows} open={open} />
  </>;
}

function Tiles({ rows }: { rows: UsageRow[] }) {
  const sum = sumTotals(rows);
  const tiles: Array<[string, string, string]> = [
    ["Tokens", tokens(allTokens(sum)), `${sum.calls.toLocaleString("en")} ${sum.calls === 1 ? "call" : "calls"}`],
    ["Input", tokens(sum.input_tokens), `${share(sum.cached_tokens, sum.input_tokens)} from cache`],
    ["Output", tokens(sum.output_tokens), `${share(sum.output_tokens, allTokens(sum))} of tokens`],
    ["Spend", cost(sum.cost), "on the API"],
  ];

  return <dl className="us-tiles" aria-label="Totals">
    {tiles.map(([label, value, note]) => <div key={label}><dt>{label}</dt><dd><b>{value}</b><small>{note}</small></dd></div>)}
  </dl>;
}

function OverTime({ period, starts, rows }: { period: Period; starts: number[]; rows: UsageRow[] }) {
  const lines = usageLines(rows), title = CHART_TITLES[period];

  return <>
    <h4 className="us-h">{title}</h4>
    <ul className="us-key" aria-label="Lines">
      {lines.map((line, i) => <li key={i} style={usageColor(line.color)}><i /><span>{line.name}</span></li>)}
    </ul>
    <UsageChart period={period} starts={starts} lines={lines} label={title} />
  </>;
}

const TABLE_TITLES: Record<UsageGroup, [title: string, column: string]> = {
  agent: ["Tokens by agent", "Agent"],
  model: ["Tokens by model", "Model"],
  provider: ["Tokens by provider", "Provider"],
  chat: ["Tokens by chat", "Chat"],
};

function UsageTable({ by, rows, open }: { by: UsageGroup; rows: UsageRow[]; open(subject: UsageSubject): (() => void) | null }) {
  const [title, column] = TABLE_TITLES[by];
  const sum = sumTotals(rows), all = allTokens(sum);
  const cells = ({ totals }: Pick<UsageRow, "totals">) => <>
    <td>{share(allTokens(totals), all)}</td>
    <td>{totals.calls.toLocaleString("en")}</td>
    <td className="us-more">{tokens(totals.input_tokens)}</td>
    <td className="us-more">{tokens(totals.cached_tokens)}</td>
    <td className="us-more">{tokens(totals.output_tokens)}</td>
    <td>{totals.cost > 0 && cost(totals.cost)}</td>
    <td>{tokens(allTokens(totals))}</td>
  </>;

  return <>
    <h4 className="us-h">{title}</h4>
    <table className="us-tbl" aria-label={title}>
      <thead><tr><th scope="col">{column}</th><th scope="col">Share</th><th scope="col">Calls</th><th scope="col" className="us-more">Input</th><th scope="col" className="us-more">Cached</th><th scope="col" className="us-more">Output</th><th scope="col">Spend</th><th scope="col">Tokens</th></tr></thead>
      <tbody>
        {rows.map((row, i) => {
          const name = subjectName(row.subject), about = subjectAbout(row.subject), go = open(row.subject);
          const shown = go
            ? <button type="button" className="us-name" onClick={go}>{name}</button>
            : <span className="us-name" tabIndex={about === null ? undefined : 0}>{name}</span>;

          return <tr key={subjectKey(row.subject)} style={usageColor(i < COLORED ? i : null)}>
            <th scope="row" title={about !== null ? undefined : row.subject.kind === "model" ? row.subject.model : name}>
              {about === null ? shown : <Suspense fallback={shown}><Explained about={about}>{shown}</Explained></Suspense>}
              <i className="us-share" style={{ width: `${all === 0 ? 0 : allTokens(row.totals) / all * 100}%` }} />
            </th>
            {cells(row)}
          </tr>;
        })}
      </tbody>
      <tfoot><tr><th scope="row">Total</th>{cells({ totals: sum })}</tr></tfoot>
    </table>
  </>;
}

function Line({ entry, openChat }: { entry: AgentLogEntry; openChat(id: string): void }) {
  const { text, chat } = logLine(entry);

  return <li>
    <span>{text}{chat.kind === "open" && <> <button className="dlog-chat" onClick={() => openChat(chat.id)}>{chat.title}</button></>}</span>
    <time dateTime={new Date(entry.at_ms).toISOString()}>{formatAgo(entry.at_ms, "since")}</time>
    {entry.detail !== null && <small>{entry.detail}</small>}
  </li>;
}

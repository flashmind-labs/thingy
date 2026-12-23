import { formatAgo } from "../ui/format.ts";
import { Spinner } from "../ui/kit.tsx";
import { cost, logLine, PERIODS, tokens, usageName, type AgentLogEntry, type AgentUsage, type Loaded, type Period, type UsageState } from "./usage-state.ts";

export interface UsageProps {
  state: UsageState;
  pick(period: Period): void;
  openChat(id: string): void;
  older(): void;
}

export function UsageView({ state, pick, openChat, older }: UsageProps) {
  const { period, metrics, log } = state;

  if (metrics.kind === "old-server" || log.kind === "old-server") {
    return <div className="dmuted">Your Thingy server is too old to report usage. Update the server to see it here.</div>;
  }

  return <>
    <h3 className="dsec-title">Tokens by agent</h3>
    <div className="dchips dgap" role="radiogroup" aria-label="Period">
      {PERIODS.map(([key, label]) =>
        <button key={key} className="dchip" role="radio" aria-checked={period === key} aria-pressed={period === key} onClick={() => pick(key)}>{label}</button>)}
    </div>
    <Part part={metrics}>{value => <UsageTable rows={value[period]} />}</Part>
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

function UsageTable({ rows }: { rows: AgentUsage[] }) {
  if (rows.length === 0) return <div className="dmuted">No model calls in this period.</div>;

  return <div className="dusage">
    <table className="dhosts-tbl" aria-label="Tokens by agent">
      <thead><tr><th scope="col">Agent</th><th scope="col">Calls</th><th scope="col">Input</th><th scope="col">Cached</th><th scope="col">Output</th><th scope="col">Cost</th></tr></thead>
      <tbody>
        {rows.map(row => <tr key={`${row.agent}:${row.job}`}>
          <th scope="row">{usageName(row)}</th>
          <td>{row.totals.calls}</td>
          <td>{tokens(row.totals.input_tokens)}</td>
          <td>{tokens(row.totals.cached_tokens)}</td>
          <td>{tokens(row.totals.output_tokens)}</td>
          <td>{cost(row.totals.cost)}</td>
        </tr>)}
      </tbody>
    </table>
  </div>;
}

function Line({ entry, openChat }: { entry: AgentLogEntry; openChat(id: string): void }) {
  const { text, chat } = logLine(entry);

  return <li>
    <span>{text}{chat.kind === "open" && <> <button className="dlog-chat" onClick={() => openChat(chat.id)}>{chat.title}</button></>}</span>
    <time dateTime={new Date(entry.at_ms).toISOString()}>{formatAgo(entry.at_ms, "since")}</time>
    {entry.detail !== null && <small>{entry.detail}</small>}
  </li>;
}

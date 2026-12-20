import { useEffect, useMemo, useState, type ReactNode } from "react";
import { z } from "zod";
import { invoke } from "../ui/tauri.ts";
import type { Memory } from "./memories.ts";
import { active, auditSchema, labels, progress, runSchema, type Audit, type Run } from "./memory-improve-state.ts";

interface Props {
  tabs: ReactNode;
  all: Memory[];
  memories: Memory[];
  filtered: boolean;
  loaded: boolean;
  error: string;
}

export default function MemoryImprove({ tabs, all, memories, filtered, loaded, error }: Props) {
  const [runs, setRuns] = useState<Run[]>([]);
  const [audit, setAudit] = useState<Audit | null>(null);
  const [sources, allowSources] = useState(false);
  const [busy, setBusy] = useState(false);
  const [problem, setProblem] = useState("");
  const [offline, setOffline] = useState(false);
  const [revision, refresh] = useState(0);
  const current = runs.find(active);
  const manual = runs.find(run => !run.automatic);
  const recent = runs.filter(run => run === current || run === manual || run === runs[0]);
  const earlier = runs.filter(run => !recent.includes(run));

  useEffect(() => {
    if (busy) return;
    let disposed = false;
    let timer = 0;
    let checkpoint = "";
    async function read() {
      let delay = 5000;
      try {
        const reports = runSchema.array().parse(await invoke("list_memory_improvements"));
        if (disposed) return;
        setRuns(reports);
        const latest = reports[0]?.updated ?? "empty";
        if (checkpoint !== latest) {
          const data = auditSchema.parse(await invoke("list_memory_audit"));
          if (disposed) return;
          setAudit(data);
          checkpoint = latest;
        }
        setOffline(false);
        delay = reports.some(active) ? 2000 : 15000;
      } catch {
        if (!disposed) setOffline(true);
      }
      if (!disposed) timer = window.setTimeout(read, delay);
    }
    void read();
    return () => { disposed = true; window.clearTimeout(timer); };
  }, [busy, revision]);

  const reviewed = useMemo(() => new Set(audit?.reviewed), [audit]);
  const ids = memories.filter(m => !reviewed.has(m.id) && m.kind !== "action" && m.kind !== "event").map(m => m.id);
  const facts = useMemo(() => {
    const links = new Map(audit?.links.map(link => [link.id, link]));
    return new Map(all.map(m => {
      const link = links.get(m.id);
      const label = link && [link.subject?.name, link.predicate, link.object?.name].filter(Boolean).join(" ");
      return [m.id, label && !m.content.includes(label) ? label + " · " + m.content : m.content];
    }));
  }, [all, audit]);

  async function change(run: Run | null) {
    setBusy(true);
    setProblem("");
    try {
      const result = runSchema.parse(run
        ? await invoke("pause_memory_improvement", { id: run.id, paused: active(run) })
        : await invoke("start_memory_improvement", { ids, sources }));
      setRuns(previous => [result, ...previous.filter(item => item.id !== result.id)]);
      if (!run) allowSources(false);
    } catch (e) {
      setProblem(e instanceof z.ZodError ? "Update the server to use memory improvement." : String(e));
    } finally {
      setBusy(false);
    }
  }

  function report(run: Run) {
    return <RunReport key={run.id} run={run} facts={facts} change={() => void change(run)}
      disabled={busy || offline || (!!current && current !== run)} />;
  }

  return <>
    <div className="dinput mi-header"><strong>Memory agent</strong>{tabs}</div>
    <div className="mi-scroll"><div className="mi-body">
      {(offline || error || problem) && <div role="alert" className="derr">
        {offline ? "Run status unavailable. Any results below may be out of date. Check your connection and server version." : error || problem}
        <button className="dbtn quiet" onClick={() => { setProblem(""); refresh(revision + 1); }}>Refresh</button>
      </div>}
      {current ? <div className="dmuted">The agent works in the background. You can leave this view and check back here.</div>
        : audit && loaded ? <section className="mi-setup">
          <div className="mi-line">
            <strong>{ids.length} {filtered ? "matching" : "eligible"} {ids.length === 1 ? "memory" : "memories"}</strong>
            <button className="dbtn pri" disabled={busy || offline || !!error || !ids.length} onClick={() => void change(null)}>Improve memories</button>
          </div>
          <div className="dmuted">{ids.length ? "Find relationships and add search topics. Original text and manual corrections stay intact." : "No eligible memories in this list. Reviewed memories and activity logs are excluded."}</div>
          {ids.length > 0 && <label><input type="checkbox" checked={sources} onChange={event => allowSources(event.currentTarget.checked)} />
            Check connected email and Slack
          </label>}
          {sources && <div className="dmuted">Read-only for this run. The agent can look up names and topics from these memories and use matching snippets.</div>}
        </section> : !offline && !error && <span className="dmuted">Loading memories…</span>}
      {recent.map(report)}
      {earlier.length > 0 && <details className="mi-history"><summary>Earlier runs ({earlier.length})</summary>{earlier.map(report)}</details>}
      {audit && !runs.length && !offline && <div className="dmuted">No runs recorded yet. Progress and results will appear here.</div>}
    </div></div>
  </>;
}

const when = (value: string) => new Date(value).toLocaleString([], { month: "short", day: "numeric", hour: "numeric", minute: "2-digit" });

function RunReport({ run, facts, change, disabled }: { run: Run; facts: Map<string, string>; change(): void; disabled: boolean }) {
  const action = { queued: "Pause", running: "Pause after batch", paused: "Resume", failed: "Retry remaining",
    completed: null, pausing: null, unknown: null }[run.status];
  const count = progress(run);
  const source = run.sources ? `${run.source_reads} connected ${run.source_reads === 1 ? "search" : "searches"}` : "Memories only";
  return <section className="mi-report">
    <div className="mi-line">
      <strong role="status" data-status={run.status}>{labels[run.status]}</strong>
      <span className="dmuted">{run.automatic ? "Automatic" : "Manual"} · {source}</span>
      {!run.automatic && action && <button className="dbtn" disabled={disabled} onClick={change}>{action}</button>}
    </div>
    <div className="mi-line"><span>{count} of {run.total} processed</span><span className="dmuted">Updated {when(run.updated)}</span></div>
    <progress aria-label="Memories processed" max={run.total} value={count} />
    <div className="dmuted">{run.relations} {run.relations === 1 ? "relationship" : "relationships"} · {run.observations} {run.observations === 1 ? "search topic" : "search topics"} · {run.skipped} skipped</div>
    {run.source_unavailable && <div>Some connected sources were unavailable. The agent used the evidence it could read.</div>}
    {(active(run) || run.status === "failed") && <div>{run.activity.at(-1)?.message}</div>}
    <details>
      <summary>View activity</summary>
      <div className="dmuted">Started {when(run.started)} · {run.batches} {run.batches === 1 ? "batch" : "batches"} · Latest activity first</div>
      <ol>{run.activity.slice(-50).reverse().map(({ at, message, memory_id }, i) =>
        <li key={at + i}><time>{new Date(at).toLocaleTimeString()}</time><div>{message}
          {memory_id && <div className="dmuted">{facts.get(memory_id) ?? "Memory no longer available"}</div>}
        </div></li>)}</ol>
    </details>
  </section>;
}

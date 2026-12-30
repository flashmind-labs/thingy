import { useEffect, useMemo, useRef, useState, type ReactNode } from "react";
import { z } from "zod";
import { useReconnecting } from "../ui/server-connection.tsx";
import { invoke, listen } from "../ui/tauri.ts";
import { loadMemories, type Memory } from "./memories.ts";
import { active, auditSchema, labels, progress, runSchema, type Audit, type Run } from "./memory-improve-state.ts";

interface Props {
  tabs: ReactNode;
  all: Memory[];
  memories: Memory[];
  filtered: boolean;
  loaded: boolean;
  error: string;
}

type Connection = "checking" | "live" | "offline" | "unsupported" | "unavailable";
const RETRY_MS = 5000;

function useRunStatus(busy: boolean, revision: number) {
  const [runs, setRuns] = useState<Run[]>([]);
  const offline = useReconnecting();
  const received = useRef(false);
  const lost = useRef(false);
  const wasActive = useRef(false);
  const [connection, setConnection] = useState<Connection>("checking");

  useEffect(() => {
    let disposed = false;
    void invoke("cached_memory_improvements").then(value => {
      const cached = runSchema.array().safeParse(value);
      if (!disposed && !received.current && cached.success) setRuns(cached.data);
    }).catch(() => {});
    return () => { disposed = true; };
  }, []);

  useEffect(() => {
    if (offline) {
      lost.current = true;
      setConnection("checking");
      return;
    }
    if (busy) return;
    let disposed = false;
    let timer = 0;
    let reading = false;
    async function read() {
      if (disposed || reading) return;
      window.clearTimeout(timer);
      reading = true;
      let delay = RETRY_MS;
      try {
        const value = await invoke("list_memory_improvements", {}, 7000);
        if (disposed) return;
        const result = runSchema.array().safeParse(value);
        if (!result.success) {
          setConnection("unsupported");
          delay = 15000;
        } else {
          received.current = true;
          const nowActive = result.data.some(active);
          setRuns(result.data);
          setConnection("live");
          if (lost.current || (wasActive.current && !nowActive)) void loadMemories();
          wasActive.current = nowActive;
          lost.current = false;
          delay = nowActive ? 2000 : 15000;
        }
      } catch (reason) {
        if (disposed) return;
        lost.current = true;
        setConnection("unavailable");
        if (reason !== "unavailable") void invoke("server_connection", { retry: true }).catch(console.warn);
      } finally {
        reading = false;
      }
      if (!disposed) timer = window.setTimeout(read, delay);
    }

    const unsubscribe = listen("reconnected", () => void read());
    void read();
    return () => {
      disposed = true;
      window.clearTimeout(timer);
      void unsubscribe.then(stop => stop());
    };
  }, [busy, revision, offline]);

  return { runs, setRuns, connection: offline ? "offline" : connection };
}

export default function MemoryImprove({ tabs, all, memories, filtered, loaded, error }: Props) {
  const [audit, setAudit] = useState<Audit | null>(null);
  const [auditFailed, setAuditFailed] = useState(false);
  const [sources, allowSources] = useState(false);
  const [busy, setBusy] = useState(false);
  const [problem, setProblem] = useState("");
  const [revision, refresh] = useState(0);
  const { runs, setRuns, connection } = useRunStatus(busy, revision);
  const live = connection === "live";
  const current = runs.find(active);
  const manual = runs.find(run => !run.automatic);
  const recent = runs.filter(run => run === current || run === manual || run === runs[0]);
  const earlier = runs.filter(run => !recent.includes(run));
  const checkpoint = runs[0]?.updated ?? null;

  // Fetch labels independently. A slow audit must never block status checks.
  useEffect(() => {
    if (!live) return;
    let disposed = false;
    void invoke("list_memory_audit", {}, 10000).then(value => {
      if (disposed) return;
      setAudit(auditSchema.parse(value));
      setAuditFailed(false);
    }).catch(() => { if (!disposed) setAuditFailed(true); });
    return () => { disposed = true; };
  }, [live, checkpoint, revision]);

  function retry() {
    setProblem("");
    if (live && error) void loadMemories();
    refresh(previous => previous + 1);
  }

  const reviewed = useMemo(() => new Set(audit?.reviewed), [audit]);
  const ids = memories.filter(m => !reviewed.has(m.id)).map(m => m.id);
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

  async function undo(run: Run) {
    setBusy(true);
    setProblem("");
    try {
      const result = runSchema.parse(await invoke("undo_memory_improvement", { id: run.id }));
      setRuns(previous => previous.map(item => item.id === result.id ? result : item));
      void loadMemories();
      refresh(previous => previous + 1);
    } catch (e) {
      setProblem(e instanceof z.ZodError ? "Update the server to undo memory runs." : String(e));
    } finally {
      setBusy(false);
    }
  }

  function report(run: Run) {
    return <RunReport key={run.id} run={run} facts={facts} change={() => void change(run)}
      undo={() => void undo(run)} live={live} disabled={busy || !live || (!!current && current !== run)} />;
  }

  return <>
    <div className="dinput mi-header"><strong>Memory agent</strong>{tabs}</div>
    <div className="mi-scroll"><div className="mi-body">
      {connection === "offline" && !runs.length && <div className="dmuted">No saved progress available.</div>}
      {connection === "checking" && <div role="status" className="dmuted">Checking agent connection…</div>}
      {connection === "unavailable" && <div role="alert" className="derr">
        Live progress unavailable. Retrying… <button className="dbtn quiet" onClick={retry}>Retry now</button>
      </div>}
      {connection === "unsupported" && <div role="alert" className="derr">
        Run status unavailable. Check your server version. <button className="dbtn quiet" onClick={retry}>Refresh</button>
      </div>}
      {live && (error || problem || auditFailed) && <div role="alert" className="derr">
        {error || problem || "Could not load memory details."}
        <button className="dbtn quiet" onClick={retry}>Refresh</button>
      </div>}
      {live && (current ? <div className="dmuted">The agent works in the background. You can leave this view and check back here.</div>
        : audit && loaded ? <section className="mi-setup">
          <div className="mi-line">
            <strong>{ids.length} {filtered ? "matching" : "eligible"} {ids.length === 1 ? "memory" : "memories"}</strong>
            <button className="dbtn pri" disabled={busy || auditFailed || !!error || !ids.length} onClick={() => void change(null)}>Improve memories</button>
          </div>
          <div className="dmuted">{ids.length ? "Consolidate related memories, prune stale clutter, and link relationships. Earlier versions stay in history and runs can be undone." : "No eligible memories in this list. Reviewed memories are excluded."}</div>
          {ids.length > 0 && <label><input type="checkbox" checked={sources} onChange={event => allowSources(event.currentTarget.checked)} />
            Check connected email and Slack
          </label>}
          {sources && <div className="dmuted">Read-only for this run. The agent can look up names and topics from these memories and use matching snippets.</div>}
        </section> : !auditFailed && !error && <span className="dmuted">Loading memories…</span>)}
      {recent.map(report)}
      {earlier.length > 0 && <details className="mi-history"><summary>Earlier runs ({earlier.length})</summary>{earlier.map(report)}</details>}
      {live && audit && !runs.length && <div className="dmuted">No runs recorded yet. Progress and results will appear here.</div>}
    </div></div>
  </>;
}

const when = (value: string) => new Date(value).toLocaleString([], { month: "short", day: "numeric", hour: "numeric", minute: "2-digit" });

function RunReport({ run, facts, change, undo, disabled, live }: { live: boolean; run: Run; facts: Map<string, string>; change(): void; undo(): void; disabled: boolean }) {
  const action = { queued: "Pause", running: "Pause after batch", paused: "Resume", failed: "Retry remaining",
    completed: null, pausing: null, unknown: null }[run.status];
  const count = progress(run);
  const source = run.sources ? `${run.source_reads} connected ${run.source_reads === 1 ? "search" : "searches"}` : "Memories only";
  const summary = [
    run.folded > 0 ? `${run.folded} folded` : null,
    run.pruned > 0 ? `${run.pruned} pruned` : null,
    `${run.relations} ${run.relations === 1 ? "relationship" : "relationships"}`,
    `${run.observations} ${run.observations === 1 ? "search topic" : "search topics"}`,
    `${run.skipped} skipped`,
  ].filter(Boolean).join(" · ");
  return <section className="mi-report">
    <div className="mi-line">
      <strong role="status" data-status={live ? run.status : "saved"}>{live ? labels[run.status] : active(run) ? "Saved progress" : "Last known · " + labels[run.status]}</strong>
      <span className="dmuted">{run.automatic ? "Automatic" : "Manual"} · {source}{run.undone ? " · Undone" : ""}</span>
      {!run.automatic && action && <button className="dbtn" disabled={disabled} onClick={change}>{action}</button>}
      {live && !active(run) && run.can_undo && !run.undone && <button className="dbtn" disabled={disabled} onClick={undo}>Undo</button>}
    </div>
    <div className="mi-line"><span>{count} of {run.total} processed</span><span className="dmuted">Updated {when(run.updated)}</span></div>
    <progress aria-label="Memories processed" max={run.total} value={count} />
    <div className="dmuted">{summary}</div>
    {run.source_unavailable && <div>Some connected sources were unavailable. The agent used the evidence it could read.</div>}
    {live && (active(run) || run.status === "failed") && <div>{run.activity.at(-1)?.message}</div>}
    {run.activity.length > 0 && <details>
      <summary>{live ? "View activity" : "Last known activity"}</summary>
      <div className="dmuted">Started {when(run.started)} · {run.batches} {run.batches === 1 ? "batch" : "batches"} · Latest activity first</div>
      <ol>{run.activity.slice(-50).reverse().map(({ at, message, memory_id }, i) =>
        <li key={at + i}><time>{new Date(at).toLocaleTimeString()}</time><div>{message}
          {memory_id && <div className="dmuted">{facts.get(memory_id) ?? "Memory no longer available"}</div>}
        </div></li>)}</ol>
    </details>}
  </section>;
}

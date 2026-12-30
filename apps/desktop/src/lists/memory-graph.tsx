import { useCallback, useEffect, useMemo, useState, type ReactNode } from "react";
import { invoke } from "../ui/tauri.ts";
import { loadMemories, memoryWhen, scopeLabel, type Memory, type MemoryScope } from "./memories.ts";
import { MemorySource, Versions } from "./memories-shell.tsx";
import type { MemoryHistory } from "./memory-history-state.ts";
import { GraphCanvas } from "./memory-graph-canvas.tsx";
import { buildGraph, colors, DEFAULT_HUB_LIMIT, findNodes, graphLinks, mergeOptions, visibleGraph, type GraphNode, type Link } from "./memory-graph-state.ts";
import { MOBILE } from "../ui/platform.ts";

type Editor = { kind: "closed" } | { kind: "label"; link: Link; text: string } | { kind: "merge"; duplicate: string };
type Action = { kind: "label"; link: Link; text: string } | { kind: "merge"; source: string; target: string };

interface Props {
  tabs: ReactNode;
  memories: Memory[];
  history: MemoryHistory;
  today: string;
  scopes: Map<string, MemoryScope>;
  openChat(memory: Memory): void;
}

function Dot({ node }: { node: GraphNode }) {
  return <i className="mg-dot" style={{ backgroundColor: colors[node.kind] }} />;
}

export default function MemoryGraph({ tabs, memories, scopes, history, today, openChat }: Props) {
  const [links, setLinks] = useState<Link[]>([]);
  const [loading, setLoading] = useState(true);
  const [saving, setSaving] = useState(false);
  const [error, setError] = useState("");
  const [revision, refresh] = useState(0);
  const [full, setFull] = useState(false);
  const [showFacts, setShowFacts] = useState(false);
  const [hubLimit, setHubLimit] = useState(DEFAULT_HUB_LIMIT);
  const [query, search] = useState("");
  const [shown, show] = useState(30);
  const [picked, pick] = useState<string | null>(null);
  const [editor, edit] = useState<Editor>({ kind: "closed" });

  useEffect(() => {
    let current = true;
    setLoading(true);
    setError("");
    void invoke("list_memory_graph").then(value => {
      if (!current) return;
      const parsed = graphLinks.safeParse(value);
      if (parsed.success) setLinks(parsed.data);
      else setError("This server did not return a memory graph. You can still use List.");
    }).catch(e => { if (current) setError(String(e)); })
      .finally(() => { if (current) setLoading(false); });
    return () => { current = false; };
  }, [revision]);

  const graph = useMemo(() => buildGraph(links, memories), [links, memories]);
  const active = (picked ? graph.nodes.get(picked) : null) ?? graph.first;
  const results = query.trim() ? findNodes(graph, query) : [];
  const select = useCallback((id: string) => {
    pick(id);
    show(30);
    setHubLimit(DEFAULT_HUB_LIMIT);
    search("");
    edit({ kind: "closed" });
  }, []);
  function focusResult(id: string) {
    setFull(false);
    select(id);
  }

  const duplicates = useMemo(() => active ? mergeOptions(graph, active) : [], [graph, active]);

  async function save(action: Action) {
    setSaving(true);
    setError("");
    try {
      if (action.kind === "label") {
        const predicate = action.text.trim();
        await invoke("update_memory_relation", { id: action.link.id, previous: action.link.predicate, predicate });
        setLinks(old => old.map(link => link.id === action.link.id ? { ...link, predicate } : link));
      } else {
        const { source, target } = action;
        await invoke("merge_memory_entities", { source, target });
        select(target);
        refresh(r => r + 1);
      }
      edit({ kind: "closed" });
    } catch (e) {
      setError(String(e));
    } finally { setSaving(false); }
  }

  const busy = saving || loading;
  const scope = active?.facts[0] ? scopes.get(active.facts[0].memory.id) : null;
  const duplicate = editor.kind === "merge" ? duplicates.find(n => n.id === editor.duplicate) : null;
  const visible = useMemo(
    () => active ? visibleGraph(graph, { focus: full ? null : active.id, showFacts, limit: hubLimit }) : null,
    [graph, active, full, showFacts, hubLimit],
  );
  const kinds = new Set((visible?.nodes ?? []).map(node => node.kind));
  const hasFacts = (visible?.hiddenFacts ?? 0) > 0 || (visible?.nodes.some(node => node.kind === "fact") ?? false);

  return <>
    <div className="dinput mg-search">
      <input autoFocus={!MOBILE} type="search" aria-label="Search graph" placeholder="Search connections" value={query}
        onChange={event => search(event.currentTarget.value)}
        onKeyDown={event => { if (event.key === "Enter" && results[0]) focusResult(results[0].id); }} />
      {tabs}
      {query.trim() && <div className="mg-results">
        {!results.length && <div className="dpad dmuted">No matching memories</div>}
        {results.slice(0, 40).map(n => <button key={n.id} onClick={() => focusResult(n.id)}>
          <Dot node={n} /><span>{n.name}</span><small>{n.kind} · {n.facts.length}</small>
        </button>)}
        {results.length > 40 && <div className="dmuted dpad">Showing 40 of {results.length}. Type more to narrow the results.</div>}
      </div>}
    </div>
    <div className="mg-toolbar">
      <div className="mg-tabs" role="group" aria-label="Graph range">
        <button aria-pressed={!full} onClick={() => setFull(false)}>Focused</button>
        <button aria-pressed={full} onClick={() => setFull(true)}>Full graph</button>
      </div>
      {hasFacts && <label className="mg-facts-toggle">
        <input type="checkbox" checked={showFacts} onChange={event => setShowFacts(event.currentTarget.checked)} />
        <span>Show facts{!showFacts && visible && visible.hiddenFacts > 0 ? ` (${visible.hiddenFacts})` : ""}</span>
      </label>}
      <span className="dmuted">{visible ? `${visible.nodes.length} ${showFacts ? "nodes" : "entities"} · ${visible.edges.length} ${visible.edges.length === 1 ? "link" : "links"}` : "0 entities"}</span>
      <button className="dbtn small quiet" disabled={busy} onClick={() => { edit({ kind: "closed" }); void loadMemories(); refresh(r => r + 1); }}>Refresh</button>
    </div>
    {error && <div className="dpad derr" role="alert">{error}</div>}
    {!active || !visible ? <div className="dempty"><b>{loading ? "Loading graph…" : "No connections yet"}</b>
      {!loading && !error && <span className="dmuted">Connections appear as Thingy indexes your memories. Refresh to check again.</span>}</div>
      : <div className="mg-body">
        <div className="mg-workspace">
          <GraphCanvas visible={visible} active={active.id} full={full} select={select} />
          <div className="mg-legend">{[...kinds].map(kind => <span key={kind}><i className="mg-dot" style={{ background: colors[kind] }} />{kind}</span>)}</div>
          {visible.hiddenNeighbors > 0 && <button type="button" className="dbtn small mg-more" onClick={() => setHubLimit(n => n + 30)}>+{visible.hiddenNeighbors} more entities</button>}
        </div>
        <aside key={active.id} className="mg-inspector" aria-label="Memory details">
          <header><span className="mg-kind"><Dot node={active} />{active.kind}{scope && " · " + scopeLabel(scope)}</span>
            <h2>{active.kind === "fact" ? active.facts[0]?.link.predicate : active.name}</h2>
            {active.aliases.size > 0 && <p className="dmuted">Also known as {[...active.aliases].join(", ")}</p>}
            <div className="mg-actions">
              <span>{active.facts.length} {active.facts.length === 1 ? "memory" : "memories"}</span>
              {duplicates.length > 0 && <button className="dbtn small" disabled={busy} onClick={() => edit({ kind: "merge", duplicate: "" })}>Merge duplicate</button>}
            </div>
            {editor.kind === "merge" && <form className="mg-form" onSubmit={event => {
              event.preventDefault();
              if (duplicate && !busy) void save({ kind: "merge", source: duplicate.id, target: active.id });
            }}>
              <label>Merge into {active.name}
                <select required value={editor.duplicate} onChange={e => edit({ kind: "merge", duplicate: e.currentTarget.value })}>
                  <option value="">Choose another {active.kind}</option>
                  {duplicates.map(n => <option key={n.id} value={n.id}>{n.name} · {n.facts.length} · {n.facts[0]?.memory.content.slice(0, 48)}</option>)}
                </select>
              </label>
              {duplicate && <p>Move all {duplicate.facts.length} linked memories from {duplicate.name} to {active.name}? This cannot be undone.</p>}
              <div className="mg-actions"><button className="dbtn" disabled={!duplicate || busy}>Confirm merge</button>
                <button type="button" className="dbtn quiet" onClick={() => edit({ kind: "closed" })}>Cancel</button></div>
            </form>}
          </header>
          {active.facts.slice(0, shown).map(({ memory, link, from, to }) => {
            const neighbor = graph.nodes.get(from === active.id ? to : from);
            const ended = memory.valid_until && memory.valid_until < today;
            return <article key={link.id} className="dmem">
              {neighbor && neighbor.kind !== "fact" && <button className="mg-neighbor" onClick={() => select(neighbor.id)}>
                <Dot node={neighbor} />{neighbor.name}
              </button>}
              {editor.kind === "label" && editor.link.id === link.id ?
                <form className="mg-form" onSubmit={event => { event.preventDefault(); if (!busy && editor.text.trim()) void save(editor); }}>
                  <label>Relationship label<input autoFocus required maxLength={120} value={editor.text} onChange={e => edit({ ...editor, text: e.currentTarget.value })} /></label>
                  <div className="mg-actions"><button className="dbtn" disabled={busy || !editor.text.trim()}>Save</button>
                    <button className="dbtn quiet" type="button" onClick={() => edit({ kind: "closed" })}>Cancel</button></div>
                </form> : <div className="mg-actions"><strong>{link.subject && link.object ? <>{link.subject.name} <span>{link.predicate}</span> {link.object.name}</> : link.predicate}</strong>
                  <button className="mg-edit" disabled={busy} onClick={() => edit({ kind: "label", link, text: link.predicate })}>Edit label</button></div>}
              <span className="c">{memory.content}</span>
              {memory.quote && <q>{memory.quote}</q>}
              <div className="m">{ended && "Ended · "}<MemorySource memory={memory} openChat={openChat} /> · {memoryWhen(memory) || memory.updated}</div>
              <Versions versions={history.byMemory.get(memory.id) ?? []} />
            </article>;
          })}
          {shown < active.facts.length && <button className="dbtn" onClick={() => show(shown + 30)}>More memories</button>}
        </aside>
      </div>}
  </>;
}

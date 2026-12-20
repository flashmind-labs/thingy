import { useEffect, useMemo, useRef, useState, type ReactNode } from "react";
import { z } from "zod";
import { invoke } from "../ui/tauri.ts";
import { loadMemories, memoryWhen, graphScope, scopeLabel, type Memory, type MemoryScope } from "./memories.ts";
import { MemorySource, Versions } from "./memories-shell.tsx";
import type { MemoryHistory } from "./memory-history-state.ts";
import { entityKind, graphLinks } from "./memory-graph-state.ts";
import { auditEntries, auditSchema, batches, choices, endpoint, type Audit, type Endpoint, type Entry, type Relation } from "./memory-audit-state.ts";

interface Props {
  tabs: ReactNode;
  memories: Memory[];
  history: MemoryHistory;
  today: string;
  scopes: Map<string, MemoryScope>;
  openChat(memory: Memory): void;
  initialQuery: string;
  error: string;
}

const filters = ["All", "Unreviewed", "Unlinked", "Reviewed"] as const;
type Filter = typeof filters[number];
type Build = { kind: "idle" } | { kind: "confirm" | "running" | "paused"; groups: string[][]; total: number };

function matches(entry: Entry, filter: Filter, query: string) {
  const { memory, reviewed, link } = entry;
  if (filter === "Unreviewed" && reviewed || filter === "Reviewed" && !reviewed) return false;
  if (filter === "Unlinked" && (link?.object || link?.subject)) return false;
  return !query || [memory.content, memory.category, memory.quote, link?.predicate, link?.subject?.name, link?.object?.name,
    ...link?.subject?.aliases ?? [], ...link?.object?.aliases ?? []].some(text => text?.toLowerCase().includes(query));
}

const readAudit = async () => auditSchema.parse(await invoke("list_memory_audit"));
const count = (groups: string[][]) => groups.reduce((n, group) => n + group.length, 0);

export default function MemoryAudit(props: Props) {
  const { memories, scopes, tabs, initialQuery } = props;
  const [audit, setAudit] = useState<Audit | null>(null);
  const [selected, select] = useState<string | null>(null);
  const [query, search] = useState(initialQuery);
  const [filter, choose] = useState<Filter>("All");
  const [shown, show] = useState(40);
  const [error, fail] = useState("");
  const [notice, tell] = useState("");
  const [revision, refresh] = useState(0);
  const [saving, save] = useState(false);
  const [build, setBuild] = useState<Build>({ kind: "idle" });
  const stop = useRef(false);

  useEffect(() => {
    let current = true;
    setAudit(null);
    fail("");
    void readAudit().then(data => { if (current) setAudit(data); }).catch(e => {
      if (current) fail(e instanceof z.ZodError ? "This server does not support memory audits." : String(e));
    });
    return () => { current = false; stop.current = true; };
  }, [revision]);

  const entries = useMemo(() => audit ? auditEntries(memories, audit, id => {
    const scope = scopes.get(id);
    return scope ? graphScope(scope) : "";
  }) : [], [memories, scopes, audit]);
  const visible = entries.filter(entry => matches(entry, filter, query.trim().toLowerCase()));
  const active = visible.find(entry => entry.memory.id === selected) ?? visible[0] ?? null;
  const groups = batches(visible);
  const busy = saving || build.kind !== "idle";
  const scope = active ? scopes.get(active.memory.id) : null;

  function reset() {
    show(40);
    select(null);
    tell("");
  }

  async function review(entry: Entry, relation: Relation | null) {
    if (!audit || busy) return;
    save(true);
    fail("");
    tell("");
    try {
      const review = { id: entry.memory.id, content: entry.memory.content, previous: entry.link, relation };
      const link = graphLinks.element.nullable().parse(await invoke("review_memory", { review }));
      const links = audit.links.filter(item => item.id !== review.id);
      if (link) links.push(link);
      setAudit({ links, reviewed: [...new Set([...audit.reviewed, review.id])] });
      tell(link ? "Relationship saved" : "Reviewed without a link");
    } catch (e) {
      fail(String(e));
    } finally { save(false); }
  }

  async function run(pending: string[][], total: number) {
    stop.current = false;
    fail("");
    tell("");
    let remaining = pending;
    try {
      while (remaining.length && !stop.current) {
        setBuild({ kind: "running", groups: remaining, total });
        const [ids, ...later] = remaining;
        const saved = new Set(z.array(z.string()).parse(await invoke("build_memory_relations", { ids })));
        const retry = ids.filter(id => !saved.has(id));
        if (retry.length === ids.length) throw new Error("No memories in this batch were updated. Retry or refresh the audit.");
        remaining = retry.length ? [retry, ...later] : later;
      }
    } catch (e) {
      fail(String(e));
    }
    try { setAudit(await readAudit()); } catch { fail("Refresh to load the latest relationships."); }
    setBuild(remaining.length ? { kind: "paused", groups: remaining, total } : { kind: "idle" });
    if (!remaining.length) tell(`Processed ${total} ${total === 1 ? "memory" : "memories"}. Review the results below.`);
  }

  return <>
    <div className="dinput ma-search">
      <input type="search" autoFocus aria-label="Search audit" placeholder="Search memories and links" value={query} disabled={busy}
        onChange={e => { search(e.currentTarget.value); reset(); }} />
      {tabs}
    </div>
    <div className="mg-toolbar ma-toolbar">
      <div className="mg-tabs" role="group" aria-label="Review status">
        {filters.map(f => <button key={f} disabled={busy} aria-pressed={f === filter} onClick={() => { choose(f); reset(); }}>{f}</button>)}
      </div>
      <button className="dbtn small quiet" disabled={busy} onClick={() => { reset(); void loadMemories(); refresh(r => r + 1); }}>Refresh</button>
      <button className="dbtn small" disabled={busy || !groups.length} onClick={() => setBuild({ kind: "confirm", groups, total: count(groups) })}>Build relationships</button>
    </div>
    {build.kind !== "idle" && <div className="ma-progress" role="status">
      {build.kind === "confirm"
        ? <span>Use the memory agent on {build.total} unreviewed {build.total === 1 ? "memory" : "memories"} in this view? This can replace automatic links. Reviewed memories stay unchanged.</span>
        : <span>{build.total - count(build.groups)} of {build.total} processed. {build.kind === "running" ? "Keep Audit open to continue." : "Paused."}</span>}
      {build.kind === "running" ? <button className="dbtn small" onClick={() => { stop.current = true; }}>Pause after batch</button>
        : <><button className="dbtn small pri" onClick={() => void run(build.groups, build.total)}>{build.kind === "confirm" ? "Start" : "Retry remaining"}</button>
          <button className="dbtn small quiet" onClick={() => setBuild({ kind: "idle" })}>Cancel</button></>}
    </div>}
    {(error || props.error) && <div className="derr dpad" role="alert">{error || props.error}</div>}
    {notice && <div className="dmuted ma-progress" role="status">{notice}</div>}
    {!active ? <div className="dempty">{audit ? "No memories match this view." : !error && "Loading memories…"}</div>
      : <div className="mg-body ma-body">
        <div className="ma-list" key={query + filter} role="group" aria-label="Memories to audit">
          <div className="mg-actions"><span>{visible.length} {visible.length === 1 ? "memory" : "memories"}</span><span>{visible.filter(e => e.reviewed).length} reviewed</span></div>
          {visible.slice(0, shown).map(({ memory, reviewed, link }) => <button key={memory.id} disabled={busy}
            aria-pressed={memory.id === active.memory.id} onClick={() => { select(memory.id); tell(""); fail(""); }}>
            <span>{memory.content}</span>
            <small>{reviewed ? "Reviewed" : link?.object || link?.subject ? "Suggested" : "Unlinked"}{link && " · " + link.predicate}</small>
          </button>)}
          {visible.length > shown && <button className="dbtn" onClick={() => show(shown + 40)}>More memories</button>}
        </div>
        <aside className="mg-inspector ma-detail" aria-label="Review memory" key={active.memory.id}>
          <div className="dmem">
            <div className="mg-actions"><span>{scope ? scopeLabel(scope) : "You"} · {active.memory.category}</span><span>{active.reviewed ? "Reviewed" : "Needs review"}</span></div>
            <span className="c">{active.memory.content}</span>
            {active.memory.quote && <q>{active.memory.quote}</q>}
            <div className="m">{active.memory.valid_until && active.memory.valid_until < props.today && "Ended · "}
              <MemorySource memory={active.memory} openChat={props.openChat} /> · {memoryWhen(active.memory) || active.memory.updated}</div>
            <Versions versions={props.history.byMemory.get(active.memory.id) ?? []} />
          </div>
          <RelationEditor key={JSON.stringify(active.link)} entry={active} entries={entries} busy={busy}
            subjectLabel={scope ? scopeLabel(scope) : "You"} submit={relation => void review(active, relation)} />
        </aside>
      </div>}
  </>;
}

function RelationEditor({ entry, entries, subjectLabel, submit, busy }: {
  entry: Entry; entries: Entry[]; subjectLabel: string; submit(relation: Relation | null): void; busy: boolean;
}) {
  const { link, scope } = entry;
  const [subject, setSubject] = useState(endpoint(link?.subject ?? null));
  const [object, setObject] = useState(endpoint(link?.object ?? null));
  const [label, setLabel] = useState(link?.predicate ?? "");
  const [removing, remove] = useState(false);
  const options = useMemo(() => choices(entries, scope), [entries, scope]);
  const same = subject?.id && subject.id === object?.id;
  const valid = label.trim() && !same && (!subject || subject.name.trim()) && (!object || object.name.trim());
  const unchanged = link && subject?.id === link.subject?.id && object?.id === link.object?.id && label.trim() === link.predicate;

  return <form className="mg-form ma-form" onSubmit={event => {
    event.preventDefault();
    if (valid && !busy && !removing) submit({ subject, predicate: label.trim(), object });
  }}>
    <strong>Relationship</strong>
    <EndpointPicker label="From" fallback={subjectLabel} value={subject} change={setSubject} options={options} disabled={busy} />
    <label>Relationship label<input placeholder="e.g. works at" value={label} maxLength={120} disabled={busy} onChange={e => setLabel(e.currentTarget.value)} /></label>
    <EndpointPicker label="To" fallback="This fact" value={object} change={setObject} options={options} disabled={busy} />
    {same && <p className="derr">Choose two different entities.</p>}
    {removing ? <><p>Remove this link and keep the memory?</p><div className="mg-actions">
      <button type="button" className="dbtn warn" disabled={busy} onClick={() => submit(null)}>Confirm removal</button>
      <button type="button" className="dbtn quiet" onClick={() => remove(false)}>Cancel</button></div></>
      : <div className="mg-actions">
        <button className="dbtn pri" disabled={busy || !valid || Boolean(unchanged && entry.reviewed)}>{unchanged ? entry.reviewed ? "Reviewed" : "Mark reviewed" : "Save relationship"}</button>
        {(link || !entry.reviewed) && <button type="button" className="dbtn quiet" disabled={busy} onClick={() => link ? remove(true) : submit(null)}>{link ? "Remove link" : "Keep unlinked"}</button>}
      </div>}
  </form>;
}

function EndpointPicker({ label, fallback, value, options, change, disabled }: {
  label: string; fallback: string; value: Endpoint | null; options: ReturnType<typeof choices>; change(value: Endpoint | null): void; disabled: boolean;
}) {
  const [query, search] = useState("");
  const term = query.trim().toLowerCase();
  const matches = term ? options.filter(option => [...option.names, option.mention.kind].some(name => name.toLowerCase().includes(term))) : options;
  const shown = matches.slice(0, 60);
  const selected = options.find(option => option.mention.id === value?.id);
  if (selected && !shown.includes(selected)) shown.unshift(selected);

  return <div>
    <label>{label}</label>
    {options.length > 30 && <input type="search" aria-label={label + " entity search"} placeholder="Filter by name, alias or type"
      value={query} disabled={disabled} onChange={event => search(event.currentTarget.value)}
      onKeyDown={event => { if (event.key === "Enter") event.preventDefault(); }} />}
    <select aria-label={label} value={value ? value.id ?? "new" : ""} disabled={disabled} onChange={e => {
      const id = e.currentTarget.value;
      search("");
      change(id === "new" ? { id: null, name: query.trim().slice(0, 160), kind: "person" } : endpoint(options.find(o => o.mention.id === id)?.mention ?? null));
    }}>
      <option value="">{fallback}</option>
      <option value="new">New entity…</option>
      {shown.map(({ mention, example, count }) => <option key={mention.id} value={mention.id}>
        {value?.id === mention.id ? value.name : mention.name} · {mention.kind} · {count} {count === 1 ? "memory" : "memories"} · {example.slice(0, 50)}
      </option>)}
    </select>
    {matches.length > 60 && <small className="dmuted">Showing 60 of {matches.length}. Type more to narrow the results.</small>}
    {term && !matches.length && <small className="dmuted">No matching entities</small>}
    {value?.id === null && <div className="ma-new">
      <input aria-label={label + " name"} placeholder="Name" required disabled={disabled} maxLength={160} value={value.name} onChange={e => change({ ...value, name: e.currentTarget.value })} />
      <select aria-label={label + " type"} value={value.kind} disabled={disabled} onChange={e => change({ ...value, kind: entityKind.parse(e.currentTarget.value) })}>
        {entityKind.options.map(kind => <option key={kind}>{kind}</option>)}
      </select>
    </div>}
  </div>;
}

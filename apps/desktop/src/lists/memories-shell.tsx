import { HintView, type HintViewModel } from "../bar/hints-view.tsx";
import { lazy, Suspense, Fragment, useLayoutEffect, useRef, useState } from "react";
import { mark } from "../chat/chats.ts";
import { FORGOTTEN, MEM_SOURCE, memoryWhen, scopeTag, shortDate, type MemAction, type Memory, type MemoryScope } from "./memories.ts";
import { MEMORY_SORTS, memorySection, parseMemorySort, type MemorySort } from "./memory-sort-state.ts";
import { versionNote, type MemoryHistory, type MemoryVersion } from "./memory-history-state.ts";
import { ICON, Icon } from "../ui/icons.tsx";
import { DELETED_CHAT, memoryOrigin } from "./memory-origin-state.ts";
import { MOBILE } from "../ui/platform.ts";

const MemoryImprove = lazy(() => import("./memory-improve.tsx"));
const MemoryGraph = lazy(() => import("./memory-graph.tsx"));

interface Filter { key: string; label: string; about?: string; ids?: Set<string>; read?: boolean }
export function MemoriesShell({ all, filters, picked, count, hints, search, filter, act, pick, menu, openChat, memories, selected, mode, scopes, history, query, today, loaded, total, error, sort, resort }: {
  filters: Filter[]; picked: string; count: string; hints: HintViewModel;
  search(value: string): void; filter(key: string): void; act(action: MemAction): void; pick(index: number): void; menu(event: globalThis.MouseEvent, index: number): void;
  openChat(memory: Memory): void;
  all: Memory[]; memories: Memory[]; selected: number; mode: "list" | "edit" | "clear" | "graph" | "improve"; scopes: Map<string, MemoryScope>; history: MemoryHistory; query: string; today: string; loaded: boolean; total: number; error: string;
  sort: MemorySort; resort(sort: MemorySort): void;
}) {
  const input = useRef<HTMLInputElement>(null);
  useLayoutEffect(() => { if (!MOBILE) input.current?.focus(); }, [mode === "graph" || mode === "improve"]);
  const firstRead = filters.findIndex(item => item.read);
  const choose = (key: string) => { filter(key); if (!MOBILE) input.current?.focus(); };
  const tabs = <div className="mg-tabs" role="group" aria-label="Memory view">
    <button aria-pressed={mode === "list"} onClick={() => act("list")}>List</button>
    <button aria-pressed={mode === "graph"} onClick={() => act("graph")}>Graph</button>
    <button aria-pressed={mode === "improve"} onClick={() => act("improve")}>Improve</button>
  </div>;

  if (mode === "improve") return <Suspense fallback={<div className="dpad">Loading runs…</div>}>
    <MemoryImprove {...{ tabs, all, memories, loaded, error }} filtered={!!query || picked !== "all"} />
  </Suspense>;

  if (mode === "graph") return <Suspense fallback={<div className="dpad">Loading graph…</div>}>
    <MemoryGraph memories={all} {...{ tabs, history, openChat, scopes, today }} />
  </Suspense>;

  return <><div className="dinput"><input ref={input} defaultValue={query} id="mfind" placeholder="Search memories" autoComplete="off" spellCheck={false} onChange={event => search(event.currentTarget.value)} /><span className="dmuted" id="mcount">{count}</span>{picked !== FORGOTTEN && <select id="msort" className="dchip" aria-label="Sort memories" value={sort} onChange={event => { resort(parseMemorySort(event.currentTarget.value)); input.current?.focus(); }}>{MEMORY_SORTS.map(s => <option key={s.sort} value={s.sort}>{s.label}</option>)}</select>}{mode === "list" && tabs}<kbd>⌘M</kbd></div>
    <div id="mchips" className="dtop">{filters.length > 0 && <><div className="dchips dchipbar">{filters.map((item, i) => <span key={item.key} style={{ display: "contents" }}>{i === firstRead && <span className="dsep" />}<button className="dchip" aria-pressed={item.key === picked} data-mf={item.key} onClick={() => choose(item.key)}>{item.label}{item.ids && <> <span className="dmut">{item.ids.size}</span></>}</button></span>)}</div>{filters.find(item => item.key === picked)?.about && <div className="dmuted dpadx">{filters.find(item => item.key === picked)?.about}</div>}</>}</div>
    <div className="dlist top" id="mlist" role="listbox" aria-label="Memories">
      {error && <div className="derr dpad">{error}</div>}
      {mode === "clear" ? <div className="dcard dm8"><div className="dask"><b className="dtitle">Forget everything?</b><div className="dmuted dblock">Thingy will forget all {total} memories. This cannot be undone.</div><div className="dline"><button className="dbtn warn" onClick={() => act("clear-yes")}>Forget all</button><button className="dbtn quiet" onClick={() => act("list")}>Cancel</button></div></div></div>
        : loaded && !total ? <div className="dempty"><span className="dicon"><Icon name="memory" /></span><b className="dbig">Nothing remembered yet.</b><span className="dmuted dblock">Thingy learns as you chat, or tell it "remember that…"</span></div>
        : picked === FORGOTTEN && !query ? <ForgottenRows history={history} />
        : <><MemoryRows {...{ memories, selected, mode, scopes, history, query, today, picked, sort, act, pick, menu, openChat }} />{total > 0 && !query && picked === "all" && <div className="dpad"><button className="dbtn warn" onClick={() => act("clear")}>Forget all…</button></div>}</>}
    </div>
    <div id="mhints"><HintView value={hints} /></div>
  </>;
}

/// Memories marked no longer true, each with why and what it said before.
function ForgottenRows({ history }: { history: MemoryHistory }) {
  return <>{history.forgotten.map(({ memory, earlier }) => <div key={memory.id} className="dmem ended" data-forgotten={memory.id}>
    <div className="top"><span className="c">{memory.content}</span></div>
    <div className="m">{[memoryWhen(memory), versionNote(memory)].filter(Boolean).join(" · ")}</div>
    <Versions versions={earlier} />
  </div>)}</>;
}

/// A memory's earlier versions, folded under "History".
export function Versions({ versions }: { versions: MemoryVersion[] }) {
  if (!versions.length) return null;
  return <details className="dhist" onClick={event => event.stopPropagation()}>
    <summary className="dmuted">History <span className="dmut">{versions.length}</span></summary>
    <ul>{versions.map(v => <li key={v.id}><span className="c">{v.content}</span> <span className="dmuted">{[memoryWhen(v), versionNote(v)].filter(Boolean).join(" · ")}</span></li>)}</ul>
  </details>;
}

function MemoryRows({ memories, selected, mode, scopes, history, query, today, picked, sort, act, pick, menu, openChat }: { memories: Memory[]; selected: number; mode: "list" | "edit"; scopes: Map<string, MemoryScope>; history: MemoryHistory; query: string; today: string; picked: string; sort: MemorySort;
  act(action: MemAction): void; pick(index: number): void; menu(event: globalThis.MouseEvent, index: number): void; openChat(memory: Memory): void }) {
  const token = `${query}\0${picked}\0${sort}`;
  const now = new Date();
  const [window, setWindow] = useState({ token, count: 20, height: 0 });
  const count = Math.min(memories.length, Math.max(window.token === token ? window.count : 20, selected + 1));
  const sentinel = useRef<HTMLDivElement>(null), first = useRef<HTMLDivElement>(null), active = useRef<HTMLDivElement>(null), edit = useRef<HTMLTextAreaElement>(null);
  useLayoutEffect(() => { if (window.token !== token) setWindow({ token, count: 20, height: 0 }); }, [token, window.token]);
  useLayoutEffect(() => { active.current?.scrollIntoView({ block: "nearest" }); }, [selected]);
  useLayoutEffect(() => { if (mode === "edit" && edit.current) { edit.current.focus(); edit.current.setSelectionRange(edit.current.value.length, edit.current.value.length); } }, [mode, selected]);
  useLayoutEffect(() => {
    const end = sentinel.current;
    if (!end || typeof IntersectionObserver === "undefined") return;
    const root = end.closest("#mlist");
    const observer = new IntersectionObserver(entries => {
      if (!entries.some(entry => entry.isIntersecting)) return;
      const height = window.height || (first.current && count ? Math.max(0, (end.getBoundingClientRect().top - first.current.getBoundingClientRect().top) / count) : 0);
      setWindow({ token, count: Math.min(memories.length, count + 20), height });
    }, { root, rootMargin: "800px 0px" });
    observer.observe(end);
    return () => observer.disconnect();
  }, [token, count, memories.length, window.height]);
  const limit = typeof IntersectionObserver === "undefined" ? memories.length : count;
  return <>{memories.slice(0, limit).map((memory, index) => {
    const on = index === selected, section = memorySection(memory, sort, now), scope = scopes.get(memory.id);
    const when = memoryWhen(memory), date = memory.at ? "" : shortDate(memory.updated);
    const days = memory.valid_from || memory.valid_until ? ` · ${memory.valid_from ? shortDate(memory.valid_from) : ""} to ${memory.valid_until ? shortDate(memory.valid_until) : ""}` : "";
    const meta = <>{when && `${when} · `}<MemorySource memory={memory} openChat={openChat} />{date && ` · ${date}`}{days}</>;
    return <Fragment key={memory.id}>{(!index || section !== memorySection(memories[index - 1], sort, now)) && <div className="dsec bare">{section}</div>}
      <div ref={element => { if (!index) first.current = element; if (on) active.current = element; }} className={`dmem${memory.valid_until && memory.valid_until < today && !(on && mode === "edit") ? " ended" : ""}`} role={on && mode === "edit" ? undefined : "option"} aria-selected={on} data-i={index} onClick={() => { if (mode !== "edit") pick(index); }} onContextMenu={event => { if (mode !== "edit") menu(event.nativeEvent, index); }}>
        <div className="top">{on && mode === "edit" ? <><textarea ref={edit} id="medit" rows={2} aria-label="Memory" defaultValue={memory.content} /><span className="dfine dsave"><span dangerouslySetInnerHTML={{ __html: ICON.ret }} /> save</span></> : <><span className="c" dangerouslySetInnerHTML={{ __html: mark(memory.content, query) }} />{on && <span className="acts"><button className="dbtn" onClick={event => { event.stopPropagation(); act("edit"); }}>Edit</button><button className="dbtn warn" onClick={event => { event.stopPropagation(); act("forget"); }}>Forget<kbd>⌘⌫</kbd></button></span>}</>}</div>
        <div className="m">{scope && <><span dangerouslySetInnerHTML={{ __html: scopeTag(scope) }} /> · </>}{meta}</div>{!(on && mode === "edit") && memory.quote && <q dangerouslySetInnerHTML={{ __html: mark(memory.quote, query) }} />}
        {!(on && mode === "edit") && <Versions versions={history.byMemory.get(memory.id) ?? []} />}
      </div></Fragment>;
  })}{limit < memories.length && <div ref={sentinel} style={{ height: (memories.length - limit) * window.height }} />}</>;
}

/// Where a memory came from; one learned in a chat opens it at that moment.
export function MemorySource({ memory, openChat }: { memory: Memory; openChat(memory: Memory): void }) {
  const label = MEM_SOURCE[memory.source] ?? "";
  const origin = memoryOrigin(memory);

  switch (origin.kind) {
    case "chat":
      return <a href="#" className="dlink" title="Open the chat" onClick={event => { event.preventDefault(); event.stopPropagation(); openChat(memory); }}>{label}</a>;
    case "deleted":
      return <>{label} ({DELETED_CHAT})</>;
    case "none":
      return <>{label}</>;
  }
}

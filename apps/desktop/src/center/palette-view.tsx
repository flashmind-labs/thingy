import { Fragment, useLayoutEffect, useMemo, useRef, type RefObject } from "react";
import { hitKey, type Hit } from "./palette-rank.ts";
import { Icon, type IconName } from "../ui/icons.tsx";
import { formatAgo } from "../ui/format.ts";
import { useDialogRef } from "../ui/parts.ts";

function Marked({ text, pattern }: { text: string; pattern: RegExp | null }) {
  if (!pattern) return text;
  const parts: React.ReactNode[] = [];
  let end = 0;
  for (const match of text.matchAll(pattern)) {
    parts.push(text.slice(end, match.index), <mark key={match.index}>{match[0]}</mark>);
    end = match.index + match[0].length;
  }
  parts.push(text.slice(end));
  return <>{parts}</>;
}

export function PaletteView<T extends Hit>({ input, hits, selected, query, subscribed, searchIcon, group, icon, search, choose, hover, ask }: {
  input: RefObject<HTMLInputElement | null>; hits: T[]; selected: number; query: string; subscribed: boolean;
  searchIcon: string;
  group(hit: Hit, query: string): string; icon(hit: Hit): IconName;
  search(value: string): void; choose(hit: T): void; hover(index: number): void; ask(value: string): void;
}) {
  const active = useRef<HTMLButtonElement>(null), dialog = useDialogRef();
  const { pattern, multi } = useMemo(() => {
    const terms = query.trim().split(/\s+/u).filter(Boolean);
    return {
      pattern: terms.length ? new RegExp(terms.map(term => term.replace(/[.*+?^${}()|[\]\\]/g, "\\$&")).join("|"), "giu") : null,
      multi: terms.length > 1,
    };
  }, [query]);
  useLayoutEffect(() => { input.current?.focus(); }, []);
  useLayoutEffect(() => { active.current?.scrollIntoView({ block: "nearest" }); }, [selected, query]);
  return <div ref={dialog} className="cc-pal" role="dialog" aria-label="Search"><div className="q"><span style={{ display: "contents" }} dangerouslySetInnerHTML={{ __html: searchIcon }} /><input ref={input} type="text" placeholder={subscribed ? "Search for anything, or something to do…" : "Search settings…"} autoComplete="off" spellCheck={false} aria-label="Search" role="combobox" aria-controls="pal-list" aria-expanded="true" aria-activedescendant={hits[selected] ? `pal-opt-${selected}` : undefined} onChange={e => search(e.currentTarget.value)} /></div>
    <div className="res" role="listbox" id="pal-list">{hits.map((hit, i) => {
      const title = group(hit, query), previous = i ? group(hits[i - 1], query) : null;
      const detail = hit.detail && hit.kind !== "memory" && hit.kind !== "action" ? hit.detail : null;
      const side = hit.updated_at !== null ? formatAgo(hit.updated_at, "chat") : hit.kind === "memory" ? hit.detail : null;
      return <Fragment key={hitKey(hit)}>{title !== previous && <h5>{title}</h5>}<button ref={i === selected ? active : null} type="button" className="it" tabIndex={-1} role="option" aria-selected={i === selected} id={`pal-opt-${i}`} onMouseMove={e => { if (i !== selected && (e.movementX || e.movementY)) hover(i); }} onClick={() => choose(hit)}>
        <Icon name={icon(hit)} size={14} />
        <span className="t"><span><Marked text={hit.title} pattern={pattern} /></span>{detail && <small style={multi ? { whiteSpace: "normal" } : undefined}><Marked text={detail} pattern={pattern} /></small>}{hit.snippet && <small style={multi ? { whiteSpace: "normal" } : undefined}><Marked text={hit.snippet} pattern={pattern} /></small>}</span>{side && <span className="w">{side}</span>}
      </button></Fragment>;
    })}{!hits.length && <div className="none">Nothing matches “{query}”.{query && subscribed && <><br /><button type="button" className="dbtn" onClick={() => ask(query)}>Ask Thingy “{query}”<kbd>⌘↵</kbd></button></>}</div>}</div>
    <div className="foot">{[["↑↓", "move"], ["↵", "open"], ...(subscribed ? [["⌘↵", "ask Thingy"]] : []), ["esc", "close"]].map(([key, label]) => <span key={key}><kbd>{key}</kbd>{label}</span>)}</div>
  </div>;
}

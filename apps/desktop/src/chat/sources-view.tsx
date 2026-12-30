// Web sources and memories shown under a reply.
import { memo, useState } from "react";
import { plural } from "../ui/format.ts";
import { windowHooks } from "../bar/core.ts";
import { askMemory, renderMemories, type Memory } from "../lists/memories.ts";

/// A page a reply used; `site` is its host.
export interface Source { url: string; title: string; site: string }

export const Sources = memo(function Sources({ items, open }: { items: readonly Source[]; open: (url: string) => void }) {
  const [all, setAll] = useState(false);
  const shown = all ? items : items.slice(0, 3), more = items.length - shown.length;
  return <>{shown.map((source, i) => <button key={`${source.url}:${i}`} className="dsrc" data-i={i} title={source.title || source.url} onClick={() => open(source.url)}><i>{source.site[0].toUpperCase()}</i><span>{source.site}</span></button>)}{more > 0 && <button className="dsrc more" aria-label={`Show ${more} more sources`} onClick={() => setAll(true)}>+{more}</button>}</>;
});

export type MemoryReference = Pick<Memory, "id" | "content">;

type Tag = MemoryReference | Pick<Memory, "content">;

export const MemoryTags = memo(function MemoryTags({ items, limit = 3 }: { items: readonly Tag[]; limit?: number }) {
  const [all, setAll] = useState(false);
  const shown = all ? items : items.slice(0, limit), more = items.length - shown.length;

  function open(item: Tag) {
    askMemory("id" in item ? item.id : item);

    if (windowHooks) windowHooks.settingsAway("memories");
    else renderMemories();
  }

  return <>
    {shown.map(item => <button type="button" className="dsrc" key={"id" in item ? item.id : item.content} title={item.content} onClick={() => open(item)}><span>{item.content}</span></button>)}
    {more > 0 && <button type="button" className="dsrc more" aria-label={`Show ${plural(more, "more memory", "more memories")}`} onClick={() => setAll(true)}>+{more}</button>}
  </>;
});

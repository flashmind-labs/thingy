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

export const ReplyMemories = memo(function ReplyMemories({ items }: { items: readonly MemoryReference[] }) {
  const [all, setAll] = useState(false);
  const shown = all ? items : items.slice(0, 3), more = items.length - shown.length;

  function open(id: string) {
    askMemory(id);

    if (windowHooks) windowHooks.settingsAway("memories");
    else renderMemories();
  }

  return <>
    {shown.map(({ id, content }) => <button type="button" className="dsrc" key={id} title={content} onClick={() => open(id)}><span>{content}</span></button>)}
    {more > 0 && <button type="button" className="dsrc more" aria-label={`Show ${plural(more, "more memory", "more memories")}`} onClick={() => setAll(true)}>+{more}</button>}
  </>;
});

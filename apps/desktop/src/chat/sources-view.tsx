// The web pages a reply used, as chips, on the desktop and the phone.
import { memo, useState } from "react";

/// A page a reply used; `site` is its host.
export interface Source { url: string; title: string; site: string }

export const Sources = memo(function Sources({ items, open }: { items: readonly Source[]; open: (url: string) => void }) {
  const [all, setAll] = useState(false);
  const shown = all ? items : items.slice(0, 3), more = items.length - shown.length;
  return <>{shown.map((source, i) => <button key={`${source.url}:${i}`} className="dsrc" data-i={i} title={source.title || source.url} onClick={() => open(source.url)}><i>{source.site[0].toUpperCase()}</i><span>{source.site}</span></button>)}{more > 0 && <button className="dsrc more" aria-label={`Show ${more} more sources`} onClick={() => setAll(true)}>+{more}</button>}</>;
});

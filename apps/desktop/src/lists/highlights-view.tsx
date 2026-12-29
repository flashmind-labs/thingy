import { useEffect, useState } from "react";
import { HintView, type HintViewModel } from "../bar/hints-view.tsx";
import type { ChatHighlight } from "../chat/highlights.ts";
import { drawnHtml } from "../share/other-text.ts";
import { formatAgo } from "../ui/format.ts";
import { Icon } from "../ui/icons.tsx";
import { invoke } from "../ui/tauri.ts";

interface Props {
  list: readonly ChatHighlight[];
  loaded: boolean;
  error: string;
  hints: HintViewModel;
  open(highlight: ChatHighlight): void;
  remove(highlight: ChatHighlight): void;
}

export function HighlightsList({ list, loaded, error, hints, open, remove }: Props) {
  return <>
    <div className="dhead"><span className="tt"><b>Highlights</b><small>What you marked in your chats</small></span></div>
    {error && <div className="derr dpadx">{error}</div>}
    {loaded && !error && !list.length
      ? <div className="dempty"><span className="dicon"><Icon name="highlight" size={18} /></span><b className="dbig">No highlights yet.</b><span className="dmuted dblock">Select text in a chat and press H.</span></div>
      : <div className="dlist top dmarks" role="list" aria-label="Highlights">{list.map(highlight => <Row key={highlight.id} highlight={highlight} open={open} remove={remove} />)}</div>}
    <HintView value={hints} />
  </>;
}

/// One mark, with its formatting. All of it opens its chat, so the links in it do too. A mark does
/// not say whose words it holds, so each is drawn as if beside a shared chat, where nothing loads.
function Row({ highlight, open, remove }: { highlight: ChatHighlight; open: Props["open"]; remove: Props["remove"] }) {
  const { text, markdown, title, created_at } = highlight;
  const [html, setHtml] = useState<string | null>(null);

  useEffect(() => {
    let shown = true;
    invoke<string | null>("prompt_markup", { text: markdown }).then(html => { if (shown) setHtml(html && drawnHtml(html, "beside_shared")); }, () => {});
    return () => { shown = false; };
  }, [markdown]);

  return <div className="dmark" role="listitem">
    <div className="dcoderen agent md dmark-text" inert>{html ? <div className="dreplytext" dangerouslySetInnerHTML={{ __html: html }} /> : <div className="dreplytext">{text}</div>}</div>
    <button type="button" className="dmark-open" aria-label={`Open in ${title || "its chat"}: ${text.slice(0, 80)}`} onClick={() => open(highlight)} />
    <small>{[title, formatAgo(created_at, "day")].filter(Boolean).join(" · ")}</small>
    <button type="button" className="dbtn quiet dmark-remove" aria-label="Remove highlight" title="Remove highlight" onClick={() => remove(highlight)}><Icon name="remove" /></button>
  </div>;
}

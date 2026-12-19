import { useEffect, useState, type ComponentType } from "react";
import { invoke } from "../ui/tauri.ts";
import type { SentFile } from "./media.ts";
import { openReader } from "./reader.ts";
import { parseShownCard, shownRows, type ShownCard } from "./shown-state.ts";

type Loaded = { kind: "loading" } | { kind: "shown"; card: ShownCard } | { kind: "failed" };

/// What a `show` call put in the chat: each email opens in the reader and
/// each file opens as a sent file does, drawn by `File`.
export function ShownView({ callId, File }: { callId: string; File: ComponentType<{ file: SentFile }> }) {
  const [loaded, setLoaded] = useState<Loaded>({ kind: "loading" });
  useEffect(() => {
    let active = true;
    void invoke<unknown>("shown_card", { callId }).then(value => {
      const card = parseShownCard(value);
      if (active) setLoaded(card ? { kind: "shown", card } : { kind: "failed" });
    }, () => { if (active) setLoaded({ kind: "failed" }); });
    return () => { active = false; };
  }, [callId]);

  if (loaded.kind === "loading") return <div className="dmuted"><span className="dspin" />Loading</div>;
  if (loaded.kind === "failed") return null;
  const rows = shownRows(loaded.card);
  const emails = rows.flatMap(row => row.kind === "email" ? [row] : []);
  const files = rows.flatMap(row => row.kind === "file" ? [row] : []);
  return <>
    {emails.length > 0 && <div className="dchart dshown"><ol>{emails.map(row => <li key={row.key}>
      <button type="button" className="dopen" aria-label={`Open ${row.subject}`} onClick={event => { event.stopPropagation(); openReader(row.email, row.subject); }}>
        <span className="mn">{row.subject}</span>
        <span className="sc">{[row.from, row.when].filter(Boolean).join(" · ")}</span>
        {row.snippet && <span className="dt">{row.snippet}</span>}
      </button>
    </li>)}</ol></div>}
    {files.map(row => <File key={row.key} file={row.file} />)}
  </>;
}

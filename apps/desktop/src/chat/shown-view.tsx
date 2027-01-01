import { useContext, useEffect, useState, type ComponentType } from "react";
import { HoldPictures } from "../share/held-picture-view.tsx";
import { invoke } from "../ui/tauri.ts";
import { picMime, type SentFile, type SentImage } from "./media.ts";
import { openReader } from "./reader.ts";
import { firstShown, parseShownCard, shownRows, type ShownCard } from "./shown-state.ts";

type Loaded = { kind: "loading" } | { kind: "shown"; card: ShownCard } | { kind: "failed" };

/// What a `show` call put in the chat: each email opens in the reader and
/// each file opens as a sent file does, drawn by `File`. Pictures already
/// drawn in the same turn's photo or album are skipped instead of repeated as
/// document cards, and standalone picture sets draw through `Pictures` when
/// given. A long card draws its first rows and a "Show all" button.
export function ShownView({
  callId,
  File,
  Pictures,
  skipFileIds,
}: {
  callId: string;
  File: ComponentType<{ file: SentFile }>;
  Pictures?: ComponentType<{ images: readonly SentImage[] }>;
  skipFileIds?: ReadonlySet<string>;
}) {
  const held = useContext(HoldPictures);
  const [loaded, setLoaded] = useState<Loaded>({ kind: "loading" });
  const [all, setAll] = useState(false);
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
  const keptFiles = rows.flatMap(row => (
    row.kind === "file" && !skipFileIds?.has(row.file.id) ? [row] : []
  ));
  const shownImages: SentImage[] = [];
  const docFiles = Pictures && !held
    ? keptFiles.filter(row => {
        const mime = picMime(row.file);
        if (!mime) return true;
        shownImages.push({ caption: "", file: { ...row.file, mime } });
        return false;
      })
    : keptFiles;

  if (emails.length === 0 && shownImages.length === 0 && docFiles.length === 0) return null;
  const [firstEmails, firstFiles] = [firstShown(emails, all), firstShown(docFiles, all)];
  const showAll = (count: number, noun: string) => <button type="button" className="dshowall" data-hold-before="" onClick={event => { event.stopPropagation(); setAll(true); }}>Show all {count} {noun}</button>;
  return <>
    {emails.length > 0 && <div className="dchart dshown"><ol>{firstEmails.shown.map(row => <li key={row.key}>
      <button type="button" className="dopen" aria-label={`Open ${row.subject}`} onClick={event => { event.stopPropagation(); openReader(row.email, row.subject); }}>
        <span className="mn">{row.subject}</span>
        <span className="sc">{[row.from, row.when].filter(Boolean).join(" · ")}</span>
        {row.snippet && <span className="dt">{row.snippet}</span>}
      </button>
    </li>)}</ol>{firstEmails.hidden > 0 && showAll(emails.length, "emails")}</div>}
    {Pictures && shownImages.length > 0 && <div className="drpics"><Pictures images={shownImages} /></div>}
    {firstFiles.shown.map(row => <File key={row.key} file={row.file} />)}
    {firstFiles.hidden > 0 && showAll(docFiles.length, "files")}
  </>;
}

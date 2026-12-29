// A spreadsheet in the side panel, to read. Only the cells in view are drawn.
import { CANNOT_SHOW } from "./panel-state.ts";
import { useEffect, useLayoutEffect, useMemo, useRef, useState, type KeyboardEvent } from "react";
import { MOBILE } from "../ui/platform.ts";
import { writeClipboard } from "../ui/parts.ts";
import { BLOCK_ROWS, COLUMN_MAX, columnName, columnsSeen, columnStarts, rowsSeen, type SheetInfo, type SheetReply, type SheetRequest, type SheetRow } from "./sheet-state.ts";

const ROW = MOBILE ? 34 : 26;
/// The column of row numbers.
const GUTTER = 52;
/// A phone shows more than one column at a time.
const WIDEST = MOBILE ? 200 : COLUMN_MAX;

type Opened = { kind: "opening" } | { kind: "open"; sheets: SheetInfo[] } | { kind: "failed"; message: string };
type Blocks = ReadonlyMap<string, SheetRow[]>;

export default function SheetPages({ bytes, extension, held }: { bytes: Uint8Array<ArrayBuffer>; extension: string; held: boolean }) {
  const [opened, setOpened] = useState<Opened>({ kind: "opening" });
  const [blocks, setBlocks] = useState<Blocks>(new Map());
  const [shown, setShown] = useState(0);
  const worker = useRef<Worker | null>(null), asked = useRef(new Set<string>());

  useEffect(() => {
    const reader = worker.current = new Worker(new URL("sheet-worker.js", document.baseURI), { type: "module" });
    asked.current = new Set();
    reader.onmessage = (event: MessageEvent<SheetReply>) => {
      const reply = event.data;
      if (reply.kind === "opened") setOpened({ kind: "open", sheets: reply.sheets });
      else if (reply.kind === "failed") setOpened(reply);
      else setBlocks(had => new Map(had).set(`${reply.sheet}:${reply.block}`, reply.rows));
    };
    reader.onerror = () => setOpened({ kind: "failed", message: "Could not read this file. Try opening it in another app." });
    reader.postMessage({ kind: "open", bytes, extension } satisfies SheetRequest);
    return () => reader.terminate();
  }, [bytes, extension]);

  if (opened.kind !== "open") return <div className="dmuted dcenter dfill cc-beside-note" role={opened.kind === "failed" ? "alert" : "status"}>{opened.kind === "failed" ? held ? CANNOT_SHOW : opened.message : "Opening the file..."}</div>;
  const sheet = opened.sheets[shown];
  const ask = (block: number) => {
    const key = `${shown}:${block}`;
    if (asked.current.has(key)) return;
    asked.current.add(key);
    worker.current?.postMessage({ kind: "rows", sheet: shown, block } satisfies SheetRequest);
  };

  return <div className="cc-sheet">
    {sheet && sheet.rows > 0 ? <Grid key={shown} sheet={sheet} block={at => blocks.get(`${shown}:${at}`) ?? null} ask={ask} /> : <div className="dmuted dcenter dfill cc-beside-note">This sheet is empty.</div>}
    {opened.sheets.length > 1 && <div className="cc-sheet-tabs" role="tablist" aria-label="Sheets">
      {opened.sheets.map((each, at) => <button key={at} type="button" role="tab" aria-selected={at === shown} onClick={() => setShown(at)}>{each.name}</button>)}
    </div>}
  </div>;
}

interface GridProps { sheet: SheetInfo; block(at: number): SheetRow[] | null; ask(block: number): void }

function Grid({ sheet, block, ask }: GridProps) {
  const scroller = useRef<HTMLDivElement>(null);
  const [view, setView] = useState({ left: 0, top: 0, width: 0, height: 0 });
  const [picked, setPicked] = useState<{ row: number; column: number } | null>(null);
  const widths = useMemo(() => sheet.widths.map(width => Math.min(WIDEST, width)), [sheet]);
  const starts = useMemo(() => columnStarts(widths), [widths]);
  const [firstRow, lastRow] = rowsSeen(view.top, view.top + view.height, ROW, sheet.rows);
  const [firstColumn, lastColumn] = columnsSeen(view.left, view.left + view.width, starts);
  const cell = (row: number, column: number) => block(Math.floor(row / BLOCK_ROWS))?.[row % BLOCK_ROWS]?.[column] ?? null;

  useLayoutEffect(() => {
    const el = scroller.current;
    if (!el) return;
    const look = () => setView({ left: el.scrollLeft, top: el.scrollTop, width: el.clientWidth, height: el.clientHeight });
    look();
    const resized = new ResizeObserver(look);
    resized.observe(el);
    el.addEventListener("scroll", look, { passive: true });
    return () => { resized.disconnect(); el.removeEventListener("scroll", look); };
  }, []);
  useEffect(() => {
    for (let at = Math.floor(firstRow / BLOCK_ROWS); at <= Math.floor(lastRow / BLOCK_ROWS); at++) ask(at);
  });

  const move = (row: number, column: number) => {
    const next = { row: Math.max(0, Math.min(sheet.rows - 1, row)), column: Math.max(0, Math.min(sheet.widths.length - 1, column)) }, el = scroller.current;
    setPicked(next);
    if (!el) return;
    const top = next.row * ROW, left = starts[next.column], right = starts[next.column + 1];
    if (top < el.scrollTop) el.scrollTop = top;
    else if (top + 2 * ROW > el.scrollTop + el.clientHeight) el.scrollTop = top + 2 * ROW - el.clientHeight;
    if (left < el.scrollLeft) el.scrollLeft = left;
    else if (right + GUTTER > el.scrollLeft + el.clientWidth) el.scrollLeft = right + GUTTER - el.clientWidth;
  };
  const onKeyDown = (event: KeyboardEvent) => {
    const at = picked ?? { row: 0, column: 0 };
    const text = picked && cell(picked.row, picked.column)?.text;
    if ((event.metaKey || event.ctrlKey) && event.key === "c" && text && getSelection()?.isCollapsed !== false) { event.preventDefault(); void writeClipboard(text); return; }
    if (event.metaKey || event.ctrlKey || event.altKey) return;
    const page = Math.max(1, Math.floor(view.height / ROW) - 2);
    const to: Record<string, [number, number]> = { ArrowUp: [-1, 0], ArrowDown: [1, 0], ArrowLeft: [0, -1], ArrowRight: [0, 1], PageUp: [-page, 0], PageDown: [page, 0] };
    const step = Object.hasOwn(to, event.key) ? to[event.key] : null;
    if (!step) return;
    event.preventDefault();
    move(at.row + step[0], at.column + step[1]);
  };

  const rows = Array.from({ length: Math.max(0, lastRow - firstRow + 1) }, (_, at) => firstRow + at);
  const columns = Array.from({ length: Math.max(0, lastColumn - firstColumn + 1) }, (_, at) => firstColumn + at);

  return <>
    <div className="cc-sheet-value" aria-live="polite"><b>{picked ? `${columnName(picked.column)}${picked.row + 1}` : ""}</b><span>{picked ? cell(picked.row, picked.column)?.text ?? "" : MOBILE ? "Tap a cell to read all of it" : "Click a cell to read all of it"}</span></div>
    <div ref={scroller} className="cc-sheet-grid" role="grid" aria-label={sheet.name} aria-rowcount={sheet.rows} aria-colcount={sheet.widths.length} aria-readonly="true" tabIndex={0} onKeyDown={onKeyDown}>
      <div className="in" style={{ width: GUTTER + starts[starts.length - 1], height: (sheet.rows + 1) * ROW }}>
        <div className="hd" style={{ height: ROW }} aria-hidden="true">
          <span className="no" style={{ width: GUTTER, height: ROW }} />
          {columns.map(column => <span key={column} className={column === picked?.column ? "on" : undefined} style={{ left: GUTTER + starts[column], width: widths[column], height: ROW }}>{columnName(column)}</span>)}
        </div>
        {rows.map(row => <div key={row} className="rw" role="row" aria-rowindex={row + 1} style={{ top: (row + 1) * ROW, height: ROW }}>
          <span className={`no${row === picked?.row ? " on" : ""}`} role="rowheader" style={{ width: GUTTER, height: ROW }}>{row + 1}</span>
          {columns.map(column => {
            const value = cell(row, column), on = row === picked?.row && column === picked.column;
            return <span key={column} role="gridcell" aria-colindex={column + 1} aria-selected={on} className={value?.number ? "num" : undefined} style={{ left: GUTTER + starts[column], width: widths[column], height: ROW }} onClick={() => setPicked({ row, column })}>{value?.text}</span>;
          })}
        </div>)}
      </div>
    </div>
  </>;
}

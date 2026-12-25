// Reads Excel, OpenDocument and CSV files with SheetJS, for the sheet worker.
import { read, utils, type CellObject, type WorkBook, type WorkSheet } from "xlsx";
import { BLOCK_ROWS, COLUMN_MAX, COLUMN_MIN, type SheetCell, type SheetInfo, type SheetRow } from "./sheet-state.ts";

/// A file's visible sheets and how to read their rows.
export interface OpenedWorkbook { sheets: SheetInfo[]; rows(sheet: number, block: number): SheetRow[] }

const SEPARATED = new Set(["csv", "tsv"]);
/// What makes SheetJS take text for another format than separated values. A line put before it helps.
const LOOKS_OTHER = /^(<|\{|TABLE|ID|PK)/;
const NUMBER = /^[-+]?[\d.,\s]*\d[\d.,\s]*%?$/;

export function openWorkbook(bytes: Uint8Array<ArrayBuffer>, extension: string): OpenedWorkbook {
  const separated = SEPARATED.has(extension), text = separated ? decode(bytes) : "", led = LOOKS_OTHER.test(text);
  const book = separated ? readSeparated(led ? `-\n${text}` : text, extension) : read(bytes, { type: "array", dense: true, cellFormula: false, cellHTML: false, cellStyles: true, dateNF: "yyyy-mm-dd" });
  const shown = book.SheetNames.filter((_, at) => !book.Workbook?.Sheets?.[at]?.Hidden).map(name => ({ name, grid: gridOf(book.Sheets[name], led ? 1 : 0) }));

  return {
    sheets: shown.map(({ name, grid }) => ({ name, rows: grid.rows.length, widths: grid.widths })),
    rows: (sheet, block) => (shown[sheet]?.grid.rows.slice(block * BLOCK_ROWS, (block + 1) * BLOCK_ROWS) ?? []).map(row => Array.from({ length: row?.length ?? 0 }, (_, at) => cellOf(row?.[at], separated))),
  };
}

function decode(bytes: Uint8Array<ArrayBuffer>): string {
  try { return new TextDecoder("utf-8", { fatal: true }).decode(bytes); }
  catch { return new TextDecoder("windows-1252").decode(bytes); }
}

/// Values stay as they are written, so 007 is not 7 and 1/2 is not a date.
function readSeparated(text: string, extension: string): WorkBook {
  return read(text, { type: "string", raw: true, dense: true, ...(extension === "tsv" ? { FS: "\t" } : {}) });
}

type Cells = (CellObject | undefined)[] | undefined;

/// The rows and columns that hold something, after the first `skip` rows: a file may claim a
/// million formatted, empty ones.
function gridOf(sheet: WorkSheet, skip: number): { rows: Cells[]; widths: number[] } {
  const all: Cells[] = sheet["!data"] ?? [];
  let end = 0, columns = 0;
  for (let at = 0; at < all.length; at++) {
    const row = all[at];
    if (!row) continue;
    let last = row.length;
    while (last > 0 && !textOf(row[last - 1])) last--;
    if (last === 0) continue;
    end = at + 1;
    columns = Math.max(columns, last);
  }

  // A sheet's empty rows are holes, which `map` would skip.
  const rows = Array.from(all.slice(skip, end));
  const widths = Array.from({ length: columns }, (_, column) => {
    const set = sheet["!cols"]?.[column];
    const longest = Math.max(0, ...rows.slice(0, 200).map(row => textOf(row?.[column]).length));
    return Math.round(Math.min(COLUMN_MAX, Math.max(COLUMN_MIN, set?.wpx ?? longest * 7.5 + 20)));
  });
  return { rows, widths };
}

/// A cell's text as its app shows it.
function textOf(cell: CellObject | undefined): string {
  return !cell || cell.t === "z" ? "" : cell.w ?? utils.format_cell(cell);
}

function cellOf(cell: CellObject | undefined, separated: boolean): SheetCell | null {
  const text = textOf(cell);
  return text ? { text, number: separated ? NUMBER.test(text) : cell?.t === "n" } : null;
}

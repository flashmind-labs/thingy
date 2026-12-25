// What the sheet worker and the grid that shows its rows say to each other,
// and which part of a large sheet the grid draws.

export interface SheetCell { text: string; number: boolean }
/// A row's cells; an empty one is null.
export type SheetRow = (SheetCell | null)[];
export interface SheetInfo { name: string; rows: number; widths: number[] }

export type SheetRequest = { kind: "open"; bytes: Uint8Array<ArrayBuffer>; extension: string } | { kind: "rows"; sheet: number; block: number };
export type SheetReply = { kind: "opened"; sheets: SheetInfo[] } | { kind: "rows"; sheet: number; block: number; rows: SheetRow[] } | { kind: "failed"; message: string };

/// Rows the grid asks for at a time.
export const BLOCK_ROWS = 200;
export const COLUMN_MIN = 56;
export const COLUMN_MAX = 320;

/// A column's letters: A, Z, AA.
export function columnName(column: number): string {
  let left = column + 1, name = "";
  while (left > 0) {
    name = String.fromCharCode(65 + (left - 1) % 26) + name;
    left = Math.floor((left - 1) / 26);
  }
  return name;
}

/// Where each column starts, and after the last, where they end.
export function columnStarts(widths: readonly number[]): number[] {
  const starts = [0];
  for (const width of widths) starts.push(starts[starts.length - 1] + width);
  return starts;
}

/// The first and the last of `count` equal rows, or of the columns that start at `starts`, seen from `from` to `to`.
export function rowsSeen(from: number, to: number, height: number, count: number): [number, number] {
  return [Math.max(0, Math.floor(from / height) - 4), Math.min(count - 1, Math.ceil(to / height) + 4)];
}
export function columnsSeen(from: number, to: number, starts: readonly number[]): [number, number] {
  const last = starts.length - 2;
  let first = 0;
  while (first < last && starts[first + 1] <= from) first++;
  let end = first;
  while (end < last && starts[end + 1] < to) end++;
  return [Math.max(0, first - 1), Math.min(last, end + 1)];
}

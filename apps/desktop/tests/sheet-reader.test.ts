import test from "node:test";
import assert from "node:assert/strict";
import { utils, write, type WorkBook } from "xlsx";
import { openWorkbook } from "../src/chat/sheet-reader.ts";
import { BLOCK_ROWS, columnName, columnsSeen, columnStarts, rowsSeen } from "../src/chat/sheet-state.ts";

const text = (value: string) => new TextEncoder().encode(value);
const texts = (bytes: Uint8Array<ArrayBuffer>, extension: string) => openWorkbook(bytes, extension).rows(0, 0).map(row => row.map(cell => cell?.text ?? ""));
const saved = (book: WorkBook, bookType: "xlsx" | "xls" | "ods") => new Uint8Array(write(book, { type: "array", bookType }) as ArrayBuffer);

test("separated values stay as they are written", () => {
  assert.deepEqual(texts(text('id,when,note\n007,1/2/2024,"a, b"\n'), "csv"), [["id", "when", "note"], ["007", "1/2/2024", "a, b"]]);
  assert.deepEqual(texts(text("a;b\n1,5;2\n"), "csv"), [["a", "b"], ["1,5", "2"]]);
  assert.deepEqual(texts(text("a\tb, c\n1\t2\n"), "tsv"), [["a", "b, c"], ["1", "2"]]);
  assert.deepEqual(texts(new Uint8Array([0x63, 0x61, 0x66, 0xe9, 0x2c, 0x31]), "csv"), [["caf\u00e9", "1"]]);
});

test("a CSV that starts like another format is still a CSV", () => {
  for (const first of ["ID", "<b>", "TABLE", "{x}", "PK"]) assert.deepEqual(texts(text(`${first},b\n1,2\n`), "csv"), [[first, "b"], ["1", "2"]], first);
});

test("a workbook shows its visible sheets as its app would", () => {
  const book = utils.book_new();
  const costs = utils.aoa_to_sheet([["Item", "Share"], ["Rent", 0.256], [], ["Paid", 45292]]);
  costs.B2.z = "0.0%";
  costs.B4.z = "yyyy-mm-dd";
  costs["!cols"] = [{ wpx: 140 }];
  utils.book_append_sheet(book, costs, "Costs");
  utils.book_append_sheet(book, utils.aoa_to_sheet([["secret"]]), "Hidden");
  utils.book_append_sheet(book, utils.aoa_to_sheet([]), "Empty");
  book.Workbook = { Sheets: [{}, { Hidden: 1 }, {}] };

  for (const type of ["xlsx", "xls"] as const) {
    const opened = openWorkbook(saved(book, type), type);
    assert.deepEqual(opened.sheets.map(sheet => [sheet.name, sheet.rows]), [["Costs", 4], ["Empty", 0]], type);
    const rows = opened.rows(0, 0);
    assert.deepEqual(rows[1], [{ text: "Rent", number: false }, { text: "25.6%", number: true }], type);
    assert.equal(rows[2].filter(Boolean).length, 0);
    assert.equal(rows[3][1]?.text, "2024-01-01", type);
  }
  assert.ok(Math.abs(openWorkbook(saved(book, "xlsx"), "xlsx").sheets[0].widths[0] - 140) < 8);
});

test("rows come in blocks, and empty rows at the end do not count", () => {
  const lines = Array.from({ length: BLOCK_ROWS + 5 }, (_, at) => `${at},x`).join("\n");
  const opened = openWorkbook(text(`${lines}\n,\n,\n`), "csv");
  assert.equal(opened.sheets[0].rows, BLOCK_ROWS + 5);
  assert.equal(opened.rows(0, 1)[0][0]?.text, String(BLOCK_ROWS));
  assert.equal(opened.rows(0, 1).length, 5);
});

test("only what is in view is drawn", () => {
  assert.deepEqual(["A", "Z", "AA", "XFD"], [0, 25, 26, 16383].map(columnName));
  const starts = columnStarts([100, 50, 200, 80]);
  assert.deepEqual(starts, [0, 100, 150, 350, 430]);
  assert.deepEqual(columnsSeen(160, 300, starts), [1, 3]);
  assert.deepEqual(columnsSeen(0, 90, starts), [0, 1]);
  assert.deepEqual(rowsSeen(2600, 2860, 26, 1000), [96, 114]);
  assert.deepEqual(rowsSeen(0, 260, 26, 3), [0, 2]);
});

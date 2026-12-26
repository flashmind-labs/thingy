import assert from "node:assert/strict";
import { test } from "node:test";
import {
  annotateSourceFor, canAnnotate, fitSize, formatAnnotationMessage, formatCellRange,
  intersectRect, isSelectionLargeEnough, locationLabel, normalizeRect, popoverPosition,
} from "../src/chat/annotate-state.ts";

test("canAnnotate and annotateSourceFor allow pdf, sheet, markdown, and text only", () => {
  assert.equal(canAnnotate("pdf"), true);
  assert.equal(canAnnotate("sheet"), true);
  assert.equal(canAnnotate("markdown"), true);
  assert.equal(canAnnotate("text"), true);
  assert.equal(canAnnotate("page"), false);
  assert.equal(canAnnotate("model"), false);

  assert.deepEqual(annotateSourceFor("pdf", "doc.pdf"), { kind: "pdf", name: "doc.pdf" });
  assert.deepEqual(annotateSourceFor("sheet", "q4.xlsx"), { kind: "sheet", name: "q4.xlsx" });
  assert.deepEqual(annotateSourceFor("markdown", "notes.md"), { kind: "text", name: "notes.md" });
  assert.equal(annotateSourceFor("page", "index.html"), null);
  assert.equal(annotateSourceFor("model", "part.glb"), null);
});

test("normalizeRect handles reverse drags and clamps to bounds", () => {
  const bounds = { left: 0, top: 0, width: 400, height: 300 };
  assert.deepEqual(normalizeRect({ x: 120, y: 100 }, { x: 40, y: 20 }, bounds), { left: 40, top: 20, width: 80, height: 80 });
  assert.deepEqual(normalizeRect({ x: -20, y: 50 }, { x: 500, y: 400 }, bounds), { left: 0, top: 50, width: 400, height: 250 });
  assert.equal(isSelectionLargeEnough({ left: 0, top: 0, width: 12, height: 12 }), true);
  assert.equal(isSelectionLargeEnough({ left: 0, top: 0, width: 11, height: 40 }), false);
});

test("intersectRect returns overlap or null", () => {
  assert.deepEqual(
    intersectRect({ left: 10, top: 10, width: 100, height: 100 }, { left: 60, top: 50, width: 100, height: 100 }),
    { left: 60, top: 50, width: 50, height: 60 },
  );
  assert.equal(
    intersectRect({ left: 0, top: 0, width: 50, height: 50 }, { left: 60, top: 0, width: 50, height: 50 }),
    null,
  );
});

test("fitSize scales down preserving aspect ratio without upscaling", () => {
  assert.deepEqual(fitSize(2048, 1024, 1024), { width: 1024, height: 512 });
  assert.deepEqual(fitSize(400, 300, 1024), { width: 400, height: 300 });
});

test("formatCellRange formats single cells and ranges with sheet names", () => {
  assert.equal(formatCellRange("Budget", 2, 5, 2, 4), "Budget!B2:D5");
  assert.equal(formatCellRange("Sheet1", 1, 1, 1, 1), "Sheet1!A1");
  assert.equal(formatCellRange("", 3, 4, 27, 28), "AA3:AB4");
});

test("locationLabel and formatAnnotationMessage format each source kind", () => {
  assert.equal(locationLabel({ kind: "pdf", name: "invoice.pdf", pages: [1] }), "invoice.pdf (Page 1)");
  assert.equal(locationLabel({ kind: "pdf", name: "invoice.pdf", pages: [2, 3] }), "invoice.pdf (Pages 2-3)");
  assert.equal(locationLabel({ kind: "sheet", name: "q4.xlsx", sheet: "Summary", range: "Summary!B2:C4" }), "q4.xlsx (Summary!B2:C4)");
  assert.equal(locationLabel({ kind: "picture", name: "photo.png" }), "photo.png");

  assert.equal(
    formatAnnotationMessage({ kind: "pdf", name: "invoice.pdf", pages: [1] }, "  Check this total  "),
    "[invoice.pdf (Page 1)]\nCheck this total",
  );
  assert.equal(
    formatAnnotationMessage({ kind: "text", name: "notes.md", excerpt: "Line one\nLine two" }, "Fix typo"),
    "[notes.md]\n\n> Line one\n> Line two\n\nFix typo",
  );
});

test("popoverPosition stays below selection when room allows, else flips above and clamps", () => {
  const bounds = { left: 0, top: 0, width: 400, height: 400 };
  const pop = { width: 300, height: 150 };

  assert.deepEqual(popoverPosition({ left: 20, top: 20, width: 100, height: 80 }, bounds, pop), { x: 20, y: 108 });
  assert.deepEqual(popoverPosition({ left: 250, top: 280, width: 100, height: 80 }, bounds, pop), { x: 92, y: 122 });
});

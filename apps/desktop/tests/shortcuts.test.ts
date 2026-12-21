import test from "node:test";
import assert from "node:assert/strict";
import { filterShortcuts, SHORTCUTS, visibleShortcuts } from "../src/ui/shortcuts.ts";

const rows = (q: string) => filterShortcuts(SHORTCUTS, q).flatMap(s => s.rows.map(r => r.does));

test("the filter matches words and keys", () => {
  assert.deepEqual(rows("match"), ["Next or previous match, while searching", "Next match, in the search field", "Previous match, in the search field"]);
  assert.ok(filterShortcuts(SHORTCUTS, "⌘k").some(s => s.title === "Window" && s.rows.some(r => r.does === "Search")));
  assert.deepEqual(filterShortcuts(SHORTCUTS, ""), [...SHORTCUTS]);
  assert.deepEqual(filterShortcuts(SHORTCUTS, "zzzz"), []);
});

test("a section title keeps all its rows", () => {
  const found = filterShortcuts(SHORTCUTS, "find in chat");
  assert.equal(found[0].rows.length, SHORTCUTS.find(s => s.title === "Find in chat")!.rows.length);
});

test("rows for features that are off are left out", () => {
  const off = visibleShortcuts({ server: false, live: false });
  const all = off.flatMap(s => s.rows.map(r => r.does));
  assert.ok(!all.includes("Memories") && !all.includes("Talk while held"));
  assert.ok(!off.some(s => s.title === "Lists"));
  assert.ok(visibleShortcuts({ server: true, live: true }).some(s => s.title === "Lists"));
});

test("zoom is under General", () => {
  const general = SHORTCUTS.find(s => s.title === "General")!;
  assert.deepEqual(general.rows.map(r => [r.keys, r.does]), [["⌘= ⌘-", "Zoom in, out"], ["⌘0", "Actual size"]]);
  assert.deepEqual(rows("zoom"), ["Zoom in, out"]);
});

test("the quick bar's voice note shows only where live mode can run", () => {
  const note = (on: { server: boolean; live: boolean }) => visibleShortcuts(on).some(s => s.rows.some(r => r.keys === "hold ⌥ 3s"));
  assert.ok(note({ server: true, live: true }));
  assert.ok(!note({ server: true, live: false }));
});

test("the quick bar lists ⌘O to open Thingy", () => {
  const quick = visibleShortcuts({ server: false, live: false }).find(s => s.title === "Quick bar");
  assert.deepEqual(quick?.rows, [{ keys: "⌘O", does: "Open Thingy" }]);
});

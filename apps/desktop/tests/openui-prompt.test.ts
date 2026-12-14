// The assistant's instructions for OpenUI blocks come from the desktop's
// component library. These fail when the checked-in text is stale, or when it
// teaches something the runtime does not take.
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";
import { createParser } from "@openuidev/react-lang";
import { EXAMPLE, INTERFACE_BLOCKS_FILE, interfaceBlocks } from "../scripts/openui-prompt.ts";
import { thingyLibrary } from "../src/ui/openui-library.tsx";

const parser = createParser(thingyLibrary.toJSONSchema(), thingyLibrary.root);

test("the server's interface blocks prompt matches the component library", () => {
  assert.equal(readFileSync(INTERFACE_BLOCKS_FILE, "utf8"), interfaceBlocks(), "run `npm run openui-prompt` in apps/desktop");
});

test("the interface blocks prompt stays small", () => {
  assert.ok(Buffer.byteLength(interfaceBlocks()) < 5500, `${Buffer.byteLength(interfaceBlocks())} bytes`);
});

test("the prompt's example and the functions and actions it names parse without errors", () => {
  const taught = [
    "root = Stack([total, rows, reset])",
    '$min = 2',
    'items = [{name: "a", n: 1}, {name: "b", n: 3}]',
    'kept = @Sort(@Filter(items, "n", ">=", $min), "n", "desc")',
    'total = Stat("Total", @Round(@Sum(kept.n) + @Avg(kept.n) + @Min(kept.n) + @Max(kept.n), 1), @Count(kept) + " kept")',
    'rows = List(@Each(kept, "x", Row(x.name, "n " + x.n)))',
    'reset = Button("Reset", Action([@Set($min, 0), @Reset($min), @OpenUrl("https://example.com"), @ToAssistant("Done")]))',
  ].join("\n");

  for (const source of [EXAMPLE, taught]) {
    const result = parser.parse(source);
    assert.equal(result.root?.typeName, "Stack");
    assert.deepEqual(result.meta.errors, []);
    assert.deepEqual(result.meta.unresolved, []);
    assert.deepEqual(result.meta.orphaned, []);
  }
});

test("blocks written for the earlier renderer still parse", () => {
  const result = parser.parse([
    "root = Card([chart, form, go])",
    'chart = BarChart("Price", [Bar("Friday", 310, 262, "ok"), Bar("Monday", 280, "warn")])',
    'form = Form("booking", [Select("seat", "Seat", ["aisle", "window"]), Input("name", "Name", "Ada"), Toggle("bag", "Checked bag", "23 kg", true)], "Book it")',
    'go = Button("Go", @ToAssistant("Go ahead"), "primary")',
  ].join("\n"));

  assert.equal(result.root?.typeName, "Card");
  assert.deepEqual(result.meta.errors, []);
});

import test from "node:test";
import assert from "node:assert/strict";
import { MASKED, countLabel, parseArguments, startsFolded, toParam } from "../src/chat/approval-params-state.ts";

test("a card's arguments read as a tree in their order, secrets as masked", () => {
  const entries = parseArguments(JSON.stringify({ to: "sam@example.com", token: MASKED, opts: { n: 2, on: true, none: null } }));
  assert.deepEqual(entries, [
    { key: "to", value: { kind: "text", text: "sam@example.com" } },
    { key: "token", value: { kind: "masked" } },
    { key: "opts", value: { kind: "map", entries: [
      { key: "n", value: { kind: "literal", text: "2" } },
      { key: "on", value: { kind: "literal", text: "true" } },
      { key: "none", value: { kind: "literal", text: "null" } },
    ] } },
  ]);
});

test("several calls read as one row each; nothing to show reads as none", () => {
  assert.deepEqual(parseArguments(JSON.stringify([{ a: 1 }, { a: 2 }]))?.map(entry => entry.key), ["Call 1", "Call 2"]);
  for (const none of ["", "  ", "{}", "[]", null, 3]) assert.equal(parseArguments(none), null);
  // Text that is not JSON still shows, as it came.
  assert.deepEqual(parseArguments("not json"), [{ key: "Arguments", value: { kind: "text", text: "not json" } }]);
});

test("long lists start folded and say their length", () => {
  const long = toParam(Array.from({ length: 6 }, (_, i) => i));
  const short = toParam([1, 2]);
  assert.ok(long.kind === "list" && startsFolded(long) && countLabel(long) === "6 items");
  assert.ok(short.kind === "list" && !startsFolded(short));
  const one = toParam({ a: 1 });
  assert.ok(one.kind === "map" && !startsFolded(one) && countLabel(one) === "1 field");
});

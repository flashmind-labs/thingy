import test from "node:test";
import assert from "node:assert/strict";
import { IDLE, goalLine, partOf, readWork, step } from "../src/overlay/overlay-state.ts";
import { accessLine, readPermissions } from "../src/center/mac-access-state.ts";

test("a page is the ring only when it says so", () => {
  assert.equal(partOf("?part=ring"), "ring");
  assert.equal(partOf("?part=strip"), "strip");
  assert.equal(partOf(""), "strip");
});

test("begin shows the goal, points move the ring and end hides it", () => {
  const working = step(IDLE, { kind: "begin", goal: "Book a table" });
  assert.deepEqual(working, { kind: "working", goal: "Book a table", spot: null, pointed: 0 });
  const pointed = step(step(working, { kind: "point", x: 10, y: 20 }), { kind: "point", x: 30, y: 40 });
  assert.deepEqual(pointed, { kind: "working", goal: "Book a table", spot: { x: 30, y: 40 }, pointed: 2 });
  // A second task's goal replaces the first, and the ring stays where it was.
  assert.deepEqual(step(pointed, { kind: "begin", goal: "Next" }), { ...pointed, goal: "Next" });
  assert.deepEqual(step(pointed, { kind: "end" }), IDLE);
});

test("a point while nothing works is dropped", () => {
  assert.deepEqual(step(IDLE, { kind: "point", x: 1, y: 2 }), IDLE);
});

test("only work the app sends is read", () => {
  assert.deepEqual(readWork({ kind: "begin", goal: "x" }), { kind: "begin", goal: "x" });
  assert.deepEqual(readWork({ kind: "point", x: 1, y: 2 }), { kind: "point", x: 1, y: 2 });
  assert.deepEqual(readWork({ kind: "end" }), { kind: "end" });
  for (const bad of [null, "end", { kind: "begin" }, { kind: "point", x: "1", y: 2 }, { kind: "point", x: Infinity, y: 2 }, { kind: "other" }]) assert.equal(readWork(bad), null);
});

test("a long goal is cut to one line", () => {
  assert.equal(goalLine("  Find\n the  receipt "), "Find the receipt");
  assert.equal(goalLine(""), "something");
  const long = goalLine("a".repeat(200));
  assert.equal(long.length, 90);
  assert.ok(long.endsWith("…"));
});

test("the permission prompt names what is off", () => {
  assert.deepEqual(readPermissions(["ScreenRecording", "Accessibility", "Other", "Accessibility"]), ["ScreenRecording", "Accessibility"]);
  assert.deepEqual(readPermissions(null), []);
  assert.equal(accessLine(["Accessibility"]), "To use this Mac for you, Thingy needs Accessibility.");
  assert.equal(accessLine(["Accessibility", "ScreenRecording"]), "To use this Mac for you, Thingy needs Accessibility and Screen Recording.");
});

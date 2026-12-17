import test from "node:test";
import assert from "node:assert/strict";
import { FRONT, IDLE, goalLine, partOf, placeLine, readWork, step, withPlace } from "../src/overlay/overlay-state.ts";

test("a page is the ring only when it says so", () => {
  assert.equal(partOf("?part=ring"), "ring");
  assert.equal(partOf("?part=strip"), "strip");
  assert.equal(partOf(""), "strip");
});

test("begin shows the goal, points move the ring and end hides it", () => {
  const working = step(IDLE, { kind: "begin", goal: "Book a table" });
  assert.deepEqual(working, { kind: "working", goal: "Book a table", spot: null, pointed: 0, paused: false, place: FRONT });
  const pointed = step(step(working, { kind: "point", x: 10, y: 20 }), { kind: "point", x: 30, y: 40 });
  assert.deepEqual(pointed, { kind: "working", goal: "Book a table", spot: { x: 30, y: 40 }, pointed: 2, paused: false, place: FRONT });
  // A second task's goal replaces the first, and the ring stays where it was.
  assert.deepEqual(step(pointed, { kind: "begin", goal: "Next" }), { ...pointed, goal: "Next" });
  assert.deepEqual(step(pointed, { kind: "end" }), IDLE);
});

test("a pause shows until the work goes on", () => {
  const working = step(IDLE, { kind: "begin", goal: "Book a table" });
  const paused = step(working, { kind: "paused" });
  assert.deepEqual(paused, { ...working, paused: true });
  assert.deepEqual(step(paused, { kind: "begin", goal: "Book a table" }), working);
  assert.deepEqual(step(IDLE, { kind: "paused" }), IDLE);
  assert.deepEqual(readWork({ kind: "paused" }), { kind: "paused" });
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

test("the strip says where the work is, and a task in front says nothing", () => {
  const working = step(IDLE, { kind: "begin", goal: "Add milk" });
  const behind = step(working, { kind: "place", place: { kind: "background", app: "Notes" } });
  assert.equal(behind.kind === "working" && placeLine(behind.place), "In the background in Notes");
  // Pausing and going on keep it.
  const again = step(step(behind, { kind: "paused" }), { kind: "begin", goal: "Add milk" });
  assert.deepEqual(again, behind);
  assert.deepEqual(step(behind, { kind: "place", place: FRONT }), working);
  assert.equal(placeLine(FRONT), null);
  assert.equal(placeLine({ kind: "background", app: null }), "In the background");
  assert.equal(withPlace("Typing", { kind: "background", app: "Notes" }), "In the background in Notes · Typing");
  assert.equal(withPlace("Typing", FRONT), "Typing");
  // A place while nothing works is dropped.
  assert.deepEqual(step(IDLE, { kind: "place", place: FRONT }), IDLE);
});

test("a place is read as the app sends it", () => {
  assert.deepEqual(readWork({ kind: "place", place: { background: true, app: "Notes" } }), { kind: "place", place: { kind: "background", app: "Notes" } });
  assert.deepEqual(readWork({ kind: "place", place: { background: true, app: null } }), { kind: "place", place: { kind: "background", app: null } });
  assert.deepEqual(readWork({ kind: "place", place: { background: false, app: null } }), { kind: "place", place: FRONT });
  for (const bad of [{ kind: "place" }, { kind: "place", place: { background: "yes" } }, { kind: "place", place: null }]) assert.equal(readWork(bad), null);
});

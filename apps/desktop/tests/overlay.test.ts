import test from "node:test";
import assert from "node:assert/strict";
import { FRONT, IDLE, readWork, step } from "../src/overlay/overlay-state.ts";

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

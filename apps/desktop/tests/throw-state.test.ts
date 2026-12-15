import test from "node:test";
import assert from "node:assert/strict";
import { advance, fly, launch, readThrown, rest, screenFor, velocity, type Flight, type Screen, type Thrown } from "../src/avatar/throw-state.ts";

const MAIN: Screen = { area: { x: 0, y: 25, width: 1440, height: 875 }, scale: 1 };
// A second screen to the right of the main one.
const SIDE: Screen = { area: { x: 1440, y: 0, width: 1920, height: 1080 }, scale: 1 };
const CELL = 72;
const MARGIN = 12;

const thrown = (samples: Thrown["samples"], screens: Screen[] = [MAIN]): Thrown => ({ samples, screens, cell: CELL, margin: MARGIN });

function land(flight: Flight, frames = 600): { flight: Flight; path: Flight[] } {
  const path = [flight];
  let now = flight;
  for (let i = 0; i < frames && now.phase !== "done"; i++) { now = advance(now, 1 / 60); path.push(now); }
  return { flight: now, path };
}

test("the speed comes from the last moves of the drag", () => {
  const v = velocity([{ ms: -200, x: 0, y: 0 }, { ms: -80, x: 100, y: 100 }, { ms: -40, x: 140, y: 120 }, { ms: 0, x: 180, y: 140 }]);
  assert.equal(Math.round(v.x), 1000);
  assert.equal(Math.round(v.y), 500);
  // Held still before letting go, it is not thrown.
  assert.deepEqual(velocity([{ ms: -300, x: 0, y: 0 }, { ms: -200, x: 200, y: 0 }]), { x: 0, y: 0 });
  assert.deepEqual(velocity([{ ms: 0, x: 5, y: 5 }]), { x: 0, y: 0 });
  assert.deepEqual(velocity([]), { x: 0, y: 0 });
});

test("one move in the window still has the one before it to go by", () => {
  const v = velocity([{ ms: -120, x: 0, y: 0 }, { ms: -20, x: 100, y: 0 }]);
  assert.equal(Math.round(v.x), 1000);
});

test("a slow let go is no throw and settles where it is", () => {
  const flight = launch(thrown([{ ms: -50, x: 700, y: 400 }, { ms: 0, x: 702, y: 400 }]));
  assert.ok(flight);
  assert.equal(flight.phase, "settling");
  assert.deepEqual(flight.to, { x: 702, y: 400 });
});

test("friction slows a throw smoothly until it stops", () => {
  const flight = launch(thrown([{ ms: -40, x: 400, y: 400 }, { ms: 0, x: 440, y: 400 }]));
  assert.ok(flight && flight.phase === "flying");
  const { flight: end, path } = land(flight);
  assert.equal(end.phase, "done");
  const speeds = path.filter(f => f.phase === "flying").map(f => f.v.x);
  for (let i = 1; i < speeds.length; i++) assert.ok(speeds[i] < speeds[i - 1]);
  // It went on to the right and stopped well short of the edge.
  assert.ok(end.at.x > 440 + 100 && end.at.x < 1440 - 36);
});

test("a throw into an edge with no screen beyond bounces back softly", () => {
  const flight: Flight = { at: { x: 1390, y: 400 }, v: { x: 3000, y: 0 }, phase: "flying", to: null, screens: [MAIN], cell: CELL, margin: MARGIN };
  const next = fly(flight, 1 / 30);
  assert.ok(next.v.x < 0 && Math.abs(next.v.x) < 3000 * 0.5);
  assert.ok(next.at.x <= 1440 - 36);
  const { flight: end, path } = land(flight);
  for (const step of path) assert.ok(step.at.x <= 1440 - 36 + 0.001);
  assert.equal(end.phase, "done");
});

test("the menu bar's edge bounces it too: the work area starts under it", () => {
  const flight: Flight = { at: { x: 700, y: 80 }, v: { x: 0, y: -3000 }, phase: "flying", to: null, screens: [MAIN], cell: CELL, margin: MARGIN };
  const { path } = land(flight);
  for (const step of path) assert.ok(step.at.y >= 25 + 36 - 0.001);
});

test("thrown toward another screen it carries on onto it and stays there", () => {
  const flight = launch(thrown([{ ms: -40, x: 1300, y: 500 }, { ms: 0, x: 1400, y: 500 }], [MAIN, SIDE]));
  assert.ok(flight);
  const { flight: end } = land(flight);
  assert.equal(screenFor(end.at, end.screens), SIDE);
  assert.ok(end.at.x >= 1440 + 36 && end.at.x <= 1440 + 1920 - 36);
});

test("a robot that stops near an edge sticks to it, and one in the middle stays put", () => {
  assert.deepEqual(rest({ x: 700, y: 400 }, [MAIN], CELL, MARGIN), { x: 700, y: 400 });
  // Within 40 px past the usual gap of the left edge and the bottom: the corner.
  assert.deepEqual(rest({ x: 60, y: 820 }, [MAIN], CELL, MARGIN), { x: 48, y: 900 - 48 });
  // Past the edge it comes back inside, stuck to it.
  assert.deepEqual(rest({ x: 1500, y: 400 }, [MAIN], CELL, MARGIN), { x: 1440 - 48, y: 400 });
  // On a Retina screen the distances double.
  const retina: Screen = { area: { x: 0, y: 50, width: 2880, height: 1750 }, scale: 2 };
  assert.deepEqual(rest({ x: 150, y: 900 }, [retina], CELL, MARGIN), { x: 96, y: 900 });
});

test("settling eases into its last spot and ends there exactly", () => {
  const flight: Flight = { at: { x: 70, y: 400 }, v: { x: 0, y: 0 }, phase: "settling", to: { x: 48, y: 400 }, screens: [MAIN], cell: CELL, margin: MARGIN };
  const { flight: end, path } = land(flight);
  assert.equal(end.phase, "done");
  assert.deepEqual(end.at, { x: 48, y: 400 });
  for (let i = 1; i < path.length; i++) assert.ok(path[i].at.x <= path[i - 1].at.x);
});

test("the native payload is read, and anything else is dropped", () => {
  const read = readThrown({ samples: [{ ms: -16, x: 1, y: 2 }], screens: [{ area: { x: 0, y: 0, width: 10, height: 10 }, scale: 2 }], cell: 72, margin: 12 });
  assert.deepEqual(read, { samples: [{ ms: -16, x: 1, y: 2 }], screens: [{ area: { x: 0, y: 0, width: 10, height: 10 }, scale: 2 }], cell: 72, margin: 12 });
  assert.equal(readThrown({ samples: [], screens: [], cell: "72", margin: 12 }), null);
  assert.equal(readThrown(null), null);
  assert.equal(launch(thrown([])), null);
});

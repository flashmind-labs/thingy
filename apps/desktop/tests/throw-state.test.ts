import test from "node:test";
import assert from "node:assert/strict";
import { advance, launch, rest, screenFor, velocity, type Flight, type Screen, type Thrown } from "../src/avatar/throw-state.ts";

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

test("a slow let go is no throw and settles where it is", () => {
  const flight = launch(thrown([{ ms: -50, x: 700, y: 400 }, { ms: 0, x: 702, y: 400 }]));
  assert.ok(flight);
  assert.equal(flight.phase, "settling");
  assert.deepEqual(flight.to, { x: 702, y: 400 });
});

test("a throw stays at the first closed edge through landing", () => {
  const inset = CELL / 2 + MARGIN;
  const { area } = MAIN;
  const cases = [
    { start: flick(900, 3000), x: area.width - inset, y: 400 },
    { start: flick(500, -3000), x: inset, y: 400 },
    // The top centre is below the menu bar and camera housing.
    { start: flick(720, 0, 400, -3000), x: 720, y: area.y + inset },
    { start: flick(720, 0, 400, 3000), x: 720, y: area.y + area.height - inset },
  ];

  for (const { start, x, y } of cases) {
    const { flight, path } = land(start);
    const hit = path.findIndex(step => step.at.x === x && step.at.y === y);
    assert.ok(hit > 0);
    assert.ok(path.every(step => step.v.x * start.v.x >= 0 && step.v.y * start.v.y >= 0));
    assert.equal(flight.phase, "done");

    for (const step of path.slice(hit)) {
      assert.deepEqual(step.at, { x, y });
      assert.deepEqual(step.v, { x: 0, y: 0 });
    }
  }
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

function flick(x: number, vx: number, y = 400, vy = 0): Flight {
  const start = launch(thrown([{ ms: -50, x: x - vx / 20, y: y - vy / 20 }, { ms: 0, x, y }]));
  assert.ok(start);
  return start;
}

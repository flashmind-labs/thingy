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
  const speeds = path.map(f => f.v.x);
  for (let i = 1; i < speeds.length; i++) assert.ok(speeds[i] < speeds[i - 1]);
  // It went on to the right and stopped well short of the edge.
  assert.ok(end.at.x > 440 + 100 && end.at.x < 1440 - 36);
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

test("a throw stops above the Dock on a Retina display", () => {
  const screen = { area: { x: 0, y: 64, width: 2880, height: 1800 - 64 - 120 }, scale: 2 };
  const start = { ...flick(1440, 0, 1400, 3000), screens: [screen] };
  const { flight, path } = land(start);
  const bottom = 1800 - 120 - (CELL / 2 + MARGIN) * screen.scale;
  assert.equal(flight.at.y, bottom);
  assert.ok(path.every(step => step.at.y <= bottom && step.v.y >= 0));
});

test("thrown toward another screen it carries on onto it and stays there", () => {
  const flight = launch(thrown([{ ms: -40, x: 1300, y: 500 }, { ms: 0, x: 1400, y: 500 }], [MAIN, SIDE]));
  assert.ok(flight);
  const { flight: end } = land(flight);
  assert.equal(screenFor(end.at, end.screens), SIDE);
  assert.ok(end.at.x >= 1440 + 36 && end.at.x <= 1440 + 1920 - 36);
});

test("the exposed part of a shared edge still stops the throw", () => {
  const lower = { ...SIDE, area: { ...SIDE.area, y: 450 } };
  const start = { ...flick(1300, 2400), screens: [MAIN, lower] };
  const { flight, path } = land(start);
  assert.deepEqual(flight.at, { x: 1440 - CELL / 2 - MARGIN, y: 400 });
  assert.ok(path.every(step => step.at.x <= flight.at.x && step.v.x >= 0));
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
  const flight = flick(70, 0);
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

test("the fit resists endpoint jitter and a burst of closely spaced events", () => {
  const moves = Array.from({ length: 11 }, (_, i) => {
    const ms = i * 8 - 80;
    const jitter = i === 0 ? -3 : i === 10 ? 3 : 0;
    return { ms, x: 400 + ms + jitter, y: 200 - ms / 2 - jitter };
  });
  const burst = Array.from({ length: 50 }, (_, i) => ({ ms: -15 + i / 50, x: 388, y: 207 }));
  const v = velocity([...moves, ...burst]);

  assert.ok(Math.abs(v.x - 1000) < 40);
  assert.ok(Math.abs(v.y + 500) < 40);
});

test("a pause before release, repeated coordinates or only a tiny time span give no momentum", () => {
  const start = { ms: -110, x: 200, y: 200 };
  const last = { ms: -61, x: 400, y: 200 };
  const still = { x: 0, y: 0 };
  assert.deepEqual(velocity([start, last]), still);
  assert.deepEqual(velocity([start, last, { ms: 0, x: 401, y: 200 }]), still);
  assert.deepEqual(velocity([{ ...start, ms: -1 }, { ...last, ms: 0 }]), still);
  assert.deepEqual(velocity([{ ...start, ms: 0 }, { ...last, ms: 0 }]), still);
  assert.ok(velocity([start, { ...last, ms: -60 }]).x > 0);
});

test("the speed cap preserves direction and scales with the display", () => {
  for (const scale of [1, 2]) {
    const start = launch(thrown([{ ms: -10, x: 100, y: 200 }, { ms: 0, x: 400, y: 600 }], [{ ...MAIN, scale }]));
    assert.ok(start);
    assert.equal(Math.hypot(start.v.x, start.v.y), 4600 * scale);
    assert.equal(start.v.x / start.v.y, 0.75);
  }
});

function flick(x: number, vx: number, y = 400, vy = 0): Flight {
  const start = launch(thrown([{ ms: -50, x: x - vx / 20, y: y - vy / 20 }, { ms: 0, x, y }]));
  assert.ok(start);
  return start;
}

function close(actual: number, expected: number) {
  assert.ok(Math.abs(actual - expected) < 1e-6, `${actual} should be near ${expected}`);
}

test("a strong flick crosses most of a screen and a gentle one drifts a short distance", () => {
  close(land(flick(200, 3600)).flight.at.x, 1325);
  close(land(flick(200, 200)).flight.at.x, 262.5);
});

test("the glide, impact and spring agree at 60 and 120 Hz and after a missed frame", () => {
  for (const start of [flick(200, 2400), flick(1300, 2600, 800, 900), flick(160, -256)]) {
    let slow = start, fast = start;
    for (let frame = 1; frame <= 150; frame++) {
      slow = advance(slow, 1 / 60);
      fast = advance(advance(fast, 1 / 120), 1 / 120);
      const delayed = advance(start, frame / 60);

      for (const other of [fast, delayed]) {
        assert.equal(other.phase, slow.phase);
        close(other.at.x, slow.at.x);
        close(other.at.y, slow.at.y);
        close(other.v.x, slow.v.x);
        close(other.v.y, slow.v.y);
      }
    }
    assert.equal(slow.phase, "done");
  }
});

test("a glancing hit stops across the edge and keeps gliding along it", () => {
  const start = flick(1390, 2400, 400, 600);
  const free = fly({ ...start, screens: [MAIN, SIDE] }, 1 / 60);
  const hit = fly(start, 1 / 60);
  assert.equal(hit.v.x, 0);
  assert.equal(hit.at.x, 1440 - CELL / 2 - MARGIN);
  close(hit.v.y, free.v.y);
  close(hit.at.y, free.at.y);

  const { path, flight } = land(hit);
  assert.ok(path.every(step => step.at.x === hit.at.x && step.v.x === 0));
  close(flight.at.y, 587.5);
});

test("projection picks an edge before entering snap range and leaves a near miss alone", () => {
  const { path, flight } = land(flick(160, -256));
  const spring = path.find(step => step.phase === "settling");
  assert.ok(spring && spring.at.x > 88 && spring.v.x < 0);
  assert.deepEqual(spring.to, { x: 48, y: 400 });
  assert.deepEqual(flight.at, spring.to);
  assert.deepEqual(flight.v, { x: 0, y: 0 });
  assert.equal(advance(flight, 1), flight);
  close(land(flick(170, -256)).flight.at.x, 90);
});

test("a diagonal throw slides into the corner and stops on both axes", () => {
  const { path, flight } = land(flick(100, -2000, 300, -1500));
  assert.ok(path.some(step => step.at.x === 48 && step.v.x === 0 && step.v.y < 0));
  assert.ok(path.every(step => step.at.x >= 48 && step.at.y >= 73 && step.v.x <= 0 && step.v.y <= 0));
  assert.deepEqual(flight.at, { x: 48, y: 73 });
  assert.deepEqual(flight.v, { x: 0, y: 0 });
  assert.equal(flight.phase, "done");
});

test("a release already inside the corner margin settles without reversing", () => {
  const { path, flight } = land(flick(45, -160, 70, -160));
  assert.deepEqual(flight.at, { x: 48, y: 73 });
  assert.ok(path.slice(1).every(step => step.v.x === 0 && step.v.y === 0));
});

test("a delayed frame crosses a shared edge into a differently scaled display", () => {
  const start = flick(1350, 1600);
  const side = { ...SIDE, scale: 2 };
  const end = advance({ ...start, screens: [MAIN, side] }, 3);
  assert.equal(end.phase, "done");
  assert.equal(screenFor(end.at, end.screens), side);
  close(end.at.x, 1850);
});

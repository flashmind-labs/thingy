import test from "node:test";
import assert from "node:assert/strict";
import { IDLE, glide, onWheel, stepRow, wheelKind, type Wheel } from "../src/ui/tick-scroll.ts";

const wheel = (deltaY: number, at: number, more: Partial<Wheel> = {}): Wheel => ({ deltaY, deltaX: 0, deltaMode: 0, ctrlKey: false, at, mac: false, ...more });
// Rows of different heights: two links, a header gap, then chats.
const box = { scrollTop: 0, maxTop: 200, rows: [0, 26, 70, 96, 122, 148, 174, 200, 226, 252] };

test("a mouse wheel's tick is told from a trackpad's stream", () => {
  assert.equal(wheelKind(IDLE, wheel(100, 0)), "tick");
  assert.equal(wheelKind(IDLE, wheel(3, 0, { deltaMode: 1 })), "tick");
  assert.equal(wheelKind(IDLE, wheel(4, 0)), "free");
  // A fling's large deltas keep the kind of the small ones that opened the stream.
  assert.equal(wheelKind({ last: { kind: "free", at: 0 }, spin: null }, wheel(120, 16)), "free");
  assert.equal(wheelKind({ last: { kind: "free", at: 0 }, spin: null }, wheel(120, 500)), "tick");
  // Pinch zoom, sideways scrolls, and 2D pixel gestures (trackpad / Magic Mouse) are free.
  assert.equal(wheelKind(IDLE, wheel(100, 0, { ctrlKey: true })), "free");
  assert.equal(wheelKind(IDLE, wheel(50, 0, { deltaX: 80 })), "free");
  assert.equal(wheelKind(IDLE, wheel(80, 0, { deltaX: 2 })), "free");
});

test("a tick steps rows cleanly, past a header's gap, and stays in the list", () => {
  assert.equal(stepRow(box, 0, 1), 26);
  assert.equal(stepRow(box, 26, 1), 70);
  assert.equal(stepRow(box, 70, -1), 26);
  assert.equal(stepRow(box, 0, 1, 3), 96);
  assert.equal(stepRow(box, 122, -1, 2), 70);
  // Between rows, a tick goes to the next row's top either way.
  assert.equal(stepRow(box, 50, 1), 70);
  assert.equal(stepRow(box, 50, -1), 26);
  assert.equal(stepRow(box, 200, 1), 200);
  assert.equal(stepRow(box, 0, -1), 0);
  // Rows past the end clamp to it.
  assert.equal(stepRow({ ...box, maxTop: 190 }, 174, 1), 190);
});

test("a slow mouse notch on macOS is a tick of one row", () => {
  const mac = { mac: true };
  assert.equal(wheelKind(IDLE, wheel(4, 0, mac)), "tick");
  assert.equal(wheelKind(IDLE, wheel(-12.0007, 0, mac)), "tick");
  assert.equal(wheelKind(IDLE, wheel(1, 0, mac)), "free");
  assert.equal(wheelKind(IDLE, wheel(6, 0, mac)), "free");

  const first = onWheel(IDLE, wheel(4, 0, mac), box);
  assert.equal(first.scrollTo, 26);
  assert.equal(onWheel(first.state, wheel(12, 60, mac), { ...box, scrollTop: 26 }).scrollTo, 70);

  // A trackpad's stream that opened at 4 px turns free, and stays so.
  const odd = onWheel(first.state, wheel(7, 16, mac), box);
  assert.equal(odd.scrollTo, null);
  assert.equal(wheelKind(odd.state, wheel(8, 32, mac)), "free");
});

test("a glide keeps its speed when its target moves, and never swings back", () => {
  let motion = { top: 0, velocity: 0 };
  const tops = [0];
  for (let i = 0; i < 40; i++) {
    const before = motion.velocity;
    if (i === 4) assert.ok(glide(motion, 56, 0).velocity === before && before > 0);
    motion = glide(motion, i < 4 ? 28 : 56, 1000 / 60);
    tops.push(motion.top);
  }
  assert.ok(tops.every((top, i) => i === 0 || top >= (tops[i - 1] ?? 0)));
  assert.ok(Math.abs(motion.top - 56) < 0.1);
});

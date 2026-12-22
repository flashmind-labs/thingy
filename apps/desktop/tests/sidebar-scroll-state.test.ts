import test from "node:test";
import assert from "node:assert/strict";
import { formatSidebarAge, scrollEdges } from "../src/center/sidebar-scroll-state.ts";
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

test("fast ticks accelerate while spinning and reset when paused or reversed", () => {
  let state = IDLE, at = 0, scrollTop = 0;
  const targets: number[] = [];
  for (let i = 0; i < 3; i++) {
    const out = onWheel(state, wheel(100, at), { ...box, scrollTop });
    state = out.state;
    scrollTop = out.scrollTo ?? Number.NaN;
    targets.push(scrollTop);
    at += 30;
  }

  // 1 row, then +2 rows, then +3 rows (rows: 0, 26, 70, 96, 122, 148, 174, 200).
  assert.deepEqual(targets, [26, 96, 174]);
  // Reversing resets the streak to 1 row.
  assert.equal(onWheel(state, wheel(-100, at), { ...box, scrollTop }).scrollTo, 148);
  // Once it has settled, the next tick starts from where the list is at 1 row.
  assert.equal(onWheel(state, wheel(-100, 2000), { ...box, scrollTop: 148 }).scrollTo, 122);
});

test("larger wheel deltas step multiple rows in one tick", () => {
  assert.equal(onWheel(IDLE, wheel(200, 0), box).scrollTo, 70);
  assert.equal(onWheel(IDLE, wheel(300, 0), box).scrollTo, 96);
  assert.equal(onWheel(IDLE, wheel(6, 0, { deltaMode: 1 }), box).scrollTo, 70);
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

test("a free scroll leaves the list to the browser and forgets the ticks", () => {
  const out = onWheel({ last: null, spin: { at: 0, direction: 1, streak: 2 } }, wheel(3, 10), box);
  assert.equal(out.scrollTo, null);
  assert.equal(out.state.spin, null);
});

test("scrollEdges tracks top and bottom overflow cleanly", () => {
  assert.deepEqual(scrollEdges({ scrollTop: 0, clientHeight: 140, scrollHeight: 140 }), {
    awayFromTop: false,
    moreBelow: false,
  });
  assert.deepEqual(scrollEdges({ scrollTop: 0, clientHeight: 140, scrollHeight: 300 }), {
    awayFromTop: false,
    moreBelow: true,
  });
  assert.deepEqual(scrollEdges({ scrollTop: 60, clientHeight: 140, scrollHeight: 300 }), {
    awayFromTop: true,
    moreBelow: true,
  });
  assert.deepEqual(scrollEdges({ scrollTop: 160, clientHeight: 140, scrollHeight: 300 }), {
    awayFromTop: true,
    moreBelow: false,
  });
});

test("formatSidebarAge formats compact relative ages", () => {
  const now = Date.UTC(2026, 6, 15, 12, 0, 0);
  assert.equal(formatSidebarAge(0, now), "");
  assert.equal(formatSidebarAge(now - 20_000, now), "now");
  assert.equal(formatSidebarAge(now - 5 * 60_000, now), "5m ago");
  assert.equal(formatSidebarAge(now - 3 * 3_600_000, now), "3h ago");
  assert.equal(formatSidebarAge(now - 2 * 86_400_000, now), "2d ago");
  assert.equal(formatSidebarAge(now - 20 * 86_400_000, now), "Jun 25");
});

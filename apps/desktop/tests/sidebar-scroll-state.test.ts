import test from "node:test";
import assert from "node:assert/strict";
import {
  IDLE,
  formatSidebarAge,
  onWheel,
  scrollEdges,
  stepRow,
  wheelKind,
  type Wheel,
} from "../src/center/sidebar-scroll-state.ts";

const wheel = (deltaY: number, at: number, more: Partial<Wheel> = {}): Wheel => ({ deltaY, deltaX: 0, deltaMode: 0, ctrlKey: false, at, ...more });
// Rows of different heights: two links, a header gap, then chats.
const box = { scrollTop: 0, maxTop: 200, rows: [0, 26, 70, 96, 122, 148, 174, 200, 226, 252] };

test("a mouse wheel's tick is told from a trackpad's stream", () => {
  assert.equal(wheelKind(IDLE, wheel(100, 0)), "tick");
  assert.equal(wheelKind(IDLE, wheel(3, 0, { deltaMode: 1 })), "tick");
  assert.equal(wheelKind(IDLE, wheel(4, 0)), "free");
  // A fling's large deltas keep the kind of the small ones that opened the stream.
  assert.equal(wheelKind({ last: { kind: "free", at: 0 }, target: null }, wheel(120, 16)), "free");
  assert.equal(wheelKind({ last: { kind: "free", at: 0 }, target: null }, wheel(120, 500)), "tick");
  // Pinch zoom and sideways scrolls are the browser's.
  assert.equal(wheelKind(IDLE, wheel(100, 0, { ctrlKey: true })), "free");
  assert.equal(wheelKind(IDLE, wheel(50, 0, { deltaX: 80 })), "free");
});

test("a tick steps one row, past a header's gap, and stays in the list", () => {
  assert.equal(stepRow(box, 0, 1), 26);
  assert.equal(stepRow(box, 26, 1), 70);
  assert.equal(stepRow(box, 70, -1), 26);
  // Between rows, a tick goes to the next row's top either way.
  assert.equal(stepRow(box, 50, 1), 70);
  assert.equal(stepRow(box, 50, -1), 26);
  assert.equal(stepRow(box, 200, 1), 200);
  assert.equal(stepRow(box, 0, -1), 0);
  // Rows past the end clamp to it.
  assert.equal(stepRow({ ...box, maxTop: 190 }, 174, 1), 190);
});

test("fast ticks add up while the list is still moving", () => {
  let state = IDLE, at = 0;
  const targets: number[] = [];
  for (let i = 0; i < 3; i++) {
    const out = onWheel(state, wheel(100, at), box);
    state = out.state;
    targets.push(out.scrollTo ?? Number.NaN);
    at += 30;
  }

  assert.deepEqual(targets, [26, 70, 96]);
  // Once it has settled, the next tick starts from where the list is.
  assert.equal(onWheel(state, wheel(-100, 2000), { ...box, scrollTop: 148 }).scrollTo, 122);
});

test("a free scroll leaves the list to the browser and forgets the ticks", () => {
  const out = onWheel({ last: null, target: { top: 70, at: 0 } }, wheel(3, 10), box);
  assert.equal(out.scrollTo, null);
  assert.equal(out.state.target, null);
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

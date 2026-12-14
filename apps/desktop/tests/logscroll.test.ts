import test from "node:test";
import assert from "node:assert/strict";
import { followsAfterScroll, returnScroll } from "../src/chat/logscroll.ts";

test("scrolling up from the end lets go at once, inside the slack too", () => {
  // The regression (#369): a move up of a few pixels still counted as at
  // the bottom, so the log was pinned back down until the reader's scroll
  // grew past the slack.
  const box = { scrollTop: 990, scrollHeight: 2000, clientHeight: 1000 };
  assert.equal(followsAfterScroll(true, 1000, box), false);
  // Down, or still: it keeps following, and the bottom takes it back.
  assert.equal(followsAfterScroll(true, 900, { ...box, scrollTop: 950 }), true);
  assert.equal(followsAfterScroll(false, 900, box), true);
  assert.equal(followsAfterScroll(false, 500, { ...box, scrollTop: 600 }), false);
  // A bounce past the end settling back is not a move up.
  assert.equal(followsAfterScroll(true, 1030, { ...box, scrollTop: 1000 }), true);
});

test("a log put back goes to its end unless the reader had scrolled up", () => {
  const box = { scrollTop: 0, scrollHeight: 3000, clientHeight: 800 };
  assert.equal(returnScroll(box, 1200), 3000);
  assert.equal(returnScroll({ ...box, stuck: true }, 1200), 3000);
  assert.equal(returnScroll({ ...box, stuck: false }, 1200), 1200);
});

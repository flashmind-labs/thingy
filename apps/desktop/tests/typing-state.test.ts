import assert from "node:assert/strict";
import { test } from "node:test";
import { typeOn } from "../src/chat/typing-state.ts";

test("a burst types out over several frames and ends exactly at its end", () => {
  let shown = 0, frames = 0;
  while (shown < 200) {
    const next = typeOn(shown, 200, 1000 / 60);
    assert.ok(next > shown && next - shown < 30);
    shown = next;
    frames++;
  }
  assert.equal(shown, 200);
  assert.ok(frames > 15 && frames < 60, `${frames} frames`);
});

test("text far behind shows at once but for its end", () => {
  assert.ok(typeOn(0, 10_000, 16) > 9_700);
});

test("a reply that got shorter shows whole", () => {
  assert.equal(typeOn(50, 20, 16), 20);
});

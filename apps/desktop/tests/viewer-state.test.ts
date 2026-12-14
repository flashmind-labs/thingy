import test from "node:test";
import assert from "node:assert/strict";
import { ZOOM_MAX, pinchStep, zoomAt, type Touches } from "../src/chat/viewer-state.ts";

test("zooming keeps the point under the pointer in place", () => {
  const v = zoomAt({ scale: 1, x: 0, y: 0, fit: true }, 2, 100, 50);
  assert.deepEqual(v, { scale: 2, x: -100, y: -50, fit: false });
  // The picture point under (100, 50) is the same before and after.
  assert.equal((100 - v.x) / v.scale, 100);
  assert.equal(zoomAt({ scale: ZOOM_MAX, x: 0, y: 0, fit: false }, 2, 0, 0).scale, ZOOM_MAX);
});

test("two fingers spreading apart zoom about their midpoint; one finger does not", () => {
  const touches: Touches = new Map([[1, { x: 0, y: 0 }]]);
  assert.equal(pinchStep(touches, 1, 0, 0), null);

  touches.set(2, { x: 100, y: 0 });
  assert.deepEqual(pinchStep(touches, 2, 200, 0), { factor: 2, x: 100, y: 0, dx: 50, dy: 0 });
  assert.equal(pinchStep(touches, 3, 0, 0), null);
});

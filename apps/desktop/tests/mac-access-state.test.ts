import test from "node:test";
import assert from "node:assert/strict";
import { type Granted, type Setup, START, offersReopen, readGranted, readPermissions, step, stepState } from "../src/center/mac-access-state.ts";

const none: Granted = { Accessibility: false, ScreenRecording: false };
const both: Granted = { Accessibility: true, ScreenRecording: true };

function opened(setup: Setup) {
  assert.equal(setup.kind, "open");
  if (setup.kind !== "open") throw new Error("the sheet is closed");
  return setup;
}

test("missing permissions open the sheet with what is granted already", () => {
  const setup = opened(step(START, { kind: "needed", missing: ["ScreenRecording"] }));
  assert.deepEqual(setup.granted, { Accessibility: true, ScreenRecording: false });
  assert.equal(stepState(setup, "Accessibility"), "done");
  assert.equal(stepState(setup, "ScreenRecording"), "todo");
  assert.deepEqual(step(START, { kind: "needed", missing: [] }), START);
});

test("Not now keeps the sheet closed for the launch, and Settings opens it anyway", () => {
  const dismissed = step(step(START, { kind: "needed", missing: ["Accessibility"] }), { kind: "dismiss" });
  assert.deepEqual(dismissed, { kind: "closed", dismissed: true });
  assert.deepEqual(step(dismissed, { kind: "needed", missing: ["Accessibility"] }), dismissed);
  assert.deepEqual(opened(step(dismissed, { kind: "open", granted: none })).granted, none);
});

test("Allow marks a step asked, and the check flips it to done", () => {
  let setup: Setup = step(START, { kind: "needed", missing: ["Accessibility", "ScreenRecording"] });
  setup = step(setup, { kind: "asked", permission: "Accessibility" });
  assert.equal(stepState(opened(setup), "Accessibility"), "asked");
  assert.equal(step(setup, { kind: "asked", permission: "Accessibility" }), setup);
  setup = step(setup, { kind: "checked", granted: { Accessibility: true, ScreenRecording: false } });
  assert.equal(stepState(opened(setup), "Accessibility"), "done");
});

test("the sheet closes itself once the last permission is on", () => {
  const setup = step(START, { kind: "needed", missing: ["ScreenRecording"] });
  assert.deepEqual(step(setup, { kind: "checked", granted: both }), { kind: "closed", dismissed: false });
  // Opened from Settings with everything on, it stays to show that.
  const shown = step(START, { kind: "open", granted: both });
  assert.equal(step(shown, { kind: "checked", granted: both }), shown);
  assert.deepEqual(step(shown, { kind: "dismiss" }), { kind: "closed", dismissed: false });
  assert.deepEqual(step(START, { kind: "checked", granted: both }), START);
});

test("Reopen Thingy is offered once Screen Recording was asked for and is still off", () => {
  const setup = step(START, { kind: "needed", missing: ["ScreenRecording"] });
  assert.equal(offersReopen(setup), false);
  const asked = step(setup, { kind: "asked", permission: "ScreenRecording" });
  assert.equal(offersReopen(asked), true);
  assert.equal(offersReopen(step(asked, { kind: "checked", granted: { Accessibility: false, ScreenRecording: true } })), false);
});

test("only what the app sends is read", () => {
  assert.deepEqual(readPermissions(["ScreenRecording", "Accessibility", "Other", "Accessibility"]), ["ScreenRecording", "Accessibility"]);
  assert.deepEqual(readPermissions(null), []);
  assert.deepEqual(readGranted({ accessibility: true, screen_recording: false }), { Accessibility: true, ScreenRecording: false });
  for (const bad of [null, "x", {}, { accessibility: 1, screen_recording: false }]) assert.equal(readGranted(bad), null);
});

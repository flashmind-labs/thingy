import test from "node:test";
import assert from "node:assert/strict";
import { type Granted, type Setup, START, offersReopen, readGranted, step, stepState, watchesChrome } from "../src/center/mac-access-state.ts";

const none: Granted = { Accessibility: false, ScreenRecording: false, FullDiskAccess: false, Microphone: false };
const all: Granted = { Accessibility: true, ScreenRecording: true, FullDiskAccess: true, Microphone: true };

function opened(setup: Setup) {
  assert.equal(setup.kind, "open");
  if (setup.kind !== "open") throw new Error("the sheet is closed");
  return setup;
}

test("missing permissions open the sheet with what is granted already", () => {
  const setup = opened(step(START, { kind: "needed", missing: ["ScreenRecording"] }));
  assert.deepEqual(setup.granted, { Accessibility: true, ScreenRecording: false, FullDiskAccess: true, Microphone: true });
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

test("the sheet closes itself once the last permission is on", () => {
  const setup = step(START, { kind: "needed", missing: ["ScreenRecording"] });
  assert.deepEqual(step(setup, { kind: "checked", granted: all }), { kind: "closed", dismissed: false });
  // Opened from Settings with everything on, it stays to show that.
  const shown = step(START, { kind: "open", granted: all });
  assert.equal(step(shown, { kind: "checked", granted: all }), shown);
  assert.deepEqual(step(shown, { kind: "dismiss" }), { kind: "closed", dismissed: false });
  assert.deepEqual(step(START, { kind: "checked", granted: all }), START);
});

test("a Chrome switch the assistant needed opens the sheet even after Not now", () => {
  const dismissed = step(step(START, { kind: "needed", missing: ["Accessibility"] }), { kind: "dismiss" });
  const setup = opened(step(dismissed, { kind: "chrome", state: "ChromeJavaScript" }));
  assert.equal(setup.chrome, "ChromeJavaScript");
  assert.equal(watchesChrome(setup.chrome), true);
  // A check that finds Chrome ready only updates an open sheet, never opens one.
  assert.deepEqual(step(START, { kind: "chrome", state: "Ready" }), START);
  const ready = opened(step(setup, { kind: "chrome", state: "Ready" }));
  assert.equal(ready.chrome, "Ready");
  assert.equal(watchesChrome(ready.chrome), false);
  // Chrome stays optional: the four switches alone close the sheet.
  const needed = step(START, { kind: "needed", missing: ["ScreenRecording"] });
  assert.equal(opened(needed).chrome, "unchecked");
  assert.deepEqual(step(needed, { kind: "checked", granted: all }), { kind: "closed", dismissed: false });
});

test("Full Disk Access asked for and still off offers to reopen Thingy", () => {
  const setup = step(START, { kind: "open", granted: { ...all, FullDiskAccess: false } });
  assert.equal(offersReopen(setup), false);
  const asked = step(setup, { kind: "asked", permission: "FullDiskAccess" });
  assert.equal(stepState(opened(asked), "FullDiskAccess"), "asked");
  assert.equal(offersReopen(asked), true);
  assert.deepEqual(step(asked, { kind: "checked", granted: all }), { kind: "closed", dismissed: false });
});

test("the app's answer names every permission", () => {
  assert.deepEqual(readGranted({ accessibility: true, screen_recording: true, full_disk: false, microphone: true }), { ...all, FullDiskAccess: false });
  assert.equal(readGranted({ accessibility: true, screen_recording: true, microphone: true }), null);
});

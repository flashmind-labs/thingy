import test from "node:test";
import assert from "node:assert/strict";
import { type Granted, type Setup, START, offersReopen, readChrome, readChromeNeed, readGranted, readPermissions, step, stepState, watchesChrome } from "../src/center/mac-access-state.ts";

const none: Granted = { Accessibility: false, ScreenRecording: false, Microphone: false };
const all: Granted = { Accessibility: true, ScreenRecording: true, Microphone: true };

function opened(setup: Setup) {
  assert.equal(setup.kind, "open");
  if (setup.kind !== "open") throw new Error("the sheet is closed");
  return setup;
}

test("missing permissions open the sheet with what is granted already", () => {
  const setup = opened(step(START, { kind: "needed", missing: ["ScreenRecording"] }));
  assert.deepEqual(setup.granted, { Accessibility: true, ScreenRecording: false, Microphone: true });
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
  setup = step(setup, { kind: "checked", granted: { Accessibility: true, ScreenRecording: false, Microphone: true } });
  assert.equal(stepState(opened(setup), "Accessibility"), "done");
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

test("Reopen Thingy is offered once Screen Recording was asked for and is still off", () => {
  const setup = step(START, { kind: "needed", missing: ["ScreenRecording"] });
  assert.equal(offersReopen(setup), false);
  const asked = step(setup, { kind: "asked", permission: "ScreenRecording" });
  assert.equal(offersReopen(asked), true);
  assert.equal(offersReopen(step(asked, { kind: "checked", granted: { Accessibility: false, ScreenRecording: true, Microphone: true } })), false);
});

test("only what the app sends is read", () => {
  assert.deepEqual(readPermissions(["ScreenRecording", "Accessibility", "Other", "Accessibility", "Microphone"]), ["ScreenRecording", "Accessibility", "Microphone"]);
  assert.deepEqual(readPermissions(null), []);
  assert.deepEqual(readGranted({ accessibility: true, screen_recording: false, microphone: true }), { Accessibility: true, ScreenRecording: false, Microphone: true });
  for (const bad of [null, "x", {}, { accessibility: 1, screen_recording: false, microphone: true }, { accessibility: true, screen_recording: false }]) assert.equal(readGranted(bad), null);
});

test("the microphone is the third step, and the sheet waits for it before closing itself", () => {
  let setup: Setup = step(START, { kind: "open", granted: { Accessibility: true, ScreenRecording: true, Microphone: false } });
  assert.equal(stepState(opened(setup), "Microphone"), "todo");
  setup = step(setup, { kind: "asked", permission: "Microphone" });
  assert.equal(stepState(opened(setup), "Microphone"), "asked");
  assert.equal(offersReopen(setup), false);
  assert.deepEqual(step(setup, { kind: "checked", granted: all }), { kind: "closed", dismissed: false });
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
  // Chrome stays optional: the three switches alone close the sheet.
  const needed = step(START, { kind: "needed", missing: ["ScreenRecording"] });
  assert.equal(opened(needed).chrome, "unchecked");
  assert.deepEqual(step(needed, { kind: "checked", granted: all }), { kind: "closed", dismissed: false });
});

test("the app's Chrome answers are read strictly", () => {
  assert.equal(readChrome("Ready"), "Ready");
  assert.equal(readChrome("unchecked"), null);
  assert.equal(readChrome(3), null);
  assert.equal(readChromeNeed(["Accessibility", "ChromeJavaScript"]), "ChromeJavaScript");
  assert.equal(readChromeNeed(["Automation", "ChromeJavaScript"]), "Automation");
  assert.equal(readChromeNeed(["Accessibility"]), null);
  assert.deepEqual(readPermissions(["ChromeJavaScript", "Accessibility"]), ["Accessibility"]);
});

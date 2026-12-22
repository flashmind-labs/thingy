import test from "node:test";
import assert from "node:assert/strict";
import { windowCommand } from "../src/ui/windowkeys.ts";

const key = (key: string, extra: Partial<KeyboardEvent> = {}) => ({ key, ctrlKey: false, metaKey: true, shiftKey: false, ...extra });

test("window commands open the palette, Settings, the shortcuts and the assistant's pages", () => {
  assert.deepEqual(windowCommand(key("k"), true, false), { kind: "palette" });
  assert.deepEqual(windowCommand(key(","), true, false), { kind: "settings" });
  assert.deepEqual(windowCommand(key("/"), true, false), { kind: "shortcuts" });
  assert.deepEqual(windowCommand(key("m"), true, false), { kind: "pane", view: "memories" });
  assert.deepEqual(windowCommand(key("j"), true, false), { kind: "pane", view: "routines" });
  assert.deepEqual(windowCommand(key("l"), true, false), { kind: "pane", view: "skills" });
  assert.equal(windowCommand(key("n"), true, false), null);
  assert.equal(windowCommand(key("q"), true, false), null);
});

test("with no account the assistant's keys are blocked and the palette stays", () => {
  assert.deepEqual(windowCommand(key("k"), false, false), { kind: "palette" });
  for (const command of ["m", "j", "l", "g"]) assert.deepEqual(windowCommand(key(command), false, false), { kind: "blocked" });
});

test("the command key is Control on Windows and Command elsewhere", () => {
  assert.equal(windowCommand(key("k", { metaKey: false, ctrlKey: true }), true, false), null);
  assert.equal(windowCommand(key("k"), true, true), null);
  assert.deepEqual(windowCommand(key("k", { metaKey: false, ctrlKey: true }), true, true), { kind: "palette" });
  assert.deepEqual(windowCommand(key("K", { altKey: true, shiftKey: true }), true, false), { kind: "palette" });
});

test("Cmd+W closes the window and Cmd+Shift+W archives the open chat", () => {
  assert.deepEqual(windowCommand(key("w"), true, false), { kind: "close" });
  assert.deepEqual(windowCommand(key("W", { shiftKey: true }), true, false), { kind: "archive" });
  assert.deepEqual(windowCommand(key("W", { shiftKey: true, metaKey: false, ctrlKey: true }), true, true), { kind: "archive" });
});

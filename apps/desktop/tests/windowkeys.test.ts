import test from "node:test";
import assert from "node:assert/strict";
import { windowCommand, windowTakes } from "../src/ui/windowkeys.ts";

const key = (key: string, extra: Partial<KeyboardEvent> = {}) => ({ key, ctrlKey: false, metaKey: true, shiftKey: false, ...extra });

test("the window owns its pages' keys and leaves the rest to the pane", () => {
  for (const owned of ["k", "K", ",", "/", "m", "j", "l"]) assert.equal(windowTakes(owned), true, owned);
  for (const left of ["r", "n", "g", "q"]) assert.equal(windowTakes(left), false, left);
});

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

test("window history and closing keep their priority and modifiers", () => {
  assert.deepEqual(windowCommand(key("[", { altKey: true }), false, false), { kind: "history", forward: false });
  assert.deepEqual(windowCommand(key("]"), false, false), { kind: "history", forward: true });
  assert.equal(windowCommand(key("[", { shiftKey: true }), true, false), null);
  assert.deepEqual(windowCommand(key("w", { altKey: true }), true, false), { kind: "close" });
  assert.equal(windowCommand(key("w", { shiftKey: true }), true, false), null);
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

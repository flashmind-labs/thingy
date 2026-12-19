import test from "node:test";
import assert from "node:assert/strict";
import { screenOptionsShown, withGroup, type MacAccess } from "../src/settings/mac-settings-state.ts";

const both: MacAccess = { commands: true, screen: true };

test("switching one group keeps the other", () => {
  assert.deepEqual(withGroup(both, "screen", false), { commands: true, screen: false });
  assert.deepEqual(withGroup(both, "commands", false), { commands: false, screen: true });
  assert.deepEqual(withGroup({ commands: false, screen: false }, "commands", true), { commands: true, screen: false });
});

test("the screen's options show only while the screen is allowed", () => {
  assert.equal(screenOptionsShown(both), true);
  assert.equal(screenOptionsShown({ commands: true, screen: false }), false);
  assert.equal(screenOptionsShown({ commands: false, screen: true }), true);
});

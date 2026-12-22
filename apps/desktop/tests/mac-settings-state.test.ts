import test from "node:test";
import assert from "node:assert/strict";
import { withGroup, type MacAccess } from "../src/settings/mac-settings-state.ts";

const both: MacAccess = { commands: true, screen: true };

test("switching one group keeps the other", () => {
  assert.deepEqual(withGroup(both, "screen", false), { commands: true, screen: false });
  assert.deepEqual(withGroup(both, "commands", false), { commands: false, screen: true });
  assert.deepEqual(withGroup({ commands: false, screen: false }, "commands", true), { commands: true, screen: false });
});

import test from "node:test";
import assert from "node:assert/strict";
import { blockApp, unblockApp } from "../src/settings/privacy-state.ts";
import type { PrivacyShield } from "../src/settings/settings.ts";

const shield: PrivacyShield = { on: true, blocked: ["1Password", "Bitwarden"] };

test("blocking adds a trimmed name once", () => {
  assert.deepEqual(blockApp(shield, "  Signal ").blocked, ["1Password", "Bitwarden", "Signal"]);
  assert.equal(blockApp(shield, "bitwarden"), shield);
  assert.equal(blockApp(shield, "   "), shield);
});

test("unblocking removes only that app", () => {
  assert.deepEqual(unblockApp(shield, "1Password"), { on: true, blocked: ["Bitwarden"] });
  assert.deepEqual(unblockApp(shield, "Signal"), shield);
});

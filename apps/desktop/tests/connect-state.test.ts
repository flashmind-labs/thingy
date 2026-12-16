import test from "node:test";
import assert from "node:assert/strict";
import { canChange, readAddress, readAssistant } from "../src/connect/connect-state.ts";

const ID = "3b6a27bcceb6a42d62a3a8d02a6f0d73653215771de243a63ac048a18b59da29";

test("an address is taken with its prefix, bare or in a link", () => {
  const address = { kind: "address", address: `iroh:${ID}` };
  for (const typed of [`iroh:${ID}`, ID, `  ${ID.toUpperCase()}\n`, `thingy://assistant?address=iroh:${ID}`, `thingy://assistant?address=iroh%3A${ID}`, `thingy://assistant/?address=${ID}`]) {
    assert.deepEqual(readAddress(typed), address, typed);
  }
});

test("nothing typed is not an error, and anything else is invalid", () => {
  assert.deepEqual(readAddress("  "), { kind: "empty" });
  for (const typed of ["iroh:", "hello", `iroh:${ID.slice(1)}`, `iroh:${ID}0`, `iroh:${ID}@192.0.2.1:4433`, "https://example.com", "thingy://assistant", `thingy://assistant?key=${ID}`]) {
    assert.deepEqual(readAddress(typed), { kind: "invalid" }, typed);
  }
});

test("what Rust answers is read as an assistant or not at all", () => {
  assert.deepEqual(readAssistant({ address: null, source: null, key: ID }), { address: null, source: null, key: ID });
  assert.deepEqual(readAssistant({ address: `iroh:${ID}`, source: "saved", key: ID }), { address: `iroh:${ID}`, source: "saved", key: ID });
  assert.equal(readAssistant(null), null);
  assert.equal(readAssistant({ address: 7, key: ID }), null);
  assert.equal(readAssistant({ address: null }), null);
});

test("only the address the app was started with cannot be changed", () => {
  assert.equal(canChange({ address: "https://example.com", source: "started", key: ID }), false);
  for (const source of ["this-mac", "saved", "built", "local", null] as const) assert.equal(canChange({ address: source ? "https://example.com" : null, source, key: ID }), true);
});

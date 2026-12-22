import assert from "node:assert/strict";
import test from "node:test";
import { pageRequest } from "../src/lists/dashboard-page-state.ts";

test("pageRequest reads the requests a page may make", () => {
  assert.deepEqual(pageRequest({ kind: "thingy-ready" }), { kind: "thingy-ready" });
  assert.deepEqual(pageRequest({ kind: "thingy-data", call: 1, name: "inbox", tool: "other" }), { kind: "thingy-data", call: 1, name: "inbox" });
  assert.deepEqual(pageRequest({ kind: "thingy-json", call: 2, url: "https://example.com/a.json" }), { kind: "thingy-json", call: 2, url: "https://example.com/a.json" });
  assert.deepEqual(pageRequest({ kind: "thingy-open", url: "https://example.com" }), { kind: "thingy-open", url: "https://example.com" });
});

test("pageRequest drops everything else", () => {
  for (const message of [
    null,
    "thingy-ready",
    { kind: "send_prompt", text: "hi" },
    { kind: "thingy-data", call: "1", name: "inbox" },
    { kind: "thingy-data", call: 1 },
    { kind: "thingy-json", url: "https://example.com" },
    { kind: "thingy-open", url: "file:///etc/passwd" },
    { kind: "thingy-open", url: "javascript:alert(1)" },
  ]) assert.equal(pageRequest(message), null, JSON.stringify(message));
});

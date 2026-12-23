import test from "node:test";
import assert from "node:assert/strict";
import { logLine, usageName, type AgentLogEntry } from "../src/settings/usage-state.ts";

const entry: AgentLogEntry = { id: 1, at_ms: 0, agent: "memory_keeper", action: "memory_added", chat_id: "c1", chat_title: "Trip", chat_deleted: false, detail: null };

test("a line names its chat, and only a chat that is there can be opened", () => {
  assert.deepEqual(logLine(entry), { text: "Memory keeper added a memory after chat", chat: { kind: "open", id: "c1", title: "Trip" } });
  assert.deepEqual(logLine({ ...entry, chat_id: null, chat_title: null, chat_deleted: true }), { text: "Memory keeper added a memory after a deleted chat", chat: { kind: "deleted" } });
  assert.deepEqual(logLine({ ...entry, chat_id: null, chat_title: null }), { text: "Memory keeper added a memory", chat: { kind: "none" } });
  assert.equal(logLine({ ...entry, agent: "chat_titler", action: "chat_titled" }).text, "Chat titler titled chat");
});

test("calls from before agents were recorded are named by their job", () => {
  const totals = { calls: 1, input_tokens: 0, output_tokens: 0, cached_tokens: 0, cost: 0 };
  assert.equal(usageName({ agent: null, job: "helpers", totals }), "Earlier: Helpers");
  assert.equal(usageName({ agent: null, job: null, totals }), "Earlier calls");
  assert.equal(usageName({ agent: "log_merger", job: null, totals }), "Log merger");
});

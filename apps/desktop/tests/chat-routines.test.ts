import "./bar-env.ts";
import { describe, it } from "node:test";
import assert from "node:assert/strict";
import { routinesForChat } from "../src/center/chat-routines-state.ts";
import { isRunning, type Cron } from "../src/lists/routines.ts";

const cron = (over: Partial<Cron> = {}): Cron => ({
  id: "r1",
  label: "Check upload",
  prompt: "Check upload progress every hour.",
  schedule: "0 * * * *",
  enabled: true,
  created_at: "2026-12-21T10:00:00Z",
  run_once: false,
  last_run_at: null,
  next_run_at: "2026-12-21T12:00:00Z",
  chat_id: "chat-1",
  ...over,
});

describe("chat routines header state", () => {
  it("filters routines for the open chat with enabled routines first", () => {
    const list = [
      cron({ id: "other", chat_id: "chat-2" }),
      cron({ id: "paused", enabled: false, created_at: "2026-12-21T11:00:00Z" }),
      cron({ id: "active-old", enabled: true, created_at: "2026-12-21T09:00:00Z" }),
      cron({ id: "active-new", enabled: true, created_at: "2026-12-21T10:00:00Z" }),
    ];

    assert.deepEqual(routinesForChat(list, null), []);
    assert.deepEqual(
      routinesForChat(list, "chat-1").map(c => c.id),
      ["active-new", "active-old", "paused"],
    );
  });
});

describe("a routine's run", () => {
  it("is running while its chat has a run", () => {
    assert.equal(isRunning(cron(), ["chat-1"]), true);
    assert.equal(isRunning(cron(), ["chat-2"]), false);
    assert.equal(isRunning(cron({ chat_id: null }), ["chat-1"]), false);
  });
});

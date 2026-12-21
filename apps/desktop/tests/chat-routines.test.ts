import "./bar-env.ts";
import { describe, it } from "node:test";
import assert from "node:assert/strict";
import { nextRunText, pillForRoutines, routinesForChat } from "../src/center/chat-routines-state.ts";
import type { Cron } from "../src/lists/routines.ts";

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

  it("summarizes single, paused, and multiple routines for the header pill", () => {
    assert.deepEqual(pillForRoutines([]), { kind: "hidden" });

    const single = pillForRoutines([cron()]);
    assert.equal(single.kind, "shown");
    if (single.kind === "shown") {
      assert.equal(single.text, "Every hour");
      assert.equal(single.active, true);
      assert.equal(single.count, 1);
    }

    const paused = pillForRoutines([cron({ enabled: false })]);
    assert.equal(paused.kind, "shown");
    if (paused.kind === "shown") {
      assert.equal(paused.text, "Every hour · Paused");
      assert.equal(paused.active, false);
    }

    const mixed = pillForRoutines([cron({ id: "a", enabled: true }), cron({ id: "b", enabled: false })]);
    assert.equal(mixed.kind, "shown");
    if (mixed.kind === "shown") {
      assert.equal(mixed.text, "1 of 2 routines");
      assert.equal(mixed.active, true);
    }

    const allPaused = pillForRoutines([cron({ id: "a", enabled: false }), cron({ id: "b", enabled: false })]);
    assert.equal(allPaused.kind, "shown");
    if (allPaused.kind === "shown") {
      assert.equal(allPaused.text, "2 paused");
      assert.equal(allPaused.active, false);
    }
  });

  it("formats next run status for enabled and paused routines", () => {
    assert.equal(nextRunText({ enabled: false, next_run_at: "2026-12-21T12:00:00Z" }), "Paused");
    assert.equal(nextRunText({ enabled: true, next_run_at: null }), null);
    assert.match(nextRunText({ enabled: true, next_run_at: "2026-12-21T12:00:00Z" }) ?? "", /^Next: /);
  });
});

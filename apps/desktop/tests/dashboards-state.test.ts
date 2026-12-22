import assert from "node:assert/strict";
import test from "node:test";
import {
  removeDashboard,
  stripDashboardPrefix,
  turnsFromHistory,
  upsertDashboard,
  type Dashboard,
} from "../src/lists/dashboards-state.ts";

const board = (id: string, title: string, updated_at: string): Dashboard => ({
  id,
  title,
  description: "",
  source: 'root = Stack([Heading("Hi")])',
  format: "openui",
  chat_id: "chat-1",
  created_at: "2026-12-21T10:00:00Z",
  updated_at,
});

test("upsertDashboard replaces existing entries and keeps newest updated first", () => {
  const initial = [
    board("b1", "Older", "2026-12-21T10:00:00Z"),
    board("b2", "Newer", "2026-12-21T11:00:00Z"),
  ];
  const updated = upsertDashboard(initial, board("b1", "Older Updated", "2026-12-21T12:00:00Z"));
  assert.deepEqual(updated.map(b => [b.id, b.title]), [["b1", "Older Updated"], ["b2", "Newer"]]);

  const removed = removeDashboard(updated, "b1");
  assert.deepEqual(removed.map(b => b.id), ["b2"]);
});

test("turnsFromHistory strips dashboard prefixes and keeps assistant HTML", () => {
  const turns = turnsFromHistory([
    { role: "user", text: '[Dashboard "Auctions" (id: dash-1)]\nAdd a map' },
    { role: "assistant", steps: [{ kind: "thinking" }, { kind: "text", html: "<p>Done.</p>" }] },
    { role: "scheduled" },
  ]);
  assert.equal(stripDashboardPrefix('[Dashboard "A" (id: 1)]\nHello'), "Hello");
  assert.deepEqual(turns, [
    { id: "h-u-0", role: "user", text: "Add a map" },
    { id: "h-a-1", role: "assistant", html: "<p>Done.</p>" },
  ]);
});

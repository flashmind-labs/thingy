import test from "node:test";
import assert from "node:assert/strict";
import { groupHistory, parseVersion, versionNote, type MemoryVersion } from "../src/lists/memory-history-state.ts";

const version = (id: string, memory_id: string, extra: Partial<MemoryVersion> = {}): MemoryVersion => ({
  id, memory_id, content: id, at: null, kind: "person", replaced_at: null, reason: null, forgotten: false, ...extra,
});

test("versions go under the memory that replaced them, forgotten memories on their own", () => {
  const history = groupHistory([
    version("old-2", "live"),
    version("gone", "gone", { forgotten: true, reason: "Ana moved back" }),
    version("old-1", "live"),
    version("before-gone", "gone"),
  ]);

  assert.deepEqual(history.byMemory.get("live")?.map(v => v.id), ["old-2", "old-1"]);
  assert.equal(history.byMemory.has("gone"), false);
  assert.deepEqual(history.forgotten.map(f => [f.memory.id, f.earlier.map(v => v.id)]), [["gone", ["before-gone"]]]);
});

test("a version from the server is checked, and an unknown kind reads as null", () => {
  assert.equal(parseVersion({ id: "a" }), null);
  assert.equal(parseVersion(null), null);
  const parsed = parseVersion({ id: "a", memory_id: "b", content: "x", kind: "rumour", forgotten: true, reason: "wrong" });
  assert.deepEqual(parsed, { id: "a", memory_id: "b", content: "x", at: null, kind: null, replaced_at: null, reason: "wrong", forgotten: true });
});

test("a version's note says what happened and why", () => {
  assert.equal(versionNote(version("a", "b", { reason: "Ana moved" })), "Replaced: Ana moved");
  assert.equal(versionNote(version("a", "a", { forgotten: true })), "Forgotten");
  const at = new Date(2026, 8, 2, 15, 4).toISOString();
  assert.equal(versionNote(version("a", "b", { replaced_at: at })), "Replaced 2 Sep, 15:04");
});

import test from "node:test";
import assert from "node:assert/strict";
import { groupHistory, type MemoryVersion } from "../src/lists/memory-history-state.ts";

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

import { answers, calls } from "./bar-env.ts";
import test from "node:test";
import assert from "node:assert/strict";
import { S } from "../src/bar/core.ts";
import { GR, NR, R, grantKeys, pickGrant, routineKeys, suggestRoutineName, type Cron, type Grant } from "../src/lists/routines.ts";

const grant = (id: string): Grant => ({ id, routine_id: id, routine: id, app: "gmail", action: "Send email", fields: [], per_run: 1, expires_at: 0, created_at: 0, last_used_at: null });

test("Enter revokes the grant whose confirm row shows, not one clicked after", async () => {
  S.view = "grants";
  Object.assign(GR, { list: [grant("a"), grant("b")], sel: 0, mode: "confirm", error: "", loaded: true });
  pickGrant(1);
  grantKeys({ key: "Enter", preventDefault() {} } as KeyboardEvent, false);
  S.view = "chat";
  await new Promise(r => setImmediate(r));
  assert.deepEqual(calls.filter(c => c.cmd === "revoke_grant").map(c => c.args), [{ id: "a" }]);
});

test("Suggest a name fills in the server's name for the routine being edited", async () => {
  S.view = "chat";
  const routine: Cron = { id: "r1", label: "Remind me to water the plants on the b", prompt: "Remind me to water the plants on the balcony", schedule: "0 9 * * *", enabled: true, created_at: "", run_once: false, last_run_at: null, next_run_at: null, chat_id: null };
  Object.assign(NR, { edit: routine, label: routine.label, labelKey: 0, suggest: { kind: "idle" } });
  answers.suggest_cron_name = "Balcony plants";
  await suggestRoutineName();
  assert.deepEqual(calls.filter(c => c.cmd === "suggest_cron_name").map(c => c.args), [{ id: "r1" }]);
  assert.equal(NR.label, "Balcony plants");
  assert.equal(NR.labelKey, 1);
  assert.deepEqual(NR.suggest, { kind: "idle" });

  // Nothing to suggest for a routine not made yet.
  Object.assign(NR, { edit: null });
  await suggestRoutineName();
  assert.equal(calls.filter(c => c.cmd === "suggest_cron_name").length, 1);
});

test("Enter in the routines list opens the routine's dedicated chat", async () => {
  S.view = "routines";
  const routine: Cron = { id: "r2", label: "Evening digest", prompt: "Summarize mail", schedule: "0 18 * * *", enabled: true, created_at: "", run_once: false, last_run_at: null, next_run_at: null, chat_id: null };
  Object.assign(R, { list: [routine], sel: 0, mode: "list", error: "", loaded: true });
  answers.open_cron_chat = "chat-evening";
  routineKeys({ key: "Enter", preventDefault() {} } as KeyboardEvent, false);
  // Avoid mounting the bar's React tree in the stubbed DOM once openRecent runs.
  S.session = "chat-evening";
  S.view = "chat";
  await new Promise(r => setImmediate(r));
  assert.deepEqual(calls.filter(c => c.cmd === "open_cron_chat").map(c => c.args), [{ id: "r2" }]);
  assert.equal(routine.chat_id, "chat-evening");
});

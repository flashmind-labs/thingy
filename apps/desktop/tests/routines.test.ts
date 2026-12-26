import { answers, calls } from "./bar-env.ts";
import test from "node:test";
import assert from "node:assert/strict";
import { S } from "../src/bar/core.ts";
import { GR, R, grantKeys, pickGrant, routineFields, routineKeys, routineWhen, type Cron, type Grant } from "../src/lists/routines.ts";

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

test("an event routine says what starts it and keeps its schedule in the form", () => {
  assert.equal(routineWhen("event:mail"), "On new mail");
  assert.equal(routineWhen("*/15 * * * *"), "Every 15 minutes");
  assert.equal(routineWhen("0 */2 * * *"), "Every 2 hours");
  assert.equal(routineWhen("*/7 * * * *"), "*/7 * * * *");
  assert.equal(routineWhen("event:calendar_upcoming"), "Before a calendar event");
  assert.equal(routineWhen("event:something_new"), "On an app event");
  assert.deepEqual(routineFields("event:mail"), { repeat: "place" });
});

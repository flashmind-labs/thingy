import test from "node:test";
import assert from "node:assert/strict";
import { type Alert, completed, waiting, resolved, alertIds, badge, bellLabel, find, markRead, rows, subLine, unreadCount, unreadIds, without } from "../src/center/notices-state.ts";

const alert = (id: string, over: Partial<Alert> = {}): Alert => ({ session_id: id, title: `Title ${id}`, source: "Apps", text: `Text ${id}`, read: false, at: 1_760_000_000_000, ...over });

test("alerts list newest first, and none before the server answers", () => {
  assert.deepEqual(rows([alert("a", { at: 1 }), alert("b", { at: 3 }), alert("c", { at: 2 })]).map(i => i.id), ["b", "c", "a"]);
  assert.deepEqual(rows(null), []);
});

test("the badge counts what is unread and clears when it is read", () => {
  const list = rows([alert("a"), alert("b"), alert("c", { read: true })]);
  assert.equal(unreadCount(list), 2);
  assert.equal(badge(list), "2");
  assert.equal(bellLabel(list), "Notifications, 2 unread");
  assert.deepEqual(unreadIds(list).sort(), ["a", "b"]);
  const read = markRead(list, ["a", "b"]);
  assert.equal(unreadCount(read), 0);
  assert.equal(badge(read), "");
  assert.equal(bellLabel(read), "Notifications");
  // The list it came from is not changed.
  assert.equal(unreadCount(list), 2);
});

test("the badge stops counting at 9", () => {
  const many = rows(Array.from({ length: 12 }, (_, i) => alert(String(i))));
  assert.equal(badge(many), "9+");
});

test("dismissing leaves the others", () => {
  const list = rows([alert("a"), alert("b"), alert("c")]);
  assert.deepEqual(without(list, ["b"]).map(i => i.id).sort(), ["a", "c"]);
  assert.deepEqual(without(list, list.map(i => i.id)), []);
  assert.equal(without(list, ["gone"]).length, 3);
});

test("an opened alert is found while the list has it", () => {
  const list = rows([alert("a"), alert("b")]);
  assert.equal(find(list, "b")?.text, "Text b");
  assert.equal(find(without(list, ["b"]), "b"), null);
  assert.equal(find(list, null), null);
});

test("a row says where it came from and when", () => {
  assert.equal(subLine(rows([alert("a", { source: "Places" })])[0], "4 min"), "Places · 4 min");
});

test("only background replies enter the bell and only alerts go to the server", () => {
  const chat = { id: "c", title: "Trip" };
  const alerts = rows([alert("a")]);
  assert.equal(completed(alerts, chat, "c"), alerts);
  const list = completed(alerts, chat, "other");
  assert.equal(badge(list), "2");
  assert.deepEqual(alertIds(list, unreadIds(list)), ["a"]);
  const refreshed = rows(null, markRead(list, ["c"]));
  assert.equal(badge(refreshed), "");
  const again = completed(refreshed, chat, null);
  assert.deepEqual(unreadIds(again), ["c"]);
  assert.equal(again.length, 1);
});

test("waiting prompts enter the bell when out of the chat and clear when resolved", () => {
  const alerts = rows([alert("a")]);
  const prompt = { id: "c", title: "Trip", reason: "input" as const };
  assert.equal(waiting(alerts, prompt, "c"), alerts);

  const list = waiting(alerts, prompt, "other");
  assert.equal(find(list, "c")?.kind, "waiting");
  assert.equal(find(list, "c")?.source, "Input needed");
  assert.equal(badge(list), "2");
  assert.deepEqual(alertIds(list, unreadIds(list)), ["a"]);

  const kept = rows([alert("a")], list);
  assert.equal(find(kept, "c")?.kind, "waiting");

  const updated = waiting(kept, { id: "c", title: "Trip", reason: "secret" }, null);
  assert.equal(find(updated, "c")?.source, "Secret needed");
  assert.equal(updated.length, 2);

  const cleared = resolved(updated, "c");
  assert.equal(find(cleared, "c"), null);
  assert.equal(cleared.length, 1);

  const done = completed(updated, { id: "c", title: "Trip" }, null);
  assert.equal(find(done, "c")?.kind, "chat");
  assert.equal(find(done, "c")?.source, "Reply ready");
  assert.equal(resolved(done, "c"), done);
  assert.equal(resolved(done, "a"), done);
});

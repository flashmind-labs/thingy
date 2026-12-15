import test from "node:test";
import assert from "node:assert/strict";
import { asked, caption, readView, type View } from "../src/orb/orb-state.ts";

const view = (over: Partial<View>): View => ({
  phase: "holding", words: "", line: null, step: null, speaking: false, title: null, finishing: false, drive: true, ...over,
});

test("a view comes from the native event and anything else is dropped", () => {
  const read = readView({ kind: "view", phase: "speaking", words: "", line: "Done.", step: null, speaking: true, title: null, finishing: false, drive: true, prev: null });
  assert.deepEqual(read, view({ phase: "speaking", line: "Done.", speaking: true }));
  assert.equal(readView({ phase: "dancing", words: "" }), null);
  assert.equal(readView(null), null);
  // An app older than drive sends no `drive`.
  assert.equal(readView({ phase: "listening", words: "" })?.drive, false);
});

test("the caption follows listening, working and answering", () => {
  assert.equal(caption(view({ words: "" })), null);
  assert.deepEqual(caption(view({ words: "open  safari" })), { kind: "words", text: "open safari" });
  assert.deepEqual(caption(view({ phase: "thinking", words: "", step: "Looking at the Mac" })), { kind: "step", text: "Looking at the Mac" });
  assert.deepEqual(caption(view({ phase: "speaking", line: "Safari is open.", step: "Looking at the Mac" })), { kind: "reply", text: "Safari is open." });
  // A turn started early works while the words still come.
  assert.deepEqual(caption(view({ phase: "holding", step: "On the Mac: open Safari" })), { kind: "step", text: "On the Mac: open Safari" });
  // A voice note shows its own title instead.
  assert.equal(caption(view({ phase: "speaking", line: "Hi", title: "Anna" })), null);
  const long = caption(view({ words: "word ".repeat(80) }));
  assert.ok(long && long.text.length <= 160 && long.text.endsWith("…"));
});

test("the Mac asks to be used for the goal, other apps ask their action", () => {
  const mac = asked({ query_id: "q", app: "Mac", action: "use your Mac", fields: [{ label: "For", value: "add milk to my list" }, { label: "First step", value: "open Notes" }] });
  assert.equal(mac.title, "Use your Mac for: add milk to my list?");
  assert.deepEqual(mac.fields, [{ label: "First step", value: "open Notes" }]);
  assert.equal(asked({ query_id: "q", app: "Mac", action: "use your Mac", fields: [] }).title, "Use your Mac?");
  const mail = asked({ query_id: "q", app: "Gmail", action: "send an email", fields: [{ label: "To", value: "anna@example.com" }] });
  assert.equal(mail.title, "Send an email?");
  assert.equal(mail.fields.length, 1);
});

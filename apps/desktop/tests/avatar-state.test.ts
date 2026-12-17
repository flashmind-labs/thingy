import test from "node:test";
import assert from "node:assert/strict";
import { asked, caption, face, readCorner, readView, readWork, readWorkPlace, replyDone, type Scene, type View } from "../src/avatar/avatar-state.ts";
import { FRONT } from "../src/overlay/overlay-state.ts";

const view = (over: Partial<View>): View => ({
  phase: "holding", hold_only: false, words: "", line: null, step: null, speaking: false, title: null, finishing: false, ...over,
});

test("a view comes from the native event and anything else is dropped", () => {
  const read = readView({ kind: "view", phase: "speaking", words: "", line: "Done.", step: null, speaking: true, title: null, finishing: false, prev: null });
  assert.deepEqual(read, view({ phase: "speaking", line: "Done.", speaking: true }));
  assert.equal(readView({ phase: "listening", words: "", hold_only: true })?.hold_only, true);
  assert.equal(readView({ phase: "dancing", words: "" }), null);
  assert.equal(readView(null), null);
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

test("a reply written without its voice streams by the avatar and stays once live mode listens again", () => {
  assert.deepEqual(caption(view({ phase: "thinking", line: "GitHub is" })), { kind: "reply", text: "GitHub is" });
  const after = view({ phase: "listening", line: "GitHub is open." });
  assert.deepEqual(caption(after), { kind: "reply", text: "GitHub is open." });
  assert.equal(replyDone(after), true);
  assert.equal(replyDone(view({ phase: "thinking", line: "GitHub is" })), false);
  // What the user says next takes its place.
  assert.deepEqual(caption(view({ phase: "listening", line: "GitHub is open.", words: "thanks" })), { kind: "words", text: "thanks" });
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

const scene = (over: Partial<Scene>): Scene => ({ view: null, goal: null, place: FRONT, tucked: false, bar: false, docked: false, asking: false, ...over });

test("at rest the robot idles with nothing beside it", () => {
  assert.deepEqual(face(scene({})), { mood: "idle", chip: null, shape: "robot", cards: true, say: true, pill: false });
});

test("the robot listens while the user talks, and waits between holds of push to talk", () => {
  assert.equal(face(scene({ view: view({ phase: "holding" }) })).mood, "listening");
  assert.equal(face(scene({ view: view({ phase: "listening" }) })).mood, "listening");
  assert.equal(face(scene({ view: view({ phase: "listening", hold_only: true }) })).mood, "idle");
});

test("working, its chip says the step, or that it thinks or waits", () => {
  assert.deepEqual(face(scene({ view: view({ phase: "thinking", step: "Filing 3 emails in Mail" }) })), { mood: "working", chip: "Filing 3 emails in Mail", shape: "robot", cards: true, say: true, pill: false });
  assert.equal(face(scene({ view: view({ phase: "thinking" }) })).chip, "Thinking");
  assert.deepEqual(face(scene({ view: view({ phase: "waiting" }) })), { mood: "working", chip: "Waiting for you", shape: "robot", cards: true, say: true, pill: false });
  // An early turn at work while the user still talks.
  assert.equal(face(scene({ view: view({ phase: "listening", step: "Looking at the Mac" }) })).chip, "Looking at the Mac");
  const long = face(scene({ view: view({ phase: "thinking", step: "step ".repeat(30) }) })).chip;
  assert.ok(long && long.length <= 48 && long.endsWith("…"));
});

test("using the Mac outside live mode, the chip says the goal", () => {
  assert.deepEqual(face(scene({ goal: "Move the downloads to Archive" })), { mood: "working", chip: "Move the downloads to Archive", shape: "robot", cards: true, say: true, pill: false });
});

test("speaking, the mouth follows Thingy's voice and the reply shows in the caption, not the chip", () => {
  assert.deepEqual(face(scene({ view: view({ phase: "speaking", line: "Done.", speaking: true }) })), { mood: "speaking", chip: null, shape: "robot", cards: true, say: true, pill: false });
  assert.equal(face(scene({ view: view({ phase: "thinking", speaking: true }) })).mood, "speaking");
});

test("tucked away it is a tab until live mode, work or a card needs it", () => {
  assert.equal(face(scene({ tucked: true })).shape, "tab");
  assert.equal(face(scene({ tucked: true, view: view({ phase: "listening" }) })).shape, "robot");
  assert.equal(face(scene({ tucked: true, goal: "Open Notes" })).shape, "robot");
  assert.equal(face(scene({ tucked: true, asking: true })).shape, "robot");
});

test("with the bar up the robot keeps its face but the bar shows the chip and cards", () => {
  assert.deepEqual(face(scene({ bar: true, view: view({ phase: "thinking", step: "Reading mail" }) })), { mood: "working", chip: null, shape: "robot", cards: false, say: false, pill: false });
});

test("docked as the pill the robot keeps its face and cards, and the pill shows the words and the step", () => {
  assert.deepEqual(face(scene({ docked: true, view: view({ phase: "thinking", step: "Reading mail" }) })), { mood: "working", chip: null, shape: "robot", cards: true, say: false, pill: true });
  assert.equal(face(scene({ docked: true, view: view({ phase: "speaking", line: "Done.", speaking: true }) })).mood, "speaking");
});

test("live mode's pill stays with the avatar while the bar is up, and never shows out of live mode or for a voice note", () => {
  assert.equal(face(scene({ docked: true, bar: true, view: view({ phase: "listening", words: "What's on" }) })).pill, true);
  assert.equal(face(scene({ docked: true, view: null })).pill, false);
  assert.equal(face(scene({ docked: true, view: view({ phase: "speaking", title: "Anna" }) })).pill, false);
});

test("the corner and the work goal come from native events", () => {
  assert.deepEqual(readCorner({ side: "left", edge: "top" }), { side: "left", edge: "top" });
  assert.deepEqual(readCorner(null), { side: "right", edge: "bottom" });
  assert.equal(readWork({ kind: "begin", goal: "Open Notes" }, null), "Open Notes");
  assert.equal(readWork({ kind: "point", x: 1, y: 2 }, "Open Notes"), "Open Notes");
  assert.equal(readWork({ kind: "end" }, "Open Notes"), null);
  assert.match(readWork({ kind: "paused" }, "Open Notes") ?? "", /go on/);
});

test("the chip says when Thingy works in the background, and where", () => {
  const notes = { kind: "background", app: "Notes" } as const;
  assert.equal(face(scene({ goal: "Add milk", place: notes })).chip, "In the background in Notes · Add milk");
  assert.equal(face(scene({ goal: "Add milk" })).chip, "Add milk");
  assert.deepEqual(readWorkPlace({ kind: "place", place: { background: true, app: "Notes" } }, FRONT), notes);
  assert.deepEqual(readWorkPlace({ kind: "begin", goal: "x" }, notes), notes);
  assert.deepEqual(readWorkPlace({ kind: "end" }, notes), FRONT);
});

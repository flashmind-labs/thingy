import test from "node:test";
import assert from "node:assert/strict";
import { hears, island, leadFit, leadText, panelLines, plain, readPanelView, replyHint, replyKey, replyShownMs, rowLine, rowTime, toastMs, type PanelView, type Row } from "../src/avatar/pill-state.ts";

const view = (over: Partial<PanelView>): PanelView => ({
  phase: "listening", words: "", partial: "", steady: "", ready: true, line: null, step: null, step_app: null, reply: "", rows: [], progress: null, sounds: true, speaking: false, hold_only: false, finishing: false, title: null, ...over,
});

test("before anything is said the user's line says what to do", () => {
  assert.deepEqual(panelLines(view({}), ""), { mode: "listen", you: { kind: "hint", text: "Listening" }, thingy: { kind: "none" } });
  assert.deepEqual(panelLines(view({ hold_only: true }), "").you, { kind: "hint", text: "Hold Option to talk" });
  assert.equal(panelLines(view({ hold_only: true }), "").mode, "idle");
  assert.equal(panelLines(view({ phase: "holding", hold_only: true }), "").mode, "hold");
});

test("words still being heard show after the settled ones, apart", () => {
  assert.deepEqual(panelLines(view({ phase: "holding", partial: "what is" }), "").you, { kind: "hearing", words: "", partial: "what is" });
  assert.deepEqual(panelLines(view({ phase: "holding", words: "What is", partial: " the weather" }), "").you, { kind: "hearing", words: "What is", partial: " the weather" });
  assert.deepEqual(panelLines(view({ words: "What is the  weather?" }), "").you, { kind: "hearing", words: "What is the weather?", partial: "" });
});

test("once Option comes up with nothing heard yet, the user's line says it is sending", () => {
  assert.deepEqual(panelLines(view({ phase: "holding", finishing: true }), "earlier").you, { kind: "hint", text: "Sending…" });
  assert.deepEqual(panelLines(view({ phase: "holding", words: "open notes", finishing: true }), "").you, { kind: "hearing", words: "open notes", partial: "" });
});

test("once sent, the last thing said stays until the user talks again", () => {
  const sent = "What is on my calendar today?";
  assert.deepEqual(panelLines(view({ phase: "thinking" }), sent), { mode: "think", you: { kind: "said", text: sent }, thingy: { kind: "thinking" } });
  assert.deepEqual(panelLines(view({ line: "Two meetings." }), sent).you, { kind: "said", text: sent });
  assert.deepEqual(panelLines(view({ words: "and tomorrow" }), sent).you, { kind: "hearing", words: "and tomorrow", partial: "" });
});

test("the reply streams into Thingy's line as it is written, and stays once done", () => {
  assert.deepEqual(panelLines(view({ phase: "thinking", line: "You have" }), "x").thingy, { kind: "reply", text: "You have", streaming: true });
  assert.deepEqual(panelLines(view({ phase: "speaking", line: "You have two meetings.", speaking: true }), "x"), { mode: "speak", you: { kind: "said", text: "x" }, thingy: { kind: "reply", text: "You have two meetings.", streaming: true } });
  assert.deepEqual(panelLines(view({ line: "You have two meetings." }), "x").thingy, { kind: "reply", text: "You have two meetings.", streaming: false });
});

test("while Thingy acts its step shows as a status, and the reply's words take over", () => {
  assert.deepEqual(panelLines(view({ phase: "thinking", step: "Opening  Safari" }), "x").thingy, { kind: "step", text: "Opening Safari" });
  assert.deepEqual(panelLines(view({ phase: "thinking", line: "Looking", step: "Opening Safari" }), "x").thingy, { kind: "step", text: "Opening Safari" });
  // An early turn at work while the user still talks.
  assert.deepEqual(panelLines(view({ words: "and then", step: "Opening Safari" }), "x").thingy, { kind: "step", text: "Opening Safari" });
  assert.deepEqual(panelLines(view({ phase: "speaking", line: "Safari is open.", step: "Opening Safari" }), "x").thingy, { kind: "reply", text: "Safari is open.", streaming: true });
  assert.deepEqual(panelLines(view({ phase: "waiting" }), "x"), { mode: "wait", you: { kind: "said", text: "x" }, thingy: { kind: "waiting" } });
});

test("a long line keeps its newest words", () => {
  const long = panelLines(view({ phase: "thinking", line: `${"word ".repeat(100)}end.` }), "").thingy;
  assert.ok(long.kind === "reply" && long.text.length <= 400 && long.text.startsWith("…") && long.text.endsWith("end."));
  const heard = panelLines(view({ phase: "holding", words: "word ".repeat(100), partial: " still" }), "").you;
  assert.ok(heard.kind === "hearing" && heard.partial === " still" && heard.words.startsWith("…") && heard.words.length + heard.partial.length <= 400);
});

test("a voice note has no user line", () => {
  assert.deepEqual(panelLines(view({ phase: "speaking", line: "Hi from Anna", title: "Anna" }), "").you, { kind: "none" });
});

test("a view comes from the native event and anything else is dropped", () => {
  const read = readPanelView({ kind: "view", phase: "holding", words: "Hi", partial: " there", line: null, prev: null, step: null, speaking: false, hold_only: true, finishing: false, title: null, sheet: false });
  assert.deepEqual(read, view({ phase: "holding", words: "Hi", partial: " there", hold_only: true }));
  assert.equal(readPanelView({ phase: "listening", words: "" })?.partial, "");
  assert.equal(readPanelView({ phase: "dancing", words: "" }), null);
  assert.equal(readPanelView(null), null);
});

test("a failure stays up long enough to read", () => {
  assert.ok(toastMs(true) >= 5000);
  assert.ok(toastMs(false) < toastMs(true));
});

const row = (over: Partial<Row>): Row => ({
  kind: "event", title: "Design Review", subtitle: null, start: null, end: null, app: null, url: null, image: null, people: [], facts: [], ...over,
});
const UTC = { locale: "en-US", timeZone: "UTC", now: null };
/// Intl's thin and narrow spaces as plain ones.
const spaced = (text: string | undefined) => text?.replace(/[\u2009\u202f]/g, " ");

test("left of the notch the capsule says what goes on, and right of it the voice or the task's steps", () => {
  const top = (over: Partial<PanelView>, said = "", doing: string | null = null, gone: string | null = null) => island(panelLines(view(over), said), view(over), null, doing, gone);
  const bars = { kind: "bars", on: true };
  // Only listening: the robot with a lit dot, and the voice's bars.
  assert.deepEqual(top({}), { lead: { kind: "ready", on: true }, trail: bars, rows: [], reply: null });
  assert.deepEqual(top({ hold_only: true }).lead, { kind: "ready", on: false });
  // Until the microphone sends its first sound it says it is starting, with its bars flat.
  assert.deepEqual(top({ ready: false }), { lead: { kind: "starting" }, trail: { kind: "bars", on: false }, rows: [], reply: null });
  assert.equal(leadText({ kind: "starting" }), "Starting…");
  // Push to talk between holds is not starting: nothing listens yet anyway.
  assert.deepEqual(top({ ready: false, hold_only: true }).lead, { kind: "ready", on: false });
  // Words the guess kept as it grew read as settled; only the tail still changing is greyed.
  assert.deepEqual(top({ partial: "Open my GitHub notifica", steady: "Open my " }).lead, { kind: "hearing", words: "Open my", partial: " GitHub notifica" });
  assert.deepEqual(top({ words: "Hi.", partial: " open my mail", steady: " open my " }).lead, { kind: "hearing", words: "Hi. open my", partial: " mail" });
  assert.deepEqual(top({ partial: "Open my", steady: "Close " }).lead, { kind: "hearing", words: "", partial: "Open my" });
  // The words still being heard show greyed after the settled ones; a lone word still changing waits for more.
  assert.deepEqual(top({ words: "Open my GitHub", partial: " notifica" }).lead, { kind: "hearing", words: "Open my GitHub", partial: " notifica" });
  assert.deepEqual(top({ partial: "And" }).lead, { kind: "ready", on: true });
  assert.deepEqual(top({ words: "And" }).lead, { kind: "hearing", words: "And", partial: "" });
  const sent = "Open my GitHub notifications";
  assert.deepEqual(top({ phase: "thinking" }, sent).lead, { kind: "working", text: "Thinking", app: null });
  // At work on the Mac, it says what for: the strip at the top of the screen stays hidden behind it.
  assert.deepEqual(top({ phase: "thinking" }, sent, "Open Safari").lead, { kind: "working", text: "Open Safari", app: null });
  const step = top({ phase: "thinking", step: "Opening github.com", step_app: "github", progress: { done: 2, total: 3 } }, sent);
  assert.deepEqual(step.lead, { kind: "working", text: "Opening github.com", app: "github" });
  assert.deepEqual(step.trail, { kind: "progress", done: 2, total: 3 });
  assert.deepEqual(top({ phase: "thinking", step: "Opening github.com" }, sent).trail, bars);
  assert.deepEqual(top({ phase: "waiting" }, sent).lead, { kind: "waiting" });
  // Done: the reply on one line, and the rows it found, until it is dismissed.
  const rows = [row({})];
  const done = top({ line: "Done.", reply: "Opened, **62** notifications", rows }, sent);
  assert.deepEqual(done, { lead: { kind: "reply", text: "Opened, 62 notifications", streaming: false }, trail: bars, rows, reply: "Opened, 62 notifications|1" });
  assert.deepEqual(top({ line: "Done.", reply: "Opened, **62** notifications", rows }, sent, null, done.reply), { lead: { kind: "ready", on: true }, trail: bars, rows: [], reply: null });
  // Still written, the reply keeps every word so far.
  const words = `${"word ".repeat(40)}end.`;
  assert.deepEqual(top({ phase: "speaking", speaking: true, line: words }, sent).lead, { kind: "reply", text: words, streaming: true });
  // The user talking again takes the line back.
  assert.equal(top({ line: "Two meetings.", partial: "and tomorrow" }, sent).lead.kind, "hearing");
});

test("a toast takes the line, and one that says live mode stopped greys the capsule", () => {
  const lead = (text: string, bad: boolean, over: Partial<PanelView> = {}) => island(panelLines(view(over), ""), view(over), { text, bad }).lead;
  assert.deepEqual(lead("Out of model credits.", true), { kind: "toast", text: "Out of model credits.", bad: true });
  assert.deepEqual(lead("Stopped", false), { kind: "stopped", text: "Stopped" });
  assert.deepEqual(island(panelLines(view({}), ""), view({}), { text: "Cancelled", bad: false }).trail, { kind: "none" });
  assert.equal(lead("Stopped", false, { words: "hello there" }).kind, "hearing");
});

test("a reply reads as plain words", () => {
  assert.equal(plain("## Today\n- **Workout** at [1 PM](https://x.test)\n- `Design` review"), "Today Workout at 1 PM Design review");
});

test("rows say when they are, and how many guests an event has", () => {
  const review = row({ start: "2026-12-09T15:00:00Z", end: "2026-12-09T16:00:00Z", people: ["maya@example.com", "marcus@example.com", "thomas@example.com"] });
  assert.equal(spaced(rowLine(review, UTC)), "Wed, Dec 9 · 3:00 – 4:00 PM · 3 guests");
  assert.equal(rowLine(row({ start: "2026-12-10" }), UTC), "Thu, Dec 10");
  assert.equal(spaced(rowLine(review, { ...UTC, now: new Date("2026-12-09T08:00:00Z") })), "3:00 – 4:00 PM · 3 guests");
  assert.equal(spaced(rowLine(row({ kind: "mail", title: "Lease", subtitle: "Sam Lee", start: "2026-12-09T09:12:00Z" }), UTC)), "Sam Lee · Wed, Dec 9 · 9:12 AM");
  assert.equal(rowLine(row({ kind: "product", subtitle: "Shop · €49" }), UTC), "Shop · €49");
  const time = rowTime(review, UTC);
  assert.deepEqual(time && { time: spaced(time.time), day: time.day }, { time: "3:00 – 4:00 PM", day: "Wednesday, Dec 9 · 1h" });
  assert.deepEqual(rowTime(row({ start: "2026-12-10" }), UTC), { time: "All day", day: "Thursday, Dec 10" });
  assert.equal(rowTime(row({}), UTC), null);
});

test("a reply with rows stays longer, and its hint follows how the user talks", () => {
  assert.ok(replyShownMs(2) > replyShownMs(0));
  assert.equal(replyHint(true), "Hold Option to reply");
  assert.equal(replyHint(false), "Talk to reply");
  assert.notEqual(replyKey(view({ line: "x" })), replyKey(view({ line: "x", rows: [row({})] })));
});

test("rows come from the native event, and broken ones are dropped", () => {
  const read = readPanelView({ phase: "listening", words: "", rows: [{ kind: "event", title: "Gym", start: "2026-12-09", people: ["a", 3] }, { kind: "dance", title: "x" }, { kind: "mail" }] });
  assert.deepEqual(read?.rows, [row({ title: "Gym", start: "2026-12-09", people: ["a"] })]);
  assert.equal(read?.sounds, true);
  assert.equal(readPanelView({ phase: "listening", words: "", sounds: false, progress: { done: 1, total: 4 } })?.progress?.total, 4);
  assert.equal(readPanelView({ phase: "listening", words: "", progress: { done: 1, total: 0 } })?.progress, null);
});

test("live mode hears all the time it is on, while Thingy works and speaks too", () => {
  assert.equal(hears(view({})), true);
  assert.equal(hears(view({ phase: "thinking", step: "Opening Safari" })), true);
  assert.equal(hears(view({ phase: "speaking", speaking: true })), true);
  assert.equal(hears(view({ hold_only: true })), false);
  assert.equal(hears(view({ phase: "holding", hold_only: true })), true);
  assert.equal(hears(view({ phase: "speaking", title: "A note" })), false);
});

test("the lead's words stay on the line when they fit beside the notch, and show whole under it when not", () => {
  assert.equal(leadText({ kind: "ready", on: true }), null);
  assert.equal(leadText({ kind: "hearing", words: "Open my", partial: " mail" }), "Open my mail");
  assert.equal(leadText({ kind: "waiting" }), "Waiting for your OK");
  assert.equal(leadText({ kind: "reply", text: "Done.", streaming: false }), "Done.");

  // Measured, the width decides.
  assert.equal(leadFit("Opened, 62 notifications", 150), "row");
  assert.equal(leadFit("x", 260), "row");
  assert.equal(leadFit("Unliked the Polymarket post; it's back to 73 likes and the feed is as it was.", 261), "below");
  // Not measured yet, about as many characters as fit.
  assert.equal(leadFit("Opened, 62 notifications", null), "row");
  assert.equal(leadFit("I can see the feed posts, not their full text or who wrote them.", null), "below");
});

test("working in the background, the capsule says in which app", () => {
  const notes = { kind: "background", app: "Notes" } as const;
  const working = view({ phase: "thinking", step: "Typing the note" });
  assert.deepEqual(island(panelLines(working, ""), working, null, null, null, notes).lead, { kind: "working", text: "In the background in Notes · Typing the note", app: null });
  assert.deepEqual(island(panelLines(working, ""), working, null).lead, { kind: "working", text: "Typing the note", app: null });
});

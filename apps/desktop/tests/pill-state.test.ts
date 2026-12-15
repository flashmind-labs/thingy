import test from "node:test";
import assert from "node:assert/strict";
import { cardHint, cardShownMs, hears, island, panelLines, plain, readPanelView, rowLine, rowTime, toastMs, type PanelView, type Row } from "../src/avatar/pill-state.ts";

const view = (over: Partial<PanelView>): PanelView => ({
  phase: "listening", words: "", partial: "", line: null, step: null, step_app: null, reply: "", rows: [], speaking: false, hold_only: false, finishing: false, title: null, ...over,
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
const UTC = { locale: "en-US", timeZone: "UTC" };
/// Intl's thin and narrow spaces as plain ones.
const spaced = (text: string | undefined) => text?.replace(/[\u2009\u202f]/g, " ");

test("the capsule's status line says what Thingy does, and the card holds the dialogue", () => {
  const top = (over: Partial<PanelView>, said = "", doing: string | null = null) => island(panelLines(view(over), said), view(over), null, doing);
  // Only listening: the capsule alone, with no status and no card.
  assert.deepEqual(top({}), { status: null, card: null });
  // Hands-free, the words still being heard show greyed after the settled ones, on the card.
  assert.deepEqual(top({ words: "What's on", partial: " my calendar" }), { status: null, card: { kind: "hearing", words: "What's on", partial: " my calendar" } });
  const sent = "What's on my calendar today?";
  assert.deepEqual(top({ phase: "thinking" }, sent), { status: { kind: "step", text: "Thinking", app: null }, card: { kind: "said", text: sent } });
  assert.deepEqual(top({ phase: "thinking", step: "Checking your calendar", step_app: "googlecalendar" }, sent).status, { kind: "step", text: "Checking your calendar", app: "googlecalendar" });
  // At work on the Mac, the capsule says what for: the strip at the top of the screen stays hidden behind it.
  assert.deepEqual(top({ phase: "thinking" }, sent, "Open Safari").status, { kind: "step", text: "Open Safari", app: null });
  assert.deepEqual(top({ phase: "waiting" }, sent).status, { kind: "waiting" });
  // The reply takes the card, whole, with what the steps found.
  const rows = [row({})];
  assert.deepEqual(top({ phase: "speaking", speaking: true, line: "Two meetings.", reply: "You have **two** meetings. Two meetings.", rows }, sent),
    { status: null, card: { kind: "reply", text: "You have two meetings. Two meetings.", streaming: true, rows } });
  assert.deepEqual(top({ line: "Two meetings." }, sent).card, { kind: "reply", text: "Two meetings.", streaming: false, rows: [] });
  // The user talking again takes the card back.
  assert.deepEqual(top({ line: "Two meetings.", partial: "and tomorrow" }, sent).card, { kind: "hearing", words: "", partial: "and tomorrow" });
});

test("a toast takes the status line, and the user's words keep the card", () => {
  const failed = { text: "Out of model credits.", bad: true };
  const shown = island(panelLines(view({ words: "hello" }), ""), view({ words: "hello" }), failed);
  assert.deepEqual(shown.status, { kind: "toast", text: "Out of model credits.", bad: true });
  assert.equal(shown.card?.kind, "hearing");
});

test("a reply reads as plain words", () => {
  assert.equal(plain("## Today\n- **Workout** at [1 PM](https://x.test)\n- `Design` review"), "Today Workout at 1 PM Design review");
});

test("rows say when they are, and how many guests an event has", () => {
  const review = row({ start: "2026-12-09T15:00:00Z", end: "2026-12-09T16:00:00Z", people: ["maya@example.com", "marcus@example.com", "thomas@example.com"] });
  assert.equal(spaced(rowLine(review, UTC)), "Wed, Dec 9 · 3:00 – 4:00 PM · 3 guests");
  assert.equal(rowLine(row({ start: "2026-12-10" }), UTC), "Thu, Dec 10");
  assert.equal(spaced(rowLine(row({ kind: "mail", title: "Lease", subtitle: "Sam Lee", start: "2026-12-09T09:12:00Z" }), UTC)), "Sam Lee · Wed, Dec 9 · 9:12 AM");
  assert.equal(rowLine(row({ kind: "product", subtitle: "Shop · €49" }), UTC), "Shop · €49");
  const time = rowTime(review, UTC);
  assert.deepEqual(time && { time: spaced(time.time), day: time.day }, { time: "3:00 – 4:00 PM", day: "Wednesday, Dec 9 · 1h" });
  assert.deepEqual(rowTime(row({ start: "2026-12-10" }), UTC), { time: "All day", day: "Thursday, Dec 10" });
  assert.equal(rowTime(row({}), UTC), null);
});

test("a card with rows stays longer, and its hint follows how the user talks", () => {
  assert.ok(cardShownMs({ kind: "reply", text: "x", streaming: false, rows: [row({})] }) > cardShownMs({ kind: "reply", text: "x", streaming: false, rows: [] }));
  assert.equal(cardHint(true), "Hold Option to reply · Click to dismiss");
  assert.equal(cardHint(false), "Talk to reply · Click to dismiss");
});

test("rows come from the native event, and broken ones are dropped", () => {
  const read = readPanelView({ phase: "listening", words: "", rows: [{ kind: "event", title: "Gym", start: "2026-12-09", people: ["a", 3] }, { kind: "dance", title: "x" }, { kind: "mail" }] });
  assert.deepEqual(read?.rows, [row({ title: "Gym", start: "2026-12-09", people: ["a"] })]);
});

test("live mode hears all the time it is on, while Thingy works and speaks too", () => {
  assert.equal(hears(view({})), true);
  assert.equal(hears(view({ phase: "thinking", step: "Opening Safari" })), true);
  assert.equal(hears(view({ phase: "speaking", speaking: true })), true);
  assert.equal(hears(view({ hold_only: true })), false);
  assert.equal(hears(view({ phase: "holding", hold_only: true })), true);
  assert.equal(hears(view({ phase: "speaking", title: "A note" })), false);
});

import test from "node:test";
import assert from "node:assert/strict";
import { firstShown, liveCard, parseShownCard, savedCard, SHOWN_FIRST, shownRows } from "../src/chat/shown-state.ts";

const card = {
  emails: [
    { email: { app: "gmail", id: "18c1", account: null }, from: "Ada <ada@example.com>", subject: "Your invoice", date: "2026-12-18T08:30:00Z", snippet: "Attached is the invoice." },
    { email: { app: "fastmail", id: "M2", account: "u1" }, from: "Bob", subject: "", date: null, snippet: "" },
  ],
  files: [{ id: "f1", name: "invoice.pdf", mime: "application/pdf", size: 8 }],
};

test("a shown card parses its emails and files", () => {
  const parsed = parseShownCard(card);
  assert.ok(parsed);
  assert.deepEqual(parsed.emails[0]?.email, { app: "gmail", id: "18c1", account: null });
  assert.equal(parsed.emails[1]?.email.account, "u1");
  assert.deepEqual(parsed.files, card.files);
});

test("a row that does not parse is left out and the rest still show", () => {
  const parsed = parseShownCard({ emails: [{ email: { app: "pigeon", id: "x" } }, card.emails[0], "junk"], files: [{ name: "no id" }] });
  assert.equal(parsed?.emails.length, 1);
  assert.equal(parsed?.files.length, 0);
  assert.equal(parseShownCard(null), null);
  assert.equal(parseShownCard({ emails: [] }), null);
});

test("rows list the emails, then the files, with a subject even when the email has none", () => {
  const parsed = parseShownCard(card);
  assert.ok(parsed);
  const rows = shownRows(parsed, "en-GB");
  assert.deepEqual(rows.map(row => row.kind), ["email", "email", "file"]);
  const [first, second] = rows;
  assert.ok(first?.kind === "email" && second?.kind === "email");
  assert.equal(first.subject, "Your invoice");
  assert.notEqual(first.when, "");
  assert.equal(second.subject, "(no subject)");
  assert.equal(second.when, "");
});

test("a saved step and a live call name the card to fetch by the call's id", () => {
  assert.deepEqual(savedCard({ route: null, shown: "c1" }), { kind: "shown", callId: "c1" });
  assert.deepEqual(savedCard({ route: "c2", shown: null }), { kind: "route", callId: "c2" });
  assert.equal(savedCard({ route: null, shown: null }), null);
  assert.deepEqual(liveCard("show", "c1", true), { kind: "shown", callId: "c1" });
  assert.deepEqual(liveCard("get_route", "c2", true), { kind: "route", callId: "c2" });
  assert.equal(liveCard("show", "c1", false), null);
  assert.equal(liveCard("show", null, true), null);
  assert.equal(liveCard("web_search", "c3", true), null);
});

test("a long card draws its first rows until the reader asks for all", () => {
  const rows = Array.from({ length: 300 }, (_, i) => i);
  assert.deepEqual(firstShown(rows, false), { shown: rows.slice(0, SHOWN_FIRST), hidden: 300 - SHOWN_FIRST });
  assert.deepEqual(firstShown(rows, true), { shown: rows, hidden: 0 });
  assert.deepEqual(firstShown(rows.slice(0, SHOWN_FIRST), false), { shown: rows.slice(0, SHOWN_FIRST), hidden: 0 });
});

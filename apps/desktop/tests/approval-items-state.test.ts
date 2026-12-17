import test from "node:test";
import assert from "node:assert/strict";
import { itemPage, layoutFields, pageStep, rangeLabel, turnPage } from "../src/chat/approval-items-state.ts";
import type { ApprovalField } from "../src/chat/approval-cards.ts";

const field = (label: string, value: string, item: number | null = null): ApprovalField => ({ label, value, item });
const emails = (count: number): ApprovalField[] => Array.from({ length: count }, (_, i) => [
  field("Subject", `Sample subject ${i + 1}`, i + 1),
  field("From", `sender${i + 1}@example.com`, i + 1),
]).flat();

test("each item's fields become one row between the card's own fields", () => {
  const layout = layoutFields([field("Folder", "Receipts"), field("Items", "8"), ...emails(2), field("Received", "Today", 2), field("And", "6 more")]);
  assert.deepEqual(layout.head.map(f => f.label), ["Folder", "Items"]);
  assert.deepEqual(layout.tail.map(f => f.value), ["6 more"]);
  assert.equal(layout.items.length, 2);
  const [first, second] = layout.items;
  assert.equal(first?.main.value, "Sample subject 1");
  assert.equal(first?.secondary?.value, "sender1@example.com");
  assert.deepEqual(first?.details, []);
  assert.deepEqual(second?.details.map(f => f.value), ["Today"]);
});

test("a card without items reads as one list, as from an older server", () => {
  const fields = [field("To", "sam@example.com"), field("Subject", "Hello")];
  const layout = layoutFields(fields);
  assert.deepEqual(layout.head, fields);
  assert.deepEqual(layout.items, []);
  assert.deepEqual(layout.tail, []);
});

test("an item with one field has no second line", () => {
  const [item] = layoutFields([field("Title", "Plan the trip", 1)]).items;
  assert.equal(item?.secondary, null);
});

test("three items or fewer show without paging", () => {
  assert.equal(itemPage(layoutFields(emails(3)).items, 0).kind, "all");
  assert.equal(itemPage(layoutFields(emails(2)).items, 4).shown.length, 2);
});

test("more than three items page three at a time, kept within the pages", () => {
  const items = layoutFields(emails(8)).items;
  const first = itemPage(items, 0);
  assert.ok(first.kind === "paged");
  assert.equal(rangeLabel(first), "1-3 of 8");
  assert.deepEqual(first.shown.map(i => i.key), [1, 2, 3]);
  const last = itemPage(items, turnPage(turnPage(0, 1, 8), 1, 8));
  assert.ok(last.kind === "paged");
  assert.equal(rangeLabel(last), "7-8 of 8");
  assert.equal(last.pages, 3);
  assert.equal(turnPage(2, 1, 8), 2);
  assert.equal(turnPage(0, -1, 8), 0);
  const lone = itemPage(layoutFields(emails(7)).items, 2);
  assert.ok(lone.kind === "paged");
  assert.equal(rangeLabel(lone), "7 of 7");
});

test("the left and right arrows turn the page and other keys do nothing", () => {
  assert.equal(pageStep("ArrowLeft"), -1);
  assert.equal(pageStep("ArrowRight"), 1);
  assert.equal(pageStep("ArrowDown"), 0);
  assert.equal(pageStep("Enter"), 0);
});

test("every item of a big batch can be paged to, with what is left said under the list", () => {
  const six = itemPage(layoutFields(emails(6)).items, 1);
  assert.ok(six.kind === "paged");
  assert.equal(rangeLabel(six), "4-6 of 6");
  const layout = layoutFields([field("Messages", "150"), ...emails(100), field("And", "50 more")]);
  assert.equal(layout.items.length, 100);
  assert.deepEqual(layout.tail.map(f => `${f.label} ${f.value}`), ["And 50 more"]);
  const last = itemPage(layout.items, turnPage(0, 40, 100));
  assert.ok(last.kind === "paged");
  assert.equal(rangeLabel(last), "100 of 100");
});

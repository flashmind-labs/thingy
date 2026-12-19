import { answers, bar, calls } from "./chat-dom-env.ts";
import test from "node:test";
import assert from "node:assert/strict";
import { act, createElement } from "react";
import { createRoot } from "react-dom/client";
import { ApprovalFields } from "../src/chat/approval-items-view.tsx";
import { closeReader } from "../src/chat/reader.ts";
import type { ApprovalField } from "../src/chat/approval-cards.ts";
import type { EmailRef, EmailView } from "../src/chat/reader-state.ts";

Object.defineProperty(globalThis, "IS_REACT_ACT_ENVIRONMENT", { value: true, configurable: true });

const ref: EmailRef = { app: "outlook", id: "AAMk1", account: null };
const fields: ApprovalField[] = [
  { label: "Destination", value: "archive", item: null, email: null },
  { label: "Subject", value: "December admin update", item: 1, email: ref },
  { label: "From", value: "Slack <no-reply@example.com>", item: 1, email: ref },
  { label: "Subject", value: "No email here", item: 2, email: null },
];
const read: EmailView = {
  subject: "December admin update", from: "Slack <no-reply@example.com>", to: "me@example.com", cc: "", date: "2026-12-01T09:30:00Z",
  body: { kind: "html", blocked: "<p>Hello</p>", shown: '<p>Hello<img src="https://example.com/p.gif"></p>', remote_images: true },
  attachments: [{ name: "agenda.pdf", mime: "application/pdf", size: 2048 }],
};

test("an email row opens the reader, which shows it in a shadow root", async () => {
  answers.read_email = read;
  const host = document.createElement("div");
  bar.append(host);
  const root = createRoot(host);
  await act(() => root.render(createElement(ApprovalFields, { fields })));

  const rows = host.querySelectorAll(".ditems li");
  assert.equal(rows.length, 2);
  const open = rows[0]?.querySelector<HTMLButtonElement>("button.dopen");
  assert.ok(open, "the email row is a button");
  assert.equal(rows[1]?.querySelector("button"), null, "a row with no email stays plain");

  await act(async () => { open.click(); });
  assert.deepEqual(calls.findLast(call => call.cmd === "read_email")?.args, { email: ref });
  const reader = bar.querySelector(".dreader");
  assert.ok(reader);
  assert.equal(reader.getAttribute("role"), "dialog");
  const mail = () => reader.querySelector(".rframe")?.shadowRoot ?? null;
  assert.equal(reader.querySelector("iframe"), null);
  assert.match(mail()?.textContent ?? "", /Hello/);
  assert.equal(mail()?.querySelector("img"), null);
  assert.equal(mail()?.adoptedStyleSheets.length, 2);
  assert.match(reader.textContent ?? "", /agenda\.pdf/);

  const show = [...reader.querySelectorAll("button")].find(button => button.textContent?.includes("Show images"));
  assert.ok(show);
  await act(async () => { show.click(); });
  assert.equal(mail()?.querySelector("img")?.getAttribute("src"), "https://example.com/p.gif");

  const link = window.document.createElement("a");
  link.href = "https://example.com/news";
  link.textContent = "news";
  mail()?.querySelector(".mail")?.append(link);
  await act(async () => { link.click(); });
  assert.deepEqual(calls.findLast(call => call.cmd === "open_url")?.args, { url: "https://example.com/news" });
  assert.ok(![...bar.querySelectorAll(".dreader button")].some(button => button.textContent?.includes("Show images")));

  await act(async () => { closeReader(); });
  assert.equal(bar.querySelector(".dreader"), null);
  await act(() => root.unmount());
  host.remove();
});

test("a double click opens the email once and closing gives focus back to its row", async () => {
  answers.read_email = read;
  const host = document.createElement("div");
  bar.append(host);
  const root = createRoot(host);
  await act(() => root.render(createElement(ApprovalFields, { fields })));
  const open = host.querySelector<HTMLButtonElement>(".ditems li button.dopen");
  assert.ok(open);
  const reads = () => calls.filter(call => call.cmd === "read_email").length;
  const before = reads();

  open.focus();
  await act(async () => {
    open.click();
    open.click();
    open.dispatchEvent(new window.MouseEvent("dblclick", { bubbles: true }));
  });
  assert.equal(bar.querySelectorAll(".dreader").length, 1);
  assert.equal(reads() - before, 1);

  await act(async () => { closeReader(); });
  assert.ok(document.activeElement === open, "focus is back on the row");
  await act(() => root.unmount());
  host.remove();
});

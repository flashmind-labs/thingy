// The script Thingy runs in Chrome's pages (src-tauri/src/desktop/page.js), run here in Chromium
// the way Chrome's `execute javascript` runs it: one expression whose value is a JSON string.
import { readFileSync } from "node:fs";
import { join } from "node:path";
import { expect, test, type Page } from "@playwright/test";

const SCRIPT = readFileSync(join(import.meta.dirname, "../../src-tauri/src/desktop/page.js"), "utf8");

interface Answer { title: string; url: string; text?: string; truncated?: boolean; detail?: string; error?: string }

async function ask(page: Page, request: object): Promise<Answer> {
  const printed: unknown = await page.evaluate(`${SCRIPT}(${JSON.stringify(request)})`);
  if (typeof printed !== "string") throw new Error("the script gave back no text");
  return JSON.parse(printed) as Answer;
}

/// Serves `html` at a real address, so links resolve as they do on a site.
async function load(page: Page, html: string) {
  await page.route("https://example.com/**", route => route.fulfill({ contentType: "text/html", body: html }));
  await page.goto("https://example.com/notifications");
}

const PAGE = `
  <title>Notifications</title>
  <h1>Inbox</h1>
  <p>You have <b>2</b> unread.</p>
  <ul>
    <li><a href="/ana/notes/pull/5">Fix the build</a> <span>ci failed</span></li>
    <li><a href="https://example.org/x" aria-label="Release notes">R</a></li>
  </ul>
  <div hidden><button>Hidden</button></div>
  <label for="q">Filter</label><input id="q" value="old">
  <input type="password" id="pw" value="secret">
  <button id="go" onclick="document.title = 'clicked ' + document.getElementById('q').value">Go</button>
  <form id="f" onsubmit="event.preventDefault(); document.title = 'sent ' + this.elements.s.value"><input name="s" placeholder="Search"></form>
  <div contenteditable="true" aria-label="Comment"></div>
  <script>window.seen = []; document.getElementById("q").addEventListener("input", e => window.seen.push(e.target.value));</script>
`;

test("a read lists the text and numbers every usable element, and the numbers stay", async ({ page }) => {
  await load(page, PAGE);
  const read = await ask(page, { op: "read", max_chars: 4000 });
  expect(read.title).toBe("Notifications");
  expect(read.text).toContain("# Inbox");
  expect(read.text).toContain("You have 2 unread.");
  expect(read.text).toMatch(/\[1\] link "Fix the build" \/ana\/notes\/pull\/5 ci failed/);
  expect(read.text).toContain('link "Release notes" https://example.org/x');
  expect(read.text).toContain('textbox "Filter" value="old"');
  expect(read.text).toContain('password value="(hidden)"');
  expect(read.text).not.toContain("secret");
  expect(read.text).not.toContain("Hidden");
  expect(read.truncated).toBe(false);

  // A second read keeps the numbers, and new elements get new ones.
  await page.evaluate(() => document.body.insertAdjacentHTML("afterbegin", "<button>New</button>"));
  const again = await ask(page, { op: "read", max_chars: 4000 });
  expect(again.text).toContain('[1] link "Fix the build"');
  expect(again.text).toMatch(/\[\d+\] button "New"/);
  expect(again.text).not.toContain('[1] button "New"');
});

test("a read stops at its budget and says so", async ({ page }) => {
  await load(page, `<p>${"word ".repeat(500)}</p>`);
  const read = await ask(page, { op: "read", max_chars: 100 });
  expect(read.truncated).toBe(true);
  expect(read.text?.length).toBeLessThanOrEqual(100);
});

test("typing reaches the page's listeners, clicking and Return act", async ({ page }) => {
  await load(page, PAGE);
  const read = await ask(page, { op: "read", max_chars: 4000 });
  const ref = (pattern: RegExp) => Number(pattern.exec(read.text ?? "")?.[1]);

  const typed = await ask(page, { op: "type", element: ref(/\[(\d+)\] textbox "Filter"/), text: "ci", submit: false });
  expect(typed.detail).toBe('Typed 2 characters in textbox "Filter".');
  expect(await page.evaluate(() => (window as unknown as { seen: string[] }).seen)).toEqual(["ci"]);

  await ask(page, { op: "click", element: ref(/\[(\d+)\] button "Go"/) });
  expect(await page.title()).toBe("clicked ci");

  await ask(page, { op: "type", element: ref(/\[(\d+)\] textbox "Search"/), text: "notes", submit: true });
  expect(await page.title()).toBe("sent notes");

  await ask(page, { op: "type", element: ref(/\[(\d+)\] textbox "Comment"/), text: "On it" });
  expect(await page.evaluate(() => document.querySelector("[contenteditable]")?.textContent)).toBe("On it");

  const password = await ask(page, { op: "type", element: ref(/\[(\d+)\] password/), text: "x" });
  expect(password.error).toContain("does not type passwords");
  const gone = await ask(page, { op: "click", element: 999 });
  expect(gone.error).toContain("no longer on the page");
});

test("a find numbers what a selector matches, with its text", async ({ page }) => {
  await load(page, PAGE);
  const found = await ask(page, { op: "find", selector: "li", max: 1 });
  expect(found.text).toMatch(/^\[\d+\] li "Fix the build ci failed"$/);
  expect(found.truncated).toBe(true);
  const bad = await ask(page, { op: "find", selector: "((", max: 5 });
  expect(bad.error).toBeTruthy();
});

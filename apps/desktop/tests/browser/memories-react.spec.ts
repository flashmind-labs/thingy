import { expect, test } from "@playwright/test";
import { openDesktop } from "./harness.ts";

test("memories search, navigation and edits preserve the active draft", async ({ page }) => {
  const memories = Array.from({ length: 100 }, (_, i) => ({ id: `memory-${i}`, content: `Memory ${i}`, category: "General", source: "user", updated: "2026-01-01", valid_from: null, valid_until: null, quote: null }));
  await openDesktop(page, { status: { link: "linked", signed_out: false, server: true, live: false, session: null }, list_memories: memories, list_memory_scopes: [], list_memory_reads: [] });
  await page.evaluate(() => window.__navigation.open("memories"));
  const list = page.getByRole("listbox", { name: "Memories" });
  await expect(list.getByText("Memory 0", { exact: true })).toBeVisible();
  await page.keyboard.press("ArrowDown");
  await expect(list.locator('[data-i="1"]')).toHaveAttribute("aria-selected", "true");
  await page.keyboard.press("Enter");
  const editor = page.getByRole("textbox", { name: "Memory", exact: true });
  await editor.fill("Changed memory");
  await editor.press("Enter");
  await expect(list.getByText("Changed memory", { exact: true })).toBeVisible();
  await expect.poll(() => page.evaluate(() => window.__navigation.calls().filter(call => call.command === "update_memory").length)).toBe(1);
  const search = page.getByPlaceholder("Search memories");
  await search.fill("Memory 99");
  await expect(list.getByText("Memory 99", { exact: true })).toBeVisible();
  await expect(page.locator("#mcount")).toHaveText("1 of 100");
});

const auditFacts = ["Ana joined Northwind last spring.", "Ana lives in Lisbon.", "The retreat is in Porto.", "I prefer a quiet room."];
const auditMemories = auditFacts.map((content, i) => ({
  content, id: String(i + 1), source: "learned", category: "General", updated: "2026-01-03",
  quote: i === 0 ? "She joined the company in May." : null, chat: "chat",
}));
const person = { id: "a", name: "Ana", kind: "person", aliases: [] };
const auditLinks = [
  { id: "2", subject: person, predicate: "lives in", object: { id: "l", kind: "place", name: "Lisbon", aliases: [] }, scope: "" },
  { id: "3", subject: null, predicate: "retreat", object: { id: "p", kind: "place", name: "Porto", aliases: [] }, scope: "project:example" },
];
const auditSetup = {
  list_memories: auditMemories, list_memory_scopes: [{ id: "3", scope: { kind: "project", name: "example" } }],
  list_memory_reads: [], list_memory_history: [], list_memory_audit: { links: auditLinks, reviewed: ["4"] },
};

const time = "2026-05-01T10:00:00Z";
const run = {
  id: "run", automatic: false, sources: true, status: "running", started: time, updated: time,
  source_reads: 1, source_unavailable: false, total: 3, relations: 1, observations: 0, skipped: 0, batches: 1,
  activity: [{ at: time, memory_id: "2", message: "Saved relationship" },
    { at: time, memory_id: null, message: "Searching Gmail" }],
};

test("improvement excludes reviews, requires source opt-in and follows a background run", async ({ page }) => {
  await openDesktop(page, { ...auditSetup, list_memory_improvements: [], start_memory_improvement: run });
  await page.evaluate(() => window.__navigation.open("memories"));
  const improve = page.getByRole("button", { name: "Improve", exact: true });
  await improve.click();
  const sources = page.getByRole("checkbox", { name: /connected email/ });
  await expect(sources).not.toBeChecked();
  await sources.check();
  await page.evaluate(value => window.__navigation.respond("list_memory_improvements", [value]), run);
  await page.getByRole("button", { name: "Improve memories" }).click();
  expect(await page.evaluate(() => window.__navigation.calls().find(c => c.command === "start_memory_improvement")?.args))
    .toMatchObject({ sources: true, ids: expect.arrayContaining(["1", "2", "3"]) });
  expect(await page.evaluate(() => window.__navigation.calls().find(c => c.command === "start_memory_improvement")?.args)).not.toMatchObject({ ids: expect.arrayContaining(["4"]) });
  await expect(page.getByText("1 of 3 processed")).toBeVisible();
  await page.getByText("View activity").click();
  await expect(page.getByText("Ana lives in Lisbon.", { exact: true })).toBeVisible();
  await expect(page.getByText("Manual · 1 connected search")).toBeVisible();
  const paused = { ...run, status: "paused" };
  await page.evaluate(value => {
    window.__navigation.respond("pause_memory_improvement", value);
    window.__navigation.respond("list_memory_improvements", [value]);
  }, paused);
  await page.getByRole("button", { name: "Pause after batch" }).click();
  await expect(page.getByRole("button", { name: "Resume" })).toBeVisible();
  expect(await page.evaluate(() => window.__navigation.calls().find(c => c.command === "pause_memory_improvement")?.args)).toEqual({ id: "run", paused: true });
  await page.getByRole("button", { name: "List", exact: true }).click();
  const completed = { ...run, status: "completed", folded: 1, pruned: 1, relations: 1, observations: 0, skipped: 0, can_undo: true, undone: false, activity: run.activity.slice(0, 1) };
  await page.evaluate(value => window.__navigation.respond("list_memory_improvements", [value]), completed);
  await improve.click();
  await expect(page.getByText("Completed", { exact: true })).toBeVisible();
  await expect(page.getByText("3 of 3 processed")).toBeVisible();
  await expect(page.getByText(/1 folded · 1 pruned/)).toBeVisible();
  await page.getByText("View activity").click();

  const undone = { ...completed, can_undo: false, undone: true };
  await page.evaluate(value => {
    window.__navigation.respond("undo_memory_improvement", value);
    window.__navigation.respond("list_memory_improvements", [value]);
  }, undone);
  await page.getByRole("button", { name: "Undo", exact: true }).click();
  expect(await page.evaluate(() => window.__navigation.calls().find(c => c.command === "undo_memory_improvement")?.args)).toEqual({ id: "run" });
  await expect(page.getByText(/Manual · 1 connected search · Undone/)).toBeVisible();
  await expect(page.getByRole("button", { name: "Undo", exact: true })).toHaveCount(0);
});

test("memories groups scopes and imports into compact dropdowns and keeps the graph readable", async ({ page }) => {
  const memories = [
    { id: "m1", content: "Works on Atlas", category: "Work", source: "learned", updated: "2026-01-04", valid_from: null, valid_until: null, quote: null },
    { id: "m2", content: "Deploys Atlas weekly", category: "Work", source: "learned", updated: "2026-01-03", valid_from: null, valid_until: null, quote: null },
    { id: "m3", content: "Prefers dark theme", category: "Preferences", source: "user", updated: "2026-01-02", valid_from: null, valid_until: null, quote: null },
    { id: "m4", content: "Dinner on Saturday", category: "Plans", source: "email", updated: "2026-01-01", valid_from: null, valid_until: null, quote: null },
  ];
  const alex = { id: "e-alex", name: "Alex", kind: "person", aliases: [] };
  const atlas = { id: "e-atlas", name: "Atlas", kind: "project", aliases: [] };
  const graphLinks = [
    { id: "m1", subject: alex, predicate: "works on", object: atlas, scope: "" },
    { id: "m2", subject: alex, predicate: "deploys", object: atlas, scope: "" },
    { id: "m3", subject: alex, predicate: "prefers dark theme", object: null, scope: "" },
  ];

  await openDesktop(page, {
    list_memories: memories,
    list_memory_scopes: [
      { id: "m1", scope: { kind: "project", name: "atlas" } },
      { id: "m2", scope: { kind: "project", name: "atlas" } },
      { id: "m4", scope: { kind: "account", app: "fastmail" } },
    ],
    list_memory_reads: [
      { id: "r1", source: "Google Calendar", finished_at: "2026-01-01T10:00:00Z", memories: ["m4"] },
    ],
    list_memory_history: [],
    list_memory_graph: graphLinks,
  });

  await page.evaluate(() => window.__navigation.open("memories"));
  const chips = page.locator("#mchips");
  // Scopes and imports stay inside dropdowns instead of inline pills.
  await expect(chips.getByRole("button", { name: "Everything" })).toBeVisible();
  await expect(chips.getByRole("button", { name: /You/ })).toBeVisible();
  await expect(chips.getByRole("button", { name: /Project atlas/ })).toHaveCount(0);

  await chips.getByRole("button", { name: /Scope/ }).click();
  const scopeFilter = page.getByRole("searchbox", { name: "Filter scopes" });
  await scopeFilter.fill("atlas");
  await page.getByRole("button", { name: /Project atlas/ }).click();
  await expect(page.locator("#mcount")).toHaveText("2 of 4");
  await chips.getByRole("button", { name: "Clear scope filter" }).click();
  await expect(page.locator("#mcount")).toHaveText("4");

  await chips.getByRole("button", { name: /Imports/ }).click();
  await page.getByRole("button", { name: /Google Calendar/ }).click();
  await expect(page.locator("#mcount")).toHaveText("1 of 4");

  // Graph hides single-fact leaves by default and collapses parallel links.
  await page.getByRole("button", { name: "Graph", exact: true }).click();
  await expect(page.getByText("2 entities · 1 link")).toBeVisible();
  const showFacts = page.getByRole("checkbox", { name: /Show facts \(1\)/ });
  await expect(showFacts).not.toBeChecked();
  await showFacts.check();
  await expect(page.getByText("3 nodes · 2 links")).toBeVisible();
});

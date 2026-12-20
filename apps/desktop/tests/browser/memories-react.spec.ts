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

test("long memory lists load later rows without replacing earlier rows", async ({ page }) => {
  const memories = Array.from({ length: 200 }, (_, i) => ({ id: `memory-${i}`, content: `Memory ${i}`, category: "General", source: "user", updated: "2026-01-01", valid_from: null, valid_until: null, quote: null }));
  await openDesktop(page, { status: { link: "linked", signed_out: false, server: true, live: false, session: null }, list_memories: memories, list_memory_scopes: [{ id: "memory-199", scope: { kind: "project", name: "Example" } }], list_memory_reads: [] });
  await page.evaluate(() => window.__navigation.open("memories"));
  const list = page.getByRole("listbox", { name: "Memories" });
  const first = list.locator('[data-i="0"]');
  await expect(first).toBeVisible();
  await first.evaluate(element => { element.dataset.identity = "kept"; });
  await list.evaluate(element => { element.scrollTop = element.scrollHeight; });
  await expect(list.getByText("Memory 199", { exact: true })).toBeVisible();
  await expect(first).toHaveAttribute("data-identity", "kept");
  await page.getByRole("button", { name: /Project Example/ }).click();
  await expect(page.locator("#mcount")).toHaveText("1 of 200");
  await expect(list.getByText("Memory 199", { exact: true })).toBeVisible();
});

test("memories sort newest first under day headers, arrows follow that order, and the choice is kept", async ({ page }) => {
  const memory = (id: string, at: string | null, updated: string) => ({ id, content: id, category: "General", source: "user", updated, valid_from: null, valid_until: null, quote: null, at, kind: null });
  const memories = [memory("Older", "2026-01-02T09:00:00Z", "2026-01-02"), memory("Undated fallback", null, "2026-01-05"), memory("Newest", "2026-01-08T15:00:00Z", "2026-01-08")];
  await openDesktop(page, { status: { link: "linked", signed_out: false, server: true, live: false, session: null }, list_memories: memories, list_memory_scopes: [], list_memory_reads: [] });
  await page.evaluate(() => window.__navigation.open("memories"));
  const list = page.getByRole("listbox", { name: "Memories" });
  await expect(list.locator('[data-i="0"]')).toContainText("Older");
  await page.getByLabel("Sort memories").selectOption("newest");
  await expect(list.locator('[data-i="0"]')).toContainText("Newest");
  await expect(list.locator('[data-i="1"]')).toContainText("Undated fallback");
  await expect(list.locator(".dsec").first()).toHaveText("8 Jan");
  await page.keyboard.press("ArrowDown");
  await expect(list.locator('[data-i="1"]')).toHaveAttribute("aria-selected", "true");
  expect(await page.evaluate(() => localStorage.getItem("thingy.memorySort"))).toBe("newest");
});

test("graph explores facts, sources, labels and duplicate entities", async ({ page }) => {
  const name = (id: string, name: string, kind: string) => ({ id, name, kind, aliases: [] });
  const ana = name("a", "Ana Rivera", "person"), other = name("b", "Ana R.", "person");
  const links = [
    { id: "1", subject: ana, predicate: "works at", object: name("c", "Northwind", "organization"), scope: "" },
    { id: "2", subject: ana, predicate: "lives in", object: name("d", "Lisbon", "place"), scope: "" },
    { id: "3", subject: ana, predicate: "food allergy", object: null, scope: "" },
    { id: "4", subject: other, predicate: "sister", object: null, scope: "" },
    { id: "5", subject: ana, predicate: "leads", object: name("p", "Orchard", "project"), scope: "" },
  ];
  const facts = ["Ana works at Northwind.", "Ana lives in Lisbon.", "Ana is allergic to peanuts.", "Ana R. is my sister.", "Ana leads the Orchard project."];
  await openDesktop(page, {
    list_memory_graph: links, list_memory_scopes: [], list_memory_reads: [],
    list_memories: facts.map((content, i) => ({ id: String(i + 1), content, category: "people", source: "learned", updated: "2026-01-03", valid_from: null, valid_until: null, quote: i === 1 ? "She moved to Lisbon." : null, chat: "chat" })),
    list_memory_history: [{ id: "old", memory_id: "2", content: "Ana lived in Porto.", forgotten: false }],
  });
  await page.evaluate(() => window.__navigation.open("memories"));
  await page.getByRole("button", { name: "Graph", exact: true }).click();
  const details = page.getByRole("complementary", { name: "Memory details" });
  await expect(details.getByRole("heading")).toHaveText("Ana Rivera");
  await expect(page.locator(".mg-canvas canvas").first()).toBeVisible();
  await expect(details.getByText("She moved to Lisbon.")).toBeVisible();
  await details.getByText("History", { exact: false }).first().click();
  await expect(details.getByText("Ana lived in Porto.")).toBeVisible();
  await page.getByRole("button", { name: "Full graph" }).click();
  await page.getByLabel("Search graph").fill("Lisbon");
  await page.locator(".mg-results").getByRole("button", { name: /Lisbon/ }).click();
  await expect(details.getByRole("heading")).toHaveText("Lisbon");
  await details.getByText("Edit label").click();
  await page.getByLabel("Relationship label").fill("based in");
  await page.getByLabel("Relationship label").press("Enter");
  await expect(details.getByText("based in")).toBeVisible();
  expect(await page.evaluate(() => window.__navigation.calls().find(c => c.command === "update_memory_relation")?.args)).toEqual({id:"2",previous:"lives in",predicate:"based in"});
  await details.getByRole("button", { name: "Ana Rivera" }).click();
  await details.getByText("Merge duplicate").click();
  await details.getByRole("combobox").selectOption("b");
  expect(await page.evaluate(() => window.__navigation.calls().some(c => c.command === "merge_memory_entities"))).toBe(false);
  await page.evaluate(value => window.__navigation.respond("list_memory_graph", value),links.map(l => l.id === "4" ? {...l,subject:ana} : l));
  await details.getByText("Confirm merge").click();
  await expect(details.getByText("Ana R. is my sister.")).toBeVisible();
  expect(await page.evaluate(() => window.__navigation.calls().find(c => c.command === "merge_memory_entities")?.args)).toEqual({source:"b",target:"a"});
  await page.keyboard.press("Escape");
  await expect(page.getByPlaceholder("Search memories")).toBeVisible();
});

test("graph handles older servers, empty indexes and refresh without losing the list", async ({ page }) => {
  await openDesktop(page, {list_memories: [{id:"m",content:"New memory",category:"people",source:"user",updated:"2026-01-03"}],
    list_memory_reads:[],list_memory_scopes:[]});
  await page.evaluate(() => window.__navigation.open("memories"));
  await page.getByPlaceholder("Search memories").fill("New");
  await page.getByRole("button", {name:"Graph",exact:true}).click();
  await expect(page.getByRole("alert")).toContainText("still use List");
  await page.evaluate(() => window.__navigation.respond("list_memory_graph",[]));
  await page.getByText("Refresh",{exact:true}).click();
  await expect(page.getByText(/Connections appear/)).toBeVisible();
  await page.getByRole("button",{name:"List",exact:true}).click();
  await expect(page.getByPlaceholder("Search memories")).toHaveValue("New");
  await expect(page.getByRole("listbox").getByRole("option")).toContainText("New memory");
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
  const completed = { ...run, status: "completed", observations: 1, skipped: 1, activity: run.activity.slice(0, 1) };
  await page.evaluate(value => window.__navigation.respond("list_memory_improvements", [value]), completed);
  await improve.click();
  await expect(page.getByText("Completed", { exact: true })).toBeVisible();
  await expect(page.getByText("3 of 3 processed")).toBeVisible();
  await page.getByText("View activity").click();
});

test("filtered improvement only sends matching memories and uses no connected sources by default", async ({ page }) => {
  await openDesktop(page, { ...auditSetup, list_memory_improvements: [], start_memory_improvement: run });
  await page.evaluate(() => window.__navigation.open("memories"));
  await page.getByPlaceholder("Search memories").fill("Porto");
  await page.getByRole("button", { name: "Improve", exact: true }).click();
  await expect(page.getByText("1 matching memory")).toBeVisible();
  await page.getByRole("button", { name: "Improve memories" }).click();
  expect(await page.evaluate(() => window.__navigation.calls().find(c => c.command === "start_memory_improvement")?.args)).toEqual({ ids: ["3"], sources: false });
});

test("a failed manual run stays visible during automatic work and can retry when idle", async ({ page }) => {
  const failed = { ...run, source_unavailable: true, status: "failed", activity: [{ at: time, message: "Batch failed", memory_id: null }] };
  const automatic = { ...run, automatic: true, sources: false, id: "auto", activity: [] };
  await openDesktop(page, { ...auditSetup, list_memory_improvements: [automatic, failed], pause_memory_improvement: run });
  await page.evaluate(() => window.__navigation.open("memories"));
  await page.getByRole("button", { name: "Improve", exact: true }).click();
  const retry = page.getByRole("button", { name: "Retry remaining" });
  await expect(retry).toBeDisabled();
  await expect(page.getByText(/Some connected sources were unavailable/)).toBeVisible();
  await expect(page.getByText("Batch failed", { exact: true }).first()).toBeVisible();
  await page.evaluate(value => window.__navigation.respond("list_memory_improvements", [value]), failed);
  await retry.click();
  expect(await page.evaluate(() => window.__navigation.calls().find(c => c.command === "pause_memory_improvement")?.args)).toEqual({ id: "run", paused: false });
});

test("an unavailable server never implies that work is complete", async ({ page }) => {
  await openDesktop(page, { ...auditSetup, list_memory_improvements: null });
  await page.evaluate(() => window.__navigation.open("memories"));
  await page.getByRole("button", { name: "Improve", exact: true }).click();
  await expect(page.getByRole("alert")).toContainText("Run status unavailable");
  await expect(page.getByRole("button", { name: "Improve memories" })).toHaveCount(0);
});

test("live progress fits a narrow window and updates without reopening Improve", async ({ page }) => {
  await page.setViewportSize({ width: 720, height: 660 });
  await openDesktop(page, { ...auditSetup, list_memory_improvements: [run] });
  await page.evaluate(() => window.__navigation.open("memories"));
  await page.getByRole("button", { name: "Improve", exact: true }).click();
  await expect(page.getByText("1 of 3 processed")).toBeVisible();
  await page.getByText("View activity").click();
  await expect(page.getByText("Saved relationship")).toBeVisible();
  expect(await page.locator(".mi-scroll").evaluate(el => el.scrollWidth <= el.clientWidth)).toBe(true);
  const completed = { ...run, status: "completed", observations: 2, activity: run.activity.slice(0, 1) };
  await page.evaluate(value => window.__navigation.respond("list_memory_improvements", [value]), completed);
  await expect(page.getByText("3 of 3 processed")).toBeVisible();
  await expect(page.getByText("Saved relationship")).toBeVisible();
  await expect(page.getByRole("button", { name: "Pause after batch" })).toHaveCount(0);
});

test("Improve restores saved counts offline and automatically reconnects to the same run", async ({ page }) => {
  await page.setViewportSize({ width: 990, height: 540 });
  const saved = { ...run, activity: [], total: 40, relations: 8, observations: 6, skipped: 2 };
  await openDesktop(page, { ...auditSetup, cached_memory_improvements: [saved],
    list_memory_improvements: [{ ...saved, relations: 12 }] });
  await page.evaluate(() => {
    window.__navigation.emit("server-reconnecting", true);
    window.__navigation.rejectOnce("list_memories");
    window.__navigation.open("memories");
  });
  await page.getByRole("button", { name: "Improve", exact: true }).click();
  await expect(page.getByRole("alert")).toContainText("Reconnecting");
  await expect(page.getByText("16 of 40 processed")).toBeVisible();
  await expect(page.getByText("Running", { exact: true })).toHaveCount(0);
  await expect(page.getByText(/works in the background/)).toHaveCount(0);
  await expect(page.getByText("View activity")).toHaveCount(0);
  const pause = page.getByRole("button", { name: "Pause after batch" });
  await expect(pause).toBeDisabled();
  await expect(page.getByText("Saved progress", { exact: true })).toBeVisible();
  await page.evaluate(() => {
    window.__navigation.emit("server-reconnecting", false);
    window.__navigation.emit("reconnected", null);
  });
  await expect(page.getByText("20 of 40 processed")).toBeVisible();
  await expect(page.getByRole("alert")).toHaveCount(0);
  await expect(pause).toBeEnabled();
  expect(await page.evaluate(() => window.__navigation.calls().some(c => c.command === "start_memory_improvement"))).toBe(false);
});

test("Improve keeps progress after a lost connection and allows an immediate retry", async ({ page }) => {
  await openDesktop(page, { ...auditSetup, list_memory_improvements: [run] });
  await page.evaluate(() => window.__navigation.open("memories"));
  await page.getByRole("button", { name: "Improve", exact: true }).click();
  await expect(page.getByText("Running", { exact: true })).toBeVisible();
  await page.evaluate(() => window.__navigation.rejectOnce("list_memory_improvements"));
  await expect(page.getByRole("alert")).toContainText("Live progress unavailable");
  await expect(page.locator(".server-reconnect")).toHaveCount(0);
  await expect(page.getByText("1 of 3 processed")).toBeVisible();
  await expect(page.getByText("Searching Gmail", { exact: true }).first()).not.toBeVisible();
  await page.evaluate(value => window.__navigation.respond("list_memory_improvements", [value]), { ...run, status: "completed", observations: 2 });
  await page.getByRole("button", { name: "Retry now" }).click();
  await expect(page.getByText("Completed", { exact: true })).toBeVisible();
  await expect(page.getByRole("alert")).toHaveCount(0);
});

test("slow memory details cannot block progress or report the agent disconnected", async ({ page }) => {
  await openDesktop(page, { ...auditSetup, list_memory_improvements: [run] });
  await page.evaluate(() => {
    window.__navigation.holdNext("list_memory_audit");
    window.__navigation.open("memories");
  });
  await page.getByRole("button", { name: "Improve", exact: true }).click();
  await expect(page.getByText("1 of 3 processed")).toBeVisible();
  await page.evaluate(value => window.__navigation.respond("list_memory_improvements", [value]), { ...run, observations: 1 });
  await expect(page.getByText("2 of 3 processed")).toBeVisible();
  await page.evaluate(() => {
    window.__navigation.rejectOnce("list_memory_audit");
    window.__navigation.release("list_memory_audit");
  });
  await expect(page.getByRole("alert")).toContainText("Could not load memory details");
  await expect(page.getByText("Running", { exact: true })).toBeVisible();
});

test("Improve times out a silent server, then accepts a fresh response without waiting for the old one", async ({ page }) => {
  await openDesktop(page, { ...auditSetup, list_memory_improvements: [run] });
  await page.evaluate(() => {
    window.__navigation.holdNext("list_memory_improvements");
    window.__navigation.open("memories");
  });
  await page.getByRole("button", { name: "Improve", exact: true }).click();
  await expect(page.getByText("Checking agent connection…")).toBeVisible();
  await expect(page.getByRole("alert")).toContainText("Live progress unavailable", { timeout: 9500 });
  await page.evaluate(() => window.__navigation.emit("reconnected", null));
  await expect(page.getByText("1 of 3 processed")).toBeVisible();
  await expect(page.getByRole("alert")).toHaveCount(0);
  await page.evaluate(() => {
    window.__navigation.respond("list_memory_improvements", []);
    window.__navigation.release("list_memory_improvements");
  });
  await expect(page.getByText("1 of 3 processed")).toBeVisible();
});

import { expect, test } from "@playwright/test";
import { openDesktop, openSettings } from "./harness.ts";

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

test("settings memory backend exports, imports, migrates safely with key removal and keeps Memories resilient under Honcho", async ({ page }) => {
  const nativeMemories = [
    { id: "m1", content: "Works on Thingy", category: "Work", source: "learned", updated: "2026-01-04", valid_from: null, valid_until: null, quote: null },
    { id: "m2", content: "Prefers oat milk", category: "Preferences", source: "user", updated: "2026-01-02", valid_from: null, valid_until: "2030-12-31", quote: null },
  ];
  const nativeBackend = {
    backend: "native",
    honcho_base_url: "https://api.honcho.dev",
    honcho_workspace_prefix: "thingy",
    honcho_save_messages: true,
    honcho_timeout_ms: 5000,
    honcho_max_cosine_distance: 0.65,
    honcho_has_key: false,
    honcho_key_last4: null,
  };
  const honchoBackend = {
    ...nativeBackend,
    backend: "honcho",
    honcho_base_url: "https://honcho.example.test",
    honcho_workspace_prefix: "team_mem",
    honcho_save_messages: false,
    honcho_has_key: true,
    honcho_key_last4: "4321",
  };
  const nativeWithKey = {
    ...honchoBackend,
    backend: "native",
  };
  const nativeCleared = {
    ...nativeWithKey,
    honcho_has_key: false,
    honcho_key_last4: null,
  };

  await openDesktop(page, {
    settings: {
      name: "build-box",
      version: "0.1",
      autostart: false,
      notice_voice: "off",
      send_on_pause: false,
      mac: false,
      mac_access: { commands: false, screen: false },
      show_avatar: true,
    },
    list_devices: { devices: [], server: "answered" },
    status: { link: "linked", signed_out: false, server: true, live: false, session: null },
    list_memories: nativeMemories,
    list_memory_scopes: [{ id: "m1", scope: { kind: "project", name: "thingy" } }],
    list_memory_reads: [],
    list_memory_history: [],
    get_memory_backend: nativeBackend,
    save_memory_export: { path: "Downloads/thingy-memories-native-2026-01-04.json", backend: "native", count: 2 },
    set_memory_backend: honchoBackend,
    copy_memories_from_backend: { imported: 2, skipped_duplicates: 0, omitted_metadata: 2 },
    import_memories: { imported: 1, skipped_duplicates: 1, omitted_metadata: 0 },
  });

  // Memories view shows List, Graph and Improve on Built-in, with no noisy Storage tab.
  await page.evaluate(() => window.__navigation.open("memories"));
  await expect(page.getByRole("button", { name: "Graph", exact: true })).toBeVisible();
  await expect(page.getByRole("button", { name: "Improve", exact: true })).toBeVisible();
  await expect(page.getByRole("button", { name: "Storage", exact: true })).toHaveCount(0);
  await expect(page.getByText("Prefers oat milk")).toBeVisible();

  // A transient reload failure on the SAME backend shows the error banner without wiping already-loaded items.
  await page.evaluate(() => window.__navigation.rejectWith("list_memories", "Temporary database timeout"));
  await page.evaluate(() => window.__navigation.open("memories"));
  await expect(page.getByText(/Temporary database timeout/)).toBeVisible();
  await expect(page.getByText("Prefers oat milk")).toBeVisible();
  await page.evaluate(() => window.__navigation.acceptAgain("list_memories"));

  // Open Settings > General > Memories.
  const sheet = await openSettings(page);
  const memGroup = sheet.getByRole("group", { name: "Memories" });
  await expect(memGroup.getByText("Memory backend", { exact: true })).toBeVisible();

  // Export JSON invokes save_memory_export (bypassing blob: navigation guard on desktop).
  await memGroup.getByRole("button", { name: "Export JSON", exact: true }).click();
  await expect(memGroup.getByText(/Exported 2 memories from Built-in to Downloads\/thingy-memories-native-2026-01-04\.json\./)).toBeVisible();
  expect(await page.evaluate(() => window.__navigation.calls().filter(c => c.command === "save_memory_export").length)).toBe(1);

  // Switch Built-in -> Honcho with "Copy memories from Built-in into Honcho after switching" checked,
  // while list_memories rejects on Honcho: Built-in memories MUST clear on backend switch (`Forget all…` hidden).
  await page.evaluate(() => window.__navigation.rejectWith("list_memories", "Honcho rejected the API key"));
  await memGroup.getByRole("radio", { name: "Honcho", exact: true }).click();
  await memGroup.getByLabel("Honcho API key").fill("mock-key-4321");
  await memGroup.getByLabel("Honcho base URL").fill("https://honcho.example.test");
  await memGroup.getByLabel("Workspace prefix").fill("team_mem");
  await memGroup.getByRole("checkbox", { name: /Sync redacted chat turns/ }).uncheck();
  const copyToHoncho = memGroup.getByRole("checkbox", { name: /Copy memories from Built-in into Honcho after switching/ });
  await copyToHoncho.check();

  await page.evaluate(next => window.__navigation.respond("get_memory_backend", next), honchoBackend);
  await memGroup.getByRole("button", { name: "Switch to Honcho", exact: true }).click();
  await expect(memGroup.getByText(/Switched to Honcho\. Copied from Built-in: 2 memories/)).toBeVisible();
  expect(await page.evaluate(() => window.__navigation.calls().find(c => c.command === "set_memory_backend")?.args)).toEqual({
    backend: "honcho",
    honcho_base_url: "https://honcho.example.test",
    honcho_workspace_prefix: "team_mem",
    honcho_save_messages: false,
    honcho_timeout_ms: null,
    honcho_max_cosine_distance: null,
    api_key: "mock-key-4321",
    clear_api_key: false,
  });
  expect(await page.evaluate(() => window.__navigation.calls().find(c => c.command === "copy_memories_from_backend")?.args)).toEqual({
    source: "native",
  });

  // Import JSON parses a portable export file and uploads >500 entries oldest-chunk-first
  // so Honcho's insertion timestamps preserve multi-chunk chronological recency.
  const fileInput = memGroup.getByLabel("Import memories JSON file");
  const largeExportMemories = Array.from({ length: 620 }, (_, i) => ({
    content: `Imported note #${i}`,
    scope: i === 0 ? { kind: "project", name: "thingy" } : { kind: "user" },
    at: i < 500 ? "2026-06-01T10:00:00Z" : "2024-01-01T10:00:00Z",
  }));
  await fileInput.setInputFiles({
    name: "backup.json",
    mimeType: "application/json",
    buffer: Buffer.from(JSON.stringify({
      version: 1,
      backend: "native",
      exported_at: "2026-01-05T10:00:00Z",
      memories: largeExportMemories,
    })),
  });
  await expect(memGroup.getByText(/Imported into Honcho: 2 memories \(2 duplicates skipped\)\./)).toBeVisible();
  const importBatches = await page.evaluate(() =>
    window.__navigation
      .calls()
      .filter(c => c.command === "import_memories")
      .map(c => {
        const list = (c.args as { memories: Array<{ content: string }> }).memories;
        return { len: list.length, first: list[0]?.content, last: list[list.length - 1]?.content };
      }),
  );
  expect(importBatches).toEqual([
    { len: 120, first: "Imported note #500", last: "Imported note #619" },
    { len: 500, first: "Imported note #0", last: "Imported note #499" },
  ]);

  // Close Settings and check Memories under Honcho while list_memories rejects:
  // Built-in memories were cleared on switch, and Graph, Improve and inline Edit stay hidden.
  await page.keyboard.press("Escape");
  await page.evaluate(() => window.__navigation.open("memories"));
  await expect(page.getByText(/Honcho rejected the API key/)).toBeVisible();
  await expect(page.getByText("Prefers oat milk")).toHaveCount(0);
  await expect(page.getByRole("button", { name: "Graph", exact: true })).toHaveCount(0);
  await expect(page.getByRole("button", { name: "Improve", exact: true })).toHaveCount(0);
  await expect(page.getByRole("button", { name: "Forget all…" })).toHaveCount(0);
  await page.evaluate(() => window.__navigation.acceptAgain("list_memories"));

  // Reopen Settings and switch Honcho -> Built-in with BOTH "Remove saved Honcho API key" and
  // "Copy memories from Honcho into Built-in after switching" checked: verifies key is cleared AFTER copy!
  const sheetAgain = await openSettings(page);
  const memGroupAgain = sheetAgain.getByRole("group", { name: "Memories" });
  await memGroupAgain.getByRole("radio", { name: "Built-in", exact: true }).click();
  await memGroupAgain.getByRole("checkbox", { name: /Remove saved Honcho API key/ }).check();
  await memGroupAgain.getByRole("checkbox", { name: /Copy memories from Honcho into Built-in after switching/ }).check();

  await page.evaluate(
    ([keepKey, cleared]) => {
      const baseInvoke = window.__TAURI__.core.invoke;
      window.__TAURI__.core.invoke = async <T>(called: string, args?: Record<string, unknown>) => {
        if (called === "set_memory_backend" && args?.backend === "native") {
          window.__navigation.respond("set_memory_backend", args.clear_api_key === true ? cleared : keepKey);
        }
        return baseInvoke<T>(called, args);
      };
    },
    [nativeWithKey, nativeCleared],
  );
  await memGroupAgain.getByRole("button", { name: "Switch to Built-in", exact: true }).click();
  await expect(memGroupAgain.getByText(/Switched to Built-in\. Copied from Honcho: 2 memories/)).toBeVisible();

  const sequence = await page.evaluate(() =>
    window.__navigation
      .calls()
      .filter(c => c.command === "set_memory_backend" || c.command === "copy_memories_from_backend")
      .slice(-3)
      .map(c => ({ command: c.command, args: c.args })),
  );
  expect(sequence[0]).toMatchObject({
    command: "set_memory_backend",
    args: { backend: "native", clear_api_key: false },
  });
  expect(sequence[1]).toEqual({
    command: "copy_memories_from_backend",
    args: { source: "honcho" },
  });
  expect(sequence[2]).toMatchObject({
    command: "set_memory_backend",
    args: { backend: "native", clear_api_key: true },
  });
});

test("memory backend offers Hindsight when the server has it, with editing and copy from the built-in store", async ({ page }) => {
  const native = {
    backend: "native",
    honcho_base_url: "https://api.honcho.dev",
    honcho_workspace_prefix: "thingy",
    honcho_save_messages: true,
    honcho_timeout_ms: 5000,
    honcho_max_cosine_distance: 0.65,
    honcho_has_key: false,
    honcho_key_last4: null,
    hindsight_available: true,
  };
  const hindsight = { ...native, backend: "hindsight" };

  await openDesktop(page, {
    settings: {
      name: "build-box",
      version: "0.1",
      autostart: false,
      notice_voice: "off",
      send_on_pause: false,
      mac: false,
      mac_access: { commands: false, screen: false },
      show_avatar: true,
    },
    list_devices: { devices: [], server: "answered" },
    status: { link: "linked", signed_out: false, server: true, live: false, session: null },
    list_memories: [{ id: "m1", content: "Prefers oat milk", category: "", source: "user", updated: "2026-01-02", valid_from: null, valid_until: null, quote: null }],
    list_memory_scopes: [],
    list_memory_reads: [],
    list_memory_history: [],
    get_memory_backend: native,
    set_memory_backend: hindsight,
    copy_memories_from_backend: { imported: 1, skipped_duplicates: 0, omitted_metadata: 0 },
  });

  const sheet = await openSettings(page);
  const memGroup = sheet.getByRole("group", { name: "Memories" });
  await memGroup.getByRole("radio", { name: "Hindsight", exact: true }).click();
  await memGroup.getByRole("checkbox", { name: /Copy memories from Built-in into Hindsight after switching/ }).check();
  await page.evaluate(next => window.__navigation.respond("get_memory_backend", next), hindsight);
  await memGroup.getByRole("button", { name: "Switch to Hindsight", exact: true }).click();
  await expect(memGroup.getByText(/Switched to Hindsight\. Copied from Built-in: 1 memory/)).toBeVisible();
  await expect(memGroup.getByRole("button", { name: "Copy from Built-in", exact: true })).toBeVisible();
  await expect(memGroup.getByRole("button", { name: "Copy from Honcho", exact: true })).toHaveCount(0);

  // Hindsight memories can be edited, but have no graph or improvement runs.
  await page.evaluate(() => window.__navigation.open("memories"));
  await expect(page.getByText("Prefers oat milk")).toBeVisible();
  await expect(page.getByRole("button", { name: "Graph", exact: true })).toHaveCount(0);
  await page.keyboard.press("Enter");
  await expect(page.locator("#mlist textarea")).toBeVisible();
});

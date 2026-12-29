import { expect, test, type Page } from "@playwright/test";
import { openDesktop } from "./harness.ts";

const linked = { link: "linked", signed_out: false, server: true, live: false, session: null };
const settings = { name: "build-box", version: "0.1", autostart: false, notice_voice: "off", send_on_pause: false };
const at = Date.UTC(2026, 11, 3, 12);
const routine = { id: "r1", label: "Front door", prompt: "Tell me", schedule: "event:listeners", enabled: true, created_at: "2026-12-03T12:00:00Z", run_once: false, last_run_at: null, next_run_at: null, chat_id: null };
const door = {
  id: "l1", name: "Doors", source: "WebSocket at stream.example.com", starts_for: "a change of /open for each /door", can_watch: true, routine_id: "r1", enabled: true, state: "connected", why: null,
  wakes_per_hour: 6, wakes_used: 4, waiting: 0, last_event_at: at,
};
const lift = { ...door, id: "l3", name: "Lift" };
const dog = {
  ...door, id: "l2", name: "Dog tracker", source: "Tractive at graph.tractive.com and channel.tractive.com", starts_for: "news of its low battery", can_watch: false, routine_id: "r2", enabled: false, state: "off",
  wakes_used: 0, last_event_at: null,
};
const base = { status: linked, settings, list_devices: { devices: [], server: "answered" }, list_crons: [routine], list_secrets: [] };

async function openListeners(page: Page) {
  await page.locator("#side").getByRole("button", { name: "Settings", exact: true }).click();
  const sheet = page.getByRole("dialog", { name: "Settings" });
  await sheet.getByRole("button", { name: /^Listeners/ }).click();
  return sheet;
}

const calls = (page: Page, command: string) => page.evaluate(name => window.__navigation.calls().filter(c => c.command === name).map(c => c.args), command);

test("the page shows how each listener is doing, and changes nothing", async ({ page }) => {
  await openDesktop(page, { ...base, list_listeners: [door, dog] });
  const sheet = await openListeners(page);
  const row = sheet.getByRole("group", { name: "Doors" }), pet = sheet.getByRole("group", { name: "Dog tracker" });
  await expect(row).toContainText("WebSocket at stream.example.com");
  await expect(row).toContainText("Starts Front door for a change of /open for each /door");
  await expect(row).toContainText("4 of 6 wakes this hour");
  await expect(pet).toContainText("No events yet");
  await expect(sheet).toContainText("Ask Thingy in a chat to add, change or stop one.");
  // Only the chat and the look at a stream are offered. The pet's routine is gone, and where a pet is stays hidden.
  await expect(row.getByRole("button")).toHaveCount(2);
  await expect(pet.getByRole("button")).toHaveCount(0);
  await expect(sheet.getByRole("group", { name: "Doors" }).getByRole("switch")).toHaveCount(0);
  await expect(sheet.getByRole("form")).toHaveCount(0);

  // The page reads again by itself, and says why one stopped.
  await page.evaluate(stopped => window.__navigation.respond("list_listeners", [stopped]), { ...door, state: "needs_user", why: "it refused the saved sign-in", waiting: 12 });
  await expect(row).toContainText("Stopped: it refused the saved sign-in");
  await expect(row).toContainText("12 events wait");
  await expect(pet).toHaveCount(0);
});

test("without listeners the page says how to get one", async ({ page }) => {
  await openDesktop(page, { ...base, list_listeners: [] });
  await expect(await openListeners(page)).toContainText("No listeners yet.");
});

test("a server without listeners has no page for them", async ({ page }) => {
  await openDesktop(page, { ...base, list_listeners: null });
  await page.locator("#side").getByRole("button", { name: "Settings", exact: true }).click();
  const sheet = page.getByRole("dialog", { name: "Settings" });
  await expect(sheet.getByRole("button", { name: /^Secrets/ })).toBeVisible();
  await expect(sheet.getByRole("button", { name: /^Listeners/ })).toHaveCount(0);
});

test("a stream is watched live, one at a time", async ({ page }) => {
  await openDesktop(page, { ...base, list_listeners: [door, lift] });
  const sheet = await openListeners(page);
  const row = sheet.getByRole("group", { name: "Doors" }), other = sheet.getByRole("group", { name: "Lift" });
  const live = row.getByRole("group", { name: "Live" });
  await row.getByRole("button", { name: "Watch live" }).click();
  await expect(live.getByRole("status")).toContainText("Connecting");
  const say = (event: unknown) => page.evaluate(said => {
    const channel = window.__navigation.calls().filter(call => call.command === "watch_listener").at(-1)?.args.onEvent as { onmessage(event: unknown): void };
    channel.onmessage(said);
  }, event);
  await say({ connected: {} });
  await expect(live.getByRole("status")).toContainText("Waiting for the first message");
  await say({ message: { text: '{"door":"front"}' } });
  await say({ message: { text: '{"door":"back"}' } });
  await expect(live.getByRole("status")).toContainText("2 messages");
  await expect(live.locator("pre")).toHaveText(['{"door":"back"}', '{"door":"front"}']);

  // Another one takes its place, and what the first still says is not shown there.
  await other.getByRole("button", { name: "Watch live" }).click();
  await expect(live).toHaveCount(0);
  expect((await calls(page, "watch_listener")).map(call => call.id)).toEqual(["l1", "l3"]);
  await say({ ended: { why: "it closed the connection" } });
  await expect(other.getByRole("status")).toContainText("Stopped: it closed the connection. 0 messages.");
  await other.getByRole("button", { name: "Stop watching" }).click();
  await expect(other.getByRole("group", { name: "Live" })).toHaveCount(0);
  expect(await calls(page, "stop_watching_listener")).toHaveLength(2);
});

test("a click on a listener opens the chat of its routine", async ({ page }) => {
  await openDesktop(page, {
    ...base, list_listeners: [door], open_cron_chat: "chat-door", open_session: [], session_agents: [], session_files: [], session_sources: [],
    list_sessions: [{ id: "chat-door", title: "Front door", pinned: false, updated_at: at, snippet: null }],
  });
  // Also when that chat is the one behind Settings.
  for (const click of ["text", "button"] as const) {
    const sheet = await openListeners(page);
    const row = sheet.getByRole("group", { name: "Doors" });
    await expect(row.getByRole("button", { name: "Open chat" })).toBeVisible();
    await (click === "text" ? row.getByText("Doors", { exact: true }) : row.getByRole("button", { name: "Open chat" })).click();
    await expect(sheet).toHaveCount(0);
    await expect(page.locator("#ask")).toBeVisible();
  }
  expect(await calls(page, "open_cron_chat")).toEqual([{ id: "r1" }, { id: "r1" }]);
  expect((await calls(page, "open_session")).map(call => call.id)).toContain("chat-door");
});

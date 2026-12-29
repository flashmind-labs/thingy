import { expect, test, type Page } from "@playwright/test";
import { openDesktop } from "./harness.ts";

const linked = { link: "linked", signed_out: false, server: true, live: false, session: null };
const settings = { name: "build-box", version: "0.1", autostart: false, notice_voice: "off", send_on_pause: false };
const at = Date.UTC(2026, 11, 3, 12);
const secret = (name: string) => ({ name, hosts: ["*.example.com"], created_at: at, updated_at: at, unreadable: false, always: [] });
const routine = { id: "r1", label: "Front door", prompt: "Tell me", schedule: "event:listeners", enabled: true, created_at: "2026-12-03T12:00:00Z", run_once: false, last_run_at: null, next_run_at: null, chat_id: null };
const noRules = { filter: [], on_change: null, id_field: null, include: [] };
const door = {
  id: "l1", name: "Doors", source: { http: { url: "https://stream.example.com/events?home=1", method: "get", format: "json_lines", auth: { bearer: { secret: "STREAM_KEY" } } } },
  rules: { ...noRules, filter: [{ field: "/room", op: "equals", value: "12" }], id_field: "/id" }, routine_id: "r1", enabled: true, state: "connected", why: null, wakes_per_hour: 6, wakes_used: 4, waiting: 0, last_event_at: at,
};
const dog = {
  id: "l2", name: "Dog tracker", source: { tractive: { email_secret: "PET_EMAIL", password_secret: "PET_PASSWORD", signals: ["low_battery", "charging"] } },
  rules: noRules, routine_id: "r2", enabled: false, state: "off", why: null, wakes_per_hour: 6, wakes_used: 0, waiting: 0, last_event_at: null,
};
const base = {
  status: linked, settings, list_devices: { devices: [], server: "answered" }, list_crons: [routine, { ...routine, id: "r9", label: "Morning mail", schedule: "0 8 * * *" }],
  list_secrets: [secret("STREAM_KEY"), secret("PET_EMAIL"), secret("PET_PASSWORD")],
};

async function openListeners(page: Page) {
  await page.locator("#side").getByRole("button", { name: "Settings", exact: true }).click();
  const sheet = page.getByRole("dialog", { name: "Settings" });
  await sheet.getByRole("button", { name: /^Listeners/ }).click();
  return sheet;
}

const calls = (page: Page, command: string) => page.evaluate(name => window.__navigation.calls().filter(c => c.command === name).map(c => c.args), command);

test("a Tractive listener is added off, with a new routine", async ({ page }) => {
  await openDesktop(page, { ...base, list_listeners: [], create_listener: dog });
  const sheet = await openListeners(page);
  const form = sheet.getByRole("form", { name: "Add a listener" });
  const add = form.getByRole("button", { name: "Add listener" });
  await form.getByLabel("Name").fill("Dog tracker");
  await form.getByRole("radio", { name: "Tractive" }).click();
  await add.click();
  await expect(form.getByRole("alert")).toHaveText("Pick a secret.");

  await form.getByLabel("Email").selectOption("PET_EMAIL");
  await form.getByLabel("Password").selectOption("PET_PASSWORD");
  await form.getByLabel("Charging").check();
  await add.click();
  await expect(form.getByRole("alert")).toHaveText("Say what Thingy should do.");
  expect(await calls(page, "create_listener")).toEqual([]);

  await form.getByLabel("What to do").fill("Tell me about the dog");
  await page.evaluate(added => window.__navigation.respond("list_listeners", [added]), dog);
  await add.click();
  await expect(form).toHaveCount(0);
  const row = sheet.getByRole("group", { name: "Dog tracker" });
  await expect(row).toContainText("No events yet");
  await expect(row.getByRole("switch")).toHaveAttribute("aria-checked", "false");
  expect(await calls(page, "create_listener")).toEqual([{ name: "Dog tracker", source: dog.source, rules: noRules, starts: { task: { task: "Tell me about the dog" } }, wakesPerHour: 6 }]);
});

test("a listener shows how it is doing, and is edited, turned off and deleted", async ({ page }) => {
  await openDesktop(page, { ...base, list_listeners: [door], update_listener: { ...door, name: "House doors" } });
  const sheet = await openListeners(page);
  const row = sheet.getByRole("group", { name: "Doors" });
  await expect(row).toContainText("HTTP stream at stream.example.com");
  await expect(row).toContainText("Starts Front door");
  await expect(row).toContainText("4 of 6 wakes this hour");
  await expect(row).not.toContainText("home=1");

  // The page reads again by itself, and says why one stopped.
  await page.evaluate(stopped => window.__navigation.respond("list_listeners", [stopped]), { ...door, state: "needs_user", why: "it refused the saved sign-in", waiting: 12 });
  await expect(row).toContainText("Stopped: it refused the saved sign-in");
  await expect(row).toContainText("12 events wait");

  // Text that looks like a number is quoted, so saving another part leaves the rules alone.
  await row.getByRole("button", { name: "Edit" }).click();
  await expect(row.getByLabel("Value 1")).toHaveValue('"12"');
  await expect(row.getByLabel("Then").getByRole("option", { name: "Start Morning mail" })).toHaveCount(0);
  await row.getByLabel("Name", { exact: true }).fill("House doors");
  await page.evaluate(renamed => window.__navigation.respond("list_listeners", [renamed]), { ...door, name: "House doors" });
  await row.getByRole("button", { name: "Save" }).click();
  const renamed = sheet.getByRole("group", { name: "House doors" });
  await renamed.getByRole("button", { name: "Edit" }).click();

  await renamed.getByRole("button", { name: "Add condition" }).click();
  await renamed.getByLabel("Field 2").fill("/level");
  await renamed.getByLabel("Comparison 2").selectOption("at_least");
  await renamed.getByLabel("Value 2").fill("high");
  await renamed.getByRole("button", { name: "Save" }).click();
  await expect(renamed.getByRole("alert")).toContainText("compare numbers");
  await renamed.getByLabel("Value 2").fill("3");
  await renamed.getByLabel("On change of").fill("/open, /level");
  await renamed.getByLabel("For each").fill("/door");
  await renamed.getByLabel("Wakes an hour").fill("100");
  await renamed.getByRole("button", { name: "Save" }).click();
  await expect(renamed.getByRole("alert")).toHaveText("Enter a number from 1 to 60.");
  await renamed.getByLabel("Wakes an hour").fill("12");
  await renamed.getByRole("button", { name: "Save" }).click();
  await expect(renamed.getByRole("form")).toHaveCount(0);
  await renamed.getByRole("switch").click();

  const same = { id: "l1", name: null, source: null, rules: null, starts: null, enabled: null, wakesPerHour: null };
  await expect.poll(() => calls(page, "update_listener")).toEqual([
    { ...same, name: "House doors" },
    { ...same, rules: { filter: [...door.rules.filter, { field: "/level", op: "at_least", value: 3 }], on_change: { fields: ["/open", "/level"], per: "/door" }, id_field: "/id", include: [] }, wakesPerHour: 12 },
    { ...same, enabled: false },
  ]);

  await renamed.getByRole("button", { name: "Delete" }).click();
  expect(await calls(page, "delete_listener")).toEqual([]);
  await page.evaluate(() => window.__navigation.respond("list_listeners", []));
  await renamed.getByRole("button", { name: "Delete" }).click();
  await expect(renamed).toHaveCount(0);
  expect(await calls(page, "delete_listener")).toEqual([{ id: "l1" }]);
});

test("a server's refusal is shown", async ({ page }) => {
  await openDesktop(page, { ...base, list_listeners: [dog] });
  const sheet = await openListeners(page);
  const row = sheet.getByRole("group", { name: "Dog tracker" });
  await page.evaluate(() => window.__navigation.rejectWith("update_listener", "The secret PET_EMAIL is not allowed for graph.tractive.com."));
  await row.getByRole("switch").click();
  await expect(row.getByRole("alert")).toContainText("not allowed for graph.tractive.com");
  await expect(row.getByRole("switch")).toHaveAttribute("aria-checked", "false");
});

test("a server without listeners has no page for them", async ({ page }) => {
  await openDesktop(page, { ...base, list_listeners: null });
  await page.locator("#side").getByRole("button", { name: "Settings", exact: true }).click();
  const sheet = page.getByRole("dialog", { name: "Settings" });
  await expect(sheet.getByRole("button", { name: /^Secrets/ })).toBeVisible();
  await expect(sheet.getByRole("button", { name: /^Listeners/ })).toHaveCount(0);
});

test("the live view shows what a stream sends, and its fields fill in the rules", async ({ page }) => {
  await openDesktop(page, { ...base, list_listeners: [], create_listener: door });
  const sheet = await openListeners(page);
  const form = sheet.getByRole("form", { name: "Add a listener" });
  const live = form.getByRole("group", { name: "Live view", exact: true });
  await live.getByRole("button", { name: "Listen now" }).click();
  await expect(form.getByRole("alert")).toContainText("https://");
  expect(await calls(page, "preview_listener")).toEqual([]);

  await form.getByLabel("Address").fill("https://stream.example.com/events");
  await live.getByRole("button", { name: "Listen now" }).click();
  await expect(live.getByRole("status")).toContainText("Connecting");
  const say = (event: unknown) => page.evaluate(said => {
    const channel = window.__navigation.calls().filter(call => call.command === "preview_listener").at(-1)?.args.onEvent as { onmessage(event: unknown): void };
    channel.onmessage(said);
  }, event);
  await say({ connected: {} });
  await expect(live.getByRole("status")).toContainText("Waiting for the first message");
  await say({ message: { text: JSON.stringify({ id: 1, door: { state: "open" }, room: "12" }) } });
  await say({ message: { text: JSON.stringify({ id: 2, door: { state: "shut" }, room: "12" }) } });
  await expect(live.getByRole("status")).toContainText("2 messages");

  const field = (path: string) => live.getByRole("group", { name: path });
  await expect(field("/door/state")).toContainText("shut");
  await expect(field("/door/state")).toContainText("2 values so far");
  await field("/room").getByRole("button", { name: "Only when" }).click();
  await field("/door/state").getByRole("button", { name: "On change" }).click();
  await field("/door/state").getByRole("button", { name: "Share" }).click();
  await field("/id").getByRole("button", { name: "Event id" }).click();
  await expect(form.getByLabel("Value 1")).toHaveValue('"12"');
  await expect(form.getByLabel("On change of")).toHaveValue("/door/state");
  await field("/id").getByRole("button", { name: "Event id" }).click();
  await expect(form.getByLabel("Event id", { exact: true })).toHaveValue("");

  await live.getByRole("button", { name: "Stop" }).click();
  await expect(live.getByRole("status")).toContainText("Stopped");
  expect((await calls(page, "stop_listener_preview")).length).toBeGreaterThan(0);

  await form.getByLabel("Name", { exact: true }).fill("Doors");
  await form.getByLabel("What to do").fill("Tell me");
  await form.getByRole("button", { name: "Add listener" }).click();
  await expect.poll(async () => (await calls(page, "create_listener")).map(call => call.rules)).toEqual([
    { filter: [{ field: "/room", op: "equals", value: "12" }], on_change: { fields: ["/door/state"], per: null }, id_field: null, include: ["/door/state"] },
  ]);
});

test("a WebSocket sends its messages in order, and keeps them when edited", async ({ page }) => {
  const login = '{"id":1,"method":"login","params":["{{STREAM_KEY}}"]}', watch = '{"id":2,"method":"subscribe"}';
  const socket = { ...door, name: "Chain", source: { websocket: { url: "wss://rpc.example.com/", auth: null, send: [login, watch] } } };
  await openDesktop(page, { ...base, list_listeners: [], create_listener: socket, update_listener: socket });
  const sheet = await openListeners(page);
  const form = sheet.getByRole("form", { name: "Add a listener" });
  await form.getByLabel("Name", { exact: true }).fill("Chain");
  await form.getByRole("radio", { name: "WebSocket" }).click();
  await form.getByLabel("Address").fill("wss://rpc.example.com/");
  await form.getByLabel("What to do").fill("Tell me");
  await form.getByLabel("Send first").fill(Array.from({ length: 11 }, () => watch).join("\n"));
  await form.getByRole("button", { name: "Add listener" }).click();
  await expect(form.getByRole("alert")).toHaveText("Send at most 10 messages.");

  await form.getByLabel("Send first").fill(`${login}\n\n ${watch}\n`);
  await page.evaluate(added => window.__navigation.respond("list_listeners", [added]), socket);
  await form.getByRole("button", { name: "Add listener" }).click();
  await expect.poll(async () => (await calls(page, "create_listener")).map(call => call.source)).toEqual([socket.source]);

  // Another part saved leaves them out of the request.
  const row = sheet.getByRole("group", { name: "Chain" });
  await row.getByRole("button", { name: "Edit" }).click();
  await expect(row.getByLabel("Send first")).toHaveValue(`${login}\n${watch}`);
  await row.getByLabel("Wakes an hour").fill("12");
  await row.getByRole("button", { name: "Save" }).click();
  await expect.poll(async () => (await calls(page, "update_listener")).map(call => [call.source, call.wakesPerHour])).toEqual([[null, 12]]);
});

import { expect, test, type Page } from "@playwright/test";
import { openDesktop } from "./harness.ts";

const base = { status: { link: "linked", signed_out: false, server: true, live: false, session: null }, settings: { name: "build-box", version: "0.1", autostart: false, notice_voice: "off", send_on_pause: false }, list_apps: [], list_mcp_servers: [] };
const none = { unavailable: null, networks: [] };
const home = { name: "home", state: "connected", machines: 0, can_invite: true, address: "thingy.home.ray", peers: [] };
const waiting = { name: "ef35da6a64792e15", state: "waiting_for_approval", machines: 0, can_invite: false, address: null, peers: [] };
const CODE = "7QmInviteCodeForOneMachine";

async function openApps(page: Page, rayfish: unknown, more: Record<string, unknown> = {}) {
  await openDesktop(page, { ...base, ...(rayfish === undefined ? {} : { get_rayfish: rayfish }), ...more });
  await page.locator("#side").getByRole("button", { name: "Settings", exact: true }).click();
  const settings = page.getByRole("dialog", { name: "Settings" });
  await settings.getByRole("button", { name: /^Apps/ }).click();
  return settings;
}

const sent = (page: Page, command: string) => page.evaluate(name => window.__navigation.calls().filter(call => call.command === name).map(call => call.args), command);
const answer = (page: Page, command: string, value: unknown) => page.evaluate(([name, reply]) => window.__navigation.respond(name as string, reply), [command, value] as const);

test("a network lists its machines under it", async ({ page }) => {
  const peers = [{ name: "laptop", address: "laptop.home.ray", state: "connected" }, { name: "nas", address: "nas.home.ray", state: "offline" }];
  const settings = await openApps(page, { ...none, networks: [{ ...home, machines: 2, peers }, waiting] });
  await settings.locator("[data-integration=rayfish]").click();

  const machines = settings.getByRole("list", { name: "Machines on home" }).getByRole("listitem");
  await expect(machines).toHaveCount(2);
  await expect(machines.nth(0)).toHaveText("laptoplaptop.home.rayConnected");
  await expect(machines.nth(1)).toHaveText("nasnas.home.rayOffline");
  await expect(settings.getByRole("list", { name: /^Machines on/ })).toHaveCount(1);
});

test("a network is created with an invite to share, joined, and left once confirmed", async ({ page }) => {
  const settings = await openApps(page, none, { create_rayfish_network: { ...none, networks: [home] }, invite_to_rayfish_network: { code: CODE, expires_secs: 604800 } });
  const row = settings.locator("[data-integration=rayfish]");
  await expect(row).toContainText("Reach MCP servers on your private networks");
  await expect(row.locator("img")).toHaveJSProperty("naturalWidth", 112);
  await row.click();
  await expect(settings.locator(".dset-crumbs").getByRole("img", { name: "Rayfish" })).toBeVisible();
  await expect(settings.locator(".dset-crumbs img")).toHaveJSProperty("naturalWidth", 112);
  await expect(settings.getByText("Rayfish", { exact: true })).toHaveCount(0);
  await expect(settings.getByRole("switch")).toHaveCount(0);

  await settings.getByRole("button", { name: "Create network" }).click();
  await settings.getByRole("textbox", { name: /Network name/ }).fill(" home ");
  await settings.getByRole("button", { name: "Create", exact: true }).click();
  await expect(settings.getByText(CODE)).toBeVisible();
  // The page reads the networks every few seconds, so what it reads changes only after the page did.
  await answer(page, "get_rayfish", { ...none, networks: [home] });
  expect(await sent(page, "create_rayfish_network")).toEqual([{ name: "home" }]);
  expect(await sent(page, "invite_to_rayfish_network")).toEqual([{ network: "home" }]);
  await expect(settings.locator("[data-network=home]")).toContainText("thingy.home.ray");
  await settings.getByRole("button", { name: "Done" }).click();
  await expect(settings.getByText(CODE)).toHaveCount(0);

  const both = { ...none, networks: [home, waiting] };
  await answer(page, "join_rayfish_network", both);
  await settings.getByRole("button", { name: "Join network" }).click();
  await settings.getByRole("textbox", { name: /Invite code/ }).fill(` ${CODE} `);
  await settings.getByRole("button", { name: "Join", exact: true }).click();
  await expect.poll(() => sent(page, "join_rayfish_network")).toEqual([{ code: CODE }]);
  await answer(page, "get_rayfish", both);
  const asked = settings.locator(`[data-network=${waiting.name}]`);
  await expect(asked).toContainText("ef35da6a");
  await expect(asked).toContainText("Waiting for approval");
  await expect(asked.getByRole("button")).toHaveCount(0);

  const listed = settings.locator("[data-network=home]");
  await listed.getByRole("button", { name: "Leave" }).click();
  await expect(listed).toContainText("may lose the only one that can invite");
  await listed.getByRole("button", { name: "Cancel" }).click();
  expect(await sent(page, "leave_rayfish_network")).toEqual([]);
  await answer(page, "leave_rayfish_network", none);
  await listed.getByRole("button", { name: "Leave" }).click();
  await listed.getByRole("button", { name: "Leave" }).click();
  await expect.poll(() => sent(page, "leave_rayfish_network")).toEqual([{ network: "home" }]);
  await answer(page, "get_rayfish", none);
  await expect(settings.getByText("No networks yet.", { exact: false })).toBeVisible();
});

test("the open page shows a machine that joined, and a refused code keeps the form", async ({ page }) => {
  const settings = await openApps(page, { ...none, networks: [home] });
  await settings.locator("[data-integration=rayfish]").click();
  await expect(settings.locator("[data-network=home]")).toContainText("no other machines yet");
  await answer(page, "get_rayfish", { ...none, networks: [{ ...home, machines: 1 }] });
  await expect(settings.locator("[data-network=home]")).toContainText("1 other machine", { timeout: 6000 });

  await page.evaluate(() => window.__navigation.rejectWith("join_rayfish_network", "That is not an invite code or a network key."));
  await settings.getByRole("button", { name: "Join network" }).click();
  await settings.getByRole("textbox", { name: /Invite code/ }).fill("nope");
  await settings.getByRole("button", { name: "Join", exact: true }).click();
  await expect(settings.getByRole("alert")).toContainText("not an invite code");
  await expect(settings.getByRole("textbox", { name: /Invite code/ })).toHaveValue("nope");
});

test("a server is added through Rayfish, and one already added can switch to it", async ({ page }) => {
  const nas = { id: "mcp_nas", name: "NAS", url: "http://nas.home.ray:8000/mcp", connected: true, sign_in: false, tools: [], icon_url: null, transport: { kind: "http", auth: { kind: "none" } }, process: null };
  const over = { ...nas, transport: { kind: "http", auth: { kind: "none" }, proxy: "Rayfish", rayfish: true } };
  const settings = await openApps(page, { ...none, networks: [home] }, { add_mcp_server_with: nas, list_mcp_tools: { tools: [] }, use_rayfish_for_mcp: over });
  await settings.getByRole("button", { name: "New connection" }).click();
  await settings.getByRole("textbox", { name: "Server URL" }).fill(nas.url);
  await settings.getByRole("textbox", { name: "Name" }).fill("NAS");
  await settings.getByRole("radio", { name: "Rayfish" }).click();
  await expect(settings.getByLabel("Proxy URL")).toHaveCount(0);
  await answer(page, "list_mcp_servers", [nas]);
  await settings.getByRole("button", { name: /Add server/ }).click();
  await expect.poll(() => sent(page, "add_mcp_server_with")).toEqual([{ name: "NAS", transport: { kind: "rayfish_http", url: nas.url, auth: { kind: "none" } } }]);

  await settings.locator("[data-mopen=mcp_nas]").click();
  await settings.getByRole("button", { name: "Add proxy" }).click();
  await settings.getByRole("radio", { name: "Rayfish" }).click();
  await settings.getByRole("button", { name: "Save and connect" }).click();
  await expect(settings.locator(".dserver-setting").filter({ hasText: "Proxy" })).toContainText("Rayfish");
  expect(await sent(page, "use_rayfish_for_mcp")).toEqual([{ id: "mcp_nas" }]);
});

test("the proxy choice sends a user with no network to join one, and is off with OAuth", async ({ page }) => {
  const settings = await openApps(page, none);
  await settings.getByRole("button", { name: "New connection" }).click();
  await settings.getByRole("radio", { name: "Rayfish" }).click();
  await settings.getByRole("combobox", { name: "Sign-in" }).selectOption("oauth");
  await expect(settings.getByRole("radio", { name: "Rayfish" })).toBeDisabled();
  await settings.getByRole("combobox", { name: "Sign-in" }).selectOption("none");
  await settings.getByRole("button", { name: "Join a network first" }).click();
  await expect(settings.getByRole("button", { name: "Join network" })).toBeVisible();
});

test("a server without Rayfish says so", async ({ page }) => {
  const settings = await openApps(page, { unavailable: "Rayfish is not part of this server.", networks: [] });
  const row = settings.locator("[data-integration=rayfish]");
  await expect(row).toContainText("not part of this server");
  await expect(row).not.toHaveAttribute("role", "button");
});

test("an older server shows nothing of Rayfish", async ({ page }) => {
  const settings = await openApps(page, null);
  await settings.getByRole("button", { name: "New connection" }).click();
  await expect(settings.getByRole("radio", { name: "Custom" })).toBeVisible();
  await expect(settings.getByRole("radio", { name: "Rayfish" })).toHaveCount(0);
  await expect(settings.locator("[data-integration=rayfish]")).toHaveCount(0);
});

test("Apps does not wait for Rayfish, and the open page follows it back up", async ({ page }) => {
  const settings = await openApps(page, { ...none, networks: [home] });
  await settings.locator("[data-integration=rayfish]").click();
  await expect(settings.locator("[data-network=home]")).toBeVisible();
  await answer(page, "get_rayfish", { unavailable: "Rayfish is starting. Try again in a moment.", networks: [] });
  await expect(settings.getByText("Rayfish is starting.", { exact: false })).toBeVisible({ timeout: 6000 });
  await expect(settings.getByRole("button", { name: "Create network" })).toHaveCount(0);
  await answer(page, "get_rayfish", { ...none, networks: [home] });
  await expect(settings.locator("[data-network=home]")).toBeVisible({ timeout: 6000 });

  await page.evaluate(() => window.__navigation.hold("get_rayfish"));
  await settings.getByRole("button", { name: "Back to Apps" }).click();
  await expect(settings.getByRole("button", { name: "New connection" })).toBeVisible();
  await page.evaluate(() => window.__navigation.release("get_rayfish"));
});

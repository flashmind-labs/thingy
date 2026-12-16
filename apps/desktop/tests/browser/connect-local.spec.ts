import { expect, test, type Page } from "@playwright/test";
import { openDesktop, pageErrors } from "./harness.ts";

const KEY = "ab".repeat(32);
const fresh = { link: "unlinked", signed_out: false, server: true, live: false, session: null, needs_address: true };
const linked = { link: "linked", signed_out: false, server: true, live: false, session: null, needs_address: false };
const local = (mode: "remote" | "this-mac", status: Record<string, unknown>, hasKey = false) => ({ available: true, mode, status, has_key: hasKey });
const called = (page: Page, command: string) => page.evaluate(name => window.__navigation.calls().filter(call => call.command === name).map(call => call.args), command);

test("connecting to a server comes first, and Run on this Mac takes a key and starts it", async ({ page }) => {
  const errors = pageErrors(page);
  await openDesktop(page, { status: fresh, assistant: { address: null, source: null, key: KEY }, local_server: local("remote", { state: "stopped" }) }, "simple");
  const connect = page.getByRole("dialog", { name: "Set up your assistant" });
  await expect(connect.getByRole("button", { name: "Connect to my server" })).toHaveAttribute("aria-pressed", "true");
  await expect(connect.getByRole("button", { name: "Create my assistant" })).toBeVisible();

  await connect.getByRole("button", { name: "Run on this Mac" }).click();
  await expect(connect.getByText("only while this Mac is awake")).toBeVisible();
  const start = connect.getByRole("button", { name: "Start", exact: true });
  await expect(start).toBeDisabled();
  await connect.getByLabel("Your OpenRouter key").fill("  sk-or-test  ");
  await start.click();

  await expect.poll(() => called(page, "run_on_this_mac")).toEqual([{ key: "sk-or-test" }]);
  await expect(connect).toHaveCount(0);
  expect(errors).toEqual([]);
});

test("a start that failed shows why and the server's last lines", async ({ page }) => {
  await openDesktop(page, { status: fresh, assistant: { address: null, source: null, key: KEY }, local_server: local("remote", { state: "stopped" }, true) }, "simple");
  const connect = page.getByRole("dialog", { name: "Set up your assistant" });
  await connect.getByRole("button", { name: "Run on this Mac" }).click();
  await page.evaluate(() => window.__navigation.hold("run_on_this_mac"));
  await connect.getByRole("button", { name: "Start", exact: true }).click();
  await page.evaluate(() => window.__navigation.emit("local-server", { state: "starting", step: "database" }));
  await expect(connect.locator("#localStatus")).toHaveText("Starting the database…");
  await page.evaluate(() => window.__navigation.emit("local-server", { state: "failed", message: "the database did not start", log: ["line one", "line two"] }));
  await expect(connect.locator("#localError")).toHaveText("the database did not start");
  await expect(connect.locator("#localLog")).toHaveText("line one\nline two");
});

test("Settings shows the server on this Mac and switches back to a server", async ({ page }) => {
  const settingsAnswer = { name: "build-box", version: "0.1", autostart: false, notice_voice: "off", send_on_pause: false };
  await openDesktop(page, { status: linked, settings: settingsAnswer, list_devices: { devices: [], server: "answered" }, assistant: { address: "iroh:x@127.0.0.1:4433", source: "this-mac", key: KEY }, local_server: local("this-mac", { state: "running" }, true) });
  await page.locator("#side").getByRole("button", { name: "Settings", exact: true }).click();
  const settings = page.getByRole("dialog", { name: "Settings" });
  await settings.getByRole("button", { name: "Thingy server", exact: true }).click();
  await expect(settings.locator("#localStatus")).toHaveText("Running on this Mac");
  await expect(settings.locator("#assistantNow")).toHaveText("The server on this Mac");
  await expect(settings.getByRole("button", { name: "Change…" })).toHaveCount(0);

  await settings.getByLabel("OpenRouter key for this Mac").fill("sk-or-new");
  await settings.getByRole("button", { name: "Save", exact: true }).click();
  await expect.poll(() => called(page, "set_local_key")).toEqual([{ key: "sk-or-new" }]);

  // No saved server: switching shows the connect screen.
  await page.evaluate(() => window.__navigation.respond("assistant", { address: null, source: null, key: "k" }));
  await settings.getByRole("button", { name: "Use my server" }).click();
  await expect.poll(() => called(page, "use_remote_server")).toHaveLength(1);
  await expect(page.getByRole("dialog", { name: "Set up your assistant" })).toBeVisible();
});

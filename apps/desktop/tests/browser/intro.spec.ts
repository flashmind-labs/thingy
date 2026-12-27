import { expect, test, type Page } from "@playwright/test";
import { openDesktop, pageErrors } from "./harness.ts";

const ADDRESS = `iroh:${"3b6a27bcceb6a42d62a3a8d02a6f0d73653215771de243a63ac048a18b59da29"}`;
const linked = { link: "linked", signed_out: false, server: true, live: false, session: null, needs_address: false };
const auth = { can_change: true, needs_setup: true, chatgpt_connected: false, chatgpt_email: null, chatgpt_plan: null, chatgpt_usage_url: "", openrouter_connected: false, openrouter_source: "none", embeddings_enabled: false };
const signedIn = { ...auth, needs_setup: false, chatgpt_connected: true };
const app = (slug: string, name: string, connected = false) => ({ slug, name, description: "", logo_url: null, connected, configured: true, kind: slug === "fastmail" ? "fastmail" : "composio", tool_count: null });
const none = { accessibility: false, screen_recording: false, full_disk: false, microphone: false };
const fresh = {
  status: { ...linked, link: "unlinked", needs_address: true }, assistant: { address: null, source: null, key: "ab".repeat(32) },
  provider_auth: auth, connect_provider_auth: signedIn, list_apps: [app("fastmail", "Fastmail"), app("notion", "Notion")],
  settings: { name: "build-box", version: "0.1", autostart: false, notice_voice: "off", send_on_pause: false, mac: true, mac_access: { commands: true, screen: false } },
  desktop_permissions: none,
};
const called = (page: Page, command: string) => page.evaluate(name => window.__navigation.calls().filter(call => call.command === name).map(call => call.args), command);
const step = (page: Page, name: string) => page.getByRole("dialog", { name });
const next = (page: Page, name = "Continue") => page.locator(".dintro").getByRole("button", { name, exact: true }).click();

async function connect(page: Page) {
  await page.getByLabel("Server address").fill(ADDRESS);
  await page.getByRole("button", { name: "Connect", exact: true }).click();
}

test("a new user connects a model and an app, sets up the Mac, tries the shortcut and lands in the first chat", async ({ page }) => {
  const errors = pageErrors(page);
  await openDesktop(page, fresh, "simple");
  await connect(page);

  const model = step(page, "Give Thingy a brain");
  await expect(model.getByRole("button", { name: "Continue" })).toBeDisabled();
  await page.evaluate(value => window.__navigation.respond("provider_auth", value), signedIn);
  await model.getByRole("button", { name: "Sign in ChatGPT" }).click();
  await expect(model.getByText("Loud and clear.")).toBeVisible();
  expect(await called(page, "connect_provider_auth")).toEqual([{ provider: "chat_gpt" }]);
  await next(page);

  // Only apps the introduction has an example for show.
  const apps = step(page, "Connect what you use");
  await expect(apps.getByText("Notion")).toHaveCount(0);
  await apps.getByRole("button", { name: "Allow", exact: true }).click();
  await expect(apps.getByText("Archived 17 emails.")).toBeVisible();
  await page.evaluate(value => window.__navigation.respond("list_apps", value), [app("fastmail", "Fastmail", true)]);
  await apps.getByRole("button", { name: "Connect Fastmail" }).click();
  await expect(apps.getByText("Connected", { exact: true })).toBeVisible();
  expect(await called(page, "connect_app")).toEqual([{ slug: "fastmail", kind: "fastmail", add: false }]);
  await next(page);

  const mac = step(page, "Let Thingy help on this Mac");
  await expect(mac.getByRole("switch", { name: "Run commands and use files" })).toBeChecked();
  await mac.getByRole("switch", { name: "See and control the screen" }).click();
  expect(await called(page, "set_mac_access")).toEqual([{ access: { commands: true, screen: true } }]);
  await mac.getByRole("button", { name: "Allow Accessibility" }).click();
  expect(await called(page, "desktop_open_settings")).toEqual([{ permission: "Accessibility" }]);
  await page.evaluate(value => window.__navigation.respond("desktop_permissions", value), { ...none, accessibility: true, screen_recording: true });
  await expect(mac.getByText("Done. I changed it in System Settings")).toBeVisible();
  await next(page);

  const shortcut = step(page, "Call Thingy from anywhere");
  await expect(shortcut).toBeVisible();
  await page.keyboard.press("Alt");
  await page.keyboard.press("Alt");
  await expect(shortcut.getByText("That is all there is to it")).toBeVisible();
  await next(page, "Start chatting");

  const welcome = page.locator("#welcome");
  await expect(welcome).toContainText("I can use Fastmail now.");
  await expect(welcome.getByRole("button", { name: "Tidy my Downloads folder" })).toBeVisible();
  expect(errors).toEqual([]);
  await welcome.getByRole("button", { name: "Brief me every weekday at 8:00" }).click();
  await expect.poll(async () => (await called(page, "send_prompt")).map(args => args.message)).toEqual(["Brief me every weekday at 8:00"]);
});

test("steps can be skipped and gone back to, and a reopened app goes on where it stopped, once", async ({ page }) => {
  await openDesktop(page, { ...fresh, status: linked, assistant: { address: ADDRESS, source: "saved", key: "ab".repeat(32) } }, "simple");
  // A user who already has an assistant is not introduced.
  await expect(page.locator("#welcome")).toBeVisible();
  await expect(page.locator(".dintro")).toHaveCount(0);

  // Connecting reloads the window, as a first assistant may.
  await page.evaluate(() => localStorage.setItem("thingy.intro", "waiting"));
  await page.reload();
  await expect(step(page, "Give Thingy a brain")).toBeVisible();
  await next(page, "Set up later");
  await expect(step(page, "Connect what you use")).toBeVisible();
  await page.keyboard.press("Escape");
  await expect(step(page, "Give Thingy a brain")).toBeVisible();
  await next(page, "Set up later");
  await next(page, "Connect later");
  await expect(step(page, "Let Thingy help on this Mac")).toBeVisible();

  await page.reload();
  await expect(step(page, "Let Thingy help on this Mac")).toBeVisible();
  await next(page);
  await next(page, "Start chatting");
  await expect(page.locator(".dintro")).toHaveCount(0);
  // Without a model the chat still asks for one.
  await expect(page.locator("#welcome")).toContainText("Connect a model provider");

  await page.reload();
  await expect(page.locator("#welcome")).toBeVisible();
  await expect(page.locator(".dintro")).toHaveCount(0);
});

test("another computer can sign in to a model, and a failed sign-in says why", async ({ page }) => {
  await openDesktop(page, { ...fresh, invite_phone: { qr_svg: "<svg></svg>", code: "ABCDE12345", expires_in: 600 } }, "simple");
  await connect(page);
  const model = step(page, "Give Thingy a brain");
  await page.evaluate(() => window.__navigation.rejectOnce("connect_provider_auth"));
  await model.getByRole("button", { name: "Connect OpenRouter" }).click();
  await expect(model.getByRole("alert")).toContainText("Requested test failure");

  await model.getByRole("button", { name: "Link", exact: true }).click();
  await expect(model.getByText("ABCDE12345")).toBeVisible();
  await page.evaluate(value => window.__navigation.respond("provider_auth", value), signedIn);
  await expect(model.getByRole("button", { name: "Continue" })).toBeEnabled();
});

import { expect, test, type Page } from "@playwright/test";
import { openDesktop, pageErrors } from "./harness.ts";

const KEY = "ab".repeat(32);
const ADDRESS = `iroh:${"3b6a27bcceb6a42d62a3a8d02a6f0d73653215771de243a63ac048a18b59da29"}`;
const fresh = { status: { link: "unlinked", signed_out: false, server: true, live: false, session: null, needs_address: true }, assistant: { address: null, source: null, key: KEY } };
const linked = { link: "linked", signed_out: false, server: true, live: false, session: null, needs_address: false };
const called = (page: Page, command: string) => page.evaluate(name => window.__navigation.calls().filter(call => call.command === name).map(call => call.args), command);

test("an app with no address shows the connect screen and how to get an address", async ({ page }) => {
  const errors = pageErrors(page);
  await openDesktop(page, fresh, "simple");
  const connect = page.getByRole("dialog", { name: "Set up your assistant" });
  await expect(connect).toBeVisible();
  await expect(connect.locator("#appKey")).toHaveCount(0);
  await expect(connect.getByRole("button", { name: "Back" })).toHaveCount(0);

  // How to get an address comes before the field to paste it in.
  await expect(connect.locator("#connectHow")).toContainText("thingy-server link");
  await expect(connect.getByRole("button", { name: "Create my assistant" })).toHaveCount(0);
  const how = await connect.locator("#connectHow").boundingBox();
  const paste = await connect.getByLabel("Paste your assistant's address").boundingBox();
  expect(how && paste && how.y < paste.y).toBe(true);

  // Keys do not reach the window behind it.
  await page.keyboard.press("Escape");
  await expect(connect).toBeVisible();
  expect(errors).toEqual([]);
});

test("a wrong address says so and calls nothing; what the server refuses shows too", async ({ page }) => {
  await openDesktop(page, fresh, "simple");
  const connect = page.getByRole("dialog", { name: "Set up your assistant" });
  const field = connect.getByLabel("Paste your assistant's address");
  await expect(connect.getByRole("button", { name: "Connect", exact: true })).toBeDisabled();

  await field.fill("iroh:not-an-address");
  await connect.getByRole("button", { name: "Connect", exact: true }).click();
  await expect(connect.getByRole("alert")).toContainText("That is not an assistant's address");
  expect(await called(page, "connect_assistant")).toEqual([]);

  // Typing again clears it.
  await field.fill(ADDRESS);
  await expect(connect.getByRole("alert")).toHaveText("");
  await page.evaluate(() => window.__navigation.rejectOnce("connect_assistant"));
  await field.press("Enter");
  await expect(connect.getByRole("alert")).toContainText("Requested test failure");
  await expect(connect).toBeVisible();
});

test("a good address connects and goes to the chat", async ({ page }) => {
  await openDesktop(page, fresh, "simple");
  const connect = page.getByRole("dialog", { name: "Set up your assistant" });
  await connect.getByLabel("Paste your assistant's address").fill(`thingy://assistant?address=${ADDRESS}`);
  await connect.getByRole("button", { name: "Connect", exact: true }).click();

  await expect.poll(() => called(page, "connect_assistant")).toEqual([{ address: ADDRESS }]);
  await expect(connect).toHaveCount(0);
  await expect(page.locator("#welcome")).toContainText("Hi, I am Thingy");
  await expect(page.locator("#ask")).toBeVisible();
});

test("an app with an address goes straight to the chat, and a link that failed shows why", async ({ page }) => {
  await openDesktop(page, { status: linked, assistant: { address: ADDRESS, source: "saved", key: KEY } }, "simple");
  await expect(page.locator("#welcome")).toBeVisible();
  await expect(page.locator("#connect")).toHaveCount(0);

  await page.evaluate(() => window.__navigation.emit("assistant-failed", "Could not reach your assistant."));
  const connect = page.getByRole("dialog", { name: "Set up your assistant" });
  await expect(connect.getByRole("alert")).toHaveText("Could not reach your assistant.");
  // There is an assistant to go back to.
  await connect.getByRole("button", { name: "Back" }).click();
  await expect(connect).toHaveCount(0);
});

test("Settings shows the assistant and this app's key, and Change returns to the connect screen", async ({ page }) => {
  const settingsAnswer = { name: "build-box", version: "0.1", autostart: false, notice_voice: "off", send_on_pause: false };
  await openDesktop(page, { status: linked, settings: settingsAnswer, list_devices: { devices: [], server: "answered" }, assistant: { address: ADDRESS, source: "saved", key: KEY } });
  await page.locator("#side").getByRole("button", { name: "Settings", exact: true }).click();
  const settings = page.getByRole("dialog", { name: "Settings" });
  await settings.getByRole("button", { name: "Thingy server", exact: true }).click();
  await expect(settings.locator("#assistantNow")).toHaveText(ADDRESS);
  await expect(settings.locator("#settingsKey")).toHaveText(KEY);

  await settings.getByRole("button", { name: "Change…" }).click();
  await expect(settings).toHaveCount(0);
  await expect(page.getByRole("dialog", { name: "Set up your assistant" })).toBeVisible();
});

test("an address the app was started with is shown and cannot be changed", async ({ page }) => {
  const settingsAnswer = { name: "build-box", version: "0.1", autostart: false, notice_voice: "off", send_on_pause: false };
  await openDesktop(page, { status: linked, settings: settingsAnswer, list_devices: { devices: [], server: "answered" }, assistant: { address: "https://example.com", source: "started", key: KEY } });
  await page.locator("#side").getByRole("button", { name: "Settings", exact: true }).click();
  const settings = page.getByRole("dialog", { name: "Settings" });
  await settings.getByRole("button", { name: "Thingy server", exact: true }).click();
  await expect(settings.locator("#assistantNow")).toHaveText("https://example.com");
  await expect(settings.getByText("THINGY_SERVER_URL")).toBeVisible();
  await expect(settings.getByRole("button", { name: "Change…" })).toHaveCount(0);
});

test("a QR image connects immediately with the address and invitation", async ({ page }) => {
  const { toBuffer } = await import("qrcode");
  const code = "ABCDE12345";
  const value = `thingy-pair:${ADDRESS.slice(5)}:${code}`;
  await openDesktop(page, { ...fresh, scan_assistant: { address: ADDRESS, code } }, "simple");
  await page.locator('input[type="file"][accept="image/*"]').setInputFiles({
    name: "invitation.png", mimeType: "image/png", buffer: await toBuffer(value),
  });
  await expect.poll(() => called(page, "connect_assistant")).toEqual([{ address: ADDRESS, code }]);
});

test("the camera reads a QR frame and releases the video track", async ({ page }) => {
  const { toDataURL } = await import("qrcode");
  const code = "ABCDE12345";
  const value = `thingy-join:${code}`;
  await openDesktop(page, { ...fresh, scan_assistant: { address: null, code } }, "simple");
  await page.evaluate(async src => {
    const image = new Image();
    image.src = src;
    await image.decode();
    const canvas = document.createElement("canvas");
    canvas.width = canvas.height = image.width;
    const context = canvas.getContext("2d");
    if (!context) throw new Error("Missing test canvas");
    Object.defineProperty(navigator.mediaDevices, "getUserMedia", { value: async () => {
      const stream = canvas.captureStream(10);
      const timer = setInterval(() => {
        if (!stream.active) {
          clearInterval(timer);
          document.body.dataset.camera = "off";
        } else context.drawImage(image, 0, 0);
      }, 50);
      return stream;
    } });
  }, await toDataURL(value));
  await page.getByRole("button", { name: "Scan QR code" }).click();
  await expect(page.getByLabel("Invitation code")).toHaveValue(code);
  await expect(page.locator("#connectErr")).toContainText("no assistant address");
  await expect(page.locator("body")).toHaveAttribute("data-camera", "off");
  expect(await called(page, "scan_assistant")).toEqual([{ value }]);
  expect(await called(page, "connect_assistant")).toEqual([]);
});

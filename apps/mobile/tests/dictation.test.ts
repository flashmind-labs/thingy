import assert from "node:assert/strict";
import { test } from "node:test";
import { chromium } from "playwright";

// Playwright has a fake microphone for Chromium only.
test("records in the app and adds the words to the draft", async (t) => {
  const instance = await chromium.launch({
    args: [
      "--use-fake-ui-for-media-stream",
      "--use-fake-device-for-media-stream",
    ],
  });
  t.after(() => instance.close());
  const page = await instance.newPage({
    viewport: { width: 390, height: 800 },
  });
  page.setDefaultTimeout(5000);
  await page.route("https://mobile.test/**", (r) =>
    r.fulfill({
      path:
        "dist/" +
        (new URL(r.request().url()).pathname.slice(1) || "index.html"),
    }),
  );
  await page.addInitScript(() => {
    Object.assign(window, {
      __TAURI_INTERNALS__: {
        transformCallback: () => 1,
        invoke: async (cmd: string, args: { audio: string }) => {
          switch (cmd) {
            case "is_linked":
              return true;
            case "new_id":
              return "fresh";
            case "suggestions":
              return { personal: false, suggestions: [] };
            case "models":
              return { models: [] };
            case "dictate": {
              const pcm = atob(args.audio);
              document.body.dataset.bytes = String(pcm.length);
              document.body.dataset.sound = String(/[^\0]/.test(pcm));
              return " at noon ";
            }
            default:
              return [];
          }
        },
      },
    });
  });
  await page.goto("https://mobile.test");
  const composer = page.getByRole("textbox", { name: "Message", exact: true });
  const mic = page.getByRole("button", { name: "Dictate a message" });
  const use = page.getByRole("button", { name: "Use recording" });
  const sent = () => page.locator("body").getAttribute("data-bytes");
  await composer.fill("Lunch");
  assert.equal(await page.locator('input[accept^="audio"]').count(), 0);

  await mic.click();
  await page.locator(".recorder time").waitFor();
  await page.getByRole("button", { name: "Cancel dictation" }).click();
  assert.equal(await composer.inputValue(), "Lunch");
  assert.equal(await sent(), null);

  await mic.click();
  await page.getByText("0:01").waitFor();
  await use.click();
  await composer.waitFor();
  assert.equal(await composer.inputValue(), "Lunch at noon");
  assert.ok(Number(await sent()) > 16000);
  assert.equal(await page.locator("body").getAttribute("data-sound"), "true");

  await page.evaluate(() => {
    navigator.mediaDevices.getUserMedia = async () => {
      throw new DOMException("Denied", "NotAllowedError");
    };
  });
  await mic.click();
  await page.getByText(/Allow the microphone/).waitFor();
  assert.equal(await composer.inputValue(), "Lunch at noon");
});

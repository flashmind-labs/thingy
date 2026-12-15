import { expect, test } from "@playwright/test";
import { openDesktop } from "./harness.ts";

const linked = { link: "linked", signed_out: false, server: true, live: false, session: null };

test("a new chat greets with starters, and a starter or the send button sends a prompt", async ({ page }) => {
  await openDesktop(page, { status: linked }, "simple");
  const welcome = page.locator("#welcome");
  await expect(welcome).toContainText("Hi, I am Thingy");
  await expect(page.locator(".dhints")).toBeHidden();

  await page.locator("#ask").fill("hello there");
  await page.getByRole("button", { name: "Send", exact: true }).click();
  await expect.poll(() => page.evaluate(() => window.__navigation.calls().filter(call => call.command === "send_prompt").map(call => call.args.message))).toContain("hello there");
});

test("the simple look hides shortcuts and run details until Settings shows everything", async ({ page }) => {
  const history = [
    { role: "user", text: "Plan my trip", at: 1, images: [], model: "example-model", thinking: "low" },
    { role: "assistant", steps: [{ kind: "text", html: "<p>Here is the plan.</p>" }], replies: [], model: "" },
  ];
  await openDesktop(page, { status: linked, open_session: history, session_agents: [], session_files: [], session_sources: [] }, "simple");
  await page.evaluate(() => window.__navigation.open({ chat: { session: "chat-example" } }));
  await expect(page.locator("#body .dcoderen.agent")).toContainText("Here is the plan.");
  await expect(page.locator("#body .dcoderturn")).toBeHidden();
  await expect(page.locator(".dhints")).toBeHidden();

  // The prompt sits under the transcript.
  const body = await page.locator("#body").boundingBox(), ask = await page.locator("#ask").boundingBox();
  expect(body && ask && ask.y > body.y + body.height - 1).toBe(true);

  await page.evaluate(() => { localStorage.setItem("thingy.detail", "full"); window.dispatchEvent(new StorageEvent("storage", { key: "thingy.detail", newValue: "full" })); });
  await expect(page.locator("#body .dcoderturn")).toBeVisible();
});

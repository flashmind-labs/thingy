import { expect, test, type Page } from "@playwright/test";
import { openDesktop } from "./harness.ts";

const linked = { link: "linked", signed_out: false, server: true, live: false, session: null };

/// Sends `event` down the channel the last `dictation_start` gave the native side.
async function hear(page: Page, event: Record<string, unknown>) {
  await page.evaluate(sent => {
    const call = window.__navigation.calls().filter(c => c.command === "dictation_start").at(-1);
    const channel = call?.args.onEvent;
    if (typeof channel !== "object" || channel === null || !("onmessage" in channel) || typeof channel.onmessage !== "function") throw new Error("no dictation channel");
    channel.onmessage(sent);
  }, event);
}

const calls = (page: Page, command: string) => page.evaluate(name => window.__navigation.calls().filter(c => c.command === name).length, command);

test("the mic button puts words in the prompt as they are heard, and Escape stops it", async ({ page }) => {
  await openDesktop(page, { status: linked, open_session: [], session_agents: [], session_files: [], session_sources: [] });
  await page.evaluate(() => window.__navigation.open({ chat: { session: "chat-example" } }));
  const ask = page.locator("#ask"), mic = page.getByRole("button", { name: "Dictate" });
  await ask.fill("Note:");
  await mic.click();
  await expect.poll(() => calls(page, "dictation_start")).toBe(1);
  await hear(page, { kind: "listening" });
  const listening = page.getByRole("button", { name: "Stop dictating" });
  await expect(listening).toHaveAttribute("aria-pressed", "true");
  await expect(listening).toHaveAttribute("data-phase", "listening");
  await hear(page, { kind: "level", level: 0.5 });
  await hear(page, { kind: "partial", text: "buy" });
  await expect(ask).toHaveValue("Note: buy");
  await hear(page, { kind: "words", text: "Buy milk." });
  await hear(page, { kind: "partial", text: " and eggs" });
  await expect(ask).toHaveValue("Note: Buy milk. and eggs");

  await ask.press("Escape");
  await expect.poll(() => calls(page, "dictation_stop")).toBe(1);
  await expect(page.locator("#micAsk")).toHaveAttribute("data-phase", "stopping");
  await hear(page, { kind: "words", text: " And eggs." });
  await hear(page, { kind: "done" });
  await expect(mic).toHaveAttribute("data-phase", "idle");
  await expect(ask).toHaveValue("Note: Buy milk. And eggs.");
  // The words stay for the user to edit and send.
  await ask.press("End");
  await ask.pressSequentially(" Thanks");
  await expect(ask).toHaveValue("Note: Buy milk. And eggs. Thanks");
  expect(await calls(page, "send_prompt")).toBe(0);
});

test("pressing the mic again stops it, and a server without voice says so plainly", async ({ page }) => {
  await openDesktop(page, { status: linked, open_session: [], session_agents: [], session_files: [], session_sources: [] }, "simple");
  const mic = page.getByRole("button", { name: "Dictate" });
  await expect(mic).toBeVisible();
  await mic.click();
  await hear(page, { kind: "listening" });
  await page.getByRole("button", { name: "Stop dictating" }).click();
  await expect.poll(() => calls(page, "dictation_stop")).toBe(1);
  await hear(page, { kind: "done" });

  await mic.click();
  await expect.poll(() => calls(page, "dictation_start")).toBe(2);
  await hear(page, { kind: "failed", message: "Voice is not set up on your assistant yet." });
  await expect(page.getByRole("alert")).toHaveText("Voice is not set up on your assistant yet.");
  await expect(mic).toHaveAttribute("aria-pressed", "false");
  await expect(page.locator("#ask")).toHaveValue("");
  await page.locator("#ask").fill("typed instead");
  await expect(page.getByRole("alert")).toHaveCount(0);
});

test("sending while dictating ends the dictation", async ({ page }) => {
  await openDesktop(page, { status: linked, open_session: [], session_agents: [], session_files: [], session_sources: [] });
  await page.getByRole("button", { name: "Dictate" }).click();
  await hear(page, { kind: "listening" });
  await hear(page, { kind: "words", text: "What is the weather" });
  await page.getByRole("button", { name: "Send", exact: true }).click();
  await expect.poll(() => page.evaluate(() => window.__navigation.calls().filter(c => c.command === "send_prompt").map(c => c.args.message))).toContain("What is the weather");
  await expect.poll(() => calls(page, "dictation_cancel")).toBe(1);
  // Words that come late do not come back into the prompt.
  await hear(page, { kind: "words", text: " today" });
  await expect(page.getByRole("button", { name: "Dictate" })).toHaveAttribute("data-phase", "idle");
  await expect(page.locator("#ask")).not.toHaveValue(/today/);
});

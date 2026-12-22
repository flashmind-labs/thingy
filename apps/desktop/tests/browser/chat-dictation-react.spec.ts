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

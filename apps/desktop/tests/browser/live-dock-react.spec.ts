import { expect, test } from "@playwright/test";
import { openDesktop } from "./harness.ts";

test("voice updates keep dock controls and microphone level", async ({ page }) => {
  await openDesktop(page, { status: { link: "linked", signed_out: false, server: true, live: true, session: null }, open_session: [], session_agents: [], session_files: [], session_sources: [] });
  await page.goto("https://app.test/index.html");
  const view = { kind: "view", phase: "listening", words: "First words", line: null, prev: null, step: null, speaking: false, pause_sends: false, session: null, title: null, hold_only: false, finishing: false, sheet: false };
  await page.evaluate(value => window.__navigation.emit("live", value), view);
  const orb = page.locator("#orb"), caption = page.locator("#ldock .cap");
  await expect(orb).toBeVisible();
  // The words show in the avatar's pill, not here as well.
  await expect(caption).toHaveText("");
  await orb.focus();
  await orb.evaluate(el => Reflect.set(window, "savedOrb", el));
  await page.evaluate(() => window.__navigation.emit("live", { kind: "level", level: 0.5 }));
  await page.evaluate(value => window.__navigation.emit("live", value), { ...view, words: "More words" });
  await expect(caption).toHaveText("");
  expect(await orb.evaluate(el => el === Reflect.get(window, "savedOrb") && document.activeElement === el && el.style.getPropertyValue("--lvl") === "0.500")).toBe(true);
  await page.evaluate(value => window.__navigation.emit("live", value), { ...view, words: "More words", sheet: true });
  const sheet = page.getByRole("dialog", { name: "What to say" });
  await expect(sheet).toContainText("Send now");
  await page.evaluate(value => window.__navigation.emit("live", value), { ...view, words: "More words", sheet: false });
  await expect(sheet).toHaveCount(0);
  await expect(orb).toBeFocused();
  await orb.click();
  await expect.poll(() => page.evaluate(() => window.__navigation.calls().some(call => call.command === "live_tap"))).toBe(true);
  await page.locator("#lleave").click();
  await expect.poll(() => page.evaluate(() => window.__navigation.calls().some(call => call.command === "cancel_live"))).toBe(true);
});

test("holding Option lights the dock's orb before any words come", async ({ page }) => {
  await openDesktop(page, { status: { link: "linked", signed_out: false, server: true, live: true, session: null }, open_session: [], session_agents: [], session_files: [], session_sources: [] });
  await page.goto("https://app.test/index.html");
  const view = { kind: "view", phase: "holding", words: "", line: null, prev: null, step: null, speaking: false, pause_sends: false, session: null, title: null, hold_only: true, finishing: false, sheet: false };
  await page.evaluate(value => window.__navigation.emit("live", value), view);
  const orb = page.locator("#orb");
  await expect(orb).toHaveClass(/\bhold\b/);
  await expect(page.locator("#ldock .word")).toHaveText("Listening");
  await expect(page.locator("#ldock .hint")).toHaveText("Let go of Option to send");

  await page.evaluate(value => window.__navigation.emit("live", value), { ...view, phase: "listening" });
  await expect(orb).not.toHaveClass(/\bhold\b/);
  await expect(page.locator("#ldock .word")).toHaveText("Push to talk");
});

test("a chat the server does not have opens under the dock as a new chat, not a turn that did not finish", async ({ page }) => {
  await openDesktop(page, { status: { link: "linked", signed_out: false, server: true, live: true, session: null }, open_session: [], session_agents: [], session_files: [], session_sources: [] });
  await page.goto("https://app.test/index.html");
  await page.evaluate(() => window.__navigation.rejectWith("open_session", "not found"));
  const view = { kind: "view", phase: "holding", words: "", partial: "", line: null, prev: null, step: null, speaking: false, pause_sends: false, session: "6f1c2a52-0000-4000-8000-000000000001", title: null, hold_only: true, finishing: false, sheet: false };
  await page.evaluate(value => window.__navigation.emit("live", value), view);
  await expect.poll(() => page.evaluate(() => window.__navigation.calls().some(call => call.command === "new_chat"))).toBe(true);
  await expect(page.locator("#ldock")).toBeVisible();
  await expect(page.locator(".derrcard")).toHaveCount(0);

  // Later views of the same chat do not ask the server again.
  const asked = await page.evaluate(() => window.__navigation.calls().filter(call => call.command === "open_session").length);
  await page.evaluate(value => window.__navigation.emit("live", value), { ...view, phase: "listening" });
  await page.evaluate(() => window.__navigation.emit("live", { kind: "left", draft: null, session: "6f1c2a52-0000-4000-8000-000000000001", quiet: false, failure: null }));
  await expect(page.locator("#ldock")).toHaveCount(0);
  await expect(page.locator(".derrcard")).toHaveCount(0);
  expect(await page.evaluate(() => window.__navigation.calls().filter(call => call.command === "open_session").length)).toBe(asked);
});

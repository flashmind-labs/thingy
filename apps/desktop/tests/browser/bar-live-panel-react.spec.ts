import { expect, type Page, test } from "@playwright/test";
import { openDesktop, pageErrors } from "./harness.ts";

const VIEW = {
  kind: "view", phase: "listening", words: "", partial: "", steady: "", line: null, prev: null, step: null, step_app: null,
  reply: "", rows: [], progress: null, sounds: false, ready: true, speaking: false, pause_sends: true, session: null, title: null,
  hold_only: false, finishing: false, sheet: false, watching: true, hears: true, problem: null,
};

async function openPanel(page: Page, view: Partial<typeof VIEW> | Record<string, unknown> = {}) {
  await page.setViewportSize({ width: 360, height: 420 });
  await openDesktop(page, { status: { link: "linked", signed_out: false, server: true, live: true, session: null }, live_chats: [], open_session: [], session_agents: [], session_files: [], session_sources: [] });
  await page.goto("https://app.test/index.html");
  await expect(page.locator("#bar")).toBeVisible();
  await page.evaluate(() => window.__navigation.emit("bar-shown", null));
  await show(page, view);
  await expect(page.locator("#ldock")).toBeVisible();
}

const show = (page: Page, view: Record<string, unknown>) =>
  page.evaluate(payload => window.__navigation.emit("live", payload), { ...VIEW, ...view });

const sent = (page: Page, command: string) =>
  page.evaluate(name => window.__navigation.calls().filter(call => call.command === name).map(call => call.args), command);

test("typing asks once and clears the field", async ({ page }) => {
  const errors = pageErrors(page);
  await openPanel(page);
  const field = page.getByLabel("Ask about the screen");
  await expect(field).toBeFocused();
  await page.keyboard.type("what is this?");
  // A view drawn meanwhile keeps what is typed.
  await show(page, { words: "" });
  await expect(field).toHaveValue("what is this?");
  await page.keyboard.press("Enter");
  await expect(field).toHaveValue("");
  await page.keyboard.press("Enter");
  expect(await sent(page, "live_ask")).toEqual([{ text: "what is this?" }]);
  expect(await sent(page, "leave_live")).toEqual([]);
  expect(errors).toEqual([]);
});

test("typing goes to the field from elsewhere in the panel", async ({ page }) => {
  await openPanel(page);
  await page.locator("#liveMic").focus();
  await page.keyboard.type("hi");
  await expect(page.getByLabel("Ask about the screen")).toHaveValue("hi");
});

test("the microphone switches off and on, and Stop leaves", async ({ page }) => {
  await openPanel(page);
  await page.getByRole("button", { name: "Turn the microphone off" }).click();
  await show(page, { hears: false });
  await expect(page.locator("#ldock")).toContainText("Microphone off");
  await page.getByRole("button", { name: "Turn the microphone on" }).click();
  expect(await sent(page, "live_mic")).toEqual([{ on: false }, { on: true }]);

  await page.getByRole("button", { name: "Stop", exact: true }).click();
  expect(await sent(page, "leave_live")).toHaveLength(1);
});

test("words show as they are heard, and why it does not hear", async ({ page }) => {
  await openPanel(page, { words: "What is", partial: " this" });
  await expect(page.locator("#ldock")).toContainText("What is this");

  await show(page, { hears: false, problem: "Thingy cannot hear you." });
  await expect(page.locator("#ldock .lphear.bad")).toHaveText("Thingy cannot hear you.");
  await expect(page.getByLabel("Ask about the screen")).toBeEnabled();
});

test("the field sits under the chat and nothing is cut off", async ({ page }) => {
  await openPanel(page);
  await page.evaluate(() => window.__navigation.emit("live", { kind: "sent", session: "chat-1", text: "Why does it say #VALUE!?", run: "run-1" }));
  await expect(page.getByText("Why does it say #VALUE!?")).toBeVisible();
  const [dock, asked] = [await page.locator("#ldock").boundingBox(), await page.getByText("Why does it say #VALUE!?").boundingBox()];
  expect(asked!.y + asked!.height).toBeLessThan(dock!.y);
  expect(await page.evaluate(() => document.documentElement.scrollWidth)).toBeLessThanOrEqual(360);
  await page.screenshot({ path: `test-results/live-panel-${test.info().project.name}.png` });
});

test("what is typed in another field stays there", async ({ page }) => {
  await openPanel(page);
  await page.evaluate(() => {
    const secret = Object.assign(document.createElement("input"), { type: "password", id: "secret" });
    document.querySelector("#bar")!.append(secret);
    secret.focus();
  });
  await page.keyboard.type("hunter2");
  await expect(page.locator("#secret")).toHaveValue("hunter2");
  await expect(page.getByLabel("Ask about the screen")).toHaveValue("");
});

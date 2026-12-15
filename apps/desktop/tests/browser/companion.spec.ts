import { readFile } from "node:fs/promises";
import { extname, relative, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { expect, test, type Page } from "@playwright/test";
import { pageErrors } from "./harness.ts";

interface Companion { emit(name: string, payload: unknown): void; calls: { command: string; args: Record<string, unknown> }[] }
declare global { interface Window { __companion: Companion } }

/// The avatar page as live mode's companion, on a stubbed native side.
async function openCompanion(page: Page) {
  const dist = fileURLToPath(new URL("../../dist/", import.meta.url));
  const types = new Map([[".html", "text/html"], [".js", "text/javascript"], [".css", "text/css"]]);
  await page.route("https://app.test/**", async route => {
    const path = resolve(dist, new URL(route.request().url()).pathname.replace(/^\/+/, ""));
    if (relative(dist, path).startsWith("..")) return route.fulfill({ status: 403 });
    try { await route.fulfill({ body: await readFile(path), contentType: types.get(extname(path)) ?? "application/octet-stream" }); }
    catch { await route.fulfill({ status: 404 }); }
  });
  await page.addInitScript(() => {
    const handlers = new Map<string, (event: { payload: unknown }) => void>();
    const listen = async (name: string, handler: (event: { payload: unknown }) => void) => { handlers.set(name, handler); return () => handlers.delete(name); };
    const calls: Companion["calls"] = [];
    window.__companion = { emit: (name, payload) => handlers.get(name)?.({ payload }), calls };
    Object.assign(window, { __TAURI__: {
      core: {
        invoke: async (command: string, args: Record<string, unknown> = {}) => { calls.push({ command, args }); return command === "live_approval" || command === "list_apps" ? [] : null; },
        Channel: class {},
      },
      event: { listen },
      webviewWindow: { getCurrentWebviewWindow: () => ({ listen }) },
    } });
  });
  await page.goto("https://app.test/avatar.html");
  await expect(page.locator("#robot")).toBeVisible();
}

const view = (over: Record<string, unknown>) => ({
  kind: "view", phase: "holding", words: "", line: null, prev: null, step: null, speaking: false, pause_sends: true,
  session: "chat-1", title: null, hold_only: true, finishing: false, sheet: false, ...over,
});

async function emit(page: Page, payload: unknown) {
  await page.evaluate(p => window.__companion.emit("live", p), payload);
}

test("listening shows the words as they come", async ({ page }) => {
  const errors = pageErrors(page);
  await openCompanion(page);
  await emit(page, view({ words: "" }));
  await expect(page.locator("#robot")).toHaveClass(/hold/);
  await expect(page.locator("#robot")).toHaveAttribute("data-mood", "listening");
  await expect(page.locator("#toast")).toHaveText("Let go to send");
  await expect(page.locator("#say")).toBeHidden();

  await emit(page, view({ words: "open safari and" }));
  await emit(page, { kind: "level", level: 0.6 });
  await expect(page.locator("#say")).toHaveText("open safari and");
  await expect(page.locator("#say")).toHaveClass(/words/);
  expect(await page.locator("#robot").evaluate(el => el.style.getPropertyValue("--lvl"))).toBe("0.600");
  expect(errors).toEqual([]);
});

test("working shows the step in the chip beside the robot", async ({ page }) => {
  const errors = pageErrors(page);
  await openCompanion(page);
  await emit(page, view({ phase: "thinking", words: "", step: "Looking at the Mac" }));
  await expect(page.locator("#chip")).toHaveText("Looking at the Mac");
  await expect(page.locator("#say")).toBeHidden();
  await expect(page.locator("#robot")).toHaveAttribute("data-mood", "working");
  expect(errors).toEqual([]);
});

test("the Mac approval asks in the companion and Allow answers it", async ({ page }) => {
  const errors = pageErrors(page);
  await openCompanion(page);
  await emit(page, view({ phase: "waiting" }));
  await emit(page, { kind: "approval", session: "chat-1", work: false, approval: {
    query_id: "mac-1", app: "Mac", action: "use your Mac",
    fields: [{ label: "For", value: "add milk to my shopping note" }, { label: "First step", value: "open Notes" }],
  } });
  const card = page.locator("#ask");
  await expect(card).toContainText("Use your Mac for: add milk to my shopping note?");
  await expect(card).toContainText("First step");
  await expect(card.getByRole("button", { name: "Always", exact: true })).toBeVisible();
  await expect(card.getByRole("button", { name: "Deny", exact: true })).toBeVisible();
  await card.getByRole("button", { name: "Allow", exact: true }).click();
  await expect(card).toBeHidden();
  const answer = await page.evaluate(() => window.__companion.calls.find(c => c.command === "answer_approval")?.args ?? null);
  expect(answer).toMatchObject({ session: "chat-1", queryId: "mac-1", decision: "allow" });
  expect(errors).toEqual([]);
});

test("the reply shows in a bubble and goes when live mode ends", async ({ page }) => {
  const errors = pageErrors(page);
  await openCompanion(page);
  await emit(page, view({ phase: "speaking", line: "Safari is open on the news.", speaking: true }));
  await expect(page.locator("#say")).toHaveText(/Safari is open on the news\./);
  await expect(page.locator("#say")).toHaveClass(/reply/);
  await expect(page.locator("#robot")).toHaveAttribute("data-mood", "speaking");

  await emit(page, { kind: "left" });
  await expect(page.locator("#say")).toBeHidden();
  expect(errors).toEqual([]);
});

test("a click talks, a right click opens the menu, and the tab brings it back", async ({ page }) => {
  const errors = pageErrors(page);
  await openCompanion(page);
  const robot = page.locator("#robot");
  await robot.click();
  await robot.click({ button: "right" });
  const commands = await page.evaluate(() => window.__companion.calls.map(c => c.command));
  expect(commands).toContain("avatar_talk");
  expect(commands).toContain("avatar_menu");
  // The press opens the microphone before the click starts live mode.
  expect(commands.indexOf("avatar_warm")).toBeGreaterThanOrEqual(0);
  expect(commands.indexOf("avatar_warm")).toBeLessThan(commands.indexOf("avatar_talk"));

  await page.evaluate(() => window.__companion.emit("avatar-tucked", true));
  await expect(robot).toBeHidden();
  await page.locator("#tab").click();
  const back = await page.evaluate(() => window.__companion.calls.find(c => c.command === "avatar_tuck")?.args ?? null);
  expect(back).toEqual({ tucked: false });
  // Live mode brings the robot out of its tab.
  await emit(page, view({ phase: "listening", hold_only: false }));
  await expect(robot).toHaveAttribute("data-mood", "listening");
  expect(errors).toEqual([]);
});

test("the window is fitted to what shows, with the robot in its corner", async ({ page }) => {
  await openCompanion(page);
  const fits = () => page.evaluate(() => window.__companion.calls.filter(c => c.command === "fit_avatar").map(c => c.args));
  await expect.poll(async () => (await fits()).at(-1)).toEqual({ width: 72, height: 72, tab: false });
  await emit(page, view({ phase: "thinking", step: "Filing 3 emails in Mail" }));
  await expect.poll(async () => Number((await fits()).at(-1)?.width)).toBeGreaterThan(72);
});

test("a drag or a distant release without a move never talks", async ({ page }) => {
  await openCompanion(page);
  const robot = page.locator("#robot");
  const press = { button: 0, buttons: 1, screenX: 10, screenY: 10 };
  await robot.dispatchEvent("pointerdown", press);
  await robot.dispatchEvent("pointerup", { screenX: 30, screenY: 10 });
  await robot.dispatchEvent("pointerdown", press);
  await robot.dispatchEvent("pointermove", { ...press, screenX: 30 });
  await robot.dispatchEvent("pointerup", { screenX: 10, screenY: 10 });
  const commands = await page.evaluate(() => window.__companion.calls.map(c => c.command));
  expect(commands.filter(command => command === "avatar_warm")).toHaveLength(2);
  expect(commands).not.toContain("avatar_talk");
});

import { readFile } from "node:fs/promises";
import { extname, relative, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { expect, test, type Page } from "@playwright/test";
import { pageErrors } from "./harness.ts";

interface Stub { emit(name: string, payload: unknown): void; calls: { command: string; args: Record<string, unknown> }[] }
declare global { interface Window { __pill: Stub } }

/// The avatar's page on a stubbed native side, docked at the top of the screen in live mode.
async function openDocked(page: Page, live: unknown = null) {
  const dist = fileURLToPath(new URL("../../dist/", import.meta.url));
  const types = new Map([[".html", "text/html"], [".js", "text/javascript"], [".css", "text/css"]]);
  await page.route("https://app.test/**", async route => {
    const path = resolve(dist, new URL(route.request().url()).pathname.replace(/^\/+/, ""));
    if (relative(dist, path).startsWith("..")) return route.fulfill({ status: 403 });
    try { await route.fulfill({ body: await readFile(path), contentType: types.get(extname(path)) ?? "application/octet-stream" }); }
    catch { await route.fulfill({ status: 404 }); }
  });
  await page.addInitScript(live => {
    const handlers = new Map<string, (event: { payload: unknown }) => void>();
    const listen = async (name: string, handler: (event: { payload: unknown }) => void) => { handlers.set(name, handler); return () => handlers.delete(name); };
    const calls: Stub["calls"] = [];
    window.__pill = { emit: (name, payload) => handlers.get(name)?.({ payload }), calls };
    const answers: Record<string, unknown> = {
      avatar_state: { tucked: false, bar: false, docked: true, corner: { side: "right", edge: "bottom" }, goal: null, live },
      live_approval: [],
    };
    Object.assign(window, { __TAURI__: {
      core: { invoke: async (command: string, args: Record<string, unknown> = {}) => { calls.push({ command, args }); return answers[command] ?? null; }, Channel: class {} },
      event: { listen },
      webviewWindow: { getCurrentWebviewWindow: () => ({ listen }) },
    } });
  }, live);
  await page.setViewportSize({ width: 640, height: 200 });
  await page.goto("https://app.test/avatar.html");
  await expect(page.locator("#robot")).toBeVisible();
  await expect.poll(() => page.evaluate(() => window.__pill.calls.some(c => c.command === "avatar_state"))).toBe(true);
}

const view = (over: Record<string, unknown>) => ({
  kind: "view", phase: "listening", words: "", partial: "", line: null, prev: null, step: null, speaking: false, pause_sends: true,
  session: "chat-1", title: null, hold_only: false, finishing: false, sheet: false, ...over,
});

async function emit(page: Page, name: string, payload: unknown) {
  await page.evaluate(([n, p]) => window.__pill.emit(n as string, p), [name, payload] as const);
}

const lastWidth = (page: Page) => page.evaluate(() => window.__pill.calls.filter(c => c.command === "fit_avatar").at(-1)?.args.width);

const LONG_REPLY = "You have three meetings today: design review with the platform team at ten, lunch with Sam at one at the place on Harbour Street, and a call with the landlord at four about the lease, which you asked me to remind you to read beforehand. The end of it stays in sight.";

test("docked, the avatar is a small pill while it listens, then one line: the words as they come, then the reply", async ({ page }) => {
  const errors = pageErrors(page);
  await openDocked(page);
  const pill = page.locator("#pill"), line = page.locator("#line");

  await emit(page, "live", view({}));
  await expect(pill).toHaveClass(/small/);
  await expect(line).toHaveText("Listening");
  await expect(pill.locator("#robot")).toBeVisible();
  await expect(page.locator("#chip")).toHaveCount(0);
  await expect(page.locator("#say")).toBeHidden();
  const small = await lastWidth(page);

  // Hands-free, the words still being heard show greyed after the settled ones.
  await emit(page, "live", view({ words: "What's on my", partial: " calendar" }));
  await expect(pill).not.toHaveClass(/small/);
  await expect(line).toHaveText("What's on my calendar");
  await expect(line.locator(".pt")).toHaveText(" calendar");
  await expect(page.locator(".lpwho")).toHaveCount(0);

  await emit(page, "live", { kind: "sent", session: "chat-1", text: "What's on my calendar today?", run: "run-1" });
  await emit(page, "live", view({ phase: "thinking" }));
  await expect(line).toHaveText("What's on my calendar today?");
  await emit(page, "live", view({ phase: "speaking", speaking: true, line: "Two meetings: design review at 10 and lunch with Sam at 1." }));
  await expect(line).toHaveText("Two meetings: design review at 10 and lunch with Sam at 1.");
  await expect.poll(() => lastWidth(page)).toBeGreaterThan(Number(small));
  expect(errors).toEqual([]);
});

test("a long reply wraps to three lines and keeps its end in sight", async ({ page }) => {
  await openDocked(page);
  await emit(page, "live", view({ phase: "speaking", speaking: true, line: LONG_REPLY }));
  const line = page.locator("#line");
  await expect(line).toHaveClass(/long/);
  // Three lines at most, with the text's end at the bottom of what shows.
  await expect.poll(() => line.evaluate(el => {
    const box = el.getBoundingClientRect(), text = el.firstElementChild?.getBoundingClientRect();
    return !!text && box.height <= 60 && Math.abs(box.bottom - text.bottom) <= 1;
  })).toBe(true);
});

test("the pill shows live mode's view when its page loads after live mode started", async ({ page }) => {
  await openDocked(page, view({ words: "Already talking" }));
  await expect(page.locator("#line")).toHaveText("Already talking");
});

test("the screenshot: the user talking, Thingy replying, and a long reply", async ({ page }) => {
  const out = process.env.LIVE_DOCK_DIR;
  test.skip(!out, "set LIVE_DOCK_DIR to write the screenshots");
  await openDocked(page);
  await page.evaluate(() => { document.documentElement.style.background = "#d9dde3"; });
  const shots: [string, Record<string, unknown>][] = [
    ["1-talking", view({ words: "What's on my calendar", partial: " for this afternoon" })],
    ["2-replying", view({ phase: "speaking", speaking: true, line: "Two meetings: design review at 10 and lunch with Sam at 1." })],
    ["3-long", view({ phase: "speaking", speaking: true, line: LONG_REPLY })],
  ];
  for (const [name, shown] of shots) {
    await emit(page, "live", shown);
    await page.waitForTimeout(500);
    await page.locator(".av").screenshot({ path: `${out}/${name}.png` });
  }
});

test("a failed reply says why in the pill, and the x leaves", async ({ page }) => {
  await openDocked(page);
  await emit(page, "live", view({}));
  await emit(page, "live", { kind: "toast", text: "Out of model credits. Add credits at OpenRouter.", bad: true });
  await expect(page.locator("#line .toast")).toHaveText("Out of model credits. Add credits at OpenRouter.");
  await expect(page.locator("#line .toast")).toHaveClass(/bad/);

  // A click on the line leaves live mode running, and the pill is never dragged.
  await page.locator("#line").click();
  expect(await page.evaluate(() => window.__pill.calls.map(c => c.command).filter(c => c === "leave_live_now" || c === "cancel_live" || c.includes("start_dragging")))).toEqual([]);
  await page.locator("#leave").click();
  await expect.poll(() => page.evaluate(() => window.__pill.calls.some(c => c.command === "leave_live_now"))).toBe(true);

  await emit(page, "live", { kind: "left", draft: null, session: null, quiet: false, failure: null });
  await emit(page, "avatar-docked", false);
  await expect(page.locator("#pill")).toHaveCount(0);
  await expect(page.locator("#robot")).toBeVisible();
});

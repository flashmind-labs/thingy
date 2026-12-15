import { readFile } from "node:fs/promises";
import { extname, relative, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { expect, test, type Page } from "@playwright/test";
import { pageErrors } from "./harness.ts";

interface Stub { emit(name: string, payload: unknown): void; calls: { command: string; args: Record<string, unknown> }[] }
declare global { interface Window { __pill: Stub } }

/// A plain calendar logo for the connected app the rows come from.
const CALENDAR_SVG = `<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 32 32"><rect x="3" y="5" width="26" height="24" rx="5" fill="#fff" stroke="#d0d4da"/><rect x="3" y="5" width="26" height="7" rx="3" fill="#4f86f7"/><text x="16" y="25" font-family="Arial" font-size="11" font-weight="700" text-anchor="middle" fill="#4f86f7">31</text></svg>`;

/// The avatar's page on a stubbed native side, docked at the top of the screen in live mode.
async function openDocked(page: Page, live: unknown = null, notch: unknown = null) {
  const dist = fileURLToPath(new URL("../../dist/", import.meta.url));
  const types = new Map([[".html", "text/html"], [".js", "text/javascript"], [".css", "text/css"]]);
  await page.route("https://app.test/**", async route => {
    const path = resolve(dist, new URL(route.request().url()).pathname.replace(/^\/+/, ""));
    if (relative(dist, path).startsWith("..")) return route.fulfill({ status: 403 });
    try { await route.fulfill({ body: await readFile(path), contentType: types.get(extname(path)) ?? "application/octet-stream" }); }
    catch { await route.fulfill({ status: 404 }); }
  });
  await page.addInitScript(({ live, notch, CALENDAR }) => {
    const handlers = new Map<string, (event: { payload: unknown }) => void>();
    const listen = async (name: string, handler: (event: { payload: unknown }) => void) => { handlers.set(name, handler); return () => handlers.delete(name); };
    const calls: Stub["calls"] = [];
    window.__pill = { emit: (name, payload) => handlers.get(name)?.({ payload }), calls };
    const answers: Record<string, unknown> = {
      avatar_state: { tucked: false, bar: false, docked: true, notch, corner: { side: "right", edge: "bottom" }, goal: null, live },
      live_approval: [],
      list_apps: [{ slug: "googlecalendar", name: "Google Calendar", logo_url: CALENDAR }],
    };
    Object.assign(window, { __TAURI__: {
      core: { invoke: async (command: string, args: Record<string, unknown> = {}) => { calls.push({ command, args }); return answers[command] ?? null; }, Channel: class {} },
      event: { listen },
      webviewWindow: { getCurrentWebviewWindow: () => ({ listen }) },
    } });
  }, { live, notch, CALENDAR: `data:image/svg+xml,${encodeURIComponent(CALENDAR_SVG)}` });
  await page.setViewportSize({ width: 640, height: 720 });
  await page.goto("https://app.test/avatar.html");
  await expect(page.locator("#robot")).toBeVisible();
  await expect.poll(() => page.evaluate(() => window.__pill.calls.some(c => c.command === "avatar_state"))).toBe(true);
}

const view = (over: Record<string, unknown>) => ({
  kind: "view", phase: "listening", words: "", partial: "", line: null, prev: null, step: null, speaking: false, pause_sends: true,
  session: "chat-1", title: null, hold_only: false, finishing: false, sheet: false, step_app: null, reply: "", rows: [], ...over,
});

async function emit(page: Page, name: string, payload: unknown) {
  await page.evaluate(([n, p]) => window.__pill.emit(n as string, p), [name, payload] as const);
}

const lastFit = (page: Page) => page.evaluate(() => window.__pill.calls.filter(c => c.command === "fit_avatar").at(-1)?.args);

const event = (over: Record<string, unknown>) => ({ kind: "event", title: "Design Review", subtitle: null, start: "2026-12-09T15:00:00Z", end: "2026-12-09T16:00:00Z",
  app: "googlecalendar", url: "https://calendar.example.com/event/2", image: null, people: [], facts: [], ...over });
const ROWS = [
  event({ title: "Workout (Back)", start: "2026-12-09T13:00:00Z", end: "2026-12-09T14:00:00Z", url: "https://calendar.example.com/event/1" }),
  event({ people: ["maya@example.com", "marcus@example.com", "thomas@example.com"] }),
  event({ title: "Kickball vs. Space Pandas", start: "2026-12-09T19:10:00Z", end: "2026-12-09T20:10:00Z", url: "https://calendar.example.com/event/3" }),
];
const EVENTS = "You have 3 events today: Workout (Back) from 1 to 2 PM, Design Review from 3 to 4 PM, and Kickball vs. Space Pandas from 7:10 to 8:10 PM.";

test("docked, live mode is a capsule at the top: the waveform while it listens, the words on a card, then the reply", async ({ page }) => {
  const errors = pageErrors(page);
  await openDocked(page);
  const pill = page.locator("#pill"), card = page.locator("#card");

  await emit(page, "live", view({}));
  await expect(pill.locator("#robot")).toBeVisible();
  await expect(pill.locator(".lpwave.on i")).toHaveCount(6);
  await expect(card).toHaveCount(0);
  await expect(page.locator("#line")).toHaveCount(0);
  await expect(page.locator("#chip")).toHaveCount(0);
  await expect(page.locator("#say")).toBeHidden();
  const small = await lastFit(page);

  // The bars follow the voice's level.
  const height = () => pill.locator(".lpwave i").nth(2).evaluate(el => el.getBoundingClientRect().height);
  const quiet = await height();
  await emit(page, "live", { kind: "level", level: 0.9 });
  await expect.poll(height).toBeGreaterThan(quiet + 4);

  // Hands-free, the words still being heard show greyed after the settled ones.
  await emit(page, "live", view({ words: "What's on my", partial: " calendar" }));
  await expect(card.locator("#heard")).toHaveText("What's on my calendar");
  await expect(card.locator(".pt")).toHaveText(" calendar");

  await emit(page, "live", { kind: "sent", session: "chat-1", text: "What's on my calendar today?", run: "run-1" });
  await emit(page, "live", view({ phase: "thinking", step: "Checking your calendar", step_app: "googlecalendar" }));
  await expect(page.locator("#line")).toHaveText("Checking your calendar");
  await expect(pill.locator(".lpdots")).toBeVisible();
  await expect(pill.locator(".lpleft .dapp")).toHaveAttribute("data-app", "googlecalendar");
  await expect(card.locator("#said")).toHaveText("What's on my calendar today?");

  await emit(page, "live", view({ phase: "speaking", speaking: true, line: "Two meetings.", reply: "You have **two** meetings today.", rows: ROWS.slice(0, 2) }));
  await expect(page.locator("#line")).toHaveCount(0);
  await expect(card.locator("#reply")).toHaveText("You have two meetings today.");
  await expect(card.locator(".lcrow")).toHaveCount(2);
  await expect(card.locator(".lcrow").first()).toContainText("Workout (Back)");
  await expect.poll(async () => Number((await lastFit(page))?.height)).toBeGreaterThan(Number(small?.height));
  expect(errors).toEqual([]);
});

test("the notch's size makes the capsule wide enough to sit around it", async ({ page }) => {
  await openDocked(page, view({}), { width: 200, height: 34 });
  // Once it has grown in.
  const box = () => page.locator("#pill").evaluate(el => ({ width: el.clientWidth, height: el.clientHeight, top: el.getBoundingClientRect().top }));
  await expect.poll(box).toEqual({ width: 200 + 2 * 58, height: 34, top: 0 });

  await emit(page, "avatar-notch", null);
  await expect.poll(async () => (await box()).height).toBe(32);
});

test("a row opens its details in the card, Back returns to the list, and Open opens its page", async ({ page }) => {
  await openDocked(page);
  await emit(page, "live", view({ line: EVENTS, rows: ROWS }));
  const card = page.locator("#card");
  await card.locator(".lcrow").nth(1).click();
  await expect(card).toHaveClass(/detail/);
  await expect(card.locator(".lchead b")).toHaveText("Event details");
  await expect(card.locator(".lchead small")).toHaveText("Google Calendar · 3 guests");
  await expect(card.locator(".lctitle")).toHaveText("Design Review");
  await expect(card.locator(".lcpeople span")).toHaveCount(3);
  await card.locator(".lcopen").click();
  await expect.poll(() => page.evaluate(() => window.__pill.calls.find(c => c.command === "open_url")?.args.url)).toBe("https://calendar.example.com/event/2");
  await card.locator(".lcback").click();
  await expect(card.locator(".lcrow")).toHaveCount(3);
});

test("a finished reply's card goes after a while, and a click dismisses it at once", async ({ page }) => {
  await page.clock.install();
  await openDocked(page);
  await emit(page, "live", view({ line: "Two meetings." }));
  const card = page.locator("#card");
  await expect(card).toBeVisible();
  await page.clock.fastForward(10000);
  await expect(card).toHaveCount(0);

  await emit(page, "live", view({ line: "Three meetings." }));
  await expect(card).toBeVisible();
  await card.locator("#reply").click();
  await page.clock.fastForward(500);
  await expect(card).toHaveCount(0);
  // Live mode goes on: the click did not leave it.
  expect(await page.evaluate(() => window.__pill.calls.map(c => c.command).filter(c => c === "leave_live_now" || c === "cancel_live" || c.includes("start_dragging")))).toEqual([]);
});

test("the capsule shows live mode's view when its page loads after live mode started", async ({ page }) => {
  await openDocked(page, view({ words: "Already talking" }));
  await expect(page.locator("#heard")).toHaveText("Already talking");
});

test("a failed reply says why in the capsule, and its x leaves", async ({ page }) => {
  await openDocked(page);
  await emit(page, "live", view({}));
  await emit(page, "live", { kind: "toast", text: "Out of model credits. Add credits at OpenRouter.", bad: true });
  await expect(page.locator("#line")).toHaveText("Out of model credits. Add credits at OpenRouter.");
  await expect(page.locator("#line")).toHaveClass(/bad/);

  await page.locator("#pill").hover();
  await page.locator("#leave").click();
  await expect.poll(() => page.evaluate(() => window.__pill.calls.some(c => c.command === "leave_live_now"))).toBe(true);

  await emit(page, "live", { kind: "left", draft: null, session: null, quiet: false, failure: null });
  await emit(page, "avatar-docked", false);
  await expect(page.locator("#pill")).toHaveCount(0);
  await expect(page.locator("#robot")).toBeVisible();
});

test("the screenshots: listening, at work, a reply with rows, and a row's details", async ({ page }, info) => {
  const out = process.env.VOICE_UI_DIR;
  test.skip(!out || info.project.name !== "macOS", "set VOICE_UI_DIR to write the screenshots");
  await openDocked(page, null, { width: 185, height: 32 });
  await page.setViewportSize({ width: 900, height: 620 });
  // A desktop behind the window, and the window centred on the screen's notch, as Rust puts it.
  await page.addStyleTag({ content: `html { background: radial-gradient(120% 70% at 30% 115%, #1f3fd0 0 38%, #4f8ff0 52%, transparent 60%), linear-gradient(180deg, #78c4f4, #b8cde6 70%, #c9d3ea) !important; min-height: 100% }
    body { background: transparent !important } .av.docked { left: 50% !important; transform: translateX(-50%) }` });
  const shots: [string, unknown, (() => Promise<void>) | null][] = [
    ["listening", view({}), null],
    ["hearing", view({ words: "What's on my calendar", partial: " for today" }), null],
    ["working", view({ phase: "thinking", step: "Moving design review", step_app: "googlecalendar" }), null],
    ["reply", view({ phase: "speaking", speaking: true, line: EVENTS, rows: ROWS }), null],
    ["detail", view({ line: EVENTS, rows: ROWS }), () => page.locator("#card .lcrow").nth(1).click()],
  ];
  for (const [name, shown, then] of shots) {
    await emit(page, "live", shown);
    if (name === "listening") for (const level of [0.2, 0.7, 0.5]) await emit(page, "live", { kind: "level", level });
    if (then) await then();
    await page.waitForTimeout(600);
    await page.screenshot({ path: `${out}/voice-ui-${name}.png`, clip: { x: 150, y: 0, width: 600, height: 560 } });
  }
});

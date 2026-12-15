import { readFileSync } from "node:fs";
import { readFile } from "node:fs/promises";
import { extname, relative, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { expect, test, type Page } from "@playwright/test";
import { pageErrors } from "./harness.ts";

interface Stub { emit(name: string, payload: unknown): void; calls: { command: string; args: Record<string, unknown> }[] }
declare global { interface Window { __pill: Stub } }

/// Google Calendar's logo as the server hands it to the app, the one Composio serves.
const CALENDAR_SVG = readFileSync(new URL("./fixtures/googlecalendar.svg", import.meta.url), "utf8");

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
  await expect(page.locator("#robot")).toHaveCount(1);
  await expect.poll(() => page.evaluate(() => window.__pill.calls.some(c => c.command === "avatar_state"))).toBe(true);
}

const view = (over: Record<string, unknown>) => ({
  kind: "view", phase: "listening", words: "", partial: "", line: null, prev: null, step: null, speaking: false, pause_sends: true,
  session: "chat-1", title: null, hold_only: false, finishing: false, sheet: false, step_app: null, reply: "", rows: [], progress: null, sounds: true, ...over,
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

test("docked, live mode is a black capsule around the notch: the robot and the bars, the words, the step, then the reply", async ({ page }) => {
  const errors = pageErrors(page);
  await openDocked(page);
  const pill = page.locator("#pill");

  // Until the microphone sends its first sound it says it is starting, with a spinner and flat bars.
  await emit(page, "live", view({ ready: false }));
  await expect(page.locator("#line")).toHaveText("Starting…");
  await expect(pill.locator(".lpspin")).toHaveCount(1);
  await expect(pill.locator(".lpdot")).toHaveCount(0);
  await expect(pill.locator(".lpwave.on")).toHaveCount(0);

  await emit(page, "live", view({}));
  await expect(pill.locator("#robot")).toBeVisible();
  await expect(pill.locator("#ready.lpdot.ready")).toHaveCount(1);
  await expect(pill.locator(".lpdot:not(.off)")).toHaveCount(1);
  await expect(pill.locator(".lpwave.on i")).toHaveCount(5);
  await expect(page.locator("#card")).toHaveCount(0);
  await expect(page.locator("#chip")).toHaveCount(0);
  await expect(page.locator("#say")).toBeHidden();
  const small = await lastFit(page);

  // The bars follow the voice's level.
  const height = () => pill.locator(".lpwave i").nth(3).evaluate(el => el.getBoundingClientRect().height);
  const quiet = await height();
  await emit(page, "live", { kind: "level", level: 0.9 });
  await expect.poll(height).toBeGreaterThan(quiet + 4);

  // Hands-free, the words still being heard show greyed after the settled ones, left of the notch.
  await emit(page, "live", view({ words: "Open my GitHub", partial: " notifica" }));
  await expect(page.locator("#line")).toHaveText("Open my GitHub notifica");
  await expect(page.locator("#line .pt")).toHaveText(" notifica");
  // Words the guess kept as it grew show white; only its changing tail is grey.
  await emit(page, "live", view({ partial: "Open my GitHub notifica", steady: "Open my " }));
  await expect(page.locator("#line")).toHaveText("Open my GitHub notifica");
  await expect(page.locator("#line .pt")).toHaveText(" GitHub notifica");
  // A lone word still changing shows nothing yet.
  await emit(page, "live", view({ partial: "And" }));
  await expect(page.locator("#line")).toHaveCount(0);

  await emit(page, "live", { kind: "sent", session: "chat-1", text: "Open my GitHub notifications", run: "run-1" });
  await emit(page, "live", view({ phase: "thinking", step: "Opening github.com", step_app: "googlecalendar", progress: { done: 2, total: 3 } }));
  await expect(page.locator("#line")).toHaveText("Opening github.com");
  await expect(page.locator("#progress")).toHaveText("2/3");
  await expect(pill.locator(".lpapp .dapp")).toHaveAttribute("data-app", "googlecalendar");

  await emit(page, "live", view({ line: "Done.", reply: "Opened, **62** notifications" }));
  await expect(page.locator("#reply")).toHaveText("Opened, 62 notifications");
  await expect(page.locator("#card")).toHaveCount(0);
  expect(await pill.evaluate(el => getComputedStyle(el).backgroundColor)).toBe("rgb(0, 0, 0)");

  // A reply with results grows it downward.
  await emit(page, "live", view({ line: "3 events today", rows: ROWS }));
  await expect(page.locator("#card .lprowitem")).toHaveCount(3);
  await expect(page.locator("#card .lprowitem .lpic .dapp.logo img")).toHaveCount(3);
  await expect(page.locator("#card .lpfoot")).toContainText("Talk to reply");
  await expect.poll(async () => Number((await lastFit(page))?.height)).toBeGreaterThan(Number(small?.height));
  expect(errors).toEqual([]);
});

test("the capsule is as tall as the notch and keeps the notch's space empty in its middle", async ({ page }) => {
  await openDocked(page, view({ words: "Open my GitHub notifications please" }), { width: 200, height: 32 });
  const pill = page.locator("#pill");
  await expect.poll(() => pill.evaluate(el => el.clientHeight)).toBe(32);
  // The middle column is the notch, centred in the capsule.
  await expect.poll(() => pill.evaluate(el => {
    const box = el.getBoundingClientRect(), gap = el.querySelector(".lpnotch")?.getBoundingClientRect();
    return gap ? Math.round(gap.width) === 200 && Math.abs((gap.left + gap.right) / 2 - (box.left + box.right) / 2) <= 1 : false;
  })).toBe(true);

  await emit(page, "avatar-notch", null);
  await expect.poll(() => pill.evaluate(el => el.clientHeight)).toBe(24);
});

test("words too long for the line show whole under it, wrapping, and the notch stays in the capsule's middle", async ({ page }) => {
  const errors = pageErrors(page);
  await openDocked(page, null, { width: 200, height: 32 });
  const pill = page.locator("#pill");
  const centred = () => pill.evaluate(el => {
    const box = el.getBoundingClientRect(), gap = el.querySelector(".lpnotch")?.getBoundingClientRect();
    return gap ? Math.abs((gap.left + gap.right) / 2 - (box.left + box.right) / 2) <= 1 : false;
  });

  await emit(page, "live", view({ line: "Done." }));
  await expect(pill.locator(".lpleft #reply")).toHaveText("Done.");
  await expect(pill).not.toHaveClass(/tall/);
  const short = await lastFit(page);

  const long = "Unliked the Polymarket post; it's back to 73 likes, and the feed shows the rest of the posts as they were before.";
  await emit(page, "live", view({ line: long }));
  const body = pill.locator(".lpbody #reply");
  await expect(body).toHaveText(long);
  await expect(pill).toHaveClass(/tall/);
  await expect(pill.locator(".lpleft .lptext")).toHaveCount(0);
  // Measured, not guessed from its length.
  expect(await pill.locator(".lpmeasure").evaluate(el => el.scrollWidth)).toBeGreaterThan(260);
  // All of it shows, over more than one line.
  expect(await body.evaluate(el => el.scrollWidth <= el.clientWidth && el.getBoundingClientRect().height > 30)).toBe(true);
  await expect.poll(centred).toBe(true);
  await expect.poll(async () => Number((await lastFit(page))?.height)).toBeGreaterThan(Number(short?.height));

  // The user's words too, and a click on a long reply still dismisses it.
  await emit(page, "live", view({ words: "Open my GitHub notifications and tell me which ones are about the release we did on Monday" }));
  await expect(pill.locator(".lpbody #line")).toContainText("about the release we did on Monday");
  await emit(page, "live", view({ line: long }));
  await body.click();
  await expect(page.locator("#reply")).toHaveCount(0);
  expect(errors).toEqual([]);
});

test("a row opens its details in the capsule, Back returns to the list, and Open opens its page", async ({ page }) => {
  await openDocked(page);
  await emit(page, "live", view({ line: EVENTS, rows: ROWS }));
  const card = page.locator("#card");
  await card.locator(".lprowitem").nth(1).click();
  await expect(card.locator(".lphead b")).toHaveText("Event details");
  await expect(card.locator(".lphead small")).toHaveText("Google Calendar · 3 guests");
  await expect(card.locator(".lptitle")).toHaveText("Design Review");
  await expect(card.locator(".lppeople span")).toHaveCount(3);
  await card.locator(".lpopen").click();
  await expect.poll(() => page.evaluate(() => window.__pill.calls.find(c => c.command === "open_url")?.args.url)).toBe("https://calendar.example.com/event/2");
  await card.locator(".lpback").click();
  await expect(card.locator(".lprowitem")).toHaveCount(3);
});

test("a finished reply goes after a while, and a click dismisses it at once", async ({ page }) => {
  await page.clock.install();
  await openDocked(page);
  await emit(page, "live", view({ line: "Two meetings." }));
  const reply = page.locator("#reply");
  await expect(reply).toBeVisible();
  await page.clock.fastForward(10000);
  await expect(reply).toHaveCount(0);

  await emit(page, "live", view({ line: "Three meetings.", rows: ROWS }));
  await expect(page.locator("#card")).toBeVisible();
  await page.locator("#card .lpfoot").click();
  await expect(page.locator("#card")).toHaveCount(0);
  await expect(reply).toHaveCount(0);
  // Live mode goes on: the click did not leave it.
  expect(await page.evaluate(() => window.__pill.calls.map(c => c.command).filter(c => c === "leave_live_now" || c === "cancel_live" || c.includes("start_dragging")))).toEqual([]);
});

test("the capsule shows live mode's view when its page loads after live mode started", async ({ page }) => {
  await openDocked(page, view({ words: "Already talking" }));
  await expect(page.locator("#line")).toHaveText("Already talking");
});

test("a failed reply says why in the capsule, a stop greys it, and its x leaves", async ({ page }) => {
  await openDocked(page);
  await emit(page, "live", view({}));
  await emit(page, "live", { kind: "toast", text: "Out of model credits. Add credits at OpenRouter.", bad: true });
  await expect(page.locator("#line")).toHaveText("Out of model credits. Add credits at OpenRouter.");
  await expect(page.locator("#line")).toHaveClass(/bad/);
  await emit(page, "live", { kind: "toast", text: "Stopped", bad: false });
  await expect(page.locator("#pill")).toHaveClass(/stopped/);
  await expect(page.locator(".lpdot.off")).toHaveCount(1);

  await page.locator("#pill").hover();
  await page.locator("#leave").click();
  await expect.poll(() => page.evaluate(() => window.__pill.calls.some(c => c.command === "leave_live_now"))).toBe(true);

  await emit(page, "live", { kind: "left", draft: null, session: null, quiet: false, failure: null });
  await emit(page, "avatar-docked", false);
  await expect(page.locator("#pill")).toHaveCount(0);
  await expect(page.locator("#robot")).toBeVisible();
});

test("live mode's sounds play at its moments, never while the user talks, and not with sounds off", async ({ page }) => {
  await page.addInitScript(() => {
    const played: number[][] = [];
    Reflect.set(window, "__tones", played);
    class Node { connect<T>(next: T): T { return next; } }
    class Osc extends Node { type = "sine"; frequency = { value: 0 }; start() { played.at(-1)?.push(this.frequency.value); } stop() {} }
    class Gain extends Node { gain = { setValueAtTime() {}, linearRampToValueAtTime() {}, exponentialRampToValueAtTime() {} }; }
    class Context { state = "running"; currentTime = 0; destination = {}; createOscillator() { return new Osc(); } createGain() { return new Gain(); } resume() { return Promise.resolve(); } }
    // Each sound starts its own list of tones.
    const make = Context.prototype.createOscillator;
    let last = -1;
    Context.prototype.createOscillator = function (this: Context) { if (this.currentTime !== last || played.length === 0) { played.push([]); last = this.currentTime; } this.currentTime += 1; return make.call(this); };
    Object.assign(window, { AudioContext: Context });
  });
  await openDocked(page);
  const tones = () => page.evaluate(() => (Reflect.get(window, "__tones") as number[][]).flat());
  // Ready plays when the microphone sends its first sound, not as live mode starts.
  await emit(page, "live", view({ ready: false }));
  await page.waitForTimeout(100);
  expect(await tones()).toEqual([]);
  await emit(page, "live", view({}));
  await expect.poll(tones).toEqual([660, 990]);
  await emit(page, "live", view({ words: "open my mail" }));
  await emit(page, "live", { kind: "toast", text: "Stopped", bad: false });
  await expect.poll(tones).toEqual([660, 990]);
  await emit(page, "live", view({}));
  await emit(page, "live", { kind: "sent", session: "chat-1", text: "open my mail", run: "run-1" });
  await expect.poll(tones).toEqual([660, 990, 880]);
  await emit(page, "live", view({ phase: "speaking", line: "Your mail is open." }));
  await emit(page, "live", view({ line: "Your mail is open." }));
  await expect.poll(tones).toEqual([660, 990, 880, 990, 1320]);
  await emit(page, "live", view({ sounds: false }));
  await emit(page, "live", { kind: "toast", text: "Out of model credits.", bad: true });
  await page.waitForTimeout(100);
  expect(await tones()).toEqual([660, 990, 880, 990, 1320]);
});

test("the screenshots: listening, hearing, at work, done, a reply with rows, a row's details, and stopped", async ({ page }, info) => {
  const out = process.env.VOICE_UI_DIR;
  test.skip(!out || info.project.name !== "macOS", "set VOICE_UI_DIR to write the screenshots");
  await openDocked(page, null, { width: 185, height: 32 });
  await page.setViewportSize({ width: 900, height: 420 });
  // A desktop behind the window with a menu bar, the window centred on the screen's notch, as Rust puts it.
  await page.addStyleTag({ content: `html { background: linear-gradient(rgba(255,255,255,.35) 0 32px, transparent 32px), linear-gradient(180deg, #5aa8ff, #9cc8ff 60%, #3268e6) !important; min-height: 100% }
    body { background: transparent !important } .av.docked { left: 50% !important; transform: translateX(-50%) }` });
  const shots: [string, unknown, (() => Promise<void>) | null][] = [
    ["listening", view({}), null],
    ["hearing", view({ words: "Open my GitHub", partial: " notifica" }), null],
    ["working", view({ phase: "thinking", step: "Opening github.com", progress: { done: 2, total: 3 } }), null],
    ["done", view({ line: "Opened, 62 notifications" }), null],
    ["long", view({ line: "Unliked the Polymarket post; it's back to 73 likes, and the feed shows the rest of the posts as they were before." }), null],
    ["long-hearing", view({ words: "I can see the feed posts, not their full text or", partial: " who wrote them" }), null],
    ["reply", view({ line: "3 events today", rows: ROWS }), null],
    ["detail", view({ line: "3 events today", rows: ROWS }), () => page.locator("#card .lprowitem").nth(1).click()],
    ["stopped", view({}), () => emit(page, "live", { kind: "toast", text: "Stopped", bad: false })],
  ];
  for (const [name, shown, then] of shots) {
    await emit(page, "live", shown);
    if (name === "listening") for (const level of [0.2, 0.7, 0.5]) await emit(page, "live", { kind: "level", level });
    if (then) await then();
    await page.waitForTimeout(500);
    await page.screenshot({ path: `${out}/voice-compact-${name}.png`, clip: { x: 150, y: 0, width: 600, height: name === "detail" || name === "reply" ? 300 : name.startsWith("long") ? 160 : 120 } });
  }
});

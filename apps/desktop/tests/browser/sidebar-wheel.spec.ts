import { expect, test, type Page } from "@playwright/test";
import { openDesktop, pageErrors } from "./harness.ts";

const linked = { link: "linked", signed_out: false, server: true, live: false, session: null };
/// Enough pinned chats that the sidebar's list scrolls in a short window.
const chats = Array.from({ length: 24 }, (_, i) => ({ id: `chat-${i}`, title: `Chat number ${i + 1}`, pinned: i < 18, updated_at: 100 - i }));

const list = (page: Page) => page.locator("#side .cc-side-list");
const scrollTop = (page: Page) => list(page).evaluate(el => el.scrollTop);

/// Each row's top in the list's scrolled content, top to bottom.
const rowTops = (page: Page) => list(page).evaluate(el => {
  const box = el.getBoundingClientRect();
  return [...el.querySelectorAll(".cc-si")].map(row => Math.round(row.getBoundingClientRect().top - box.top + el.scrollTop));
});

/// Waits until the list has stopped moving for a few frames.
const settled = (page: Page) => list(page).evaluate(el => new Promise<number>(resolve => {
  let last = -1, still = 0;
  const frame = () => {
    if (Math.abs(el.scrollTop - last) < 0.5) still++; else still = 0;
    last = el.scrollTop;
    if (still >= 10) resolve(el.scrollTop); else requestAnimationFrame(frame);
  };
  requestAnimationFrame(frame);
}));

async function openList(page: Page) {
  await page.setViewportSize({ width: 1000, height: 420 });
  await openDesktop(page, { status: linked, list_sessions: chats });
  await expect(page.locator("#side .cc-grp.pinned .cc-chat")).toHaveCount(18);
  const box = await list(page).boundingBox();
  if (!box) throw new Error("no sidebar list");
  await page.mouse.move(box.x + box.width / 2, box.y + box.height / 2);
  expect(await list(page).evaluate(el => el.scrollHeight > el.clientHeight + 200)).toBe(true);
}

/// The first row top past `at`, or before it going up.
const next = (tops: number[], at: number) => tops.find(top => top > at + 1) ?? Number.NaN;

test("each wheel tick steps cleanly and accelerates on rapid spins", async ({ page }) => {
  const errors = pageErrors(page);
  await openList(page);
  const tops = await rowTops(page);
  expect(await scrollTop(page)).toBe(0);

  // Where the list is each frame after one tick: over several frames, not a jump.
  const frames = list(page).evaluate(el => new Promise<number[]>(resolve => {
    const seen: number[] = [], until = performance.now() + 500;
    const sample = () => { seen.push(el.scrollTop); if (performance.now() < until) requestAnimationFrame(sample); else resolve(seen); };
    requestAnimationFrame(sample);
  }));
  await page.mouse.wheel(0, 100);
  const seen = await frames;
  const one = next(tops, 0);
  expect(await settled(page)).toBeCloseTo(one, 0);
  expect(seen.filter(at => at > 0.5 && at < one - 0.5).length).toBeGreaterThan(0);

  // Three quick ticks accelerate past three rows (1 + 2 + 3 = 6 rows).
  for (let i = 0; i < 3; i++) await page.mouse.wheel(0, 100);
  let target = one;
  for (let i = 0; i < 6; i++) target = next(tops, target);
  expect(await settled(page)).toBeCloseTo(target, 0);

  // A tick up reverses by one row.
  const prev = tops.findLast(top => top < target - 1) ?? 0;
  await page.mouse.wheel(0, -100);
  expect(await settled(page)).toBeCloseTo(prev, 0);
  expect(errors).toEqual([]);
});

test("with reduced motion a tick still moves one row, at once", async ({ page }) => {
  await page.emulateMedia({ reducedMotion: "reduce" });
  await openList(page);
  const tops = await rowTops(page);
  await page.mouse.wheel(0, 100);
  await expect.poll(() => scrollTop(page), { timeout: 200 }).toBe(next(tops, 0));
  await page.waitForTimeout(300);
  await page.mouse.wheel(0, 100);
  await expect.poll(() => scrollTop(page), { timeout: 200 }).toBe(next(tops, next(tops, 0)));
});

test("small pixel scrolls, as from a trackpad, scroll freely", async ({ page }) => {
  await openList(page);
  for (let i = 0; i < 6; i++) await page.mouse.wheel(0, 6);
  expect(await settled(page)).toBeGreaterThan(0);
});

test("Chats shows ten rows and ticks independently", async ({ page }) => {
  await openDesktop(page, { status: linked, list_sessions: chats.map(chat => ({ ...chat, pinned: false })) });
  const panel = page.locator("#side .cc-chat-scroll");
  const rows = panel.locator(".cc-chat");
  await expect(rows).toHaveCount(chats.length);
  await expect(rows.nth(9)).toBeInViewport({ ratio: 1 });
  await expect(rows.nth(10)).not.toBeInViewport();
  await panel.hover();
  await page.mouse.wheel(0, 100);
  await expect(rows.first()).not.toBeInViewport();
  await expect(rows.nth(10)).toBeInViewport({ ratio: 1 });
  await expect(rows.nth(11)).not.toBeInViewport();
  expect(await scrollTop(page)).toBe(0);
});

test("slow mouse notches on a Mac glide the chats forward, and the way back up moves nothing", async ({ page }, info) => {
  test.skip(info.project.name === "Windows", "macOS sends 4 px notches");
  await openDesktop(page, { status: linked, list_sessions: chats.map(chat => ({ ...chat, pinned: false })) });
  const panel = page.locator("#side .cc-chat-scroll");
  const rows = panel.locator(".cc-chat");
  await expect(rows).toHaveCount(chats.length);
  const before = await panel.boundingBox();
  const row = await panel.evaluate(el => { const tops = [...el.querySelectorAll(".cc-si")].map(item => item.getBoundingClientRect().top); return (tops[1] ?? 0) - (tops[0] ?? 0); });
  await panel.hover();

  const seen = await panel.evaluateHandle(el => {
    const tops: number[] = [];
    const sample = () => { tops.push(el.scrollTop); requestAnimationFrame(sample); };
    requestAnimationFrame(sample);
    return tops;
  });
  for (let i = 0; i < 3; i++) await page.mouse.wheel(0, 4);
  await expect.poll(() => panel.evaluate(el => el.scrollTop)).toBeCloseTo(row * 3, 0);
  expect(await seen.evaluate(tops => tops.every((top, i) => i === 0 || top >= (tops[i - 1] ?? 0)))).toBe(true);

  const back = page.getByRole("button", { name: "Scroll to latest chats" });
  await expect(back).toBeVisible();
  expect(await panel.boundingBox()).toEqual(before);
  await page.screenshot({ path: info.outputPath("scrolled.png"), clip: { x: 0, y: 0, width: 320, height: 700 } });

  await back.click();
  await expect(back).toBeHidden();
  expect(await panel.evaluate(el => el.scrollTop)).toBeLessThan(1);
});

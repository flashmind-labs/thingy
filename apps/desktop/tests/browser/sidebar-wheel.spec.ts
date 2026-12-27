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
  await expect(page.locator("#side .cc-chat.pinned")).toHaveCount(18);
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

  // Where the list is each frame after one tick, until it has stopped: over several frames, not a jump.
  // Sent from the page, so the first frame looked at is the first one after it.
  const seen = await list(page).evaluate(el => new Promise<number[]>(resolve => {
    const frames: number[] = [];
    let still = 0;
    const sample = () => {
      const at = el.scrollTop;
      still = at > 0 && Math.abs(at - (frames.at(-1) ?? 0)) < 0.5 ? still + 1 : 0;
      frames.push(at);
      if (still >= 10) resolve(frames); else requestAnimationFrame(sample);
    };
    el.dispatchEvent(new WheelEvent("wheel", { deltaY: 100, bubbles: true, cancelable: true }));
    requestAnimationFrame(sample);
  }));
  const one = next(tops, 0);
  expect(await settled(page)).toBeCloseTo(one, 0);
  expect(seen.filter(at => at > 0.5 && at < one - 0.5).length).toBeGreaterThan(0);

  // Three quick ticks accelerate past three rows (1 + 2 + 3 = 6 rows).
  // Sent from the page, so a busy computer does not space them out.
  await list(page).evaluate(el => { for (let i = 0; i < 3; i++) el.dispatchEvent(new WheelEvent("wheel", { deltaY: 100, bubbles: true, cancelable: true })); });
  let target = one;
  for (let i = 0; i < 6; i++) target = next(tops, target);
  expect(await settled(page)).toBeCloseTo(target, 0);

  // A tick up reverses by one row.
  const prev = tops.findLast(top => top < target - 1) ?? 0;
  await page.mouse.wheel(0, -100);
  expect(await settled(page)).toBeCloseTo(prev, 0);
  expect(errors).toEqual([]);
});

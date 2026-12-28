import { expect, test, type Page } from "@playwright/test";
import { openDesktop, startReply } from "./harness.ts";


/// Opens an empty chat whose next prompt hands back a function that sends the turn's events.
async function liveTurn(page: Page) {
  await openDesktop(page, { open_session: [], session_agents: [], session_files: [], session_sources: [] });
  return startReply(page, "Tidy my inbox");
}

test("a reply finished in another chat opens from the bell", async ({ page }) => {
  const send = await liveTurn(page);
  await page.evaluate(() => window.__navigation.open({ chat: { session: "other-chat" } }));
  await expect(page.locator("#ask")).toBeVisible();
  await send({ kind: "finished", status: "completed" });
  await expect(page.locator(".nt-n")).toHaveText("1");
  await page.locator(".nt-bell").click();
  await page.locator(".nt-row", { hasText: "Reply ready" }).click();
  await expect(page.locator(".nt-pop")).toHaveCount(0);
  await expect(page.locator(".nt-n")).toHaveCount(0);
  await expect.poll(() => page.evaluate(() => window.__navigation.calls().filter(c => c.command === "open_session").at(-1)?.args.id)).toBe("live-chat");
  await page.locator(".nt-bell").click();
  await expect(page.locator(".nt-row")).toHaveCount(0);
});

test("spinners stop with the window and go on only once the page draws again", async ({ page }) => {
  await openDesktop(page);
  const root = page.locator("html");
  await page.evaluate(() => {
    const spinner = document.createElement("span");
    spinner.className = "dspin";
    document.body.append(spinner);
    window.__navigation.emit("center-hidden", null);
  });
  await expect(root).toHaveAttribute("data-hidden", "");
  const playing = () => page.evaluate(() => getComputedStyle(document.querySelector("body > .dspin")!).animationPlayState);
  expect(await playing()).toBe("paused");

  // The app says the window shows before WebKit draws the page.
  await page.evaluate(() => {
    const frames: FrameRequestCallback[] = [];
    const draw = window.requestAnimationFrame;
    window.requestAnimationFrame = frame => frames.push(frame);
    Reflect.set(window, "drawAgain", () => { window.requestAnimationFrame = draw; for (const frame of frames) frame(performance.now()); });
    window.__navigation.emit("center-shown", null);
  });
  expect(await playing()).toBe("paused");

  await page.evaluate(() => Reflect.get(window, "drawAgain")());
  await expect(root).not.toHaveAttribute("data-hidden");
  expect(await playing()).toBe("running");
});

import { expect, test, type Page } from "@playwright/test";
import { openDesktop } from "./harness.ts";

const linked = { link: "linked", signed_out: false, server: true, live: false, session: null };

/// Opens an empty chat whose next prompt hands back a function that sends the turn's events.
async function liveTurn(page: Page) {
  await openDesktop(page, { status: linked, open_session: [], session_agents: [], session_files: [], session_sources: [] });
  await page.evaluate(() => {
    const invoke = window.__TAURI__.core.invoke;
    window.__TAURI__.core.invoke = async <T>(command: string, args?: Record<string, unknown>) => {
      if (command === "send_prompt" && args?.onEvent && typeof args.onEvent === "object" && "onmessage" in args.onEvent) {
        const channel = args.onEvent;
        Reflect.set(window, "turnEvent", (event: unknown) => { if (typeof channel.onmessage === "function") channel.onmessage(event); });
        return new Promise<T>(() => {});
      }
      return invoke<T>(command, args);
    };
  });
  await page.evaluate(() => window.__navigation.open({ chat: { session: "live-chat" } }));
  await page.locator("#ask").fill("Tidy my inbox");
  await page.locator("#ask").press("Enter");
  await expect.poll(() => page.evaluate(() => typeof Reflect.get(window, "turnEvent"))).toBe("function");
  return (event: unknown) => page.evaluate(value => Reflect.get(window, "turnEvent")(value), event);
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

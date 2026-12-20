import { expect, test, type Page } from "@playwright/test";
import { openDesktop, pageErrors } from "./harness.ts";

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

const started = { kind: "tool_started", call_id: "call-1", name: "web_search", description: "Search mail" };
const result = { kind: "tool_result", call_id: "call-1", name: "web_search", success: true, file: null, images: [], products: null, cards: null, chart: null };

test("a step seen running rises in and draws its check when it finishes", async ({ page }) => {
  const errors = pageErrors(page);
  const send = await liveTurn(page);
  const row = page.locator("#body .tool.row");

  await send(started);
  await expect(row).toHaveClass(/dstep-in/);
  await expect(row.locator(".mk .dspin")).toBeVisible();
  await row.evaluate(el => { el.dataset.identity = "kept"; });

  await send(result);
  const mark = row.locator(".mk .dok.drawn");
  await expect(mark).toBeVisible();
  await expect(row).toHaveAttribute("data-identity", "kept");
  expect(await mark.locator("path").evaluate(el => getComputedStyle(el).animationName)).toBe("dcheck-draw");
  await expect.poll(() => mark.locator(".dring").evaluate(el => getComputedStyle(el).opacity)).toBe("0");
  expect(errors).toEqual([]);
});

test("a reopened chat shows its steps' checks without animating them", async ({ page }) => {
  const errors = pageErrors(page);
  const step = { kind: "tool", name: "web_search", label: "Search mail", success: true, route: null, file: null, images: [], products: null, cards: null, chart: null };
  const history = [{ role: "user", text: "Tidy my inbox", at: 1, images: [], model: "", thinking: "" }, { role: "assistant", steps: [step, { kind: "text", html: "<p>Done.</p>" }], replies: [], model: "" }];
  await openDesktop(page, { status: linked, open_session: history, session_agents: [], session_files: [], session_sources: [] });
  await page.evaluate(() => window.__navigation.open({ chat: { session: "chat-example" } }));
  await page.locator("#body .tools .hd[data-turn]").click();
  const row = page.locator("#body .tool.row");

  await expect(row.locator(".mk .dok")).toBeVisible();
  await expect(row).not.toHaveClass(/dstep-in/);
  await expect(row.locator(".mk .dok.drawn")).toHaveCount(0);
  expect(errors).toEqual([]);
});

test("with Reduce motion a step's spinner keeps turning and its check fades in", async ({ page }) => {
  const errors = pageErrors(page);
  await page.emulateMedia({ reducedMotion: "reduce" });
  const send = await liveTurn(page);
  const row = page.locator("#body .tool.row");

  await send(started);
  expect(await row.locator(".mk .dspin").evaluate(el => getComputedStyle(el).animationName)).toBe("spin");
  expect(await row.evaluate(el => getComputedStyle(el).animationName)).toBe("dfade");

  await send(result);
  const mark = row.locator(".mk .dok.drawn");
  await expect(mark).toBeVisible();
  expect(await mark.locator("svg").evaluate(el => getComputedStyle(el).animationName)).toBe("dfade");
  expect(await mark.locator("path").evaluate(el => getComputedStyle(el).strokeDashoffset)).toBe("0px");
  expect(await mark.locator(".dring").evaluate(el => getComputedStyle(el).opacity)).toBe("0");
  expect(errors).toEqual([]);
});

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

test("a reply finished in the foreground leaves the bell empty", async ({ page }) => {
  const send = await liveTurn(page);
  await send({ kind: "finished", status: "completed" });
  await page.locator(".nt-bell").click();
  await expect(page.locator(".nt-empty")).toBeVisible();
});

test("the selected chat notifies when its window loses focus", async ({ page }) => {
  const send = await liveTurn(page);
  await page.evaluate(() => Object.defineProperty(document, "hasFocus", { value: () => false }));
  await send({ kind: "finished", status: "completed" });
  await expect(page.locator(".nt-n")).toHaveText("1");
});

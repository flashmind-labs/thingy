import { expect, test, type Page } from "@playwright/test";
import { openDesktop } from "./harness.ts";

const LINKED = { link: "linked", signed_out: false, server: true, live: false, session: null };

/// Holds `send_prompt` open and exposes its channel as `window.sendChatEvent`.
async function holdReplies(page: Page) {
  await page.evaluate(() => {
    const invoke = window.__TAURI__.core.invoke;
    window.__TAURI__.core.invoke = async <T>(command: string, args?: Record<string, unknown>) => {
      if (command === "send_prompt" && args?.onEvent && typeof args.onEvent === "object" && "onmessage" in args.onEvent) {
        const channel = args.onEvent;
        Reflect.set(window, "sendChatEvent", (event: unknown) => { if (typeof channel.onmessage === "function") channel.onmessage(event); });
        return new Promise<T>(() => {});
      }
      return invoke<T>(command, args);
    };
  });
}

const chatEvent = (page: Page, event: unknown) => page.evaluate(event => Reflect.get(window, "sendChatEvent")(event), event);

test("a running reply lights the composer and breathes a caret at its last text", async ({ page }) => {
  await openDesktop(page, { status: LINKED, open_session: [], session_agents: [], session_files: [], session_sources: [] });
  await holdReplies(page);
  await page.evaluate(() => window.__navigation.open({ chat: { session: "live-chat" } }));
  const composer = page.locator(".dinput.dgrow");
  await expect(composer).not.toHaveAttribute("data-busy");

  await page.locator("#ask").fill("Explain");
  await page.locator("#ask").press("Enter");
  await expect.poll(() => page.evaluate(() => typeof Reflect.get(window, "sendChatEvent"))).toBe("function");
  await expect(composer).toHaveAttribute("data-busy", "");
  await expect(composer.locator(".drim")).toHaveCount(1);

  await chatEvent(page, { kind: "text", segment: 0, html: "<p>First words</p>" });
  const reply = page.locator(".dcoderen.agent");
  await expect(reply).toContainText("First words");
  await expect(reply).toHaveClass(/\bwriting\b/);

  await chatEvent(page, { kind: "tool_started", call_id: "call-1", name: "web_search", description: "Read the page", parent: null });
  await expect(reply).not.toHaveClass(/\bwriting\b/);

  await chatEvent(page, { kind: "finished", status: "completed" });
  await expect(composer).not.toHaveAttribute("data-busy");
  await expect(page.locator(".dcoderen.agent.writing")).toHaveCount(0);
});

test("a message sent now pops up once; an opened chat's messages do not", async ({ page }) => {
  const history = [{ role: "user", text: "Old question", at: 1, images: [], model: "", thinking: "" }, { role: "assistant", steps: [{ kind: "text", html: "<p>Old answer</p>" }], replies: [], model: "" }];
  await openDesktop(page, { status: LINKED, open_session: history, session_agents: [], session_files: [], session_sources: [] });
  await holdReplies(page);
  await page.evaluate(() => window.__navigation.open({ chat: { session: "chat-example" } }));
  await expect(page.locator(".dcoderen.agent")).toContainText("Old answer");
  await expect(page.locator(".dcoderen.user")).toHaveCount(1);
  await expect(page.locator(".dcoderen.user.fresh")).toHaveCount(0);

  // A hidden window holds the pop, so it can be seen before it ends.
  await page.evaluate(() => document.documentElement.setAttribute("data-hidden", ""));
  await page.locator("#ask").fill("New question");
  await page.locator("#ask").press("Enter");
  const sent = page.locator(".dcoderen.user").filter({ hasText: "New question" });
  await expect(sent).toHaveClass(/\bfresh\b/);
  await expect(page.locator(".dcoderen.user.fresh")).toHaveCount(1);

  await page.evaluate(() => document.documentElement.removeAttribute("data-hidden"));
  await expect(sent).not.toHaveClass(/\bfresh\b/);
});

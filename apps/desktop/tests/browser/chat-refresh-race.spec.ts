import { expect, test } from "@playwright/test";
import { captureRun, openDesktop, runEvents } from "./harness.ts";

test("a history read started before a completed run cannot replace the new turn", async ({ page }) => {
  const user = { role: "user", text: "Original question", at: 1, images: [], model: "", thinking: "" };
  const answer = { role: "assistant", steps: [{ kind: "text", html: "<p>Original answer</p>" }], replies: [], model: "" };
  const nextUser = { ...user, text: "New question", at: 2 };
  const nextAnswer = { ...answer, steps: answer.steps.map(step => step.kind === "text" ? { ...step, html: "<p>New answer</p>" } : step) };
  await openDesktop(page, { status: { link: "linked", signed_out: false, server: true, live: false, session: null }, open_session: [user, answer], session_agents: [], session_files: [], session_sources: [] });
  await page.evaluate(() => window.__navigation.open({ chat: { session: "chat-example" } }));
  await expect(page.locator("#body")).toContainText("Original answer");
  await page.evaluate(({ old, latest }) => {
    const invoke = window.__TAURI__.core.invoke;
    let reads = 0;
    window.__TAURI__.core.invoke = async <T>(command: string, args?: Record<string, unknown>) => {
      if (command === "open_session") {
        Reflect.set(window, "guardReads", ++reads);
        if (reads === 1) return new Promise<T>(resolve => Reflect.set(window, "finishOldRead", () => resolve(old as T)));
        return latest as T;
      }
      if (command === "send_prompt" && args?.onEvent && typeof args.onEvent === "object" && "onmessage" in args.onEvent) {
        const channel = args.onEvent;
        Reflect.set(window, "finishRun", () => { if (typeof channel.onmessage === "function") channel.onmessage({ kind: "finished", status: "completed" }); });
        return new Promise<T>(() => {});
      }
      return invoke<T>(command, args);
    };
  }, { old: [user, answer], latest: [user, answer, nextUser, nextAnswer] });
  await page.evaluate(() => window.__navigation.emit("sessions-changed", "chat-example"));
  await expect.poll(() => page.evaluate(() => Reflect.get(window, "guardReads"))).toBe(1);
  await page.locator("#ask").fill("New question");
  await page.locator("#ask").press("Enter");
  await expect(page.locator("#body")).toContainText("New question");
  await page.evaluate(() => { Reflect.get(window, "finishRun")(); Reflect.get(window, "finishOldRead")(); });
  await expect.poll(() => page.evaluate(() => Reflect.get(window, "guardReads"))).toBe(2);
  await expect(page.locator("#body")).toContainText("New answer");
  await expect(page.locator("#body")).toContainText("New question");
});

test("a chat says a command still runs until the server says none does", async ({ page }) => {
  await openDesktop(page, { status: { link: "linked", signed_out: false, server: true, live: false, session: null }, open_session: [], session_agents: [], session_files: [], session_sources: [] });
  await captureRun(page, "watch_commands");
  await page.evaluate(() => window.__navigation.open({ chat: { session: "chat-example" } }));
  const send = await runEvents(page);

  const line = page.locator("#runningCommands");
  await send({ commands: ["make render"] });
  await expect(line).toContainText("1 command still running");
  await expect(line).toContainText("make render");
  await page.screenshot({ path: "../../.artifacts/running-commands.png" });

  // A lost connection ends the stream; the chat asks again once it is back.
  await captureRun(page, "watch_commands");
  await page.evaluate(() => { Reflect.deleteProperty(window, "runEvent"); });
  await page.evaluate(() => window.__navigation.emit("server-reconnecting", true));
  await page.evaluate(() => window.__navigation.emit("server-reconnecting", false));
  const again = await runEvents(page);
  await again({ commands: ["make render"] });
  await expect(line).toContainText("1 command still running");

  await again({ commands: [] });
  await expect(line).toHaveCount(0);
});

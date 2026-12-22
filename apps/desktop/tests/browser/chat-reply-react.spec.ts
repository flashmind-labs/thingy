import { expect, test } from "@playwright/test";
import { openDesktop } from "./harness.ts";

test("streamed replies retain selection and host identity until selection clears", async ({ page }) => {
  await openDesktop(page, { status: { link: 'linked', signed_out: false, server: true, live: false, session: null }, open_session: [], session_agents: [], session_files: [], session_sources: [] });
  await page.evaluate(() => {
    const invoke = window.__TAURI__.core.invoke;
    window.__TAURI__.core.invoke = async <T>(command: string, args?: Record<string, unknown>) => {
      if (command === 'send_prompt' && args?.onEvent && typeof args.onEvent === 'object' && 'onmessage' in args.onEvent) {
        const channel = args.onEvent;
        Reflect.set(window, 'sendChatEvent', (event: unknown) => { if (typeof channel.onmessage === 'function') channel.onmessage(event); });
        return new Promise<T>(() => {});
      }
      return invoke<T>(command, args);
    };
  });
  await page.evaluate(() => window.__navigation.open({ chat: { session: 'live-chat' } }));
  await page.locator('#ask').fill('Explain');
  await page.locator('#ask').press('Enter');
  await expect.poll(() => page.evaluate(() => typeof Reflect.get(window, 'sendChatEvent'))).toBe('function');
  await page.evaluate(() => Reflect.get(window, 'sendChatEvent')({ kind: 'text', segment: 0, html: '<p>First reply</p>' }));
  const reply = page.locator('.dcoderen.agent');
  await expect(reply).toContainText('First reply');
  await reply.evaluate(el => {
    el.setAttribute('data-identity', 'kept');
    const range = document.createRange();
    range.selectNodeContents(el.querySelector('p')!);
    const selection = window.getSelection();
    selection?.removeAllRanges();
    selection?.addRange(range);
  });
  await page.evaluate(() => Reflect.get(window, 'sendChatEvent')({ kind: 'text', segment: 0, html: '<p>Updated reply</p>' }));
  await page.evaluate(() => new Promise<void>(resolve => requestAnimationFrame(() => requestAnimationFrame(() => resolve()))));
  await expect(reply).toContainText('First reply');
  expect(await page.evaluate(() => window.getSelection()?.toString())).toBe('First reply');
  await page.evaluate(() => window.getSelection()?.removeAllRanges());
  await expect(reply).toContainText('Updated reply');
  await expect(reply).toHaveAttribute('data-identity', 'kept');
});

test("changed follow-ups replace old actions and send the new choice", async ({ page }) => {
  const user = { role: "user", text: "Explain", at: 1, images: [], model: "", thinking: "" };
  const answer = { role: "assistant", steps: [{ kind: "text", html: "<p>Answer</p>" }], replies: ["Old suggestion"], model: "" };
  await openDesktop(page, { status: { link: "linked", signed_out: false, server: true, live: false, session: null }, open_session: [user, answer], session_agents: [], session_files: [], session_sources: [] });
  await page.evaluate(() => window.__navigation.open({ chat: { session: "chat-example" } }));
  await expect(page.getByRole("button", { name: "Old suggestion" })).toBeVisible();
  await page.evaluate(data => { window.__navigation.respond("open_session", data); window.__navigation.emit("sessions-changed", "chat-example"); }, [user, { ...answer, replies: ["New suggestion"] }]);
  const button = page.getByRole("button", { name: "New suggestion" });
  await expect(button).toBeVisible();
  await expect(page.getByRole("button", { name: "Old suggestion" })).toHaveCount(0);
  await button.evaluate(el => Reflect.set(window, "retiredSuggestions", el.closest(".dreplies")));
  await button.click();
  await expect.poll(() => page.evaluate(() => window.__navigation.calls().some(call => call.command === "send_prompt" && call.args.message === "New suggestion"))).toBe(true);
  await expect.poll(() => page.evaluate(() => { const node = Reflect.get(window, "retiredSuggestions"); return node instanceof HTMLElement && !node.isConnected; })).toBe(true);
});

test("approval cards remain stable during refresh and clean up on answer", async ({ page }) => {
  const user = { role: "user", text: "Please proceed", at: 1, images: [], model: "", thinking: "" };
  const approval = { role: "approval", query_id: "query-1", app: "Example app", action: "Update item", fields: [{ label: "Item", value: "Example" }] };
  await openDesktop(page, { status: { link: "linked", signed_out: false, server: true, live: false, session: null }, open_session: [user, approval], session_agents: [], session_files: [], session_sources: [] });
  await page.evaluate(() => window.__navigation.open({ chat: { session: "chat-example" } }));
  const card = page.locator(".dcard");
  await expect(card).toContainText("Update item?");
  await expect(card).toContainText("Example");
  await card.evaluate(el => Reflect.set(window, "oldApproval", el));
  const reads = await page.evaluate(() => window.__navigation.calls().filter(call => call.command === "open_session").length);
  await page.evaluate(() => window.__navigation.emit("sessions-changed", "chat-example"));
  await expect.poll(() => page.evaluate(() => window.__navigation.calls().filter(call => call.command === "open_session").length)).toBeGreaterThan(reads);
  expect(await card.evaluate(el => el === Reflect.get(window, "oldApproval"))).toBe(true);
  const current = page.locator(".dcard");
  await current.evaluate(el => Reflect.set(window, "answeredApproval", el));
  await current.getByRole("button", { name: /^Allow in this chat/ }).click();
  await expect.poll(() => page.evaluate(() => window.__navigation.calls().filter(call => call.command === "answer_approval").map(call => [call.args.queryId, call.args.decision]))).toEqual([["query-1", "session"]]);
  await expect.poll(() => page.evaluate(() => { const old = Reflect.get(window, "answeredApproval"); return old instanceof HTMLElement && !old.isConnected; })).toBe(true);
});

test("an approval answered elsewhere releases its card", async ({ page }) => {
  const user = { role: "user", text: "Please proceed", at: 1, images: [], model: "", thinking: "" };
  const approval = { role: "approval", query_id: "query-2", app: "Example app", action: "Update item", fields: [] };
  await openDesktop(page, { status: { link: "linked", signed_out: false, server: true, live: false, session: null }, open_session: [user, approval], session_agents: [], session_files: [], session_sources: [] });
  await page.evaluate(() => window.__navigation.open({ chat: { session: "chat-example" } }));
  const card = page.locator(".dcard");
  await expect(card).toBeVisible();
  await card.evaluate(el => Reflect.set(window, "remoteApproval", el));
  await page.evaluate(() => window.__navigation.emit("approval-answered", { session: "chat-example", query_id: "query-2" }));
  await expect(page.locator("#body")).toContainText("Answered");
  await expect.poll(() => page.evaluate(() => { const old = Reflect.get(window, "remoteApproval"); return old instanceof HTMLElement && !old.isConnected; })).toBe(true);
});

test("reply copy reports success and failure without replacing its focused button", async ({ page }) => {
  const history = [{ role: "user", text: "Explain", at: 1, images: [], model: "", thinking: "" }, { role: "assistant", steps: [{ kind: "text", html: "<p>Answer</p>" }], replies: [], model: "" }];
  await openDesktop(page, { status: { link: "linked", signed_out: false, server: true, live: false, session: null }, open_session: history, session_agents: [], session_files: [], session_sources: [] });
  await page.evaluate(() => window.__navigation.open({ chat: { session: "chat-example" } }));
  const button = page.locator('.dreplyacts [data-act="copyReply"]');
  await expect(button).toBeVisible();
  await page.evaluate(() => Object.defineProperty(navigator, "clipboard", { configurable: true, value: { writeText: async (value: string) => { Reflect.set(window, "copiedText", value); } } }));
  await button.click();
  await expect(button).toContainText("Copied");
  expect(await page.evaluate(() => Reflect.get(window, "copiedText"))).toBe("Answer");
  await button.evaluate(el => Reflect.set(window, "copyButton", el));
  await page.evaluate(() => window.__navigation.emit("sessions-changed", "chat-example"));
  expect(await button.evaluate(el => el === Reflect.get(window, "copyButton") && document.activeElement === el)).toBe(true);
  await expect(button).toContainText("Copy", { timeout: 3000 });
  await page.evaluate(() => {
    Object.defineProperty(navigator, "clipboard", { configurable: true, value: { writeText: async () => { throw new Error("blocked"); } } });
    document.execCommand = () => { throw new Error("blocked"); };
  });
  await button.click();
  await expect(button).toContainText("Copy failed");
  await expect(button).toBeEnabled();
  await expect(button).toBeFocused();
  await expect(page.locator("body > textarea")).toHaveCount(0);
});

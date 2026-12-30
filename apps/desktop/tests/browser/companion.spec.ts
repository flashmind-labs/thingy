import { readFile } from "node:fs/promises";
import { extname, relative, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { expect, test, type Page } from "@playwright/test";
import { pageErrors } from "./harness.ts";

interface Companion { emit(name: string, payload: unknown): void; calls: { command: string; args: Record<string, unknown> }[] }
declare global { interface Window { __companion: Companion } }

/// The avatar page as live mode's companion, on a stubbed native side.
async function openCompanion(page: Page) {
  const dist = fileURLToPath(new URL("../../dist/", import.meta.url));
  const types = new Map([[".html", "text/html"], [".js", "text/javascript"], [".css", "text/css"]]);
  await page.route("https://app.test/**", async route => {
    const path = resolve(dist, new URL(route.request().url()).pathname.replace(/^\/+/, ""));
    if (relative(dist, path).startsWith("..")) return route.fulfill({ status: 403 });
    try { await route.fulfill({ body: await readFile(path), contentType: types.get(extname(path)) ?? "application/octet-stream" }); }
    catch { await route.fulfill({ status: 404 }); }
  });
  await page.addInitScript(() => {
    const handlers = new Map<string, (event: { payload: unknown }) => void>();
    const listen = async (name: string, handler: (event: { payload: unknown }) => void) => { handlers.set(name, handler); return () => handlers.delete(name); };
    const calls: Companion["calls"] = [];
    window.__companion = { emit: (name, payload) => handlers.get(name)?.({ payload }), calls };
    Object.assign(window, { __TAURI__: {
      core: {
        invoke: async (command: string, args: Record<string, unknown> = {}) => { calls.push({ command, args }); return command === "live_approval" || command === "list_apps" ? [] : null; },
        Channel: class {},
      },
      event: { listen },
      webviewWindow: { getCurrentWebviewWindow: () => ({ listen }) },
    } });
  });
  await page.goto("https://app.test/avatar.html");
  await expect(page.locator("#robot")).toBeVisible();
}

const view = (over: Record<string, unknown>) => ({
  kind: "view", phase: "holding", words: "", line: null, prev: null, step: null, speaking: false, pause_sends: true,
  session: "chat-1", title: null, hold_only: true, finishing: false, sheet: false, ...over,
});

async function emit(page: Page, payload: unknown) {
  await page.evaluate(p => window.__companion.emit("live", p), payload);
}

test("the Mac approval asks in the companion and Allow answers it", async ({ page }) => {
  const errors = pageErrors(page);
  await openCompanion(page);
  await emit(page, view({ phase: "waiting" }));
  await emit(page, { kind: "approval", session: "chat-1", work: false, approval: {
    query_id: "mac-1", app: "Mac", action: "use your Mac",
    fields: [{ label: "For", value: "add milk to my shopping note" }, { label: "First step", value: "open Notes" }],
  } });
  const card = page.locator("#ask");
  await expect(card).toContainText("Use your Mac for: add milk to my shopping note?");
  await expect(card).toContainText("First step");
  await expect(card.getByRole("button", { name: "Always", exact: true })).toBeVisible();
  await expect(card.getByRole("button", { name: "Deny", exact: true })).toBeVisible();
  await card.getByRole("button", { name: "Allow", exact: true }).click();
  await expect(card).toBeHidden();
  const answer = await page.evaluate(() => window.__companion.calls.find(c => c.command === "answer_approval")?.args ?? null);
  expect(answer).toMatchObject({ session: "chat-1", queryId: "mac-1", decision: "allow" });
  expect(errors).toEqual([]);
});

import { readFile } from "node:fs/promises";
import { extname, relative, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { expect, test, type Frame } from "@playwright/test";
import { pageErrors } from "./harness.ts";

interface Stub { emit(name: string, payload: unknown): void }
declare global { interface Window { __avatar: Stub } }

/// The four states, each in its own avatar page on a dark desktop: what to send it, and what it should show.
const STATES = [
  { name: "Idle", note: "blinks and bobs", events: [], mood: "idle" },
  { name: "Listening", note: "the mouth follows the voice, the antenna pings", events: [
    ["live", { kind: "view", phase: "listening", hold_only: false, words: "", line: null, step: null, speaking: false, title: null, finishing: false }],
    ["live", { kind: "level", level: 0.8 }],
  ], mood: "listening" },
  { name: "Working", note: "eyes scan, the chip says what it does", events: [
    ["live", { kind: "view", phase: "thinking", hold_only: false, words: "", line: null, step: "Filing 3 emails in Mail", speaking: false, title: null, finishing: false }],
  ], mood: "working" },
  { name: "Hidden", note: "a tab at the edge, click to bring back", events: [["avatar-tucked", true]], mood: null },
] as const;

test("the avatar draws each of its states", async ({ page }, info) => {
  const errors = pageErrors(page);
  const dist = fileURLToPath(new URL("../../dist/", import.meta.url));
  const types = new Map([[".html", "text/html"], [".js", "text/javascript"], [".css", "text/css"], [".woff2", "font/woff2"]]);
  await page.route("https://app.test/**", async route => {
    const path = resolve(dist, new URL(route.request().url()).pathname.replace(/^\/+/, ""));
    if (relative(dist, path).startsWith("..")) return route.fulfill({ status: 403 });
    try { await route.fulfill({ body: await readFile(path), contentType: types.get(extname(path)) ?? "application/octet-stream" }); }
    catch { await route.fulfill({ status: 404 }); }
  });
  await page.addInitScript(() => {
    const handlers = new Map<string, (event: { payload: unknown }) => void>();
    const listen = async (name: string, handler: (event: { payload: unknown }) => void) => { handlers.set(name, handler); return () => handlers.delete(name); };
    window.__avatar = { emit: (name, payload) => handlers.get(name)?.({ payload }) };
    Object.assign(window, { __TAURI__: {
      core: { invoke: async (command: string) => command === "live_approval" ? [] : null, Channel: class {} },
      event: { listen },
      webviewWindow: { getCurrentWebviewWindow: () => ({ listen }) },
    } });
  });
  await page.setViewportSize({ width: 1400, height: 300 });
  await page.setContent(`<!doctype html><html><body style="margin:0;padding:24px;background:#111214;font:13px system-ui,sans-serif;color:#8b9096;display:grid;grid-template-columns:repeat(4,1fr);gap:16px">
    ${STATES.map((s, i) => `<figure style="margin:0"><div style="height:200px;border-radius:10px;border:1px solid #2a2d31;background:#1a1c1f;position:relative;overflow:hidden">
      <div style="position:absolute;inset:0 0 auto 0;height:16px;background:#24272b"></div>
      <iframe name="s${i}" src="https://app.test/avatar.html" style="position:absolute;inset:16px 0 0 0;width:100%;height:184px;border:0;background:transparent" allowtransparency="true"></iframe>
    </div><figcaption style="margin-top:8px"><b style="color:#e9ebee;font-weight:500">${s.name}</b> ${s.note}</figcaption></figure>`).join("")}
  </body></html>`);

  for (const [i, state] of STATES.entries()) {
    const frame = page.frame({ name: `s${i}` });
    if (!frame) throw new Error(`no frame for ${state.name}`);
    await frame.locator("#robot").waitFor();
    for (const [name, payload] of state.events) await frame.evaluate(([n, p]) => window.__avatar.emit(n, p), [name, payload] as const);
    await check(frame, state.mood);
  }

  const working = page.frame({ name: "s2" });
  await expect(working!.locator("#chip")).toHaveText("Filing 3 emails in Mail");
  await page.waitForTimeout(400);
  await page.screenshot({ path: process.env.AVATAR_STATES_PNG ?? info.outputPath("avatar-states.png"), fullPage: true });
  expect(errors).toEqual([]);
});

async function check(frame: Frame, mood: string | null) {
  if (mood === null) {
    await expect(frame.locator("#tab")).toBeVisible();
    await expect(frame.locator("#robot")).toHaveCount(0);
    return;
  }

  await expect(frame.locator("#robot")).toHaveAttribute("data-mood", mood);
}

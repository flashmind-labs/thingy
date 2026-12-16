import { readFile } from "node:fs/promises";
import { extname, relative, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { expect, test, type Page } from "@playwright/test";

declare global {
  interface Window {
    __avatarEvent(name: string, payload: unknown): void;
    __moves: unknown[];
    __reply(): void;
    __calls: string[];
  }
}

async function openAvatar(page: Page) {
  const dist = fileURLToPath(new URL("../../dist/", import.meta.url));
  await page.route("https://app.test/**", async route => {
    const path = resolve(dist, new URL(route.request().url()).pathname.replace(/^\/+/, ""));
    if (relative(dist, path).startsWith("..")) return route.fulfill({ status: 403 });
    try { await route.fulfill({ body: await readFile(path), contentType: extname(path) === ".html" ? "text/html" : extname(path) === ".js" ? "text/javascript" : "text/css" }); }
    catch { await route.fulfill({ status: 404 }); }
  });
  await page.addInitScript(() => {
    const handlers = new Map<string, (event: { payload: unknown }) => void>();
    const listen = async (name: string, handler: (event: { payload: unknown }) => void) => { handlers.set(name, handler); return () => handlers.delete(name); };
    window.__moves = [];
    window.__calls = [];
    const invoke = async (command: string, args: unknown) => {
      window.__calls.push(command);
      if (command === "throw_avatar") {
        window.__moves.push(args);
        return new Promise(resolve => { window.__reply = () => resolve(true); });
      }

      return command === "live_approval" || command === "list_apps" ? [] : null;
    };
    Object.assign(window, { __avatarEvent: (name: string, payload: unknown) => handlers.get(name)?.({ payload }), __TAURI__: {
      core: { invoke, Channel: class {} },
      event: { listen },
      webviewWindow: { getCurrentWebviewWindow: () => ({ listen }) },
    } });
  });
  await page.goto("https://app.test/avatar.html");
  await expect(page.locator("#robot")).toBeVisible();
}

test("the avatar keeps cards mounted while live events arrive", async ({ page }) => {
  await openAvatar(page);
  await page.evaluate(() => {
    const emit = window.__avatarEvent;
    emit("live", { kind: "approval", session: "sample", work: false, approval: { query_id: "one", app: "Example", action: "Read", fields: [{ label: "File", value: "example.txt" }] } });
  });
  const card = page.locator("#ask");
  await expect(card).toContainText("example.txt");
  await card.evaluate(el => { el.dataset.identity = "kept"; });
  await page.evaluate(() => window.__avatarEvent("live", { kind: "view", phase: "listening", words: "", line: null, speaking: false, title: null, finishing: false }));
  await expect(card).toHaveAttribute("data-identity", "kept");
  await expect(card).toContainText("example.txt");
  await page.evaluate(() => {
    const emit = window.__avatarEvent;
    emit("live", { kind: "soon", ms: 500 });
    emit("live", { kind: "toast", text: "Listening" });
  });
  await expect(page.locator("#ring")).toBeVisible();
  await page.evaluate(() => {
    const emit = window.__avatarEvent;
    emit("live", { kind: "view", phase: "thinking", words: "", line: null, speaking: false, title: null, finishing: false });
  });
  await expect(page.locator("#robot")).toHaveAttribute("data-mood", "working");
  await card.getByText("Allow", { exact: true }).click();
  await expect(card).toBeHidden();
  await page.evaluate(() => window.__avatarEvent("live", { kind: "left" }));
  await expect(page.locator("#robot")).toHaveAttribute("data-mood", "idle");
  await expect(page.locator("#toast")).toBeHidden();
  await expect(page.locator("#ring")).toBeHidden();
});

const toss = {
  samples: [{ x: 1200, y: 400, ms: -50 }, { x: 1300, y: 400, ms: 0 }],
  screens: [{ area: { x: 0, y: 0, width: 1440, height: 900 }, scale: 1 }],
  cell: 72, margin: 12,
};

test("a slow window move skips stale frames and still saves the landing", async ({ page }) => {
  await page.clock.install();
  await openAvatar(page);
  await page.evaluate(payload => window.__avatarEvent("avatar-thrown", payload), toss);
  await page.clock.runFor(2500);
  expect(await page.evaluate(() => window.__moves)).toHaveLength(1);
  await page.evaluate(() => window.__reply());
  const moves = await page.evaluate(() => window.__moves);
  expect(moves).toHaveLength(2);
  // 625 px of travel, 104 to the wall, then 40% of the remainder back.
  expect(moves[1]).toEqual({ x: expect.closeTo(1195.6), y: 400, last: true });
});

test("reduced motion keeps the robot where it was released", async ({ page }) => {
  await page.emulateMedia({ reducedMotion: "reduce" });
  await page.clock.install();
  await openAvatar(page);
  await page.evaluate(payload => window.__avatarEvent("avatar-thrown", payload), toss);
  await page.clock.runFor(2500);
  expect(await page.evaluate(() => window.__moves)).toEqual([]);
});

const pressCalls = (page: Page) => page.evaluate(() => window.__calls.filter(command => command === "avatar_warm" || command === "avatar_talk"));

test("a click on the robot hands each press and release to the native side, which counts the clicks", async ({ page }) => {
  await openAvatar(page);
  const robot = page.locator("#robot");
  await expect(robot).toHaveAttribute("aria-label", "Ask Thingy, or double click to talk");
  await robot.click();
  await expect.poll(() => pressCalls(page)).toEqual(["avatar_warm", "avatar_talk"]);
  // A double click: Rust tells the second click from the first by its time.
  await robot.dblclick();
  await expect.poll(() => pressCalls(page)).toEqual(["avatar_warm", "avatar_talk", "avatar_warm", "avatar_talk", "avatar_warm", "avatar_talk"]);
});

test("dragging the robot is never a click", async ({ page }) => {
  await openAvatar(page);
  const box = await page.locator("#robot").boundingBox();
  if (!box) throw new Error("no robot");
  const x = box.x + box.width / 2, y = box.y + box.height / 2;
  await page.mouse.move(x, y);
  await page.mouse.down();
  await page.mouse.move(x + 30, y + 10, { steps: 4 });
  await page.mouse.up();
  await page.waitForTimeout(100);
  expect(await pressCalls(page)).toEqual(["avatar_warm"]);
});

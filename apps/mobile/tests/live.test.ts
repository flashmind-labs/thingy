import assert from "node:assert/strict";
import { test } from "node:test";
import { chromium, webkit } from "playwright";

for (const browser of [chromium, webkit]) {
  test(
    browser.name() + " follows a chat as another device goes on with it",
    async (t) => {
      const instance = await browser.launch();
      t.after(() => instance.close());
      const page = await instance.newPage({
        viewport: { width: 850, height: 800 },
      });
      page.setDefaultTimeout(6000);
      await page.route("https://mobile.test/**", (r) =>
        r.fulfill({
          path:
            "dist/" +
            (new URL(r.request().url()).pathname.slice(1) || "index.html"),
        }),
      );
      await page.addInitScript(() => {
        const chat = (id: string, title: string) => ({
          id,
          title,
          updated_at: 1,
          pinned: false,
          bot_id: null,
        });
        let chats = [chat("a", "Archive")];
        let runs: object[] = [];
        const messages: unknown[][] = [[true, "Copy the plans", 1, []]];
        let count = 1;
        let updated: (last: number) => void = () => {};
        // Another device writes, starts a chat, and its reply runs.
        window.addEventListener("elsewhere", () => {
          chats = [...chats, chat("b", "Made on the Mac")];
          messages.push([true, "Use the other folder", 2, []]);
          runs = [
            { id: "run", session_id: "a", status: "running", scheduled: null },
          ];
          updated(++count);
        });
        Object.assign(window, {
          __TAURI_INTERNALS__: {
            transformCallback: () => 1,
            invoke: async (
              cmd: string,
              args: {
                updates: { onmessage: (last: number) => void };
                delta: { onmessage: (event: unknown) => void };
              },
            ) => {
              if (args?.delta) {
                args.delta.onmessage({
                  kind: "text",
                  text: "Copying them now",
                });
                return new Promise(() => {});
              }
              switch (cmd) {
                case "is_linked":
                  return true;
                case "new_id":
                  return "fresh";
                case "models":
                  return { models: [] };
                case "suggestions":
                  return { suggestions: [], personal: false };
                case "chats":
                  return chats;
                case "active_run":
                  return null;
                case "active_runs":
                  return runs;
                case "history":
                  return {
                    turns: [
                      {
                        revision: { id: 1, update_id: count, count },
                        history: {
                          messages: [...messages],
                          scheduled: [],
                          pending: null,
                        },
                      },
                    ],
                    more: false,
                  };
                case "watch_approvals":
                  updated = (last) => args.updates.onmessage(last);
                  return;
                default:
                  return [];
              }
            },
          },
        });
      });
      await page.goto("https://mobile.test");
      await page.locator(".chat-row").getByText("Archive").click();
      await page.getByText("Copy the plans", { exact: true }).waitFor();
      await page.waitForTimeout(300);

      const started = Date.now();
      await page.evaluate(() => window.dispatchEvent(new Event("elsewhere")));
      await page.getByText("Use the other folder", { exact: true }).waitFor();
      await page.getByText("Copying them now", { exact: true }).waitFor();
      await page.locator(".chat-row").getByText("Made on the Mac").waitFor();
      assert.ok(Date.now() - started < 3000);
    },
  );
}

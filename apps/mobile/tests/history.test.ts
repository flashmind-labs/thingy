import assert from "node:assert/strict";
import { test } from "node:test";
import { chromium, webkit } from "playwright";

for (const browser of [chromium, webkit]) {
  test(
    browser.name() +
      " reopens a bounded snapshot offline and reconciles changed turns",
    async (t) => {
      const instance = await browser.launch();
      t.after(() => instance.close());
      const page = await instance.newPage({
        viewport: { width: 390, height: 780 },
      });
      page.setDefaultTimeout(10000);
      await page.route("https://mobile.test/**", (r) =>
        r.fulfill({
          path:
            "dist/" +
            (new URL(r.request().url()).pathname.slice(1) || "index.html"),
        }),
      );
      await page.addInitScript(() => {
        Object.assign(window, {
          __TAURI_INTERNALS__: {
            transformCallback: () => 1,
            invoke: async (
              cmd: string,
              args: {
                id: string;
                before: number | null;
                known: { id: number }[];
              },
            ) => {
              const mode = localStorage.getItem("mode");
              switch (cmd) {
                case "is_linked":
                  return true;
                case "new_id":
                  return "draft";
                case "history_scope":
                  return mode === "other" ? "other" : "test";
                case "chats":
                  if (mode === "many")
                    return Array.from({ length: 9 }, (_, i) => ({
                      id: "row" + i,
                      title: "Row " + i,
                      updated_at: 123,
                      pinned: false,
                      bot_id: null,
                    }));
                  return mode === "offline" || mode === "other"
                    ? null
                    : [
                        {
                          id: "a",
                          title: "Sample chat",
                          updated_at: 123,
                          pinned: false,
                          bot_id: null,
                        },
                      ];
                case "suggestions":
                  return { personal: false, suggestions: [] };
                case "models":
                  return { models: [] };
                case "history": {
                  if (mode === "offline") throw Error("Offline");
                  if (mode === "many")
                    return {
                      messages: [[true, args.id, 1, []]],
                      pending: null,
                      scheduled: [],
                    };
                  const turn = (id: number, changed = false) => ({
                    revision: { id, update_id: changed ? 99 : id, count: 3 },
                    history:
                      !changed && args.known.some((t) => t.id === id)
                        ? null
                        : {
                            messages: [
                              [true, "Question " + id, id * 3, []],
                              [false, "Step " + id, id * 3 + 1, []],
                              [
                                false,
                                (changed ? "Edited " : "Reply ") + id,
                                id * 3 + 2,
                                [],
                              ],
                            ],
                            scheduled: [],
                            pending: null,
                          },
                  });
                  if (args.before !== null)
                    return { turns: [turn(args.before - 1)], more: false };
                  localStorage.setItem("known", String(args.known.length));
                  return {
                    more: true,
                    turns:
                      mode === "changed"
                        ? [turn(49, true), turn(51), turn(52)]
                        : Array.from({ length: 50 }, (_, i) => turn(i + 2)),
                  };
                }
                default:
                  return [];
              }
            },
          },
        });
      });
      async function open() {
        await page.getByRole("button", { name: "Chats", exact: true }).click();
        await page.locator(".chat-row").getByText("Sample chat").click();
        await page.getByText("Reply 51", { exact: true }).waitFor();
      }
      await page.goto("https://mobile.test");
      await open();
      await page.getByText("Load older messages").click();
      await page.getByText("Question 1", { exact: true }).waitFor();
      await page.evaluate(() => localStorage.setItem("mode", "offline"));
      await page.reload();
      await open();
      assert.equal(await page.getByText(/^Question \d+$/).count(), 33);
      assert.equal(
        await page.getByText("Question 1", { exact: true }).count(),
        0,
      );
      await page.evaluate(() => localStorage.setItem("mode", "changed"));
      await page.reload();
      await open();
      await page.getByText("Edited 49").waitFor();
      assert.equal(
        await page.evaluate(() => localStorage.getItem("known")),
        "33",
      );
      assert.equal(await page.getByText("Reply 50").count(), 0);
      assert.equal(await page.getByText("Reply 51").count(), 1);
      await page.getByText("Reply 52").waitFor();
      if (browser === chromium) {
        await page.evaluate(() => localStorage.setItem("mode", "many"));
        await page.reload();
        for (let i = 0; i < 9; i++) {
          await page
            .getByRole("button", { name: "Chats", exact: true })
            .click();
          await page
            .locator(".chat-row")
            .getByText("Row " + i, { exact: true })
            .click();
          await page.getByText("row" + i, { exact: true }).waitFor();
        }
        await page.evaluate(() => localStorage.setItem("mode", "offline"));
        await page.reload();
        await page.getByRole("button", { name: "Chats", exact: true }).click();
        await page.locator(".chat-row").getByText("Row 8").waitFor();
        assert.equal(await page.locator(".chat-row").count(), 8);
        assert.equal(
          await page.locator(".chat-row").getByText("Row 0").count(),
          0,
        );
      }
      await page.evaluate(() => localStorage.setItem("mode", "other"));
      await page.reload();
      await page.getByRole("button", { name: "Chats", exact: true }).click();
      await page.getByPlaceholder("Search chats").waitFor();
      assert.equal(await page.locator(".chat-row").count(), 0);
    },
  );
}

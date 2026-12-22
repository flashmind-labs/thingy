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
                request: { ids: string[] };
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
                  if (mode === "removed") throw Error("Refused");
                  if (mode === "deleted" || mode === "waiting")
                    return [
                      {
                        id: "b",
                        title: "Other chat",
                        updated_at: 123,
                        pinned: false,
                        bot_id: null,
                      },
                    ];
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
                case "existing_sessions":
                  return mode === "deleted" ? [] : args.request.ids;
                case "removed":
                  return mode === "removed";
                case "history": {
                  if (mode === "offline") throw Error("Offline");
                  if (mode === "waiting")
                    return {
                      more: false,
                      turns: [
                        {
                          revision: { id: 1, update_id: 1, count: 1 },
                          history: {
                            messages: [[true, "Send the report", 3, []]],
                            scheduled: [],
                            pending: {
                              query_id: "ask",
                              approval: {
                                app: "Example",
                                action: "Send",
                                fields: [],
                                arguments: "",
                              },
                            },
                          },
                        },
                      ],
                    };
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
      // A live refresh of more than 50 turns runs and keeps the older one.
      await page.evaluate(() => {
        localStorage.removeItem("known");
        document.dispatchEvent(new Event("visibilitychange"));
      });
      await page.waitForFunction(() => localStorage.getItem("known") === "50");
      await page.waitForTimeout(200);
      assert.equal(
        await page.getByText("Question 1", { exact: true }).count(),
        1,
      );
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
      // Turns older than the server's newest page stay.
      assert.equal(
        await page.getByText("Question 30", { exact: true }).count(),
        1,
      );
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
        // The whole list shows, and more than eight chats open offline.
        await page.locator(".chat-row").getByText("Row 8").waitFor();
        assert.equal(await page.locator(".chat-row").count(), 9);
        await page.locator(".chat-row").getByText("Row 0").click();
        await page.getByText("row0", { exact: true }).waitFor();
      }
      // A waiting approval does not keep its chat out of the cache.
      const kept = () =>
        page.evaluate(
          () =>
            new Promise<string[]>((done) => {
              const request = indexedDB.open("chat-history-v1");
              request.onsuccess = () => {
                const all = request.result
                  .transaction("snapshots")
                  .objectStore("snapshots")
                  .getAllKeys();
                all.onsuccess = () => done(all.result.map(String));
              };
            }),
        );
      await page.evaluate(() => localStorage.setItem("mode", "waiting"));
      await page.reload();
      await page.getByRole("button", { name: "Chats", exact: true }).click();
      await page.locator(".chat-row").getByText("Other chat").click();
      await page.getByText("Send the report", { exact: true }).waitFor();
      await page.waitForTimeout(200);
      assert.ok((await kept()).includes("chat/b"));
      // A snapshot of a chat the server no longer has goes.
      await page.evaluate(() => localStorage.setItem("mode", "deleted"));
      await page.reload();
      await page.getByRole("button", { name: "Chats", exact: true }).click();
      await page.locator(".chat-row").getByText("Other chat").waitFor();
      await page.waitForTimeout(200);
      assert.ok(!(await kept()).includes("chat/a"));
      // A removed device keeps no chats.
      await page.evaluate(() => localStorage.setItem("mode", "removed"));
      await page.reload();
      await page.getByText("This device was removed").waitFor();
      assert.deepEqual(await kept(), []);
      await page.evaluate(() => localStorage.setItem("mode", "other"));
      await page.reload();
      await page.getByRole("button", { name: "Chats", exact: true }).click();
      await page.getByPlaceholder("Search chats").waitFor();
      assert.equal(await page.locator(".chat-row").count(), 0);
    },
  );
}

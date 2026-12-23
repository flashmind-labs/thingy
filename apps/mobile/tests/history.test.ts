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
                turns: number;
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
                  if (args.before !== null) {
                    const from = Math.max(1, args.before - args.turns);
                    return {
                      turns: Array.from(
                        { length: args.before - from },
                        (_, i) => turn(from + i),
                      ),
                      more: from > 1,
                    };
                  }
                  localStorage.setItem("known", String(args.known.length));
                  return {
                    more: true,
                    turns:
                      mode === "changed"
                        ? [turn(49, true), turn(51), turn(52)]
                        : Array.from({ length: args.turns }, (_, i) =>
                            turn(52 - args.turns + i),
                          ),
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
      /// Scrolls up until every message kept here is drawn.
      async function all() {
        for (let i = 0; i < 6; i++) {
          await page.evaluate((top) => {
            document.querySelector(".thread")?.scrollTo(0, top);
          }, 300 + i);
          await page.waitForTimeout(80);
        }
      }
      await page.goto("https://mobile.test");
      await open();
      // The newest ten turns hold 30 messages here, 20 of them drawn. The
      // rest, then the pages before, come as the reader nears the top.
      assert.equal(await page.locator(".thread > article").count(), 20);
      for (const count of [30, 50, 60, 80, 90, 110, 120, 140, 150, 153]) {
        // The place of one message, read as the log moves and again after.
        const before = await page.evaluate(() => {
          const log = document.querySelector(".thread");
          const mark = log?.querySelectorAll("article")[3];
          if (!log || !mark) throw Error("No messages");
          log.scrollTop = 400;
          return {
            text: mark.querySelector(".said, .dreplytext")?.textContent,
            top: mark.getBoundingClientRect().top,
          };
        });
        await page.waitForFunction(
          (n) => document.querySelectorAll(".thread > article").length === n,
          count,
        );
        const after = await page.evaluate(
          (text) =>
            Array.from(document.querySelectorAll(".thread > article"))
              .find(
                (el) =>
                  el.querySelector(".said, .dreplytext")?.textContent === text,
              )
              ?.getBoundingClientRect().top,
          before.text,
        );
        const moved = (after ?? Infinity) - before.top;
        assert.ok(Math.abs(moved) < 2, "moved by " + moved);
      }
      await page.getByText("Question 1", { exact: true }).waitFor();
      assert.equal(await page.getByText("Load older messages").count(), 0);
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
      await all();
      assert.equal(await page.getByText(/^Question \d+$/).count(), 33);
      assert.equal(
        await page.getByText("Question 1", { exact: true }).count(),
        0,
      );
      await page.evaluate(() => localStorage.setItem("mode", "changed"));
      await page.reload();
      await open();
      await page.getByText("Edited 49").waitFor();
      await all();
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
      /// What the app keeps in IndexedDB, under `database`.
      const keys = (database: string, store: string) =>
        page.evaluate(
          ([database, store]) =>
            new Promise<string[]>((done) => {
              const request = indexedDB.open(database!);
              request.onsuccess = () => {
                const all = request.result
                  .transaction(store!)
                  .objectStore(store!)
                  .getAllKeys();
                all.onsuccess = () => {
                  request.result.close();
                  done(all.result.map(String));
                };
              };
            }),
          [database, store] as const,
        );
      const kept = () => keys("chat-history-v1", "snapshots");
      const drafts = async () =>
        (await keys("keyval-store", "keyval")).filter((k) =>
          k.startsWith("thread-v1/"),
        );
      async function until(check: () => Promise<boolean>) {
        for (let i = 0; i < 100; i++) {
          if (await check()) return;
          await page.waitForTimeout(50);
        }
        assert.fail("the store did not change");
      }
      /// Puts `entries` in the chat store, over what it holds.
      const seed = (entries: [string, unknown][], clear = false) =>
        page.evaluate(
          ([entries, clear]) =>
            new Promise<void>((done) => {
              const request = indexedDB.open("chat-history-v1");
              request.onsuccess = () => {
                const transaction = request.result.transaction(
                  "snapshots",
                  "readwrite",
                );
                const store = transaction.objectStore("snapshots");
                if (clear) store.clear();
                for (const [key, value] of entries) store.put(value, key);
                transaction.oncomplete = () => {
                  request.result.close();
                  done();
                };
              };
            }),
          [entries, clear] as const,
        );
      const index = () =>
        page.evaluate(
          () =>
            new Promise<string[]>((done) => {
              const request = indexedDB.open("chat-history-v1");
              request.onsuccess = () => {
                const got = request.result
                  .transaction("snapshots")
                  .objectStore("snapshots")
                  .get("index");
                got.onsuccess = () => {
                  request.result.close();
                  done(got.result.rows.map((row: { id: string }) => row.id));
                };
              };
            }),
        );
      async function show(mode: string) {
        await page.evaluate((m) => localStorage.setItem("mode", m), mode);
        await page.reload();
        await page.getByRole("button", { name: "Chats", exact: true }).click();
      }
      async function openOther(text: string) {
        await page.locator(".chat-row").getByText("Other chat").click();
        await page.getByText(text, { exact: true }).waitFor();
      }
      const approval = page.getByRole("button", { name: /Allow/ }).first();

      // A waiting approval does not keep its chat out of the cache, and
      // shows again after a restart. A chat the server still has stays.
      for (let i = 0; i < 2; i++) {
        await show("waiting");
        await openOther("Send the report");
        await approval.waitFor();
        await until(async () => (await kept()).includes("chat/b"));
      }
      assert.ok((await kept()).includes("chat/a"));
      // A snapshot of a chat the server no longer has goes.
      await show("deleted");
      await until(async () => !(await kept()).includes("chat/a"));

      // What an earlier version kept under one key moves to one per chat.
      const chat = {
        id: "b",
        title: "Other chat",
        updated_at: 123,
        pinned: false,
        bot_id: null,
      };
      const legacy = {
        messages: [[true, "From before", 1, []]],
        scheduled: [],
        pending: null,
      };
      const rows = [{ chat, turns: [], legacy, more: false }];
      await seed([["recent", { scope: "test", rows }]], true);
      await show("offline");
      await openOther("From before");
      assert.ok((await kept()).includes("chat/b"));
      assert.ok(!(await kept()).includes("recent"));

      // Any number of chats stays; one past 256 MiB pushes the oldest out.
      const many = Array.from({ length: 300 }, (_, i) => ({
        id: "x" + i,
        size: 1,
      }));
      await seed([["index", { scope: "test", rows: many }]]);
      await show("waiting");
      await openOther("Send the report");
      await until(async () => (await index())[0] === "b");
      assert.equal((await index()).length, 301);

      const big = { id: "big", size: 256 * 1024 * 1024 };
      const small = { id: "small", size: 1 };
      await seed([["index", { scope: "test", rows: [small, big] }]]);
      await show("waiting");
      await openOther("Send the report");
      await until(async () => (await index()).join() === "b,small");

      // Another account sees none of it.
      await show("other");
      await page.getByPlaceholder("Search chats").waitFor();
      assert.equal(await page.locator(".chat-row").count(), 0);

      // A removed device keeps no chats and no drafts.
      await show("waiting");
      await openOther("Send the report");
      await page.locator("textarea").fill("Half written");
      await until(async () => (await drafts()).length > 0);
      await page.evaluate(() => localStorage.setItem("mode", "removed"));
      await page.reload();
      await page.getByText("This device was removed").waitFor();
      assert.deepEqual(await kept(), []);
      assert.deepEqual(await drafts(), []);
    },
  );
}

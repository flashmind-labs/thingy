import assert from "node:assert/strict";
import { test } from "node:test";
import { chromium, webkit } from "playwright";

const picture = (name: string) =>
  `![${name}](https://pictures.example/${name}.svg)`;
const saved = `A press prints with ink.\n\n${picture("one")}\n\n${picture("two")}\n\nIt sprays ink onto a belt.`;

for (const browser of [chromium, webkit]) {
  test(browser.name() + " keeps a chat with pictures at its end", async (t) => {
    const instance = await browser.launch();
    t.after(() => instance.close());
    const page = await instance.newPage({
      viewport: { width: 390, height: 780 },
    });
    page.setDefaultTimeout(6000);
    await page.route("https://mobile.test/**", (r) =>
      r.fulfill({
        path:
          "dist/" +
          (new URL(r.request().url()).pathname.slice(1) || "index.html"),
      }),
    );
    await page.route("https://pictures.example/**", async (r) => {
      if (r.request().url().includes("missing")) return r.abort();

      // Late, so the chat is already drawn and at its end.
      await new Promise((resolve) => setTimeout(resolve, 300));
      await r.fulfill({
        contentType: "image/svg+xml",
        body: '<svg xmlns="http://www.w3.org/2000/svg" width="800" height="600"><rect width="800" height="600" fill="teal"/></svg>',
      });
    });
    await page.addInitScript((saved) => {
      localStorage.setItem("appearance", "dark");
      Object.assign(window, {
        __TAURI_INTERNALS__: {
          transformCallback: () => 1,
          invoke: async (
            cmd: string,
            args: { delta: { onmessage: (event: unknown) => void } },
          ) => {
            switch (cmd) {
              case "is_linked":
                return true;
              case "new_id":
                return "draft";
              case "models":
                return { models: [] };
              case "suggestions":
                return { suggestions: [], personal: false };
              case "active_run":
                return null;
              case "chats":
                return [
                  {
                    id: "a",
                    title: "Sample chat",
                    updated_at: 123,
                    pinned: false,
                    bot_id: null,
                  },
                ];
              case "history":
                return {
                  messages: [
                    [true, "Tell me more", 1, []],
                    [false, "A long answer. ".repeat(90), 2, []],
                    [true, "How does it print?", 3, []],
                    [false, saved, 4, []],
                  ],
                  pending: null,
                  scheduled: [],
                };
              case "send":
                Object.assign(window, {
                  reply: (event: unknown) => args.delta.onmessage(event),
                });
                return new Promise(() => {});
              default:
                return [];
            }
          },
        },
      });
    }, saved);

    const gap = () =>
      page
        .locator(".thread")
        .evaluate((el) => el.scrollHeight - el.scrollTop - el.clientHeight);
    const latest = page.getByRole("button", { name: "Latest" });
    async function drawn(count: number) {
      await page.waitForFunction((n) => {
        const all = [
          ...document.querySelectorAll<HTMLImageElement>(".reply img"),
        ];
        return all.length === n && all.every((img) => img.naturalWidth > 0);
      }, count);
      await page.waitForTimeout(150);
    }

    await page.goto("https://mobile.test");
    await page.getByRole("button", { name: "Chats", exact: true }).click();
    await page.locator(".chat-row").getByText("Sample chat").click();
    await drawn(2);
    assert.ok((await gap()) < 2, "opened off its end by " + (await gap()));
    assert.equal(await latest.count(), 0);
    if (process.env.SHOTS)
      await page.screenshot({
        path: `${process.env.SHOTS}/${browser.name()}-pictures.png`,
      });

    // Scrolled up, the chat stays put and Latest takes it back.
    await page.locator(".thread").evaluate((el) => {
      el.scrollTop -= 400;
    });
    await latest.waitFor();
    if (process.env.SHOTS)
      await page.screenshot({
        path: `${process.env.SHOTS}/${browser.name()}-latest.png`,
      });
    await latest.click();
    await latest.waitFor({ state: "detached" });
    assert.ok((await gap()) < 2);

    // Sending from further up goes to the end, and the reply is followed.
    await page.locator(".thread").evaluate((el) => {
      el.scrollTop -= 400;
    });
    await latest.waitFor();
    await page.getByPlaceholder(/^Message/).fill("Show me");
    await page.getByRole("button", { name: "Send", exact: true }).click();
    await page.waitForFunction(() => "reply" in window);
    await latest.waitFor({ state: "detached" });
    assert.ok((await gap()) < 2);
  });
}

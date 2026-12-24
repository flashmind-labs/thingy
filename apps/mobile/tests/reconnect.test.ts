import assert from "node:assert/strict";
import { test } from "node:test";
import { chromium, webkit } from "playwright";

for (const browser of [chromium, webkit]) {
  test(
    browser.name() + " loads chats and models after a start without network",
    async (t) => {
      const instance = await browser.launch();
      t.after(() => instance.close());
      const page = await instance.newPage({
        viewport: { width: 411, height: 900 },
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
        let offline = true;
        let modelsFail = true;
        window.addEventListener("network", () => (offline = false));
        const setting = {
          model: "openai:quick-one",
          thinking: "low",
          default_thinking: "low",
        };
        Object.assign(window, {
          __TAURI_INTERNALS__: {
            transformCallback: () => 1,
            invoke: async (cmd: string) => {
              switch (cmd) {
                case "is_linked":
                  return true;
                case "new_id":
                  return "fresh";
                case "suggestions":
                  return { suggestions: [], personal: false };
              }
              if (offline) throw "The assistant is unreachable.";
              switch (cmd) {
                case "chats":
                  return [
                    {
                      id: "a",
                      title: "Archive",
                      updated_at: 1,
                      pinned: false,
                      bot_id: null,
                    },
                  ];
                case "models":
                  // One read of several can fail alone.
                  if (modelsFail) {
                    modelsFail = false;
                    throw "The assistant is unreachable.";
                  }
                  return {
                    models: [
                      {
                        id: "openai:quick-one",
                        name: "Quick One",
                        suggested: true,
                        reasoning: true,
                      },
                    ],
                  };
                case "owner_models":
                  return { chat: setting, jobs: [] };
                case "active_run":
                  return null;
                default:
                  return [];
              }
            },
          },
        });
      });
      const failed = page.getByRole("status").getByText("Couldn’t load chats.");
      await page.goto("https://mobile.test");
      await failed.waitFor();
      const pill = page.locator(".dmodel-pill");
      assert.equal(await pill.count(), 0);

      await page.evaluate(() => {
        window.dispatchEvent(new Event("network"));
        window.dispatchEvent(new Event("online"));
      });
      await pill.getByText("Quick One").waitFor();
      assert.equal(await failed.count(), 0);

      await pill.click();
      assert.equal(
        await page
          .locator("[data-provider=chat_gpt]")
          .getAttribute("aria-pressed"),
        "true",
      );
      await page.getByRole("option", { name: /Default/ }).waitFor();

      // Started again without network, it still names the model.
      await page.reload();
      await failed.waitFor();
      assert.match(await pill.innerText(), /Quick One/);

      // With no event at all, it tries again by itself.
      await page.evaluate(() => window.dispatchEvent(new Event("network")));
      await failed.waitFor({ state: "hidden" });
    },
  );
}

import assert from "node:assert/strict";
import { test } from "node:test";
import { chromium, webkit } from "playwright";

for (const browser of [chromium, webkit]) {
  test(
    browser.name() + " shows a turn's tool calls live and saved",
    async (t) => {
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
      await page.addInitScript(() => {
        localStorage.setItem("appearance", "dark");
        const step = (name: string, call_id: string, output = "") => ({
          name,
          call_id,
          output,
          success: call_id !== "bad",
        });
        const agent = {
          type: "agent",
          task: "Compare three hotels",
          title: "Hotel check",
          status: "done",
          ms: 9000,
          summary: "The second one is best",
          steps: [{ name: "web_search", state: "done", output: "ok" }],
        };
        const on = (name: string) =>
          new Promise<void>((resolve) =>
            window.addEventListener(name, () => resolve(), { once: true }),
          );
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
                      title: "Trip",
                      updated_at: 20,
                      pinned: false,
                      bot_id: null,
                    },
                  ];
                case "history":
                  return {
                    messages: [
                      [true, "Plan a trip", 10, []],
                      [
                        false,
                        "Here is a plan",
                        11,
                        [
                          step("web_search", "s1", '{"results":2}'),
                          step("run_command", "bad", "exit 1"),
                          step("suggest_replies", "quiet", "hidden"),
                          step("spawn_agent", "ag", JSON.stringify(agent)),
                        ],
                      ],
                    ],
                    scheduled: [],
                    pending: null,
                  };
                case "sources":
                  return [
                    {
                      message: 10,
                      sources: ["one", "two", "three", "four"].map((s) => ({
                        title: s,
                        url: "https://www." + s + ".example/page",
                      })),
                    },
                  ];
                case "tool_details":
                  return {
                    labels: {
                      bad: "Checking the folder " + "and more ".repeat(30),
                    },
                    arguments: { s1: '{"query":"green tea"}' },
                  };
                case "send": {
                  const emit = args.delta.onmessage;
                  emit({ kind: "started", text: "run" });
                  await on("think");
                  emit({ kind: "thinking", text: "**Reading the inbox**\n" });
                  await on("lose");
                  emit({ kind: "unreachable", text: true });
                  await on("write");
                  emit({ kind: "text", text: "Let me look." });
                  await on("call");
                  emit({
                    kind: "tool",
                    text: {
                      name: "GMAIL_FETCH_EMAILS",
                      call_id: "live",
                      description: "",
                    },
                  });
                  await on("result");
                  emit({
                    kind: "step",
                    text: step("GMAIL_FETCH_EMAILS", "live", "three emails"),
                  });
                  await on("finish");
                  return "completed";
                }
                default:
                  return [];
              }
            },
          },
        });
      });
      await page.goto("https://mobile.test");
      await page.getByRole("button", { name: "Chats", exact: true }).click();
      await page.locator(".chat-row").getByText("Trip").click();

      const steps = page.locator(".phone-steps");
      await steps.getByText("Hotel check").waitFor();
      // However few, the calls fold under one line, as on the desktop.
      const fold = steps.getByText(
        "Ran 1 command (1 failed), made 1 web request, performed 1 other action",
      );
      await fold.waitFor();
      assert.equal(await steps.getByText("green tea").count(), 0);
      if (process.env.SHOTS) {
        await page.locator("#pane-box[open]").waitFor({ state: "detached" });
        await page.waitForTimeout(500);
        await page.screenshot({
          path: process.env.SHOTS + "/folded-" + browser.name() + ".png",
        });
      }
      // Sources are chips, three of them until asked for more.
      const sources = page.getByLabel("Sources", { exact: true });
      await sources.getByText("one.example", { exact: true }).waitFor();
      assert.equal(await sources.locator("button").count(), 4);
      await sources.getByRole("button", { name: "Show 1 more" }).click();
      await sources.getByText("four.example").waitFor();
      await fold.click();
      const search = steps.getByRole("button", { name: /Searched/ });
      assert.match(await search.innerText(), /green tea/);
      await steps.getByText("the folder").waitFor();
      await steps.getByText("failed", { exact: true }).waitFor();
      assert.equal(await steps.getByText(/hidden|suggest/i).count(), 0);
      const height = (await search.boundingBox())?.height ?? 0;
      const long = steps.getByRole("button", { name: /the folder/ });
      assert.equal((await long.boundingBox())?.height, height);
      assert.ok(height >= 44, "a row is " + height + "px tall");
      await search.click();
      const details = page.getByRole("region", { name: "Step details" });
      assert.match(await details.innerText(), /query[^]*green tea[^]*results/);
      if (process.env.SHOTS)
        await page.screenshot({
          path: process.env.SHOTS + "/saved-" + browser.name() + ".png",
        });

      // A call shows while it runs, also after the reply has text.
      await page
        .getByRole("textbox", { name: "Message", exact: true })
        .fill("Any mail?");
      await page.getByRole("button", { name: "Send", exact: true }).click();
      // The line under the reply is the desktop's: swept, with the time so far.
      const line = page.locator(".live-line .dlive.live .lb");
      const go = (event: string) =>
        page.evaluate((name) => window.dispatchEvent(new Event(name)), event);
      await line.getByText("Thinking", { exact: true }).waitFor();
      assert.match(
        await line.evaluate((el) => getComputedStyle(el).animationName),
        /dthinksweep/,
      );
      await page.locator(".live-line .since").waitFor();
      if (process.env.SHOTS)
        await page.screenshot({
          path: process.env.SHOTS + "/thinking-" + browser.name() + ".png",
        });
      await go("think");
      await line.getByText("Reading the inbox", { exact: true }).waitFor();
      await go("lose");
      await line.getByText(/^Can't reach/).waitFor();
      await go("write");
      await page.getByText("Let me look.").waitFor();
      assert.equal(await line.count(), 0);
      await go("call");
      await line.getByText("Working", { exact: true }).waitFor();
      const live = steps.last();
      await live.getByText("fetch emails").waitFor();
      await live.locator(".dspin").waitFor();
      await page.getByText("Let me look.").waitFor();
      if (process.env.SHOTS)
        await page.screenshot({
          path: process.env.SHOTS + "/live-" + browser.name() + ".png",
        });
      await page.evaluate(() => window.dispatchEvent(new Event("result")));
      await live.locator(".dspin").waitFor({ state: "detached" });
      await live.locator(".dok").waitFor();
      await line.getByText("Thinking", { exact: true }).waitFor();
      await page.evaluate(() => window.dispatchEvent(new Event("finish")));
      await line.waitFor({ state: "detached" });
      assert.equal(await live.getByText("fetch emails").count(), 0);

      // Expanded in the settings, they show without a tap.
      await page.evaluate(() => localStorage.setItem("details", "full"));
      await page.reload();
      await page.getByRole("button", { name: "Chats", exact: true }).click();
      await page.locator(".chat-row").getByText("Trip").click();
      await steps.getByText("green tea").waitFor();
      assert.equal(
        await page.evaluate(
          () =>
            document.documentElement.scrollWidth <=
            document.documentElement.clientWidth,
        ),
        true,
      );
    },
  );
}

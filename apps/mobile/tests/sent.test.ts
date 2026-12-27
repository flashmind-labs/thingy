import assert from "node:assert/strict";
import { test } from "node:test";
import { chromium, webkit } from "playwright";
import { box, glb } from "../../diagrams/tests/glb.mjs";

const cube = glb({
  nodes: [{ name: "cube", positions: box([0, 0, 0], [1, 1, 1]) }],
}).toString("base64");

for (const browser of [chromium, webkit]) {
  test(
    browser.name() + " shows what a turn sent and why one failed",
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
      await page.addInitScript((cube) => {
        localStorage.setItem("appearance", "dark");
        const step = (name: string, call_id: string, output: unknown) => ({
          name,
          call_id,
          output: JSON.stringify(output),
          success: true,
        });
        const file = (id: string, name: string, mime: string) => ({
          id,
          name,
          mime,
          size: 2_400_000,
        });
        const calls: [string, unknown][] = [];
        Object.assign(window, {
          calls,
          __TAURI_INTERNALS__: {
            transformCallback: () => 1,
            invoke: async (
              cmd: string,
              args: {
                id?: string;
                delta: { onmessage: (event: unknown) => void };
              },
            ) => {
              calls.push([cmd, args]);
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
                      title: "Datasheets",
                      updated_at: 123,
                      pinned: false,
                      bot_id: null,
                    },
                  ];
                // One dark pixel.
                case "file_data":
                  if (args.id === "m1") return cube;
                  return "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNk+M9QDwADhgGAWjR9awAAAABJRU5ErkJggg==";
                case "sources":
                  return [
                    {
                      message: 3,
                      sources: [
                        { title: "One", url: "https://www.one.example/a" },
                      ],
                    },
                  ];
                case "session_files":
                  return [
                    {
                      message: 3,
                      files: [file("q", "Question.pdf", "application/pdf")],
                    },
                  ];
                case "history":
                  return {
                    messages: [
                      [false, "Morning digest", 1, []],
                      [true, "Download it", 3, []],
                      [
                        false,
                        'Saved both. It costs $5 today and $10 tomorrow.\n\n```3d\n{"objects":[{"type":"model","file":"m1"}]}\n```',
                        4,
                        [
                          step("send_file", "f", {
                            file: file("z", "Plans.zip", "application/zip"),
                            images: [],
                          }),
                          step("generate_3d", "g", {
                            file: file("g", "castle.glb", "model/gltf-binary"),
                            images: [],
                          }),
                          step("send_image", "i", {
                            file: null,
                            images: [
                              {
                                url: null,
                                file: file("p", "Press.png", "image/png"),
                                caption: "The press",
                              },
                            ],
                          }),
                          step("suggest_replies", "r", {
                            replies: [
                              "Open the first one",
                              "How can I pinpoint where queueing occurs?",
                              "Compare the three plans side by side and say which one fits",
                            ],
                          }),
                        ],
                      ],
                    ],
                    pending: null,
                    scheduled: [1],
                  };
                case "send":
                  args.delta.onmessage({ kind: "started", text: "run" });
                  args.delta.onmessage({
                    kind: "failed",
                    text: "The model is out of credit",
                  });
                  return "failed";
                default:
                  return [];
              }
            },
          },
        });
      }, cube);
      const called = (cmd: string) =>
        page.evaluate(
          (name) =>
            (Reflect.get(window, "calls") as [string, { id?: string }][])
              .filter(([c]) => c === name)
              .map(([, args]) => args.id),
          cmd,
        );

      await page.goto("https://mobile.test");
      await page.getByRole("button", { name: "Chats", exact: true }).click();
      await page.locator(".chat-row").getByText("Datasheets").click();

      const thread = page.locator(".thread");
      assert.equal(
        await thread.getByRole("separator").innerText(),
        "Morning digest",
      );
      await thread.getByText("It costs $5 today and $10 tomorrow.").waitFor();

      // A 3D scene gets the model it names.
      const scene = thread.locator('iframe[title="3d"]').contentFrame();
      await scene
        .locator("#meta", { hasText: "1 object · 12 triangles" })
        .waitFor({ timeout: 30000 });

      // The file opens with a tap and has a button that saves it.
      const card = thread.getByRole("button", { name: /^Plans\.zip/ });
      assert.match(await card.innerText(), /ZIP, 2\.3 MB/);
      await card.click();
      assert.deepEqual(await called("open_file"), ["z"]);
      await thread.getByRole("button", { name: "Save Plans.zip" }).click();
      await thread.getByText("Saved to Downloads").waitFor();
      assert.deepEqual(await called("save_file"), ["z"]);
      await thread.getByRole("button", { name: /^Question\.pdf/ }).waitFor();
      await thread.getByRole("button", { name: /^castle\.glb/ }).waitFor();

      // Chips come before the reply's time.
      const [chips, time] = await Promise.all([
        thread.locator(".dsources").boundingBox(),
        thread.locator(".dreplyacts").last().boundingBox(),
      ]);
      assert.ok(chips && time && chips.y < time.y);
      if (process.env.SHOTS)
        await page.screenshot({
          path: `${process.env.SHOTS}/${browser.name()}-sent.png`,
        });

      // A picture opens over the chat, and closes back to it.
      await thread.getByRole("button", { name: "The press" }).click();
      const viewer = page.getByRole("dialog", { name: "The press" });
      await viewer.locator("img").waitFor();
      if (process.env.SHOTS)
        await page.screenshot({
          path: `${process.env.SHOTS}/${browser.name()}-viewer.png`,
        });
      await viewer.getByRole("button", { name: "Close" }).click();
      await viewer.waitFor({ state: "detached" });

      // A suggestion sends itself; the failed turn stays, with its reason.
      await thread.getByRole("button", { name: "Open the first one" }).click();
      await thread.getByText("The model is out of credit").waitFor();
      await thread.getByText("Open the first one").waitFor();
      await thread.getByRole("button", { name: "Retry" }).waitFor();
      assert.equal(await page.getByText("Move to draft").count(), 0);
    },
  );
}

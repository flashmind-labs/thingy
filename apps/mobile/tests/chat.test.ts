import assert from "node:assert/strict";
import { toBuffer } from "qrcode";
import { test } from "node:test";
import { chromium, webkit } from "playwright";
for (const browser of [chromium, webkit]) {
  test(
    browser.name() +
      " connects, opens history, streams a reply and starts another chat",
    async (t) => {
      const instance = await browser.launch();
      t.after(() => instance.close());
      const page = await instance.newPage({
        viewport: { width: 375, height: 720 },
      });
      page.setDefaultTimeout(5000);
      await page.route("https://mobile.test/**", (route) =>
        route.fulfill({
          path:
            "dist/" +
            (new URL(route.request().url()).pathname.slice(1) || "index.html"),
        }),
      );
      await page.addInitScript(() => {
        Object.defineProperty(navigator, "clipboard", {
          value: {
            writeText: async (value: string) =>
              sessionStorage.setItem("copied", value),
          },
        });
        let linked = false;
        const browserMode = () => location.search === "?image";
        Object.assign(window, {
          __TAURI_INTERNALS__: {
            transformCallback: () => 1,
            invoke: async (
              cmd: string,
              args: {
                botId: string | null;
                request: {
                  name: string;
                  builtin_tools: string[];
                  avatar_color: string;
                };
                address: string;
                code: string;
                value: string;
                delta: {
                  onmessage: (update: {
                    kind: "progress" | "text";
                    text: string;
                  }) => void;
                };
              },
            ) => {
              if (cmd === "plugin:barcode-scanner|request_permissions")
                return { camera: "granted" };
              if (cmd === "plugin:barcode-scanner|scan")
                return { content: "example" };
              if (cmd === "scan_assistant")
                return {
                  address: "iroh:example",
                  code:
                    args.value === "thingy-join:ABCDE54321"
                      ? "ABCDE54321"
                      : "ABCDE12345",
                };
              if (cmd === "create_bot") {
                if (
                  !args.request.builtin_tools.includes("memory") ||
                  args.request.avatar_color !== "sky"
                )
                  throw new Error("Missing bot preferences");
                return { ...args.request, id: "created", enabled: true };
              }
              if (cmd === "bots")
                return [
                  {
                    id: "helper",
                    name: "Guide",
                    description: "Ask Guide",
                    avatar_color: "mint",
                    enabled: true,
                  },
                ];
              if (cmd === "models")
                return { choices: [{ id: "fast", name: "Fast" }] };
              if (cmd === "apps" || cmd === "mcps") return [];
              if (cmd === "suggestions")
                return { personal: false, suggestions: [] };
              if (cmd === "is_linked") return linked;
              if (cmd === "chats")
                return linked
                  ? [
                      {
                        title: "Welcome",
                        id: "1",
                        bot_id: null,
                        pinned: true,
                        updated_at: 1,
                      },
                      ...Array.from({ length: 79 }, (_, i) => ({
                        title: "Thread " + i,
                        id: "history" + i,
                        bot_id: null,
                        pinned: false,
                        updated_at: i,
                      })),
                    ]
                  : null;
              if (cmd === "connect")
                linked =
                  args.address === "iroh:example" &&
                  args.code === (browserMode() ? "ABCDE54321" : "ABCDE12345");
              if (cmd === "history")
                return {
                  messages: [[false, "Hello", 1700000000000, []]],
                  pending: null,
                };
              if (cmd === "send") {
                if (args.botId === "helper") {
                  args.delta.onmessage({ kind: "text", text: "From Guide" });
                  return "completed";
                }
                args.delta.onmessage({
                  kind: "progress",
                  text: "Checking calendar…",
                });
                await new Promise<void>((resolve) =>
                  window.addEventListener("continue-reply", () => resolve(), {
                    once: true,
                  }),
                );
                args.delta.onmessage({ kind: "text", text: "It " });
                args.delta.onmessage({ kind: "text", text: "works" });
                return "completed";
              }
              if (cmd === "new_id") return "2";
            },
          },
        });
      });
      await page.goto("https://mobile.test/");
      await page.getByRole("button", { name: "Scan QR code" }).click();
      await page.getByRole("textbox", { name: "Message" }).waitFor();
      const linked = page.getByText("Device linked");
      await linked.waitFor();
      await linked.waitFor({ state: "hidden" });
      await page.getByRole("button", { name: "Chats" }).click();
      await page.getByRole("button", { name: "Refresh" }).click();
      const rows = page.locator(".chat-row");
      assert.equal(await rows.count(), 11);
      await page.getByText("Thread 78", { exact: true }).waitFor();
      const bot = page.getByRole("button", { name: "Guide" });
      const position = await bot.boundingBox();
      await page.getByText("Show all (79)").click();
      assert.equal(await rows.count(), 80);
      await page
        .getByText("Thread 0", { exact: true })
        .scrollIntoViewIfNeeded();
      assert.deepEqual(await bot.boundingBox(), position);
      await page.getByText("Show less").click();
      const filter = page.getByPlaceholder("Search chats");
      await filter.fill("Thread 0");
      assert.equal(await rows.count(), 1);
      await filter.clear();
      assert.equal(await rows.count(), 11);
      await page.getByRole("button", { name: "New bot" }).click();
      await page.getByText("Save bot").waitFor();
      assert.equal(await linked.count(), 0);
      await page.emulateMedia({ reducedMotion: "reduce" });
      await page.goto("https://mobile.test/?image");
      await page.locator('input[type="file"]').setInputFiles({
        name: "invite.png",
        mimeType: "image/png",
        buffer: await toBuffer("thingy-join:ABCDE54321"),
      });

      await linked.waitFor();
      assert.equal(
        await linked.evaluate((el) => getComputedStyle(el).animationName),
        "none",
      );
      await page.setViewportSize({ width: 768, height: 900 });
      await page.getByText("Hi, I am Thingy").waitFor();
      await page.getByText("Welcome").click();
      await page.getByText("Hello").waitFor();
      const prompt = [
        "**Test**",
        "Next line with `code` and $x^2$",
        "",
        "- [x] Done",
        "- ~~Later~~",
        "",
        "[Docs](https://example.com) [Unsafe](javascript:alert(1))",
        "",
        "~~~ts",
        "x".repeat(150),
        "~~~",
      ].join("\n");
      await page.locator("textarea").fill(prompt);
      const sidebar = page.locator("#pane-box");
      assert.ok(await sidebar.isVisible());
      assert.ok(
        await page.evaluate(() => document.body.scrollWidth <= innerWidth),
      );
      await page.setViewportSize({ width: 375, height: 720 });
      await sidebar.waitFor({ state: "hidden" });
      assert.equal(await page.locator("textarea").inputValue(), prompt);
      await page.getByRole("button", { name: "Send" }).click();
      await page.getByText("Checking calendar…").waitFor();
      const bubble = page.locator(".user.md .said");
      for (const selector of [
        "strong",
        "br",
        "p code",
        "math",
        "input:checked",
        "del",
        "pre code",
      ]) {
        assert.equal(await bubble.locator(selector).count(), 1, selector);
      }
      assert.deepEqual(
        await bubble
          .locator("a")
          .evaluateAll((links) => links.map((a) => a.getAttribute("href"))),
        ["https://example.com"],
      );
      assert.ok(
        await bubble.evaluate((el) => el.scrollWidth <= el.clientWidth),
      );
      await page.setViewportSize({ width: 768, height: 900 });
      await sidebar.waitFor({ state: "visible" });
      assert.ok(
        await bubble.evaluate((el) => el.scrollWidth <= el.clientWidth),
      );
      await page.setViewportSize({ width: 375, height: 720 });
      await sidebar.waitFor({ state: "hidden" });
      await page.evaluate(() =>
        window.dispatchEvent(new Event("continue-reply")),
      );
      await page.getByText("It works").waitFor();
      await bubble.getByRole("button", { name: "Copy code" }).click();
      assert.equal(
        await page.evaluate(() => sessionStorage.getItem("copied")),
        "x".repeat(150) + "\n",
      );
      const reply = page.locator(".reply").last();
      await reply.getByRole("button", { name: "Copy reply" }).click();
      await reply.getByRole("button", { name: "Copied" }).waitFor();
      assert.equal(
        await page.evaluate(() => sessionStorage.getItem("copied")),
        "It works",
      );
      assert.equal(await page.getByText("Checking calendar…").count(), 0);
      await page.getByRole("button", { name: "Chats" }).click();
      await sidebar.getByRole("button", { name: "New chat" }).click();
      await page.locator("textarea").waitFor();
      await page.getByRole("button", { name: "Chats" }).click();
      await page.getByRole("button", { name: "Guide" }).click();
      await page.getByText("Ask Guide").waitFor();
      await page.locator("textarea").fill("Hi");
      await page.getByRole("button", { name: "Send" }).click();
      await page.getByText("From Guide").waitFor();
      await page.getByRole("button", { name: "Chats" }).click();
      await page.getByRole("button", { name: "Settings" }).click();
      await page.getByRole("button", { name: "Bots" }).click();
      await page.getByRole("button", { name: "New bot" }).click();
      await page.getByText("Save bot").click();
      await page.getByText("Give the bot a name.").waitFor();
      await page.getByLabel("Name", { exact: true }).fill("Writer");
      await page.getByText("Save bot").click();
      await page.getByText("Writer", { exact: true }).waitFor();
      await page.getByRole("button", { name: "Back" }).click();
      await page.getByRole("button", { name: "Back" }).click();
      await page.getByRole("button", { name: "Chats" }).click();
      await page.getByRole("button", { name: "Writer" }).click();
      await page.getByPlaceholder("Message Writer").waitFor();
    },
  );
}

for (const browser of [chromium, webkit]) {
  test(
    browser.name() +
      " opens linked home offline and manages chats by long press",
    async (t) => {
      const instance = await browser.launch();
      t.after(() => instance.close());
      const page = await instance.newPage({
        viewport: { width: 411, height: 860 },
        colorScheme: "dark",
      });
      page.setDefaultTimeout(5000);
      await page.route("https://mobile.test/**", (route) =>
        route.fulfill({
          path:
            "dist/" +
            (new URL(route.request().url()).pathname.slice(1) || "index.html"),
        }),
      );
      await page.addInitScript(() => {
        let offline = true,
          accounts = 0;
        new MutationObserver(() => {
          if (document.querySelector(".dconnect"))
            document.body.dataset.setup = "shown";
        }).observe(document, { subtree: true, childList: true });
        Object.assign(window, {
          __TAURI_INTERNALS__: {
            invoke: async (cmd: string, args: { add: boolean }) => {
              switch (cmd) {
                case "is_linked":
                  return true;
                case "new_id":
                  return "fresh";
                case "chats":
                  if (offline) {
                    offline = false;
                    throw new Error("offline");
                  }
                  return [
                    { id: "1", title: "Sample", pinned: false, bot_id: null },
                  ];
                case "bots":
                  return [];
                case "models":
                  return { choices: [] };
                case "suggestions":
                  return {
                    personal: true,
                    suggestions: [
                      {
                        title: "Plan payments",
                        prompt: "List the payments due this month, by date.",
                      },
                    ],
                  };
                case "history":
                  return {
                    pending: null,
                    messages: [
                      [
                        true,
                        "| Column | Value |\n|--|--|\n| **Saved** | " +
                          "x".repeat(160) +
                          " |",
                        1700000000000,
                        [],
                      ],
                      [false, "A **reply**", 1700000000000, []],
                    ],
                  };
                case "memories":
                  return Array.from({ length: 607 }, (_, id) => ({
                    id: String(id),
                    category: "Preference",
                    content: "Sample memory " + id,
                  }));
                case "routines":
                  return [
                    {
                      id: "1",
                      label: "Morning briefing",
                      schedule: "0 9 * * *",
                      prompt: "Long routine prompt ".repeat(100),
                      enabled: true,
                      bot_id: null,
                    },
                  ];
                case "skills":
                  return [
                    {
                      id: "1",
                      name: "Planning",
                      description: "Plan a day",
                      enabled: true,
                      body: "Sample",
                    },
                  ];
                case "connect_fastmail":
                  if (args.add !== accounts > 0)
                    throw Error("Wrong Fastmail flow");
                  accounts++;
                  return null;
                case "accounts":
                  return Array.from({ length: accounts }, (_, i) => ({
                    id: String(i),
                    address: "account" + i + "@example.org",
                  }));
                case "permissions":
                  return { level: [0], tools: [] };
                case "apps":
                  return [
                    {
                      name: "Calendar",
                      slug: "googlecalendar",
                      connected: true,
                      logo_url: null,
                    },
                    {
                      name: "Fastmail",
                      slug: "fastmail",
                      configured: true,
                      kind: [1],
                      connected: accounts > 0,
                      logo_url: null,
                    },
                  ];
                case "mcps":
                  return [
                    {
                      name: "Sample Notes",
                      id: "notes",
                      icon_url: "https://example.invalid/icon.png",
                      connected: true,
                      transport: { kind: "http", proxy: {} },
                    },
                  ];
                case "webhooks":
                  return { webhooks: [] };
                case "unread_chat":
                case "read_chat":
                  document.body.dataset.marks =
                    (document.body.dataset.marks ?? "") + cmd + ";";
                  break;
                case "delete_chat":
                  document.body.dataset.deleted = "yes";
                  break;
              }
            },
          },
        });
      });
      await page.goto("https://mobile.test/");
      await page.getByPlaceholder("Message Thingy").waitFor();
      assert.equal(await page.locator("body").getAttribute("data-setup"), null);
      await page.getByText("Retry", { exact: true }).click();
      const button = (name: string) =>
        page.getByRole("button", { name, exact: true });

      // Press and hold shows the prompt behind a suggestion, and sends nothing.
      await button("Plan payments").hover();
      await page.mouse.down();
      const sheet = page.getByRole("dialog", { name: "Suggested prompt" });
      await sheet
        .getByText("List the payments due this month, by date.")
        .waitFor();
      await page.mouse.up();
      // The same press must not select the words of the sheet under it.
      assert.equal(
        await sheet
          .locator("p")
          .evaluate((el) => getComputedStyle(el).userSelect),
        "none",
      );
      if (process.env.SHOTS)
        await page.screenshot({
          path: `${process.env.SHOTS}/${browser.name()}-starter.png`,
        });
      await page.mouse.click(200, 40);
      await sheet.waitFor({ state: "detached" });
      await button("Plan payments").waitFor();
      await button("Plan payments").click({ button: "right" });
      await sheet.getByRole("button", { name: "Edit" }).click();
      const field = page.getByPlaceholder("Message Thingy");
      assert.equal(
        await field.inputValue(),
        "List the payments due this month, by date.",
      );
      await button("Plan payments").waitFor();
      await field.fill("");

      await button("Chats").click();
      const row = button("Sample");
      await row.waitFor();
      assert.equal(
        await row.evaluate((el) => getComputedStyle(el).userSelect),
        "none",
      );
      assert.equal(await button("Pin").count(), 0);
      await row.dispatchEvent("pointerdown", {
        clientX: 25,
        clientY: 100,
        button: 0,
        isPrimary: true,
        pointerType: "touch",
      });
      await row.dispatchEvent("pointermove", {
        clientX: 25,
        clientY: 145,
        isPrimary: true,
        pointerType: "touch",
      });
      await page.waitForTimeout(500);
      assert.equal(await button("Pin").count(), 0);
      await row.hover();
      await page.mouse.down();
      await button("Pin").waitFor();
      await page.mouse.up();
      await button("Pin").click();
      await page.getByText("Pinned", { exact: true }).waitFor();
      await row.click({ button: "right" });
      await button("Rename").click();
      await page.getByLabel("Chat title").fill("Updated");
      await button("Save name").click();
      const marks = () => page.locator("body").getAttribute("data-marks");
      await button("Updated").click({ button: "right" });
      await button("Mark as unread").click();
      // Opening the chat reads it.
      await button("Updated, unread").click();
      await page.getByText("A reply").waitFor();
      await page.waitForFunction(
        () => document.body.dataset.marks === "unread_chat;read_chat;",
      );
      // Marking the open chat leaves it unread until a chat is opened.
      await button("Chats").click();
      await button("Updated").click({ button: "right" });
      await button("Mark as unread").click();
      await button("Updated, unread").waitFor();
      await page.waitForTimeout(100);
      assert.equal(await marks(), "unread_chat;read_chat;unread_chat;");
      await button("Updated, unread").click();
      await page.waitForFunction(() =>
        document.body.dataset.marks?.endsWith("unread_chat;read_chat;"),
      );
      assert.equal(
        await page
          .locator(".reply p")
          .evaluate((el) => getComputedStyle(el).userSelect),
        "text",
      );
      await page.locator(".reply time").waitFor();
      async function swipe(selector: string, dx: number) {
        await page.locator(selector).evaluate((target, delta) => {
          for (const [name, x] of [
            ["touchstart", 200],
            ["touchmove", 200 + delta],
            ["touchend", 200 + delta],
          ] as const) {
            const event = new Event(name, { bubbles: true });
            Object.defineProperty(event, "touches", {
              value: name === "touchend" ? [] : [{ clientX: x, clientY: 240 }],
            });
            target.dispatchEvent(event);
          }
        }, dx);
      }
      const composer = page.getByPlaceholder("Message Thingy");
      await page.locator(".user table strong").waitFor();
      await page.locator(".reply strong").waitFor();
      await swipe(".user table", -150);
      assert.ok(await page.locator(".user table").isVisible());
      assert.ok(
        await page.evaluate(() => document.body.scrollWidth <= innerWidth),
      );
      await composer.fill("Draft");
      await swipe(".reply p", -150);
      assert.equal(await composer.inputValue(), "Draft");
      await composer.fill("");
      await swipe(".reply p", 150);
      await button("Updated").waitFor();
      await swipe(".side-content", -150);
      await page.locator("#pane-box[open]").waitFor({ state: "detached" });
      await page.getByText("A reply").waitFor();
      await swipe(".reply p", -150);
      await page.getByText("Hi, I am Thingy").waitFor();
      await page.emulateMedia({ reducedMotion: "reduce" });
      await swipe(".thread", 150);
      await button("Updated").click({ button: "right" });
      await button("Delete").click();
      await button("Cancel").click();
      assert.equal(
        await page.locator("body").getAttribute("data-deleted"),
        null,
      );
      await button("Updated").click({ button: "right" });
      await button("Delete").click();
      await button("Delete permanently").click();
      await page.getByText("Hi, I am Thingy").waitFor();
      assert.equal(
        await page.locator("body").getAttribute("data-deleted"),
        "yes",
      );
      const back = button("Back");
      await button("Settings").click();
      await button("Bots").click();
      await page.getByText("Create your first bot").waitFor();
      await back.click();
      await button("Memories").click();
      await page.getByText("607 memories").waitFor();
      const rows = page.locator(".rows .row");
      assert.equal(await rows.count(), 21);
      assert.equal(await page.locator("textarea").count(), 0);
      await button("Show more").click();
      assert.equal(await rows.count(), 41);
      await page.getByPlaceholder("Search memories").fill("606");
      await page.getByText("Sample memory 606").click();
      await page.locator("textarea").waitFor();
      await back.click();
      await back.click();
      await button("Routines").click();
      await page.getByText("Morning briefing").waitFor();
      await page.getByText("Every day at 9:00").waitFor();
      await page.getByText("Morning briefing").click();
      assert.equal(await page.getByLabel("Repeat").inputValue(), "day");
      assert.equal(await page.getByLabel("Time").inputValue(), "09:00");
      await back.click();
      await back.click();
      await button("Skills").click();
      await page.getByText("Planning").waitFor();
      await back.click();
      await button("Apps").click();
      await page.getByText("Calendar").waitFor();
      await page.locator(".service-icon svg").waitFor();
      await page.locator(".service-icon img").waitFor();
      assert.equal(
        await page
          .locator(".service-icon img")
          .evaluate(
            (image) =>
              image instanceof HTMLImageElement && image.naturalWidth > 0,
          ),
        true,
      );
      assert.deepEqual(
        await page
          .locator(".service-icon:has(img), .service-icon:has(svg)")
          .evaluateAll((icons) =>
            icons.map((icon) => getComputedStyle(icon).backgroundColor),
          ),
        ["rgba(0, 0, 0, 0)", "rgba(0, 0, 0, 0)"],
      );
      await page.getByText("SN", { exact: true }).waitFor();
      await page.getByText("Fastmail", { exact: true }).click();
      await button("Connect Fastmail").click();
      await button("Add account").click();
      await page.getByText("account1@example.org").waitFor();
      await back.click();
      await back.click();
      await button("Webhooks").click();
      await page.getByText("No webhooks yet").waitFor();
      await back.click();
      await page.setViewportSize({ width: 320, height: 640 });
      assert.ok(
        await page.evaluate(() => document.body.scrollWidth <= innerWidth),
      );
    },
  );
}

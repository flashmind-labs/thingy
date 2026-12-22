import assert from "node:assert/strict";
import { test } from "node:test";
import { chromium, webkit } from "playwright";

for (const browser of [chromium, webkit])
  test(
    browser.name() +
      " keeps failed sends, drafts and chat settings apart across navigation and restart",
    async (t) => {
      const instance = await browser.launch();
      t.after(() => instance.close());
      const page = await instance.newPage({
        viewport: { width: 850, height: 800 },
      });
      page.setDefaultTimeout(5000);
      await page.route("https://mobile.test/**", (r) =>
        r.fulfill({
          path:
            "dist/" +
            (new URL(r.request().url()).pathname.slice(1) || "index.html"),
        }),
      );
      const errors: string[] = [];
      page.on("pageerror", (error) => errors.push(error.message));
      await page.addInitScript(() => {
        let active = false;
        Object.assign(window, {
          __TAURI_INTERNALS__: {
            transformCallback: () => 1,
            invoke: async (
              cmd: string,
              args: {
                message: string;
                id: string;
                delta: { onmessage: (u: unknown) => void };
                options: {
                  request_id: string;
                  model: string;
                  thinking: string;
                  files: { name: string }[];
                };
              },
            ) => {
              switch (cmd) {
                case "is_linked":
                  return true;
                case "new_id":
                  return "fresh";
                case "chats":
                  return ["Alpha", "Beta"].map((id) => ({
                    title: id,
                    id,
                    updated_at: 1,
                    pinned: false,
                    bot_id: null,
                  }));
                case "models":
                  return {
                    models: [
                      {
                        id: "meta-llama/example",
                        name: "Sample model",
                        input_price: null,
                        output_price: null,
                        context_length: null,
                        reasoning: true,
                        images: false,
                        audio: false,
                        first_token_ms: null,
                        suggested: true,
                      },
                    ],
                  };
                case "suggestions":
                  return { personal: false, suggestions: [] };
                case "active_run":
                  return null;
                case "history":
                  return {
                    messages: [[false, "History for " + args.id, 42, []]],
                    pending: null,
                  };
                case "routines":
                  return [
                    {
                      id: "check",
                      label: "Weekly",
                      chat_id: "Beta",
                      enabled: true,
                      schedule: "0 9 * * 1",
                      bot_id: null,
                      prompt: "Example",
                    },
                  ];
                case "secrets_list":
                  return [
                    {
                      name: "EXAMPLE_KEY",
                      hosts: ["example.org"],
                      unreadable: false,
                    },
                  ];
                case "choose_answer":
                  window.dispatchEvent(new Event("answered"));
                  return true;
                case "profile":
                  return {
                    timezone: "UTC",
                    timezone_set: true,
                    places: [],
                    people: [],
                    entries: [],
                    curating: false,
                    last_curated_at: null,
                    location: null,
                  };
                case "dashboards":
                  return [
                    {
                      id: "d1",
                      title: "Metrics",
                      source: 'root = Heading("Sample dashboard")',
                      description: "Example",
                      chat_id: "Alpha",
                    },
                  ];
                case "stop":
                  window.dispatchEvent(new Event("stop"));
                  return;
                case "steer_run":
                  return false;
                case "send": {
                  if (args.message === "Choose") {
                    args.delta.onmessage({
                      kind: "choice",
                      text: {
                        run_id: "run",
                        query_id: "query",
                        ask: {
                          question: "Day?",
                          options: [{ label: "Monday", description: "" }],
                          multi_select: false,
                        },
                      },
                    });
                    await new Promise<void>((resolve) =>
                      window.addEventListener("answered", () => resolve(), {
                        once: true,
                      }),
                    );
                    args.delta.onmessage({
                      kind: "text",
                      text: '~~~product\n{"title":"Test item","url":"https://example.org/item"}\n~~~',
                    });
                    return "completed";
                  }
                  if (args.message === "Please stop") {
                    args.delta.onmessage({ kind: "started", text: "run" });
                    await new Promise<void>((resolve) =>
                      window.addEventListener("stop", () => resolve(), {
                        once: true,
                      }),
                    );
                    return "cancelled";
                  }
                  if (active) throw Error("Duplicate send");
                  const emit = args.delta.onmessage;
                  const request = args.options;
                  if (!sessionStorage.getItem("first")) {
                    sessionStorage.setItem("first", JSON.stringify(request));
                    active = true;
                    emit({ kind: "progress", text: "Waiting on network" });
                    await new Promise<void>((resolve) =>
                      window.addEventListener("fail", () => resolve(), {
                        once: true,
                      }),
                    );
                    active = false;
                    throw Error("Connection interrupted");
                  }
                  sessionStorage.setItem("retry", JSON.stringify(request));
                  emit({ kind: "started", text: "example" });
                  emit({
                    kind: "step",
                    text: {
                      name: "Calendar",
                      call_id: "c",
                      success: true,
                      output: "Done",
                    },
                  });
                  emit({ kind: "text", text: "Recovered" });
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
      const row = (id: string) =>
        page.locator(".chat-row .dchat").filter({ hasText: id });
      const composer = page.getByRole("textbox", {
        name: "Message",
        exact: true,
      });
      await composer.waitFor();
      assert.equal(
        await page.getByRole("button", { name: "Research" }).count(),
        0,
      );
      const model = page.locator(".dmodel-pill");
      await row("Alpha").click();
      await page
        .getByText("History for Alpha", { exact: true })
        .first()
        .waitFor();
      await page.setViewportSize({ width: 320, height: 740 });
      await page.locator("dialog#pane-box").waitFor({ state: "attached" });
      assert.ok(
        await page
          .locator(".chat-options")
          .evaluate((el) => el.scrollWidth <= el.clientWidth),
      );
      await model.click();
      await page
        .locator(".dmodel-row .dvendor[data-logo=meta] svg")
        .first()
        .waitFor();
      assert.ok(
        await page
          .locator(".dmodel-think")
          .evaluate((el) => el.scrollWidth <= el.clientWidth),
      );
      await page.getByRole("option", { name: /Sample Model/ }).click();
      assert.doesNotMatch(await model.innerText(), /\.svg/);
      await page.setViewportSize({ width: 850, height: 800 });
      await model.click();
      await page.getByRole("radio", { name: /High/ }).click();
      await model.click();
      await composer.fill("First message");
      await page.getByLabel("Attach files").setInputFiles({
        name: "sample.txt",
        mimeType: "text/plain",
        buffer: Buffer.from("example"),
      });
      await page.getByRole("button", { name: "Send", exact: true }).click();
      await page.getByText("Waiting on network").waitFor();
      await composer.fill("Second draft");
      await row("Beta").click();
      await page
        .getByText("History for Beta", { exact: true })
        .first()
        .waitFor();
      assert.doesNotMatch(await model.innerText(), /Sample Model/);
      await composer.fill("Other draft");
      await page.evaluate(() => window.dispatchEvent(new Event("fail")));
      await row("Alpha").getByText("Check message").waitFor();
      await row("Alpha").click();
      await page
        .getByText("History for Alpha", { exact: true })
        .first()
        .waitFor();
      assert.equal(await composer.inputValue(), "Second draft");
      assert.equal(await page.locator("[role=alert]:visible").count(), 1);
      await page.locator(".queued").getByText("First message").waitFor();
      await page.reload();
      await row("Alpha").click();
      await page
        .getByText("History for Alpha", { exact: true })
        .first()
        .waitFor();
      assert.equal(await composer.inputValue(), "Second draft");
      assert.match(await model.innerText(), /Sample Model/);
      assert.match(await model.innerText(), /High/i);
      await page.getByRole("button", { name: "Retry", exact: true }).click();
      await page.locator(".queued").waitFor({ state: "detached" });
      const [first, retry] = await page.evaluate(() => [
        sessionStorage.getItem("first"),
        sessionStorage.getItem("retry"),
      ]);
      assert.ok(
        first &&
          first.includes("sample.txt") &&
          first.includes("meta-llama/example"),
      );
      assert.doesNotMatch(first ?? "", /"research":/);
      assert.equal(retry, first);
      assert.equal(await composer.inputValue(), "Second draft");
      await row("Beta").click();
      await page
        .getByText("History for Beta", { exact: true })
        .first()
        .waitFor();
      assert.equal(await composer.inputValue(), "Other draft");
      await page.getByText(/Manage routine/).waitFor();
      await composer.fill("Choose");
      await page.getByRole("button", { name: "Send", exact: true }).click();
      await page.getByLabel("Monday").check();
      await page.getByText("Submit answer").click();
      await page
        .locator(".product-list strong")
        .getByText("Test item")
        .waitFor();
      await composer.fill("Please stop");
      await page.getByRole("button", { name: "Send", exact: true }).click();
      await composer.fill("Keep queued");
      await page.getByLabel("Send into reply").click();
      await page.getByLabel("Stop reply").click();
      await page.getByText("Send queued message").waitFor();
      await page.getByText("Keep queued").waitFor();
      await page.getByText("Preferences", { exact: true }).click();
      await page.getByText("Secrets", { exact: true }).click();
      await page.getByText("EXAMPLE_KEY", { exact: true }).waitFor();
      await page.getByRole("button", { name: "Back" }).click();
      await page.getByRole("button", { name: "Back" }).click();
      await page.getByText("Profile", { exact: true }).click();
      await page.locator(".pf-page").waitFor();
      await page.getByRole("button", { name: "Back" }).click();
      await page.getByText("Dashboards", { exact: true }).click();
      await page.getByText("View dashboard").click();
      await page.locator(".oui-block").getByText("Sample dashboard").waitFor();
      assert.deepEqual(errors, []);
    },
  );

for (const browser of [chromium, webkit])
  test(
    browser.name() +
      " restores approvals and sends each desktop permission scope",
    async (t) => {
      const instance = await browser.launch();
      t.after(() => instance.close());
      const page = await instance.newPage({
        viewport: { width: 850, height: 800 },
      });
      page.setDefaultTimeout(5000);
      await page.route("https://mobile.test/**", (r) =>
        r.fulfill({
          path:
            "dist/" +
            (new URL(r.request().url()).pathname.slice(1) || "index.html"),
        }),
      );
      await page.addInitScript(() => {
        let done = false;
        Object.assign(window, {
          __TAURI_INTERNALS__: {
            transformCallback: () => 1,
            invoke: async (
              cmd: string,
              args: {
                decision: string;
                queryId: string;
                notices: { onmessage: (notice: unknown) => void };
              },
            ) => {
              const approval = {
                app: "Example",
                action: "run a command",
                fields: [
                  {
                    label: "Runs",
                    value: "echo example",
                    item: null,
                    email: null,
                  },
                ],
                arguments: '{"mode":"sample"}',
              };
              switch (cmd) {
                case "is_linked":
                  return true;
                case "new_id":
                  return "fresh";
                case "chats":
                  return [
                    {
                      id: "review",
                      title: "Review",
                      updated_at: 1,
                      pinned: false,
                      bot_id: null,
                    },
                  ];
                case "suggestions":
                  return { personal: false, suggestions: [] };
                case "active_run":
                  return null;
                case "history":
                  return {
                    messages: [],
                    pending: done ? null : { query_id: "test", approval },
                  };
                case "watch_approvals":
                  window.addEventListener("install", () =>
                    args.notices.onmessage({
                      session_id: "review",
                      resolved: false,
                      pending: {
                        query_id: "install",
                        approval: {
                          ...approval,
                          action: "install with Homebrew",
                        },
                      },
                    }),
                  );
                  return;
                case "approve":
                  sessionStorage.setItem(
                    "scope",
                    args.queryId + "/" + args.decision,
                  );
                  done = true;
                  return "resumed";
                case "send":
                  return "completed";
                default:
                  return [];
              }
            },
          },
        });
      });
      for (const scope of ["allow", "session", "always", "deny"]) {
        await page.goto("https://mobile.test");
        await page
          .locator(".chat-row .dchat")
          .filter({ hasText: "Review" })
          .click();
        await page.getByText("echo example").waitFor();
        await page.setViewportSize({ width: 320, height: 730 });
        await page.getByText("All parameters").click();
        await page.getByText("sample", { exact: false }).first().waitFor();
        const buttons = page.locator(".decision [data-d]");
        assert.equal(await buttons.count(), 4);
        assert.ok(
          await page
            .locator(".decision")
            .evaluate((el) => el.scrollWidth <= el.clientWidth + 1),
        );
        await page.locator('[data-d="' + scope + '"]').click();
        await page.locator(".decision").waitFor({ state: "detached" });
        assert.equal(
          await page.evaluate(() => sessionStorage.getItem("scope")),
          "test/" + scope,
        );
        await page.evaluate(() => window.dispatchEvent(new Event("install")));
        await page.getByText("install with Homebrew?").waitFor();
        assert.deepEqual(await buttons.allTextContents(), ["Allow", "Deny"]);
        await page.setViewportSize({ width: 850, height: 800 });
      }
    },
  );

for (const browser of [chromium, webkit])
  test(
    browser.name() + " connects a model provider and starts a profile chat",
    async (t) => {
      const instance = await browser.launch();
      t.after(() => instance.close());
      const page = await instance.newPage({
        viewport: { width: 411, height: 780 },
      });
      page.setDefaultTimeout(5000);
      await page.route("https://mobile.test/**", (r) =>
        r.fulfill({
          path:
            "dist/" +
            (new URL(r.request().url()).pathname.slice(1) || "index.html"),
        }),
      );
      await page.addInitScript(() => {
        let connected = false,
          next = 0;
        Object.assign(window, {
          __TAURI_INTERNALS__: {
            transformCallback: () => 1,
            invoke: async (cmd: string, args: { provider: string }) => {
              switch (cmd) {
                case "is_linked":
                  return true;
                case "new_id":
                  return "draft" + ++next;
                case "connect_provider_auth":
                  connected = args.provider === "chat_gpt";
                  return {
                    can_change: true,
                    needs_setup: !connected,
                    chatgpt_connected: connected,
                  };
                case "provider_auth":
                  return {
                    can_change: true,
                    needs_setup: !connected,
                    chatgpt_connected: connected,
                  };
                case "profile":
                  return {
                    timezone: "UTC",
                    timezone_set: true,
                    places: [],
                    people: [],
                    entries: [],
                    curating: false,
                    last_curated_at: null,
                    location: null,
                    activity: [],
                  };
                case "suggestions":
                  return { personal: false, suggestions: [] };
                case "models":
                  return { models: [] };
                case "send":
                  throw Error("Unexpected send");
                default:
                  return [];
              }
            },
          },
        });
      });
      await page.goto("https://mobile.test");
      const connect = page.getByText("Continue with ChatGPT");
      async function checkWidths() {
        for (const width of [320, 411, 850]) {
          await page.setViewportSize({ width, height: 780 });
          assert.ok(
            await page.evaluate(() => document.body.scrollWidth <= innerWidth),
            "Content should fit at " + width + "px",
          );
        }
      }

      await connect.waitFor();
      await checkWidths();
      await connect.click();
      await page.locator("#welcome").waitFor();
      await page.setViewportSize({ width: 850, height: 800 });
      await page.getByText("Profile", { exact: true }).click();
      await page.locator(".pf-page").waitFor();
      await checkWidths();
      await page.setViewportSize({ width: 320, height: 740 });
      await page
        .getByTitle("Start a chat to update or collapse profile memories")
        .click();
      await page.locator(".pf-page").waitFor({ state: "detached" });
      assert.match(
        await page
          .getByRole("textbox", { name: "Message", exact: true })
          .inputValue(),
        /About my profile/,
      );
    },
  );

for (const browser of [chromium, webkit])
  test(
    browser.name() + " reads, dismisses and replies from the header bell",
    async (t) => {
      const instance = await browser.launch();
      t.after(() => instance.close());
      const page = await instance.newPage({
        viewport: { width: 320, height: 740 },
        hasTouch: true,
      });
      page.setDefaultTimeout(5000);
      await page.route("https://mobile.test/**", (r) =>
        r.fulfill({
          path:
            "dist/" +
            (new URL(r.request().url()).pathname.slice(1) || "index.html"),
        }),
      );
      await page.addInitScript(() => {
        let alerts = ["Digest", "Reminder"].map((title, i) => ({
          title,
          session_id: title,
          source: "Routine",
          text: title + " details",
          at: { secs_since_epoch: 100 + i, nanos_since_epoch: 0 },
          read: false,
        }));
        Object.assign(window, {
          __TAURI_INTERNALS__: {
            transformCallback: () => 1,
            invoke: async (
              cmd: string,
              args: { request: { ids: string[] }; message: string; id: string },
            ) => {
              switch (cmd) {
                case "is_linked":
                  return true;
                case "new_id":
                  return "draft";
                case "alerts_list":
                  return alerts;
                case "alerts_read":
                  for (const alert of alerts)
                    alert.read = args.request.ids.includes(alert.session_id);
                  sessionStorage.setItem(
                    "read",
                    String(alerts.filter((a) => a.read).length),
                  );
                  return null;
                case "alerts_dismiss":
                  alerts = alerts.filter(
                    (a) => !args.request.ids.includes(a.session_id),
                  );
                  sessionStorage.setItem("remaining", String(alerts.length));
                  return null;
                case "history":
                  return { messages: [], pending: null };
                case "active_run":
                  return null;
                case "send":
                  sessionStorage.setItem("sent", args.id + " " + args.message);
                  alerts = [];
                  return "completed";
                case "models":
                  return { models: [] };
                case "suggestions":
                  return { personal: false, suggestions: [] };
                default:
                  return [];
              }
            },
          },
        });
      });
      await page.goto("https://mobile.test");
      await page.getByRole("button", { name: "Notifications, 2 unread" }).tap();
      assert.equal(
        await page.evaluate(() => sessionStorage.getItem("read")),
        "2",
      );
      const pop = page.locator(".nt-pop");
      for (const width of [320, 411, 850, 320]) {
        await page.setViewportSize({ width, height: 740 });
        await page.waitForFunction(() => {
          const panel = document.querySelector(".nt-pop");
          if (!panel) return false;
          const box = panel.getBoundingClientRect();
          return (
            box.left >= 0 &&
            box.right <= innerWidth &&
            panel.scrollWidth <= panel.clientWidth
          );
        });
      }
      await pop.getByText("Digest", { exact: true }).tap();
      await pop.getByText("Digest details").waitFor();
      await pop.getByRole("button", { name: "Dismiss" }).tap();
      assert.equal(
        await page.evaluate(() => sessionStorage.getItem("remaining")),
        "1",
      );
      await pop.getByText("Reminder", { exact: true }).tap();
      await pop.getByLabel("Reply").fill("Tell me more");
      await pop.getByRole("button", { name: "Send" }).tap();
      await page.waitForFunction(() => sessionStorage.getItem("sent"));
      assert.equal(
        await page.evaluate(() => sessionStorage.getItem("sent")),
        "Reminder Tell me more",
      );
      await pop.waitFor({ state: "detached" });
    },
  );

for (const [browser, withFile] of [
  [chromium, false],
  [chromium, true],
  [webkit, false],
  [webkit, true],
] as const)
  test(
    browser.name() +
      " searches messages, retries a stopped turn and steers its new reply" +
      (withFile ? " with a file" : ""),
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
        const session = {
          id: "sample",
          title: "Shopping",
          updated_at: 20,
          pinned: false,
          bot_id: null,
        };
        const prompt = "Find a kettle";
        let messages = [
          [true, prompt, 10, []],
          [false, "Partial reply\n\n_Stopped_", 20, []],
        ];
        let finish: (() => void) | null = null;
        let sends = 0;
        window.addEventListener("other-device", () => {
          messages.push([true, "Later message", 25, []]);
        });
        Object.assign(window, {
          __TAURI_INTERNALS__: {
            transformCallback: () => 1,
            invoke: async (
              cmd: string,
              args: {
                id: string;
                request: {
                  query: string;
                  timestamp: number;
                  session_id: string;
                  run_id: string;
                  message: string;
                };
                runId: string;
                images: string[];
                files: { name: string; data: string }[];
                message: string;
                delta: { onmessage: (event: unknown) => void };
              },
            ) => {
              switch (cmd) {
                case "is_linked":
                  return true;
                case "new_id":
                  return "new";
                case "models":
                  return { models: [] };
                case "suggestions":
                  return { suggestions: [], personal: false };
                case "chats":
                  return [session];
                case "search_sessions":
                  return args.request.query === "kettle"
                    ? [{ session, snippet: prompt }]
                    : [];
                case "active_run":
                  return null;
                case "history":
                  return { messages: structuredClone(messages), pending: null };
                case "delete_turns_from":
                  if (
                    args.request.session_id !== session.id ||
                    args.request.timestamp !== 10
                  )
                    throw Error("Wrong turn");
                  messages = [];
                  return null;
                case "send":
                  if (
                    ++sends !== 1 ||
                    args.id !== session.id ||
                    args.message !== prompt ||
                    messages.length
                  )
                    throw Error("Unexpected send");
                  args.delta.onmessage({ kind: "started", text: "live" });
                  args.delta.onmessage({ kind: "text", text: "Checking" });
                  await new Promise<void>((resolve) => {
                    finish = resolve;
                  });
                  return "completed";
                case "steer_run_with":
                case "steer_run": {
                  const [run, message] =
                    cmd === "steer_run"
                      ? [args.request.run_id, args.request.message]
                      : [args.runId, args.message];
                  const file = cmd === "steer_run" ? "" : "blue.txt Ymx1ZQ==";
                  const sent = (args.files ?? [])
                    .map((f) => f.name + " " + f.data)
                    .join();
                  if (
                    run !== "live" ||
                    message !== "Only blue" ||
                    sent !== file
                  )
                    throw Error("Wrong steer");
                  Object.assign(window, { steeredWith: cmd });
                  messages = [
                    [true, prompt, 30, []],
                    [false, "Checking", 40, []],
                    [true, "Only blue", 50, []],
                    [false, "Blue kettle", 60, []],
                  ];
                  finish?.();
                  return true;
                }
                default:
                  return [];
              }
            },
          },
        });
      });
      await page.goto("https://mobile.test");
      await page.getByPlaceholder("Search chats").fill("kettle");
      await page
        .locator(".search-snippet")
        .filter({ hasText: "Find a kettle" })
        .click();
      await page.getByText("Partial reply", { exact: true }).waitFor();
      await page.evaluate(() =>
        window.dispatchEvent(new Event("other-device")),
      );
      await page.getByRole("button", { name: "Retry", exact: true }).click();
      await page.getByText("Later message", { exact: true }).waitFor();
      await page.getByText(/Chat changed/).waitFor();
      await page.getByRole("button", { name: "Retry", exact: true }).click();
      await page.getByRole("button", { name: "Confirm retry" }).click();
      await page.getByText("Checking", { exact: true }).waitFor();
      await page
        .getByRole("textbox", { name: "Message", exact: true })
        .fill("Only blue");
      if (withFile) {
        await page.locator('input[type="file"]').first().setInputFiles({
          name: "blue.txt",
          mimeType: "text/plain",
          buffer: Buffer.from("blue"),
        });
        await page.getByRole("button", { name: /blue\.txt/ }).waitFor();
      }
      await page.getByRole("button", { name: "Send into reply" }).click();
      await page.getByText("Blue kettle", { exact: true }).waitFor();
      assert.equal(
        await page.evaluate(() => Reflect.get(window, "steeredWith")),
        withFile ? "steer_run_with" : "steer_run",
      );
      assert.equal(
        await page
          .locator(".thread")
          .getByText("Only blue", { exact: true })
          .count(),
        1,
      );
      assert.equal(
        await page.locator(".queued, .stopped, [role=alert]").count(),
        0,
      );
    },
  );

for (const browser of [chromium, webkit])
  test(
    browser.name() + " edits a sent prompt and replaces it with its files",
    async (t) => {
      const instance = await browser.launch();
      t.after(() => instance.close());
      const page = await instance.newPage({
        viewport: { width: 390, height: 780 },
        hasTouch: true,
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
        const session = {
          id: "sample",
          title: "Trip",
          updated_at: 20,
          pinned: false,
          bot_id: null,
        };
        const step = { name: "run", call_id: "1", output: "", success: true };
        let messages: unknown[][] = [
          [true, "First question", 10, []],
          [false, "First answer", 11, []],
          [true, "Plan Lisbon", 20, []],
          [false, "Here is Lisbon", 21, [step]],
          [true, "And the food?", 30, []],
          [false, "Eat fish", 31, []],
        ];
        const calls: string[] = [];
        let refuse = true;
        window.addEventListener("other-device", () => {
          messages.push([true, "Later message", 40, []]);
        });
        Object.assign(window, {
          calls,
          __TAURI_INTERNALS__: {
            transformCallback: () => 1,
            invoke: async (
              cmd: string,
              args: {
                id: string;
                request: { session_id: string; timestamp: number };
                message: string;
                options: { images: string[]; files: unknown[] };
                delta: { onmessage: (event: unknown) => void };
              },
            ) => {
              switch (cmd) {
                case "is_linked":
                  return true;
                case "new_id":
                  return "new";
                case "models":
                  return { models: [] };
                case "suggestions":
                  return { suggestions: [], personal: false };
                case "chats":
                  return [session];
                case "active_run":
                  return null;
                case "history":
                  return { messages: structuredClone(messages), pending: null };
                case "session_images":
                  return messages.length > 2 && messages[2]?.[2] === 20
                    ? [
                        {
                          message: 20,
                          images: [{ id: "pic", mime: "image/png" }],
                        },
                      ]
                    : [];
                case "session_files":
                  return messages.length > 2 && messages[2]?.[2] === 20
                    ? [
                        {
                          message: 20,
                          files: [
                            {
                              id: "doc",
                              mime: "application/pdf",
                              name: "plan.pdf",
                            },
                          ],
                        },
                      ]
                    : [];
                case "file_data":
                  calls.push("read " + args.id);
                  return args.id === "pic" ? "cGlj" : "ZG9j";
                case "delete_turns_from":
                  if (refuse) {
                    refuse = false;
                    throw Error("Server busy");
                  }
                  calls.push("delete " + args.request.timestamp);
                  messages = messages.slice(0, 2);
                  return null;
                case "send":
                  calls.push(
                    "send " +
                      args.message +
                      " " +
                      JSON.stringify(args.options.images) +
                      JSON.stringify(args.options.files),
                  );
                  args.delta.onmessage({ kind: "text", text: "Here is Porto" });
                  messages.push(
                    [true, args.message, 50, []],
                    [false, "Here is Porto", 51, []],
                  );
                  return "completed";
                default:
                  return [];
              }
            },
          },
        });
      });
      await page.goto("https://mobile.test");
      await page.getByRole("button", { name: "Chats", exact: true }).tap();
      await page.getByText("Trip", { exact: true }).first().tap();
      await page.getByText("Eat fish", { exact: true }).waitFor();

      const edit = page.getByRole("button", { name: "Edit message" });
      assert.equal(await edit.count(), 3);
      await edit.nth(1).tap();
      const editor = page.getByRole("group", { name: "Edit message" });
      const field = editor.getByRole("textbox");
      assert.equal(await field.inputValue(), "Plan Lisbon");
      await editor.getByText(/every later message.*not undone/).waitFor();
      await editor.getByRole("button", { name: "Cancel" }).tap();
      await page.getByText("Plan Lisbon", { exact: true }).waitFor();

      await edit.nth(1).tap();
      await field.fill("Plan Porto");
      if (process.env.SHOTS)
        await page.screenshot({
          path: process.env.SHOTS + "/mobile-edit-" + browser.name() + ".png",
        });

      // Another device wrote meanwhile: nothing goes until the user sees it.
      await page.evaluate(() =>
        window.dispatchEvent(new Event("other-device")),
      );
      const send = editor.getByRole("button", { name: "Send" });
      await send.tap();
      await editor.getByText(/Chat changed/).waitFor();
      await page.getByText("Later message", { exact: true }).waitFor();

      // A refused delete keeps the chat and the text.
      await send.tap();
      await editor.getByText(/Server busy/).waitFor();
      assert.equal(await field.inputValue(), "Plan Porto");
      await page.getByText("Eat fish", { exact: true }).waitFor();

      await send.tap();
      await page.getByText("Here is Porto", { exact: true }).waitFor();
      await editor.waitFor({ state: "detached" });
      const calls: unknown = await page.evaluate(() =>
        Reflect.get(window, "calls"),
      );
      assert.ok(Array.isArray(calls));
      assert.deepEqual(calls.slice(-4).sort(), [
        "delete 20",
        "read doc",
        "read pic",
        'send Plan Porto ["data:image/png;base64,cGlj"][{"name":"plan.pdf","mime":"application/pdf","data":"ZG9j"}]',
      ]);
      assert.equal(calls.at(-2), "delete 20");
      assert.equal(await page.getByText("Lisbon").count(), 0);
      assert.equal(await page.getByText("Eat fish").count(), 0);
      await page.getByText("First answer", { exact: true }).waitFor();
    },
  );

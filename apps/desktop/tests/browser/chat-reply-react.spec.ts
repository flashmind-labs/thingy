import { expect, test } from "@playwright/test";
import { openDesktop, startReply } from "./harness.ts";

test("streamed replies retain selection and host identity until selection clears", async ({ page }) => {
  await openDesktop(page, { open_session: [], session_agents: [], session_files: [], session_sources: [] });
  const send = await startReply(page, 'Explain');
  await send({ kind: 'text', segment: 0, html: '<p>First reply</p>' });
  const reply = page.locator('.dcoderen.agent');
  await expect(reply).toContainText('First reply');
  await reply.evaluate(el => {
    el.setAttribute('data-identity', 'kept');
    const range = document.createRange();
    range.selectNodeContents(el.querySelector('p')!);
    const selection = window.getSelection();
    selection?.removeAllRanges();
    selection?.addRange(range);
  });
  await send({ kind: 'text', segment: 0, html: '<p>Updated reply</p>' });
  await page.evaluate(() => new Promise<void>(resolve => requestAnimationFrame(() => requestAnimationFrame(() => resolve()))));
  await expect(reply).toContainText('First reply');
  expect(await page.evaluate(() => window.getSelection()?.toString())).toBe('First reply');
  await page.evaluate(() => window.getSelection()?.removeAllRanges());
  await expect(reply).toContainText('Updated reply');
  await expect(reply).toHaveAttribute('data-identity', 'kept');
});

test("approval cards remain stable during refresh and clean up on answer", async ({ page }) => {
  const user = { role: "user", text: "Please proceed", at: 1, images: [], model: "", thinking: "" };
  const approval = { role: "approval", query_id: "query-1", app: "Example app", action: "Update item", fields: [{ label: "Item", value: "Example" }] };
  await openDesktop(page, { open_session: [user, approval], session_agents: [], session_files: [], session_sources: [] });
  await page.evaluate(() => window.__navigation.open({ chat: { session: "chat-example" } }));
  const card = page.locator(".dcard");
  await expect(card).toContainText("Update item?");
  await expect(card).toContainText("Example");
  await card.evaluate(el => Reflect.set(window, "oldApproval", el));
  const reads = await page.evaluate(() => window.__navigation.calls().filter(call => call.command === "open_session").length);
  await page.evaluate(() => window.__navigation.emit("sessions-changed", "chat-example"));
  await expect.poll(() => page.evaluate(() => window.__navigation.calls().filter(call => call.command === "open_session").length)).toBeGreaterThan(reads);
  expect(await card.evaluate(el => el === Reflect.get(window, "oldApproval"))).toBe(true);
  const current = page.locator(".dcard");
  await current.evaluate(el => Reflect.set(window, "answeredApproval", el));
  await current.getByRole("button", { name: /^Allow in this chat/ }).click();
  await expect.poll(() => page.evaluate(() => window.__navigation.calls().filter(call => call.command === "answer_approval").map(call => [call.args.queryId, call.args.decision]))).toEqual([["query-1", "session"]]);
  await expect.poll(() => page.evaluate(() => { const old = Reflect.get(window, "answeredApproval"); return old instanceof HTMLElement && !old.isConnected; })).toBe(true);
});

test("a table in a reply copies as a Markdown table, whole or in part", async ({ page }) => {
  const html = `<p>Two <strong>companies</strong>:</p><table><thead><tr><th>Ticker</th><th align="right">Models</th></tr></thead><tbody>
<tr><td><strong>AAA</strong></td><td align="right">One | Two</td></tr>
<tr><td><strong>BBB</strong></td><td align="right">Three</td></tr></tbody></table><p>Both are examples.</p>`;
  const history = [{ role: "user", text: "Explain", at: 1, images: [], model: "", thinking: "" }, { role: "assistant", steps: [{ kind: "text", html }], replies: [], model: "" }];
  await openDesktop(page, { open_session: history, session_agents: [], session_files: [], session_sources: [] });
  await page.evaluate(() => window.__navigation.open({ chat: { session: "chat-example" } }));
  await page.evaluate(() => Object.defineProperty(navigator, "clipboard", { configurable: true, value: { writeText: async (value: string) => { Reflect.set(window, "copiedText", value); } } }));

  const head = "| Ticker | Models |\n| --- | --: |", first = "| **AAA** | One \\| Two |", second = "| **BBB** | Three |";
  const button = page.locator('.dreplyacts [data-act="copyReply"]');
  await button.click();
  await expect(button).toContainText("Copied");
  expect.soft(await page.evaluate(() => Reflect.get(window, "copiedText"))).toBe(`Two **companies**:\n\n${head}\n${first}\n${second}\n\nBoth are examples.`);

  const save = page.locator('.dreplyacts [data-act="saveReply"]');
  await save.click();
  await page.getByText("Markdown", { exact: true }).click();
  await expect.poll(() => page.evaluate(() => window.__navigation.calls().find(call => call.command === "save_text")?.args)).toEqual({ name: "Thingy reply.md", text: await page.evaluate(() => Reflect.get(window, "copiedText")) });

  await page.evaluate(() => { window.print = () => Reflect.set(window, "printed", true); });
  await save.click();
  await page.getByText("PDF", { exact: true }).click();
  expect(await page.evaluate(() => Reflect.get(window, "printed"))).toBe(true);
  await page.emulateMedia({ media: "print" });
  await expect(page.locator(".dreplytext table")).toBeVisible();
  await expect(save).toBeHidden();
  await expect(page.locator("#ask")).toBeHidden();
  await page.emulateMedia({ media: "screen" });

  /// What a copy gives with the text selected from the start of `from` to the end of `to`.
  const copied = (from: string, to: string) => page.locator(".dreplytext").evaluate((reply, [from, to]) => {
    const texts: Text[] = [], walker = document.createTreeWalker(reply, NodeFilter.SHOW_TEXT);
    while (walker.nextNode()) texts.push(walker.currentNode as Text);
    const start = texts.find(text => text.data === from)!, end = texts.find(text => text.data === to)!;
    window.getSelection()!.setBaseAndExtent(start, 0, end, end.length);
    const event = new ClipboardEvent("copy", { bubbles: true, cancelable: true, clipboardData: new DataTransfer() });
    reply.dispatchEvent(event);
    return event.clipboardData!.getData("text/plain");
  }, [from, to] as const);

  expect.soft(await copied("Ticker", "Three")).toBe(`${head}\n${first}\n${second}`);
  expect.soft(await copied("BBB", "Three")).toBe(`${head}\n${second}`);
  expect.soft(await copied("One | Two", "Three")).toBe(`${head}\n|  | One \\| Two |\n${second}`);
  expect.soft(await copied("BBB", "Both are examples.")).toBe(`${head}\n${second}\n\nBoth are examples.`);
  expect.soft(await copied("Three", "Three")).toBe("Three");
});

test("Read mode shows a long reply on its own, and scrolling past it goes to the next prompt @webkit", async ({ page }) => {
  const drawing = `<pre><code class="language-svg">&lt;svg viewBox="0 0 240 220"&gt;&lt;title&gt;Flow&lt;/title&gt;&lt;rect width="240" height="220" fill="#5e6ad2"/&gt;&lt;/svg&gt;</code></pre>`;
  const long = (name: string, withDrawing = false) => [1, 40, 1, 40].map((paragraphs, index) => `<h2>${name} ${index + 1}</h2>${withDrawing && index === 1 ? drawing : ""}${`<p>${"Text. ".repeat(20)}</p>`.repeat(paragraphs)}`).join("");
  const asked = (text: string, at: number) => ({ role: "user", text, at, images: [], model: "", thinking: "" });
  const said = (html: string) => ({ role: "assistant", steps: [{ kind: "text", html }], replies: [], model: "" });
  const turns = [asked("Hello", 1), said("<p>Hi</p>"), asked("About rivers", 2), said(long("River", true)), asked("About lakes", 3), said(long("Lake")), asked("Thanks", 4), said("<p>Welcome</p>")];
  await openDesktop(page, { open_session: turns, session_agents: [], session_files: [], session_sources: [] }, "simple");
  await page.evaluate(() => window.__navigation.open({ chat: { session: "chat-example" } }));

  const body = page.locator("#body"), headings = page.locator("#body h2:visible"), prompts = page.locator("#body .dcoderen.user:visible");
  const diagrams = page.locator('#body iframe[title="SVG drawing"]:visible');
  await expect(page.frameLocator('#body iframe[title="SVG drawing"]').first().locator("#export:not(:disabled)")).toBeVisible();
  const diagramHeight = (await diagrams.boundingBox())!.height;
  expect(diagramHeight).toBeGreaterThan(200);
  const leave = page.getByRole("button", { name: "Leave Read mode" }), pull = page.locator(".dpull");
  const scroll = () => body.evaluate(el => ({ top: el.scrollTop, end: el.scrollHeight - el.clientHeight }));
  // One gesture: its events come within a moment of each other, and a pause ends it.
  const wheel = async (screens: number) => {
    await body.evaluate((el, screens) => {
      for (let step = 0; step < 10; step++) el.dispatchEvent(new WheelEvent("wheel", { deltaY: el.clientHeight * screens / 10, bubbles: true, cancelable: true }));
    }, screens);
  };
  const pause = async () => { const since = await page.evaluate(() => performance.now()); await page.waitForFunction(since => performance.now() - since > 200, since); };

  await page.getByRole("button", { name: "Read mode" }).first().click();
  await expect(headings).toHaveCount(1);
  await expect(prompts).toHaveCount(0);
  await expect(leave.locator("..")).toContainText("About rivers");
  while (await page.getByRole("button", { name: /^Previous: / }).count()) await page.getByRole("button", { name: /^Previous: / }).click();
  await expect(headings).toHaveText(["River 1"]);
  await expect(diagrams).toHaveCount(0);

  // Pages turn left to right, and each starts at its top.
  await page.keyboard.press("ArrowRight");
  await expect(headings).toHaveText(["River 2"]);
  await expect(diagrams).toHaveCount(1);
  expect((await diagrams.boundingBox())!.height).toBe(diagramHeight);
  await body.evaluate(el => { el.scrollTop = 500; });
  await page.keyboard.press("ArrowRight");
  await expect(diagrams).toHaveCount(0);
  await page.keyboard.press("ArrowLeft");
  await expect(headings).toHaveText(["River 2"]);
  await expect(diagrams).toHaveCount(1);
  expect((await scroll()).top).toBe(0);
  expect((await scroll()).end).toBeGreaterThan(500);

  // A gesture that began inside the page stays on it, and so does a short one past its end.
  await wheel(1);
  await body.evaluate(el => { el.scrollTop = el.scrollHeight; });
  await wheel(1);
  await expect(headings).toHaveText(["River 2"]);
  await expect(pull).toHaveCount(0);
  await pause();
  await wheel(.3);
  await expect(pull).toContainText("About lakes");
  await expect(pull).toHaveCount(0);
  await expect(headings).toHaveText(["River 2"]);

  // Far enough goes to the next long reply, and back to the page left, at its end.
  await wheel(.6);
  await expect(headings).toHaveText(["Lake 1"]);
  await pause();
  await wheel(-.3);
  await expect(pull).toContainText("About rivers");
  await wheel(-.3);
  await expect(headings).toHaveText(["River 2"]);
  const { top, end } = await scroll();
  expect(end - top).toBeLessThan(2);

  // Past a page's end to a short reply shows it in the chat.
  await pause();
  await wheel(.6);
  await expect(headings).toHaveText(["Lake 1"]);
  await pause();
  await wheel(.6);
  await expect(leave).toHaveCount(0);
  await expect(page.locator("#body p", { hasText: "Welcome" })).toBeInViewport();
  await expect(prompts).toHaveCount(4);

  // Escape goes back to the section that was read.
  await page.getByRole("button", { name: "Read mode" }).last().click();
  await expect(leave).toBeVisible();
  await page.getByRole("navigation", { name: "Sections of this reply" }).getByRole("button", { name: "Lake 3" }).click();
  await expect(headings).toHaveText(["Lake 3"]);
  await page.keyboard.press("Escape");
  await expect(leave).toHaveCount(0);
  await expect(headings).toHaveCount(8);
  await expect(page.getByRole("heading", { name: "Lake 3" })).toBeInViewport();

  // Find reaches what Read mode hides.
  await page.getByRole("button", { name: "Read mode" }).last().click();
  await page.keyboard.press("Meta+f");
  await page.getByRole("search", { name: "Search conversation" }).getByRole("textbox").fill("River 4");
  await expect(leave).toHaveCount(0);
  await expect(page.getByRole("heading", { name: "River 4" })).toBeInViewport();
  await page.keyboard.press("Escape");

  // A message sent from Read mode shows in the chat.
  await page.getByRole("button", { name: "Read mode" }).last().click();
  await page.locator("#ask").fill("One more");
  await page.locator("#ask").press("Enter");
  await expect(leave).toHaveCount(0);
  await expect(prompts.last()).toBeInViewport();
  await expect(prompts.last()).toContainText("One more");
});

test("Markdown h3 item sections render as an inline dropdown switcher with Find and Copy @webkit", async ({ page }) => {
  const table = (cpu: string, gpu: string) =>
    `<table><thead><tr><th>Hardware</th><th>Spec</th></tr></thead><tbody><tr><td>CPU</td><td>${cpu}</td></tr><tr><td>GPU</td><td>${gpu}</td></tr></tbody></table>`;
  const html = [
    "<p>Three hosts accepted SSH.</p>",
    "<h3>compute-01 · No GPU</h3>",
    table("Xeon 8462Y+", "None"),
    "<h3>compute-02 · 8x H100</h3>",
    table("EPYC 9654", "8x H100 80 GB"),
    "<h3>compute-03 · 4x L40S</h3>",
    table("Xeon 6542Y", "4x L40S 48 GB"),
    "<hr>",
    "<p>The fourth host rejected the login. Which username does it use?</p>",
  ].join("");
  const turns = [
    { role: "user", text: "Check all hosts", at: 1, images: [], model: "", thinking: "" },
    { role: "assistant", steps: [{ kind: "text", html }], replies: [], model: "" },
  ];
  await openDesktop(page, { open_session: turns, session_agents: [], session_files: [], session_sources: [] }, "simple");
  await page.evaluate(() => window.__navigation.open({ chat: { session: "chat-example" } }));
  await page.evaluate(() => Object.defineProperty(navigator, "clipboard", {
    configurable: true,
    value: { writeText: async (value: string) => { Reflect.set(window, "copiedItems", value); } },
  }));

  const nav = page.getByRole("navigation", { name: "Items in this reply" });
  const visibleTables = page.locator("#body .dreplytext table:visible");
  const trigger = nav.locator(".ditems-now");

  await expect(nav).toContainText("1 of 3");
  await expect(trigger).toContainText("compute-01");
  await expect(visibleTables).toHaveCount(1);
  await expect(visibleTables.first()).toContainText("Xeon 8462Y+");
  await expect(page.locator("#body p", { hasText: "Three hosts accepted SSH." })).toBeVisible();
  await expect(page.locator("#body p", { hasText: "Which username does it use?" })).toBeVisible();

  // Stepping and picking from the dropdown switch the shown item while keeping intro and outro visible.
  await nav.getByRole("button", { name: "Next item" }).click();
  await expect(nav).toContainText("2 of 3");
  await expect(trigger).toContainText("compute-02");
  await expect(visibleTables).toHaveCount(1);
  await expect(visibleTables.first()).toContainText("8x H100 80 GB");

  await trigger.click();
  await nav.locator(".ditems-list").getByRole("button", { name: /Show all/ }).click();
  await expect(visibleTables).toHaveCount(3);
  await expect(page.locator("#body .dreplytext h3:visible")).toHaveCount(3);

  await trigger.click();
  await nav.locator(".ditems-list").getByRole("button", { name: /compute-01/ }).click();
  await expect(visibleTables).toHaveCount(1);
  await expect(visibleTables.first()).toContainText("Xeon 8462Y+");

  // Find reaches hidden items (both table cells and heading names) and switches the dropdown.
  await page.keyboard.press("Meta+f");
  const searchBox = page.getByRole("search", { name: "Search conversation" }).getByRole("textbox");
  await searchBox.fill("4x L40S 48 GB");
  await expect(trigger).toContainText("compute-03");
  await expect(visibleTables).toHaveCount(1);
  await expect(visibleTables.first()).toContainText("4x L40S 48 GB");
  await searchBox.fill("compute-02");
  await expect(trigger).toContainText("compute-02");
  await expect(visibleTables.first()).toContainText("8x H100 80 GB");
  await page.keyboard.press("Escape");

  // Copy exports pure Markdown for all items without dropdown UI controls.
  await page.locator('.dreplyacts [data-act="copyReply"]').click();
  const copied = String(await page.evaluate(() => Reflect.get(window, "copiedItems")));
  expect(copied).toContain("### compute-01 · No GPU");
  expect(copied).toContain("### compute-02 · 8x H100");
  expect(copied).toContain("### compute-03 · 4x L40S");
  expect(copied).toContain("Which username does it use?");
  expect(copied).not.toContain("Show all");
  expect(copied).not.toContain("3 of 3");

  // A PDF holds every item too, and no switcher.
  await nav.getByRole("button", { name: "Next item" }).click();
  await page.evaluate(() => { window.print = () => {}; });
  await page.locator('.dreplyacts [data-act="saveReply"]').click();
  await page.getByText("PDF", { exact: true }).click();
  await page.emulateMedia({ media: "print" });
  await expect(visibleTables).toHaveCount(3);
  await expect(nav).toBeHidden();
});

test("completed replies show their own memory chips and open the selected memory", async ({ page }) => {
  const prior = { at: 1, text: "Where should I go?" }, current = { at: 3, text: "Where should I go?" };
  const memories = [
    "I prefer a quiet cafe with a shaded garden and plenty of outdoor seating.",
    "I like tea.", "I travel by train.", "I prefer window seats.",
  ].map((content, index) => ({ id: `memory-${index}`, content }));
  const history = [
    { ...prior, role: "user", images: [], model: "", thinking: "" },
    { role: "assistant", at: 2, steps: [{ kind: "text", html: "<p>Try the park.</p>" }], replies: [], model: "" },
  ];
  await openDesktop(page, {
    open_session: history, session_agents: [], session_files: [], session_sources: [],
    saved_prompts: [prior, current], session_memories: [],
    list_memories: memories.map(memory => ({ ...memory, category: "General", source: "user", updated: "2026-01-01" })),
    list_memory_reads: [], list_memory_scopes: [], list_memory_history: [],
  }, "simple");
  const send = await startReply(page, current.text);
  await send({ kind: "text", segment: 0, html: "<p>Try the cafe.</p>" });
  const rows = page.getByRole("group", { name: "Memories in context" });
  await expect(page.getByText("Try the cafe.")).toBeVisible();
  await expect(rows).toHaveCount(0);

  await page.evaluate(memories => window.__navigation.respond("session_memories", [{ message: 3, memories }]), memories);
  await send({ kind: "finished", status: "completed" });
  await expect(rows).toHaveCount(1);
  const row = page.locator("#body .turn").last().getByRole("group", { name: "Memories in context" });
  await expect(row.getByText("Memories in context", { exact: true })).toHaveCount(0);
  const long = row.getByRole("button", { name: memories[0].content });
  await expect(long).toBeVisible();
  expect(await long.locator("span").evaluate(el => el.scrollWidth > el.clientWidth && getComputedStyle(el).textOverflow === "ellipsis")).toBe(true);
  const last = row.getByRole("button", { name: memories[3].content });
  await expect(last).toHaveCount(0);
  await row.getByRole("button", { name: "Show 1 more memory" }).click();
  await last.click();
  await expect(page.getByRole("option", { selected: true })).toContainText(memories[3].content);
});

test("a reply without memories does not inherit chips from history", async ({ page }) => {
  const ask = (at: number) => ({ role: "user", text: "Plan a trip", at, images: [], model: "", thinking: "" });
  const reply = { role: "assistant", steps: [{ kind: "text", html: "<p>Take the train.</p>" }], replies: [], model: "" };
  const memories = [{ id: "travel", content: "I travel by train." }];
  await openDesktop(page, {
    open_session: [ask(1), reply, ask(3), reply, ask(5)], session_agents: [], session_files: [], session_sources: [],
    saved_prompts: [ask(1), ask(3), ask(5), ask(7)],
    session_memories: [{ message: 1, memories }, { message: 5, memories }],
  });
  const send = await startReply(page, ask(7).text);
  const rows = page.getByRole("group", { name: "Memories in context" });
  await expect(page.locator('.turn[data-at="1"]').getByRole("button", { name: memories[0].content })).toBeVisible();
  await expect(rows).toHaveCount(1);

  await page.evaluate(memories => window.__navigation.respond("session_memories", [{ message: 3, memories }]), memories);
  await send({ kind: "text", segment: 0, html: "<p>Try the bus.</p>" });
  await send({ kind: "finished", status: "completed" });
  await expect(page.locator('.turn[data-at="3"]').getByRole("button", { name: memories[0].content })).toBeVisible();
  await expect(rows).toHaveCount(1);
});

test("an opened chat holds its prompt and its end while it loads @webkit", async ({ page }) => {
  const diagram = (from: string) => `<pre><code class="language-mermaid">flowchart TD\n ${from}-->B\n B-->C\n C-->D\n D-->E</code></pre>`;
  const text = "<p>Some text in the reply.</p>".repeat(8);
  const asked = (at: number) => ({ role: "user", text: "Question", at, images: [], model: "", thinking: "" });
  const answered = (from: string) => ({ role: "assistant", steps: [{ kind: "text", html: text + diagram(from) + text }], replies: [], model: "" });
  await openDesktop(page, {
    status: { link: "linked", signed_out: false, server: true, live: false, session: null },
    open_session: [asked(1), answered("A"), asked(2), answered("X")],
    session_agents: [], session_files: [],
    session_sources: [{ message: 2, sources: [{ url: "https://example.com/page", title: "Page" }] }],
    session_memories: [{ message: 2, memories: [{ id: "m", content: "Likes tea" }] }],
  });

  // What each frame painted, from the click that opens the chat. A resize observer is told
  // after layout and before the paint, after the ones made before it, the log's own among them.
  await page.evaluate(() => new Promise<void>(opened => {
    const frames: { prompt: number; drawn: boolean; fromEnd: number }[] = [];
    Reflect.set(window, "frames", frames);
    const errors: string[] = [];
    Reflect.set(window, "errors", errors);
    window.addEventListener("error", event => errors.push(event.message));
    const sample = () => {
      const log = document.querySelector("#body")!;
      frames.push({ prompt: document.querySelector(".dinput")!.getBoundingClientRect().top, drawn: log.childElementCount > 0, fromEnd: log.scrollHeight - log.clientHeight - log.scrollTop });
    };
    const resized = document.body.appendChild(document.createElement("div"));
    resized.style.cssText = "position:fixed;top:0;left:0;height:0;visibility:hidden";
    window.__navigation.hold("open_session");
    window.__navigation.open({ chat: { session: "chat-example" } });
    requestAnimationFrame(() => {
      new ResizeObserver(sample).observe(resized);
      const each = () => { resized.style.width = resized.style.width === "1px" ? "2px" : "1px"; requestAnimationFrame(each); };
      each();
      // The history arrives after a frame without it was painted.
      requestAnimationFrame(() => setTimeout(() => { window.__navigation.release("open_session"); opened(); }));
    });
  }));

  await expect(page.locator("#body pre[data-diagram]").filter({ visible: false })).toHaveCount(2);
  await expect(page.locator("#body")).toContainText("Likes tea");
  await expect(page.locator("#body")).toContainText("example.com");
  // The frames after the last diagram took its height.
  await page.evaluate(() => new Promise<void>(done => {
    let height = 0, still = 0;
    const wait = () => {
      const next = document.querySelector("#body")!.scrollHeight;
      still = next === height ? still + 1 : 0;
      height = next;
      if (still === 10) done(); else requestAnimationFrame(wait);
    };
    wait();
  }));

  const frames: { prompt: number; drawn: boolean; fromEnd: number }[] = await page.evaluate(() => JSON.parse(JSON.stringify(Reflect.get(window, "frames"))));
  expect(new Set(frames.map(frame => frame.prompt)).size).toBe(1);
  expect(Math.max(...frames.filter(frame => frame.drawn).map(frame => frame.fromEnd))).toBeLessThanOrEqual(2);
  // A resize observer that changes what it watches reports a loop here.
  expect(await page.evaluate(() => Reflect.get(window, "errors") as unknown)).toEqual([]);
});

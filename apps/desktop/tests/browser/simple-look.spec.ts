import { expect, test } from "@playwright/test";
import { openDesktop } from "./harness.ts";

const linked = { link: "linked", signed_out: false, server: true, live: false, session: null };

test("a new chat greets with starters, and a starter or the send button sends a prompt", async ({ page }) => {
  await openDesktop(page, { status: linked }, "simple");
  const welcome = page.locator("#welcome");
  await expect(welcome).toContainText("Hi, I am Thingy");
  await expect(page.locator(".dhints")).toBeHidden();

  await page.locator("#ask").fill("hello there");
  await page.getByRole("button", { name: "Send", exact: true }).click();
  await expect.poll(() => page.evaluate(() => window.__navigation.calls().filter(call => call.command === "send_prompt").map(call => call.args.message))).toContain("hello there");
});

test("the simple look hides shortcuts and run details until Settings shows everything", async ({ page }) => {
  const history = [
    { role: "user", text: "Plan my trip", at: 1, images: [], model: "example-model", thinking: "low" },
    { role: "assistant", steps: [{ kind: "text", html: "<p>Here is the plan.</p>" }], replies: [], model: "" },
  ];
  await openDesktop(page, { status: linked, open_session: history, session_agents: [], session_files: [], session_sources: [] }, "simple");
  await page.evaluate(() => window.__navigation.open({ chat: { session: "chat-example" } }));
  await expect(page.locator("#body .dcoderen.agent")).toContainText("Here is the plan.");
  await expect(page.locator("#body .dcoderturn")).toBeHidden();
  await expect(page.locator(".dhints")).toBeHidden();

  // The prompt sits under the transcript.
  const body = await page.locator("#body").boundingBox(), ask = await page.locator("#ask").boundingBox();
  expect(body && ask && ask.y > body.y + body.height - 1).toBe(true);

  await page.evaluate(() => { localStorage.setItem("thingy.detail", "full"); window.dispatchEvent(new StorageEvent("storage", { key: "thingy.detail", newValue: "full" })); });
  await expect(page.locator("#body .dcoderturn")).toBeVisible();
});

test("the simple look shows the collapsible steps toggle so commands and their output can be inspected", async ({ page }) => {
  const commandStep = (label: string | null, command: string, output: string) => ({
    kind: "tool", name: "run_command", label, success: true, route: null, shown: null, file: null, images: [], products: null, cards: null, chart: null, choice: null, agent: null,
    output, arguments: JSON.stringify({ command, cwd: "/srv/project" }),
  });
  const webStep = {
    kind: "tool", name: "web_scrape", label: null, success: true, route: null, shown: null, file: null, images: [], products: null, cards: null, chart: null, choice: null, agent: null,
    output: "Docs content", arguments: JSON.stringify({ url: "https://docs.example.test/api" }),
  };
  const history = [
    { role: "user", text: "Check the API status", html: "<p>Check the API status</p>", at: 1, images: [], model: "", thinking: "" },
    {
      role: "assistant",
      steps: [
        webStep,
        commandStep("Running curl -s https://api.example.test/info on the server", "curl -s https://api.example.test/info", "Exit code 0.\nstdout:\n{\"ok\":true}\nstderr: (nothing)"),
        commandStep(null, "jq .ok status.json", "Exit code 0.\nstdout:\ntrue\nstderr: (nothing)"),
        { kind: "text", html: "<p>Checked the API: status is <code>ok</code>.</p>" },
      ],
      replies: [],
      model: "",
      cut_short: false,
      stopped: null,
    },
  ];
  const sources = [{ url: "https://docs.example.test/api", title: "API Docs" }];
  await openDesktop(page, { status: linked, open_session: history, session_agents: [], session_files: [], session_sources: [{ message: 1, sources }] }, "simple");
  await page.evaluate(() => window.__navigation.open({ chat: { session: "chat-example" } }));

  const turn = page.locator("#body .turn").last();
  await expect(turn.locator(".dcoderturn.dheading")).toBeHidden();
  const fold = turn.locator(".dcoderturn.dfold button.hd");
  await expect(fold).toBeVisible();
  await expect(fold).toContainText("Ran 2 commands, made 1 web request");

  await fold.click();
  const rows = turn.locator(".dcoderen.tool.row.step");
  await expect(rows).toHaveCount(3);
  await expect(rows.nth(0)).toContainText("docs.example.test/api");
  await expect(rows.nth(1)).toContainText("curl -s https://api.example.test/info on the server");
  await expect(rows.nth(2)).toContainText("jq .ok status.json");

  await rows.nth(1).click();
  const details = turn.locator(".dstepd");
  await expect(details).toBeVisible();
  await expect(details.locator("dl")).toContainText("command");
  await expect(details.locator("dl")).toContainText("curl -s https://api.example.test/info");
  await expect(details.locator("pre")).toContainText('{"ok":true}');
});

for (const below of ["suggestions", "sources", "text"] as const) test(`a reply's Copy shows on hover with room below its ${below}, and there is no Rerun`, async ({ page }) => {
  const replies = below === "suggestions";
  const history = [
    { role: "user", text: "Find flights to Lisbon", at: 1, images: [], model: "", thinking: "" },
    { role: "assistant", steps: [{ kind: "text", html: "<p>The search found nothing for those dates.</p>" }], replies: ["Retry the search with nearby dates", "Try another airport"], model: "" },
  ];
  const sources = Array.from({ length: 5 }, (_, i) => ({ url: `https://site${i}.example.test/article`, title: `Source ${i}` }));
  const shown = replies ? history : [history[0], { ...history[1], replies: [] }];
  const sessionSources = below === "text" ? [] : [{ message: 1, sources }];
  await openDesktop(page, { status: linked, open_session: shown, session_agents: [], session_files: [], session_sources: sessionSources }, "simple");
  await page.evaluate(() => window.__navigation.open({ chat: { session: "chat-example" } }));
  const turn = page.locator("#body .turn").last();
  const above = turn.locator(below === "suggestions" ? ".dreplies" : below === "sources" ? ".dsources" : ".dcoderen.agent p").last();
  if (below === "text") await expect(turn.locator(".dsources")).toHaveCount(0);
  else await expect(turn.locator(".dsources")).toBeVisible();
  if (replies) await expect(above).toContainText("Retry the search");
  await turn.hover();

  await expect(turn.locator('[data-act="rerun"]')).toHaveCount(0);
  await expect(turn.getByRole("button", { name: "Rerun" })).toHaveCount(0);
  const copy = turn.locator('.dreplyacts [data-act="copyReply"]');
  await expect(copy).toBeVisible();
  await expect.poll(() => copy.evaluate(el => { const row = el.closest(".dreplyacts"); return row ? getComputedStyle(row).opacity : ""; })).toBe("1");
  const aboveBox = await above.boundingBox(), box = await copy.boundingBox();
  const gap = box && aboveBox ? box.y - (aboveBox.y + aboveBox.height) : -1;
  expect(gap).toBeGreaterThanOrEqual(8);
  expect(gap).toBeLessThanOrEqual(12);
  const hit = await copy.evaluate(el => {
    const r = el.getBoundingClientRect(), top = document.elementFromPoint(r.x + r.width / 2, r.y + r.height / 2);
    return !!top && el.contains(top);
  });
  expect(hit).toBe(true);

  if (replies) await page.screenshot({ path: "../../.dev/screens/no-rerun.png" });
  if (below === "text") await page.screenshot({ path: "../../.dev/screens/copy-gap.png" });
  await page.evaluate(() => Object.defineProperty(navigator, "clipboard", { configurable: true, value: { writeText: async (value: string) => { Reflect.set(window, "copiedText", value); } } }));
  await copy.click();
  await expect(copy).toContainText("Copied");
  expect(await page.evaluate(() => Reflect.get(window, "copiedText"))).toBe("The search found nothing for those dates.");
});

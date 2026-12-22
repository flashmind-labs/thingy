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

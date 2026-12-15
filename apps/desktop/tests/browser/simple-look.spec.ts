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

test("a reply's Copy and Rerun show on hover below its follow-up suggestions, uncovered", async ({ page }) => {
  const history = [
    { role: "user", text: "Find flights to Lisbon", at: 1, images: [], model: "", thinking: "" },
    { role: "assistant", steps: [{ kind: "text", html: "<p>The search found nothing for those dates.</p>" }], replies: ["Retry the search with nearby dates", "Try another airport"], model: "" },
  ];
  await openDesktop(page, { status: linked, open_session: history, session_agents: [], session_files: [], session_sources: [] }, "simple");
  await page.evaluate(() => window.__navigation.open({ chat: { session: "chat-example" } }));
  const turn = page.locator("#body .turn").last();
  const chips = turn.locator(".dreplies");
  await expect(chips).toContainText("Retry the search");
  await turn.hover();

  const chipsBox = await chips.boundingBox();
  for (const act of ["copyReply", "rerun"]) {
    const button = turn.locator(`.dreplyacts [data-act="${act}"]`);
    await expect(button).toBeVisible();
    await expect.poll(() => button.evaluate(el => { const row = el.closest(".dreplyacts"); return row ? getComputedStyle(row).opacity : ""; })).toBe("1");
    const box = await button.boundingBox();
    expect(box && chipsBox && box.y >= chipsBox.y + chipsBox.height).toBe(true);
    const hit = await button.evaluate(el => {
      const r = el.getBoundingClientRect(), top = document.elementFromPoint(r.x + r.width / 2, r.y + r.height / 2);
      return !!top && el.contains(top);
    });
    expect(hit).toBe(true);
  }

  await page.screenshot({ path: "../../.dev/screens/turn-actions.png" });
  await turn.locator('.dreplyacts [data-act="rerun"]').click();
  await expect.poll(() => page.evaluate(() => window.__navigation.calls().some(call => call.command === "rerun_prompt"))).toBe(true);
});

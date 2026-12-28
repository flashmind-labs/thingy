import { expect, test } from "@playwright/test";
import { openDesktop } from "./harness.ts";

test("a chat shows at once and takes tool labels that arrive later", async ({ page }) => {
  const user = { role: "user", text: "Find the answer", at: 1, images: [], model: "", thinking: "" };
  const tool = { kind: "tool", name: "memory", label: "Searching", success: true, route: null, shown: null, file: null, images: [], products: null, cards: null, chart: null, choice: null, agent: null, output: "", arguments: null };
  const answer = (label: string) => ({ role: "assistant", at: 2, steps: [{ ...tool, label }, { kind: "text", html: "<p>Found it.</p>" }], replies: [], model: "", cut_short: true, stopped: null });
  await openDesktop(page, { open_session: [user, answer("Searching")], session_agents: [], session_files: [], session_sources: [] });
  await page.evaluate(() => window.__navigation.open({ chat: { session: "chat-example" } }));
  await expect(page.locator("#body")).toContainText("Found it.");
  await page.locator("#body").getByText("Found it.").evaluate(el => Reflect.set(window, "reply", el));

  await page.evaluate(turns => {
    window.__navigation.respond("open_session", turns);
    window.__navigation.emit("chat-details", "chat-example");
  }, [user, answer("Searched mail for the answer")]);

  await expect(page.locator("#body")).toContainText("mail for the answer");
  expect(await page.locator("#body").getByText("Found it.").evaluate(el => el === Reflect.get(window, "reply"))).toBe(true);
});

test("a step loads the output the server left out when it opens", async ({ page }) => {
  const user = { role: "user", text: "Find the answer", at: 1, images: [], model: "", thinking: "" };
  const tool = { kind: "tool", name: "search_mail", label: "Searching mail", success: true, route: null, shown: null, file: null, images: [], products: null, cards: null, chart: null, choice: null, agent: null, output: "", unloaded: 7, arguments: '{"query":"lunch"}' };
  const answer = { role: "assistant", at: 2, steps: [tool], replies: [], model: "", cut_short: true, stopped: null };
  await openDesktop(page, { open_session: [user, answer], session_agents: [], session_files: [], session_sources: [], tool_output: "Lunch is at noon" });
  await page.evaluate(() => window.__navigation.rejectOnce("tool_output"));
  await page.evaluate(() => window.__navigation.open({ chat: { session: "chat-example" } }));

  const row = page.locator("#body .row.step"), details = page.getByRole("region", { name: "Step details" });
  const loads = () => page.evaluate(() => window.__navigation.calls().filter(call => call.command === "tool_output").map(call => call.args));
  await expect(row).toContainText("lunch");
  expect(await loads()).toEqual([]);

  await row.click();
  await expect(details).toContainText("could not be loaded");
  await details.getByRole("button", { name: "Try again" }).click();
  await expect(details.locator("pre")).toHaveText("Lunch is at noon");

  // Once loaded it stays, so opening the step again asks for nothing.
  await row.click();
  await expect(details).toHaveCount(0);
  await row.click();
  await expect(details.locator("pre")).toHaveText("Lunch is at noon");
  expect(await loads()).toEqual([{ message: 7 }, { message: 7 }]);
});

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

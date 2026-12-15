import { expect, test } from "@playwright/test";
import { openDesktop } from "./harness.ts";

test("search keeps its field and draft while results and regex mode change", async ({ page }, info) => {
  const user = { role: "user", text: "Find the answer", at: 1, images: [], model: "", thinking: "" };
  const answer = { role: "assistant", steps: [{ kind: "text", html: "<p>First answer and second answer.</p>" }], replies: [], model: "" };
  await openDesktop(page, { status: { link: "linked", signed_out: false, server: true, live: false, session: null }, open_session: [user, answer], session_agents: [], session_files: [], session_sources: [] });
  await page.evaluate(() => window.__navigation.open({ chat: { session: "chat-example" } }));
  await expect(page.locator("#body")).toContainText("second answer");
  await page.keyboard.press(info.project.name === "Windows" ? "Control+f" : "Meta+f");
  const search = page.getByRole("search", { name: "Search conversation" }), input = search.getByRole("textbox");
  await input.fill("answer");
  await expect(search.locator("output")).toContainText("of 3");
  await input.evaluate(el => Reflect.set(window, "findInput", el));
  await search.getByRole("button", { name: "Use regular expression" }).click();
  await expect(input).toBeFocused();
  expect(await input.evaluate(el => el === Reflect.get(window, "findInput"))).toBe(true);
  await input.fill("[");
  await expect(search.locator("output")).toHaveText("Invalid regex");
  await expect(input).toHaveAttribute("aria-invalid", "true");
  await search.getByRole("button", { name: "Close search (Esc)" }).click();
  await expect(search).toHaveCount(0);
});

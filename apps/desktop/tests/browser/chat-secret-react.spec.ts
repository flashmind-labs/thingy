import { expect, test, type Page } from "@playwright/test";
import { openDesktop, pageErrors, startReply } from "./harness.ts";

const SECRET = "s3cret-Code-829104";
const ASK = { kind: "secret", run_id: "run-1", query_id: "secret-1", prompt: "Enter the login code Telegram sent you", session: "mac-3", host: "mac", command: "tgcli login", cwd: "" };

/// Opens a chat, sends a prompt and delivers a secret card into its run.
async function askForSecret(page: Page) {
  await openDesktop(page, { open_session: [], session_agents: [], session_files: [], session_sources: [], answer_secret: true });
  const send = await startReply(page, "Log in to Telegram");
  await send(ASK);

  const card = page.locator(".dsecret");
  await expect(card).toContainText(ASK.prompt);
  await expect(card).toContainText("Goes to: tgcli login, on your Mac");
  return card;
}

const secretCalls = (page: Page) => page.evaluate(() => window.__navigation.calls().filter(call => call.command === "answer_secret").map(call => call.args));

test("a secret typed into the card goes to the command and is gone from the page", async ({ page }) => {
  const errors = pageErrors(page);
  const card = await askForSecret(page);
  const field = card.locator("input");
  await expect(field).toHaveAttribute("type", "password");
  await expect(field).toHaveAttribute("autocomplete", "off");
  await expect(field).toBeFocused();

  await field.fill(SECRET);
  await field.press("Enter");

  await expect.poll(() => secretCalls(page)).toEqual([{ runId: "run-1", queryId: "secret-1", session: "mac-3", secret: SECRET }]);
  await expect(page.locator(".dsecret-done")).toHaveText("Sent");
  await expect(card).toHaveCount(0);
  expect(await page.content()).not.toContain(SECRET);
  expect(await page.evaluate(secret => [...document.querySelectorAll("input")].some(input => input.value.includes(secret)), SECRET)).toBe(false);
  expect(errors).toEqual([]);
});

test("cancelling a secret card answers with no secret", async ({ page }) => {
  const errors = pageErrors(page);
  const card = await askForSecret(page);
  await card.locator("input").fill(SECRET);
  await card.getByRole("button", { name: "Cancel" }).click();

  await expect.poll(() => secretCalls(page)).toEqual([{ runId: "run-1", queryId: "secret-1", session: "mac-3", secret: null }]);
  await expect(page.locator(".dsecret-done")).toHaveText("Cancelled");
  expect(await page.content()).not.toContain(SECRET);
  expect(errors).toEqual([]);
});

test("a secret that did not go through leaves the card usable, with the error", async ({ page }) => {
  const card = await askForSecret(page);
  await page.evaluate(() => window.__navigation.rejectWith("answer_secret", "the Mac session ended"));
  await card.locator("input").fill(SECRET);
  await card.getByRole("button", { name: "Send" }).click();

  await expect(card.getByRole("alert")).toHaveText("It did not go through: the Mac session ended");
  await expect(card.locator("input")).toHaveValue("");
  await expect(card.locator("input")).toBeEnabled();
  await expect(card.getByRole("button", { name: "Send" })).toBeEnabled();
  expect(await page.content()).not.toContain(SECRET);
});

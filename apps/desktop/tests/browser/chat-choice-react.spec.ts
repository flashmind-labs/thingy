import { expect, test, type Page } from "@playwright/test";
import { openDesktop, pageErrors, runEvents, startReply } from "./harness.ts";

const ASK = {
  kind: "choice", run_id: "run-1", query_id: "choice-1", question: "Which account?", multi_select: false,
  options: [{ label: "Work", description: "you@work.example" }, { label: "Personal", description: "" }],
};
const ANSWERED = { question: ASK.question, options: ASK.options, multi_select: false, picked: ["Work"], typed: null };
const RESULT = { kind: "tool_result", call_id: "call-1", name: "ask_user", success: true, parent: null, agent: null, file: null, images: [], products: null, cards: null, chart: null, choice: ANSWERED, output: "" };

const started = (call_id: string, name: string, description: string) => ({ kind: "tool_started", call_id, name, description, parent: null });

/// Opens a chat, sends a prompt and delivers `ask` into its run.
async function askChoice(page: Page, ask: object = ASK) {
  await openDesktop(page, { open_session: [], session_agents: [], session_files: [], session_sources: [], answer_choice: true, steer_run: "taken" });
  const send = await startReply(page, "Check my mail");
  await send({ kind: "started", run_id: "run-1", session_id: "live-chat" });
  await send(started("call-1", "ask_user", "Asking you"));
  await send(ask);

  const card = page.locator(".dchoice[data-waiting]");
  await expect(card).toContainText("Which account?");
  await expect(card.getByRole("button", { name: /Work/ })).toContainText("you@work.example");
  return card;
}

const choiceCalls = (page: Page) => page.evaluate(() => window.__navigation.calls().filter(call => call.command === "answer_choice").map(call => call.args));

test("clicking an option answers the card, which then shows the answer, disabled", async ({ page }) => {
  const errors = pageErrors(page);
  const card = await askChoice(page);
  await card.getByRole("button", { name: /Personal/ }).click();

  await expect.poll(() => choiceCalls(page)).toEqual([{ runId: "run-1", queryId: "choice-1", picked: [1], typed: null }]);
  const answered = page.locator(".dchoice-answered");
  await expect(answered).toContainText("You picked: Personal");
  await answered.locator("summary").click();
  await expect(answered.getByRole("button", { name: /Personal/ })).toBeDisabled();
  await expect(answered.getByRole("button", { name: /Personal/ })).toHaveAttribute("aria-pressed", "true");
  await expect(page.locator(".dchoice[data-waiting]")).toHaveCount(0);

  // The call's result takes the card's place with the answer the server kept.
  const send = await runEvents(page);
  await send(RESULT);
  await expect(page.locator(".dchoice-answered")).toHaveCount(1);
  await expect(page.locator(".dchoice-answered")).toContainText("You picked: Work");
  expect(errors).toEqual([]);
});

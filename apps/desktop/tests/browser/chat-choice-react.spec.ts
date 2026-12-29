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
const steerCalls = (page: Page) => page.evaluate(() => window.__navigation.calls().filter(call => call.command === "steer_run"));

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

test("a message typed in the composer answers the card instead of going into the reply", async ({ page }) => {
  const errors = pageErrors(page);
  await askChoice(page);
  await page.locator("#ask").fill("the shared one");
  await page.locator("#ask").press("Enter");

  await expect.poll(() => choiceCalls(page)).toEqual([{ runId: "run-1", queryId: "choice-1", picked: null, typed: "the shared one" }]);
  expect(await steerCalls(page)).toEqual([]);
  await expect(page.locator(".dchoice-answered")).toContainText("You answered: the shared one");
  await expect(page.locator("#ask")).toHaveValue("");
  expect(errors).toEqual([]);
});

/// What the open turn shows, top to bottom: its fold lines, texts, answered questions and live line.
const shownOrder = (page: Page) => page.evaluate(() => [...document.querySelectorAll("#body .hd[data-turn], #body .dreplytext, #body .dchoice-answered, #body .dlive")]
  .map(el => el.matches(".hd") ? "steps" : el.matches(".dreplytext") ? "text" : el.matches(".dlive") ? "live" : "question"));

test("an answered question stays between the steps before and after it, live and read back", async ({ page }) => {
  const errors = pageErrors(page);
  await openDesktop(page, { open_session: [], session_agents: [], session_files: [], session_sources: [] });
  const send = await startReply(page, "Check my mail");
  const found = (call_id: string) => ({ ...RESULT, call_id, name: "web_search", choice: null });
  await send({ kind: "started", run_id: "run-1", session_id: "live-chat" });
  await send(started("before", "web_search", "Searching"));
  await send(found("before"));
  await send(started("call-1", "ask_user", "Asking you"));
  await send(ASK);
  await send(RESULT);
  await expect.poll(() => shownOrder(page)).toEqual(["steps", "question", "live"]);

  await send(started("after", "web_search", "Searching"));
  await send(found("after"));
  await send({ kind: "text", segment: 0, html: "<p>All read.</p>" });
  await send({ kind: "finished", status: "completed" });
  await expect.poll(() => shownOrder(page)).toEqual(["steps", "question", "steps", "text"]);

  const step = (call_id: string, name: string, choice: object | null) => ({ kind: "tool", call_id, name, label: null, success: true, route: null, shown: null, file: null, images: [], products: null, cards: null, chart: null, choice, agent: null, output: "", arguments: null });
  const saved = [
    { role: "user", text: "Read back", html: "", at: 1, images: [], model: "", thinking: "" },
    { role: "assistant", at: 2, steps: [step("before", "web_search", null), step("call-1", "ask_user", ANSWERED), step("after", "web_search", null), { kind: "text", html: "<p>All read.</p>" }], replies: [], model: "", cut_short: false, stopped: null },
  ];
  await page.evaluate(turns => { window.__navigation.respond("open_session", turns); window.__navigation.open({ chat: { session: "saved-chat" } }); }, saved);
  await expect(page.locator("#body")).toContainText("Read back");
  await expect.poll(() => shownOrder(page)).toEqual(["steps", "question", "steps", "text"]);
  await expect(page.locator(".dchoice-answered")).toContainText("You picked: Work");
  expect(errors).toEqual([]);
});

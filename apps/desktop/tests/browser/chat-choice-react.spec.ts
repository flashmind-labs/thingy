import { expect, test, type Page } from "@playwright/test";
import { openDesktop, pageErrors } from "./harness.ts";

const ASK = {
  kind: "choice", run_id: "run-1", query_id: "choice-1", question: "Which account?", multi_select: false,
  options: [{ label: "Work", description: "you@work.example" }, { label: "Personal", description: "" }],
};
const ANSWERED = { question: ASK.question, options: ASK.options, multi_select: false, picked: ["Work"], typed: null };
const RESULT = { kind: "tool_result", call_id: "call-1", name: "ask_user", success: true, parent: null, agent: null, file: null, images: [], products: null, cards: null, chart: null, choice: ANSWERED, output: "" };
const STATUS = { link: "linked", signed_out: false, server: true, live: false, session: null };

const runEvent = (page: Page, event: object) => page.evaluate(e => Reflect.get(window, "runEvent")(e), event);

/// Opens a chat, sends a prompt and delivers `ask` into its run.
async function askChoice(page: Page, ask: object = ASK) {
  await openDesktop(page, { status: STATUS, open_session: [], session_agents: [], session_files: [], session_sources: [], answer_choice: true, steer_run: "taken" });
  await page.evaluate(() => {
    const invoke = window.__TAURI__.core.invoke;
    window.__TAURI__.core.invoke = async <T>(command: string, args?: Record<string, unknown>) => {
      if (command === "send_prompt" && args?.onEvent && typeof args.onEvent === "object" && "onmessage" in args.onEvent) {
        const channel = args.onEvent;
        Reflect.set(window, "runEvent", (event: unknown) => { if (typeof channel.onmessage === "function") channel.onmessage(event); });
        return new Promise<T>(() => {});
      }
      return invoke<T>(command, args);
    };
  });
  await page.evaluate(() => window.__navigation.open({ chat: { session: "live-chat" } }));
  await page.locator("#ask").fill("Check my mail");
  await page.locator("#ask").press("Enter");
  await expect.poll(() => page.evaluate(() => typeof Reflect.get(window, "runEvent"))).toBe("function");
  await runEvent(page, { kind: "started", run_id: "run-1", session_id: "live-chat" });
  await page.evaluate(event => Reflect.get(window, "runEvent")(event), ask);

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
  await expect(answered.getByRole("button", { name: /Personal/ })).toBeDisabled();
  await expect(answered.getByRole("button", { name: /Personal/ })).toHaveAttribute("aria-pressed", "true");
  await expect(page.locator(".dchoice[data-waiting]")).toHaveCount(0);

  // The call's result takes the card's place with the answer the server kept.
  await runEvent(page, RESULT);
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

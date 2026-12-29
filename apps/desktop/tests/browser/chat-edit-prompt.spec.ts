import { expect, test, type Page } from "@playwright/test";
import { openDesktop, pageErrors } from "./harness.ts";

const SESSION = "chat-example";
const linked = { link: "linked", signed_out: false, server: true, live: false, session: null };
const user = (text: string, at: number, images: object[] = []) => ({ role: "user", text, html: `<p>${text}</p>`, at, images, model: "", thinking: "" });
const reply = (text: string, at: number, tools: object[] = []) => ({ role: "assistant", at, steps: [...tools, { kind: "text", html: `<p>${text}</p>` }], replies: [], model: "", cut_short: false, stopped: null });
const tool = { kind: "tool", name: "run_command", label: "Running date", success: true, route: null, shown: null, file: null, images: [], products: null, cards: null, chart: null, choice: null, agent: null, output: "", arguments: null };
const PIXEL = "data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNk+M9QDwADhgGAWjR9awAAAABJRU5ErkJggg==";
const file = { id: "file-1", name: "plan.pdf", mime: "application/pdf", size: 4 };

const history = [
  user("First question", 1), reply("First answer", 2),
  user("Plan a trip to Lisbon", 3, [{ id: "pic-1", mime: "image/png", width: 1, height: 1 }]), reply("Here is Lisbon", 4, [tool]),
  user("And the food?", 5), reply("Eat fish", 6),
];

async function open(page: Page, extra: Record<string, unknown> = {}) {
  await openDesktop(page, {
    status: linked, open_session: history, session_agents: [], session_sources: [], picture: PIXEL, file_data: "ZmlsZQ==",
    session_files: [{ message: 3, files: [file] }], delete_turns_from: null, ...extra,
  }, "simple");
  await page.evaluate(session => window.__navigation.open({ chat: { session } }), SESSION);
  await expect(page.locator("#body .turn")).toHaveCount(3);
}

const calls = (page: Page, command: string) => page.evaluate(name => window.__navigation.calls().filter(call => call.command === name).map(call => call.args), command);

async function edit(page: Page, text: string) {
  const bubble = page.locator("#body .dcoderen.user", { hasText: text });
  await bubble.hover();
  const button = bubble.getByRole("button", { name: "Edit message" });
  await expect(button).toHaveCSS("opacity", "1");
  await button.click();
  return page.getByRole("group", { name: "Edit message" });
}

test("an edited prompt replaces itself and every later turn, with its attachments", async ({ page }) => {
  const errors = pageErrors(page);
  await open(page);
  await page.locator("#body .dcoderen.user").nth(1).hover();
  await page.screenshot({ path: "../../.dev/screens/edit-prompt-hover.png" });

  const editor = await edit(page, "Plan a trip to Lisbon");
  const field = editor.getByRole("textbox", { name: "Edited message" });
  await expect(field).toBeFocused();
  await expect(field).toHaveValue("Plan a trip to Lisbon");
  await expect(editor).toContainText("every later message");
  await expect(editor).toContainText("Actions Thingy already took are not undone.");
  await page.screenshot({ path: "../../.dev/screens/edit-prompt-open.png" });
  expect(await calls(page, "delete_turns_from")).toEqual([]);

  await field.fill("Plan a trip to Porto");
  await field.press("Enter");

  await expect.poll(() => calls(page, "send_prompt")).toHaveLength(1);
  expect(await calls(page, "delete_turns_from")).toEqual([{ session: SESSION, timestamp: 3 }]);
  const [sent] = await calls(page, "send_prompt");
  expect(sent).toMatchObject({ session: SESSION, message: "Plan a trip to Porto", images: [PIXEL], files: [{ name: "plan.pdf", mime: "application/pdf", data: "ZmlsZQ==" }] });
  const order = await page.evaluate(() => window.__navigation.calls().map(call => call.command).filter(name => ["file_data", "delete_turns_from", "send_prompt"].includes(name)));
  expect(order).toEqual(["file_data", "delete_turns_from", "send_prompt"]);
  await expect(page.locator("#body .turn")).toHaveCount(2);
  await expect(page.locator("#body")).toContainText("First answer");
  await expect(page.locator("#body")).not.toContainText("Lisbon");
  await expect(page.locator("#body")).not.toContainText("Eat fish");
  expect(errors).toEqual([]);
});

test("Retry sends a picture and a file without words again", async ({ page }) => {
  const errors = pageErrors(page);
  const picture = { ...user("", 3, [{ id: "pic-1", mime: "image/png", width: 1, height: 1 }]), html: "" };
  const cutOff = { ...reply("Here", 4), cut_short: true, stopped: "cut_off" };
  await open(page, { open_session: [user("First question", 1), reply("First answer", 2), user("Second", 2.5), picture, cutOff] });
  await page.locator("#body .dstopped").getByRole("button", { name: "Retry" }).click();

  await expect.poll(() => calls(page, "send_prompt")).toHaveLength(1);
  expect(await calls(page, "delete_turns_from")).toEqual([{ session: SESSION, timestamp: 3 }]);
  expect(await calls(page, "rerun_prompt")).toEqual([]);
  const [sent] = await calls(page, "send_prompt");
  expect(sent).toMatchObject({ message: "", images: [PIXEL], files: [{ name: "plan.pdf", data: "ZmlsZQ==" }] });
  expect(errors).toEqual([]);
});

test("Escape and Cancel leave the chat as it was", async ({ page }) => {
  await open(page);
  let editor = await edit(page, "And the food?");
  await editor.getByRole("textbox").fill("Something else");
  await editor.getByRole("textbox").press("Escape");
  await expect(editor).toHaveCount(0);

  editor = await edit(page, "And the food?");
  await expect(editor).not.toContainText("later message");
  await expect(editor).not.toContainText("not undone");
  await expect(editor.getByRole("textbox")).toHaveValue("And the food?");
  await editor.getByRole("button", { name: "Cancel" }).click();
  await expect(page.locator("#ask")).toBeFocused();
  await expect(page.locator("#body .turn")).toHaveCount(3);
  expect(await calls(page, "delete_turns_from")).toEqual([]);
  expect(await calls(page, "send_prompt")).toEqual([]);
});

for (const command of ["delete_turns_from", "file_data"]) test(`a failed ${command} keeps the chat and the edited text`, async ({ page }) => {
  await open(page);
  await page.evaluate(name => window.__navigation.rejectWith(name, "the chat has a run in progress"), command);
  const editor = await edit(page, "Plan a trip to Lisbon");
  await editor.getByRole("textbox").fill("Plan a trip to Porto");
  await editor.getByRole("button", { name: "Send" }).click();

  await expect(editor.getByRole("alert")).toContainText("the chat has a run in progress");
  await expect(editor.getByRole("textbox")).toHaveValue("Plan a trip to Porto");
  await expect(page.locator("#body .turn")).toHaveCount(3);
  expect(await calls(page, "send_prompt")).toEqual([]);
  if (command === "file_data") expect(await calls(page, "delete_turns_from")).toEqual([]);
});

test("a prompt cannot be edited while a reply runs", async ({ page }) => {
  await open(page);
  await page.evaluate(() => window.__navigation.hold("send_prompt"));
  await page.locator("#ask").fill("Go on");
  await page.locator("#ask").press("Enter");
  await expect(page.locator("#body .turn")).toHaveCount(4);
  await expect(page.locator("#body").getByRole("button", { name: "Edit message" })).toHaveCount(0);
});

test("a prompt sent just now is replaced by the time the server gives it", async ({ page }) => {
  await open(page, { saved_prompts: [{ at: 1, text: "First question" }, { at: 3, text: "Plan a trip to Lisbon" }, { at: 5, text: "And the food?" }, { at: 7, text: "And the food?" }] });
  await page.locator("#ask").fill("And the food?");
  await page.locator("#ask").press("Enter");
  await expect(page.locator("#body .turn")).toHaveCount(4);
  const bubble = page.locator("#body .dcoderen.user").last();
  await bubble.hover();
  await bubble.getByRole("button", { name: "Edit message" }).click();
  await page.getByRole("group", { name: "Edit message" }).getByRole("textbox").fill("And the wine?");
  await page.getByRole("group", { name: "Edit message" }).getByRole("textbox").press("Enter");
  await expect.poll(() => calls(page, "delete_turns_from")).toEqual([{ session: SESSION, timestamp: 7 }]);
  await expect(page.locator("#body .turn")).toHaveCount(4);
});

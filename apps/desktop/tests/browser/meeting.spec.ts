import { expect, test, type Page } from "@playwright/test";
import { pageErrors, servePages } from "./harness.ts";

interface MeetingHarness { emit(payload: unknown): void; calls: { command: string; args: Record<string, unknown> }[] }
const harness = (page: Page) => page.evaluate(() => (Reflect.get(window, "__meeting") as MeetingHarness).calls);
const called = async (page: Page, command: string) => (await harness(page)).filter(call => call.command === command).map(call => call.args);

const nothing = { lines: [], partial: ["", ""], notes: "", hears: true, problem: null };
const show = (page: Page, view: Record<string, unknown>) => page.evaluate(sent => (Reflect.get(window, "__meeting") as MeetingHarness).emit(sent), { ...nothing, ...view });

/// Opens the meeting window's page on a stubbed native side, with `view` going on already.
async function openMeeting(page: Page, view: Record<string, unknown>) {
  await page.clock.install({ time: 1_000_000 });
  await page.setViewportSize({ width: 368, height: 560 });
  await servePages(page);
  await page.addInitScript(state => {
    const handlers: ((event: { payload: unknown }) => void)[] = [], calls: { command: string; args: unknown }[] = [];
    Object.assign(window, {
      __meeting: { emit: (payload: unknown) => handlers.forEach(handler => handler({ payload })), calls },
      __TAURI__: {
        core: { invoke: async (command: string, args: unknown) => { calls.push({ command, args }); return command === "meeting_state" ? state : null; }, Channel: class {} },
        event: { listen: async () => () => {} },
        webviewWindow: { getCurrentWebviewWindow: () => ({ listen: async (name: string, handler: (event: { payload: unknown }) => void) => { if (name === "meeting") handlers.push(handler); return () => {}; } }) },
      },
    });
  }, { ...nothing, ...view });
  await page.goto("https://app.test/meeting.html");
}

test("a call shows who says what, the notes so far and how long it records", async ({ page }) => {
  const errors = pageErrors(page);
  await openMeeting(page, { phase: "starting" });
  await expect(page.getByRole("status")).toContainText("Starting");
  const short = (await called(page, "meeting_fit")).at(-1)!.height as number;

  await show(page, { phase: "recording", began: 1_000_000 - 761_000, lines: [{ mine: false, text: "The venue needs an answer." }, { mine: true, text: "I can call them." }], partial: ["", "Good, then I"], notes: "Venue answer is due Thursday\nYou: call the venue" });
  await expect(page.getByRole("status")).toContainText("Recording 12:4");
  const log = page.getByRole("log");
  await expect(log).toContainText("OthersThe venue needs an answer.");
  await expect(log).toContainText("YouI can call them.");
  await expect(log).toContainText("OthersGood, then I");
  await expect(page.locator(".mnotes")).toContainText("Venue answer is due Thursday");
  // The window grows with what it shows.
  await expect.poll(async () => (await called(page, "meeting_fit")).at(-1)!.height as number).toBeGreaterThan(short + 100);

  // Dragging from the header or the card body moves the window; buttons and speaker fields do not.
  await page.getByRole("heading", { name: "Meeting" }).click();
  expect(await called(page, "meeting_drag")).toHaveLength(1);
  await page.locator(".mfoot").click();
  expect(await called(page, "meeting_drag")).toHaveLength(2);

  await page.getByRole("button", { name: "Turn your microphone off" }).click();
  await expect.poll(() => called(page, "meeting_mic")).toEqual([{ on: false }]);
  expect(await called(page, "meeting_drag")).toHaveLength(2);
  await page.getByRole("button", { name: "Stop" }).click();
  expect(await called(page, "meeting_stop")).toHaveLength(1);
  expect(await called(page, "meeting_drag")).toHaveLength(2);
  await show(page, { phase: "listening" });
  await expect(page.getByRole("status")).toContainText("Working out who said what");

  await show(page, { phase: "naming", speakers: [{ speaker: 1, sample: "The venue needs an answer.", name: "Alex" }] });
  const field = page.getByRole("textbox", { name: "Name of speaker 1" });
  await field.click();
  await field.fill("Jordan");
  expect(await called(page, "meeting_drag")).toHaveLength(2);
  await page.getByRole("heading", { name: /Who spoke\?/ }).click();
  expect(await called(page, "meeting_drag")).toHaveLength(3);
  expect(errors).toEqual([]);
});

test("a recording with no notes yet can be tried again, and is deleted only when that is sure", async ({ page }) => {
  await openMeeting(page, { phase: "failed", message: "Your last meeting has no notes yet.", kept: true });
  await page.getByRole("button", { name: "Write the notes" }).click();
  await expect.poll(() => called(page, "meeting_retry")).toHaveLength(1);
  await page.getByRole("button", { name: "Delete" }).click();
  expect(await called(page, "meeting_discard")).toHaveLength(0);
  await page.getByRole("button", { name: "Delete the recording?" }).click();
  await expect.poll(() => called(page, "meeting_discard")).toHaveLength(1);

  await show(page, { phase: "failed", message: "Thingy cannot hear the call.", kept: false });
  await expect(page.getByRole("button", { name: "Write the notes" })).toHaveCount(0);
  await expect(page.getByRole("button", { name: "Close" })).toBeVisible();
});

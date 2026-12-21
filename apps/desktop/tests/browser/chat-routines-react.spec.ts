import { expect, test } from "@playwright/test";
import { openDesktop, pageErrors } from "./harness.ts";

const uploadSession = {
  id: "chat-upload",
  title: "Upload progress",
  pinned: false,
  updated_at: Date.now(),
  snippet: null,
};

const plainSession = {
  id: "chat-plain",
  title: "Quick question",
  pinned: false,
  updated_at: Date.now() - 1000,
  snippet: null,
};

const hourlyRoutine = {
  id: "cron-upload",
  label: "Check upload progress",
  prompt: "Check how many files finished uploading and tell the user if stalled.",
  schedule: "0 * * * *",
  enabled: true,
  created_at: "2026-12-21T10:00:00Z",
  run_once: false,
  last_run_at: null,
  next_run_at: "2026-12-21T12:00:00Z",
  chat_id: "chat-upload",
};

const otherRoutine = {
  id: "cron-other",
  label: "Morning digest",
  prompt: "Summarize mail",
  schedule: "0 8 * * *",
  enabled: true,
  created_at: "2026-12-21T08:00:00Z",
  run_once: false,
  last_run_at: null,
  next_run_at: "2026-12-22T08:00:00Z",
  chat_id: "chat-digest",
};

const sessionHistory: unknown[] = [];

test("a chat with an attached routine shows the header pill and supports pause, run, edit, and delete", async ({ page }) => {
  const errors = pageErrors(page);
  await openDesktop(page, {
    list_sessions: [uploadSession, plainSession],
    open_session: sessionHistory,
    session_agents: [],
    session_files: [],
    session_sources: [],
    list_crons: [hourlyRoutine, otherRoutine],
    toggle_cron: false,
    run_cron: "chat-upload",
    delete_cron: null,
  });

  // Open the chat with an attached routine.
  await page.evaluate(() => window.__navigation.open({ chat: { session: "chat-upload" } }));

  const pill = page.locator(".rt-pill");
  await expect(pill).toBeVisible();
  await expect(pill).toHaveClass(/live/);
  await expect(pill).toContainText("Every hour");

  // Open the popover and inspect details.
  await pill.click();
  const pop = page.getByRole("dialog", { name: "Chat routines" });
  await expect(pop).toContainText("Routine in this chat");
  await expect(pop).toContainText("Check upload progress");
  await expect(pop).not.toContainText("Morning digest");

  // Pause updates the routine and pill state.
  await page.evaluate(list => window.__navigation.respond("list_crons", list), [{ ...hourlyRoutine, enabled: false }, otherRoutine]);
  await pop.getByRole("button", { name: "Pause" }).click();
  await expect(pill).toContainText("Every hour · Paused");
  await expect(pill).not.toHaveClass(/live/);
  await expect(pop.getByRole("button", { name: "Resume" })).toBeVisible();

  // Run now closes the popover and invokes run_cron.
  await pop.getByRole("button", { name: "Run now" }).click();
  await expect(pop).toHaveCount(0);
  const runCalls = await page.evaluate(() => window.__navigation.calls().filter(c => c.command === "run_cron"));
  expect(runCalls).toHaveLength(1);
  expect(runCalls[0].args).toEqual({ id: "cron-upload" });

  // Edit opens the routine editor and Cancel returns to the chat.
  await pill.click();
  await page.getByRole("dialog", { name: "Chat routines" }).getByRole("button", { name: "Edit" }).click();
  await expect(page.locator("#nrlabel")).toBeVisible();
  await page.getByRole("button", { name: "Cancel" }).click();
  await expect(pill).toBeVisible();

  // Delete asks for confirmation and hides the pill once confirmed.
  await pill.click();
  const deletePop = page.getByRole("dialog", { name: "Chat routines" });
  await deletePop.getByRole("button", { name: "Delete" }).click();
  await page.evaluate(list => window.__navigation.respond("list_crons", list), [otherRoutine]);
  await deletePop.getByRole("button", { name: "Delete routine" }).click();
  await expect(pill).toHaveCount(0);
  await expect(page.locator("#chat-routines")).toBeHidden();

  expect(errors).toEqual([]);
});

test("the pill appears after a turn attaches a routine to the open chat and hides on chats without routines", async ({ page }) => {
  const errors = pageErrors(page);
  await openDesktop(page, {
    list_sessions: [uploadSession, plainSession],
    open_session: sessionHistory,
    session_agents: [],
    session_files: [],
    session_sources: [],
    list_crons: [otherRoutine],
  });

  await page.evaluate(() => window.__navigation.open({ chat: { session: "chat-plain" } }));
  await expect(page.locator(".rt-pill")).toHaveCount(0);

  // Assistant creates a reminder attached to chat-plain during a turn.
  await page.evaluate(() => {
    window.__navigation.respond("list_crons", [
      {
        id: "cron-plain",
        label: "Follow up",
        prompt: "Check back in an hour.",
        schedule: "0 * * * *",
        enabled: true,
        created_at: "2026-12-21T11:00:00Z",
        run_once: false,
        last_run_at: null,
        next_run_at: "2026-12-21T12:00:00Z",
        chat_id: "chat-plain",
      },
    ]);
    window.__navigation.emit("sessions-changed", "chat-plain");
  });

  await expect(page.locator(".rt-pill")).toBeVisible({ timeout: 5_000 });
  await expect(page.locator(".rt-pill")).toContainText("Every hour");
  expect(errors).toEqual([]);
});

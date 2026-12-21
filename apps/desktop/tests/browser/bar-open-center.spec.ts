import { expect, test, type Page } from "@playwright/test";
import { openDesktop } from "./harness.ts";

const HISTORY = [
  { role: "user", text: "Plan the trip", at: 1, images: [], model: "", thinking: "" },
  { role: "assistant", steps: [{ kind: "text", html: "<p>Here is a plan.</p>" }], replies: [], model: "" },
];

const SESSIONS = [
  { id: "chat-0", title: "Trip", pinned: false, updated_at: Date.now() - 60_000 },
];

const commandKey = () => test.info().project.name === "Windows" ? "Control" : "Meta";
const pressCmdO = (page: Page) => page.keyboard.press(`${commandKey()}+o`);
const openCalls = (page: Page) => page.evaluate(() =>
  window.__navigation.calls().filter(call => call.command === "open_center" || call.command === "center_open"),
);

async function openBar(page: Page, responses: Record<string, unknown>, view: string | null = null) {
  await openDesktop(page, responses);
  await page.goto("https://app.test/index.html");
  await expect(page.locator("#bar")).toBeVisible();
  await page.evaluate(next => window.__navigation.emit("bar-shown", next), view);
}

test("Cmd+O in a new quick bar chat opens Thingy", async ({ page }) => {
  await openBar(page, {
    status: { link: "linked", signed_out: false, server: true, live: false, session: null },
    list_sessions: SESSIONS,
  });
  await expect(page.locator("#ask")).toBeVisible();
  await pressCmdO(page);
  await expect.poll(() => openCalls(page)).toEqual([{ command: "open_center", args: {} }]);
});

test("Cmd+O in an active quick bar chat opens that chat in Thingy", async ({ page }) => {
  await openBar(page, {
    status: { link: "linked", signed_out: false, server: true, live: false, session: "chat-0" },
    list_sessions: SESSIONS,
    open_session: HISTORY,
    session_agents: [],
    session_files: [],
    session_sources: [],
  }, "open");
  await expect(page.locator("#body")).toContainText("Plan the trip");
  await pressCmdO(page);
  await expect.poll(() => openCalls(page)).toEqual([{ command: "center_open", args: { target: { chat: { session: "chat-0" } } } }]);
});

test("Cmd+O opens Thingy from the quick bar before linking", async ({ page }) => {
  await openBar(page, {
    status: { link: "unlinked", signed_out: false, server: true, live: false, session: null },
    link_offer: { uri: "thingy://link", code: "ABCD", qr_svg: "<svg></svg>", expires_in: 60 },
  }, "link");
  await expect(page.getByText("Waiting for phone…")).toBeVisible();
  await pressCmdO(page);
  await expect.poll(() => openCalls(page)).toEqual([{ command: "open_center", args: {} }]);
});

test("Cmd+O does nothing in the main window", async ({ page }) => {
  await openDesktop(page, {
    status: { link: "linked", signed_out: false, server: true, live: false, session: null },
  });
  await expect(page.locator("#ask")).toBeVisible();
  await pressCmdO(page);
  expect(await openCalls(page)).toEqual([]);
});

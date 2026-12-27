import { expect, test } from "@playwright/test";
import { openDesktop } from "./harness.ts";

const settings = { name: "build-box", version: "0.1", autostart: false, notice_voice: "off", zoom: 1 };
const signedIn = { link: "linked", signed_out: false, server: true, live: false, session: null };
const noAccount = { ...signedIn, link: "unlinked" };
const chats = [{ id: "chat-one", title: "Example chat", pinned: false, updated_at: 1 }];
const chat = { open_session: [], session_agents: [], session_files: [], session_sources: [] };

test("the window opens on a new chat with its own navigation", async ({ page }) => {
  await openDesktop(page, { ...chat, status: signedIn, settings, list_sessions: chats });

  await expect(page.locator("#ask")).toBeVisible();
  const side = page.locator("#side");
  await expect(side.getByRole("button", { name: "New chat", exact: true }).first()).toHaveAttribute("aria-current", "true");
  await expect(side.locator(".cc-grp.chats .cc-chat").filter({ hasText: "Example chat" })).toBeVisible();
  for (const name of ["Memories", "Routines", "Skills", "Settings"]) await expect(side.getByRole("button", { name, exact: true })).toBeVisible();
  await expect(side.getByRole("button", { name: "Apps", exact: true })).toHaveCount(0);
  await expect(side.locator(".cc-foot")).toHaveCount(0);

  // The pages share one row, each named above its icon under the pointer.
  const row = ["Profile", "Memories", "Routines", "Skills", "Settings"].map(name => side.getByRole("button", { name, exact: true }));
  const tops = await Promise.all(row.map(async button => (await button.boundingBox())?.y));
  expect(new Set(tops).size).toBe(1);
  await row[1].hover();
  await expect(page.getByRole("tooltip")).toHaveText("Memories");
  await expect(page.locator(".dhints")).toContainText("new chat");
});

test("with no account the window opens on signing in", async ({ page }) => {
  await openDesktop(page, { status: noAccount, settings, link_offer: { uri: "thingy://link/example", code: "ABCD-EFGH", qr_svg: "<svg></svg>", expires_in: 300 } });

  const side = page.locator("#side");
  await expect(side.locator(".cc-foot")).toContainText("Not signed in");
  await expect(side.locator(".cc-grp.chats")).toHaveCount(0);
  await expect(page.getByRole("button", { name: "Use Thingy on this computer" })).toBeVisible();
  await expect(side.getByRole("button", { name: "New chat", exact: true })).toHaveCount(0);
});

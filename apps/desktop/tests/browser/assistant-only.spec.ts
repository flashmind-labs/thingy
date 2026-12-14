import { expect, test } from "@playwright/test";
import { openDesktop } from "./harness.ts";

const settings = { name: "build-box", version: "0.1", autostart: false, notice_voice: "off", zoom: 1 };
const signedIn = { link: "linked", signed_out: false, server: true, live: false, session: null };
const noAccount = { ...signedIn, link: "unlinked" };
const chats = [{ id: "chat-one", title: "Example chat", pinned: false, updated_at: 1 }];
const chat = { open_session: [], session_agents: [], session_files: [], session_sources: [], get_models: { choices: [], thinking: [] } };

test("the window opens on a new chat with its own navigation", async ({ page }) => {
  await openDesktop(page, { ...chat, status: signedIn, settings, list_sessions: chats, list_groups: [] });

  await expect(page.locator("#ask")).toBeVisible();
  const side = page.locator("#side");
  await expect(side.getByRole("button", { name: "New chat", exact: true }).first()).toHaveAttribute("aria-current", "true");
  await expect(side.locator(".cc-grp.chats .cc-chat").filter({ hasText: "Example chat" })).toBeVisible();
  for (const name of ["Memories", "Routines", "Skills", "Apps", "Settings"]) await expect(side.getByRole("button", { name, exact: true })).toBeVisible();
  await expect(side.locator(".cc-foot")).toContainText("Signed in");
  await expect(page.locator(".dhints")).toContainText("new chat");
});

test("the Apps page opens from the sidebar", async ({ page }) => {
  await openDesktop(page, { ...chat, status: signedIn, settings, list_sessions: chats, list_groups: [], list_apps: [], list_mcp_servers: [] });
  await page.locator("#side").getByRole("button", { name: "Apps", exact: true }).click();
  await expect(page.locator("#side").getByRole("button", { name: "Apps", exact: true })).toHaveAttribute("aria-current", "true");
});

test("with no account the window opens on signing in", async ({ page }) => {
  await openDesktop(page, { status: noAccount, settings, login_hosted: false, link_offer: { uri: "thingy://link/example", code: "ABCD-EFGH", qr_svg: "<svg></svg>", expires_in: 300 } });

  const side = page.locator("#side");
  await expect(side.locator(".cc-foot")).toContainText("Not signed in");
  await expect(side.locator(".cc-grp.chats")).toHaveCount(0);
  await expect(page.getByRole("button", { name: "Use Thingy on this computer" })).toBeVisible();
  await expect(side.getByRole("button", { name: "New chat", exact: true })).toHaveCount(0);
});

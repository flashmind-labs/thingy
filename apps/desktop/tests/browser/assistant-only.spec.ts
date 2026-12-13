import { expect, test } from "@playwright/test";
import { openDesktop } from "./harness.ts";

const settings = { name: "build-box", version: "0.1", autostart: false, notice_voice: "off", zoom: 1 };
const signedIn = { link: "linked", signed_out: false, server: true, live: false, assistant_only: true, session: null };
const noAccount = { ...signedIn, link: "unlinked" };
const chats = [{ id: "chat-one", title: "Example chat", pinned: false, updated_at: 1 }];
const chat = { agent_hosts: [{ id: "build-box", name: "build-box", online: true, agents: [] }], open_session: [], session_agents: [], session_files: [], session_sources: [], get_models: { choices: [], thinking: [] } };

test("the assistant alone opens on a new chat with only its own navigation", async ({ page }) => {
  await openDesktop(page, false, { ...chat, status: signedIn, settings, list_sessions: chats, list_groups: [] });

  await expect(page.locator("#ask")).toBeVisible();
  const side = page.locator("#side");
  await expect(side.getByRole("button", { name: "New chat", exact: true }).first()).toHaveAttribute("aria-current", "true");
  await expect(side.locator(".cc-grp.chats .cc-chat").filter({ hasText: "Example chat" })).toBeVisible();
  for (const name of ["Memories", "Routines", "Skills", "Apps", "Settings"]) await expect(side.getByRole("button", { name, exact: true })).toBeVisible();
  for (const name of ["Home", "Running", "Terminals", "Sync"]) await expect(side.getByRole("button", { name, exact: true })).toHaveCount(0);
  await expect(side.locator(".cc-grp.projects, .cc-grp.machines, .cc-grp.research")).toHaveCount(0);
  await expect(side.locator(".cc-foot")).toContainText("Signed in");
  await expect(side.getByRole("button", { name: "Add a machine" })).toHaveCount(0);
  await expect(page.locator(".dhints")).toContainText("new chat");
  await expect(page.locator(".dhints")).not.toContainText("new agent");
  await expect(page.locator("#agentGo")).toHaveCount(0);
});

test("links to coding pages land on the chat", async ({ page }) => {
  await openDesktop(page, false, { ...chat, status: signedIn, settings, list_sessions: chats, list_groups: [] });
  await expect(page.locator("#ask")).toBeVisible();

  await page.evaluate(() => window.__navigation.open({ projects: { project: "example/widget", tile: "sessions" } }));
  await expect(page.locator("#ask")).toBeVisible();
  await expect(page.locator(".pj-page, .cc-home")).toHaveCount(0);
});

test("the Apps page opens from the sidebar", async ({ page }) => {
  await openDesktop(page, false, { ...chat, status: signedIn, settings, list_sessions: chats, list_groups: [], list_apps: [], list_mcp_servers: [] });
  await page.locator("#side").getByRole("button", { name: "Apps", exact: true }).click();
  await expect(page.locator("#side").getByRole("button", { name: "Apps", exact: true })).toHaveAttribute("aria-current", "true");
});

test("with no account the assistant alone opens on signing in", async ({ page }) => {
  await openDesktop(page, false, { status: noAccount, settings, login_hosted: false, link_offer: { uri: "beep://link/example", code: "ABCD-EFGH", qr_svg: "<svg></svg>", expires_in: 300 } });

  const side = page.locator("#side");
  await expect(side.locator(".cc-foot")).toContainText("Not signed in");
  await expect(side.locator(".cc-grp.chats, .cc-grp.projects, .cc-grp.machines")).toHaveCount(0);
  await expect(page.getByRole("button", { name: "Use Beep on this computer" })).toBeVisible();
  await expect(side.getByRole("button", { name: "New chat", exact: true })).toHaveCount(0);
  await expect(page.locator(".fr-screen, .first-run")).toHaveCount(0);
});

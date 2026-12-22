import { readFileSync } from "node:fs";
import { expect, test } from "@playwright/test";
import { openDesktop, pageErrors } from "./harness.ts";

/// The Mac app's policy as Tauri serves it: the configured one with a nonce
/// added to its script and style sources, which makes the web view ignore
/// 'unsafe-inline'.
function tauriCsp(): string {
  const config: unknown = JSON.parse(readFileSync(new URL("../../src-tauri/tauri.conf.json", import.meta.url), "utf8"));
  const csp = typeof config === "object" && config !== null && "app" in config
    && typeof config.app === "object" && config.app !== null && "security" in config.app
    && typeof config.app.security === "object" && config.app.security !== null && "csp" in config.app.security
    ? config.app.security.csp : null;
  if (typeof csp !== "string") throw new Error("tauri.conf.json has no app.security.csp");
  return csp.replace(/(script-src|style-src) ([^;]*)/g, "$1 $2 'nonce-dGVzdG5vbmNl'");
}

const EMAIL = {
  subject: "December admin update", from: "Slack <no-reply@example.com>", to: "me@example.com", cc: "", date: "2026-12-01T09:30:00Z",
  body: {
    kind: "html", remote_images: false, shown: "",
    blocked: '<style>.lead{font-size:22px}</style><p class="lead" style="color:rgb(200, 0, 0)">Your workspace update is here</p><p><a href="https://example.com/read">Read more</a></p>',
  },
  attachments: [],
};

test("an HTML email shows its text and its own look in the reader under the app's policy", async ({ page }) => {
  const errors = pageErrors(page);
  const card = {
    role: "approval", query_id: "move-1", app: "Fastmail", action: "update email",
    fields: [{ label: "Subject", value: EMAIL.subject, item: 1, email: { app: "fastmail", id: "m1", account: null } }],
  };
  const user = { role: "user", text: "File this email", at: 1, images: [], model: "", thinking: "" };
  await openDesktop(page, { open_session: [user, card], session_agents: [], session_files: [], session_sources: [], list_apps: [], read_email: EMAIL }, "full", tauriCsp());
  await page.evaluate(() => window.__navigation.open({ chat: { session: "chat-example" } }));

  // The policy refuses inline CSS the parser meets, as in the Mac app.
  const parsed = await page.evaluate(() => {
    const probe = document.createElement("div");
    probe.innerHTML = '<p style="color: rgb(1, 2, 3)">probe</p>';
    document.body.append(probe);
    const color = probe.firstElementChild ? getComputedStyle(probe.firstElementChild).color : "";
    probe.remove();
    return color;
  });
  expect(parsed).not.toBe("rgb(1, 2, 3)");

  // The window itself has a refused inline style today; the reader must add none.
  const before = errors.length;
  await page.locator(".ditems button.dopen").first().click();
  const reader = page.locator(".dreader");
  const lead = reader.locator(".rframe .lead");
  await expect(lead).toHaveText("Your workspace update is here");
  await expect(lead).toBeVisible();
  await expect(lead).toHaveCSS("font-size", "22px");
  await expect(lead).toHaveCSS("color", "rgb(200, 0, 0)");
  await expect(reader.locator(".rframe")).toHaveCSS("background-color", "rgb(255, 255, 255)");

  await reader.getByRole("link", { name: "Read more" }).click();
  await expect.poll(() => page.evaluate(() => window.__navigation.calls().filter(call => call.command === "open_url").map(call => call.args))).toEqual([{ url: "https://example.com/read" }]);

  await page.keyboard.press("Escape");
  await expect(reader).toHaveCount(0);
  // WebKit and Chromium report a refusal whenever a parser meets a `style`
  // attribute, even in the inert document the reader parses in; the reader
  // applies the same CSS through the CSSOM, as the colour above shows.
  const parsedStyle = /^(Refused to apply a stylesheet because its hash, its nonce, or 'unsafe-inline' does not appear|Applying inline style violates the following Content Security Policy directive)/;
  expect(errors.slice(before).filter(error => !parsedStyle.test(error))).toEqual([]);
});

test("Escape after a click in the email's body closes the reader and leaves the window open", async ({ page }) => {
  const card = {
    role: "approval", query_id: "move-1", app: "Fastmail", action: "update email",
    fields: [{ label: "Subject", value: EMAIL.subject, item: 1, email: { app: "fastmail", id: "m1", account: null } }],
  };
  const user = { role: "user", text: "File this email", at: 1, images: [], model: "", thinking: "" };
  await openDesktop(page, { open_session: [user, card], session_agents: [], session_files: [], session_sources: [], list_apps: [], read_email: EMAIL });
  await page.evaluate(() => window.__navigation.open({ chat: { session: "chat-example" } }));

  await page.locator(".ditems button.dopen").first().click();
  const reader = page.locator(".dreader");
  const lead = reader.locator(".rframe .lead");
  await expect(lead).toBeVisible();
  // The body has nothing to focus, so focus leaves the reader.
  await lead.click();
  await expect.poll(() => page.evaluate(() => document.activeElement === document.body)).toBe(true);

  await page.keyboard.press("Escape");
  await expect(reader).toHaveCount(0);
  await expect(page.locator(".ditems button.dopen")).toBeVisible();
  const closing = await page.evaluate(() => window.__navigation.calls().filter(call => call.command === "center_close_window" || call.command === "hide_bar"));
  expect(closing).toEqual([]);
});

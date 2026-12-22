import { expect, test } from "@playwright/test";
import { openDesktop } from "./harness.ts";

test("a retired skill says why it is off until it is switched back on", async ({ page }) => {
  const retired = { id: "skill-old", name: "Old skill", description: "When needed", body: "Steps", html: "<p>Steps</p>", enabled: false, uses: 2, last_used: "2026-10-01T10:00:00Z", updated_at: "", edited: false, can_undo: false, retired_at: "2026-11-01T10:00:00Z" };
  await openDesktop(page, { status: { link: "linked", signed_out: false, server: true, live: false, session: null }, list_skills: [retired], update_skill: { ...retired, enabled: true, uses: 3, last_used: new Date().toISOString(), retired_at: null } });
  await page.evaluate(() => window.__navigation.open("skills"));
  const row = page.getByRole("option", { name: /Old skill/ });
  await expect(row).toContainText("Off: unused for 30 days");
  await row.getByRole("switch", { name: "Use Old skill" }).click();
  await expect(row).not.toContainText("Off: unused");
  await expect(row).toContainText("Used today");
});

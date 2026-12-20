import { expect, test } from "@playwright/test";
import { openDesktop } from "./harness.ts";

test("skills retain list position and editor drafts through updates", async ({ page }) => {
  const skills = Array.from({ length: 25 }, (_, i) => ({ id: `skill-${i}`, name: `Skill ${i}`, description: "When needed", body: "Original", html: "<p>Original</p>", enabled: true, uses: 0, last_used: null, updated_at: "", edited: false, can_undo: false, retired_at: null }));
  await openDesktop(page, { status: { link: "linked", signed_out: false, server: true, live: false, session: null }, list_skills: skills });
  await page.evaluate(() => window.__navigation.open("skills"));
  const row = page.getByRole("option", { name: /Skill 0/ });
  await expect(row).toBeVisible();
  const list = page.locator("#klist");
  await list.evaluate(element => { element.style.height = "120px"; element.style.overflow = "auto"; element.scrollTop = 150; });
  const top = await list.evaluate(element => element.scrollTop);
  await page.locator("#bar .dhints").evaluate(element => Reflect.set(window, "skillsHints", element));
  await page.keyboard.press("Tab");
  expect(await page.locator("#bar .dhints").evaluate(element => element === Reflect.get(window, "skillsHints"))).toBe(true);
  await expect(list).toHaveJSProperty("scrollTop", top);
  await page.keyboard.press("Tab");
  await row.click();
  await page.getByRole("button", { name: "Edit" }).click();
  const name = page.locator("#kname"), body = page.locator("#kbody");
  await name.fill("");
  await body.fill("Keep this draft");
  await body.evaluate(element => { if (element instanceof HTMLTextAreaElement) element.setSelectionRange(2, 5); });
  await page.getByRole("button", { name: "Save" }).click();
  await expect(page.locator(".derr")).toContainText("Give the skill a name.");
  await expect(body).toHaveValue("Keep this draft");
  await expect(body).toHaveJSProperty("selectionStart", 2);
  await page.getByRole("button", { name: "Cancel" }).click();
  await expect(page.locator(".reply")).toContainText("Original");
});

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

import { expect, test } from "@playwright/test";
import { openDesktop } from "./harness.ts";

const alert = (id: string, at: number) => ({ session_id: id, at, title: id, text: "Details", source: "assistant", read: false });
test("notification keyboard focus survives updates and dismissals", async ({ page }) => {
  const alerts = [alert("first", 3), alert("second", 2), alert("third", 1)];
  await openDesktop(page, { alerts_list: alerts });
  await page.getByRole("button", { name: "Search", exact: true }).focus();
  const shortcut = test.info().project.name === "macOS" ? "Meta+b" : "Control+b";
  await page.keyboard.press(shortcut);
  const second = page.locator('.nt-row[data-id="second"]');
  await expect(page.locator('.nt-row[data-id="first"]')).toBeFocused();
  await page.keyboard.press("ArrowDown");
  await expect(second).toBeFocused();
  await second.evaluate(el => Reflect.set(window, "noticeRow", el));
  await page.evaluate(value => window.__navigation.emit("alerts", value), [alert("new", 4), ...alerts]);
  await expect(second).toBeFocused();
  expect(await second.evaluate(el => el === Reflect.get(window, "noticeRow"))).toBe(true);
  await page.keyboard.press("ArrowDown");
  await page.locator('.nt-row[data-id="third"]').getByRole("button", { name: "Dismiss" }).click();
  await expect(second.getByRole("button", { name: "Dismiss" })).toBeFocused();
  await page.keyboard.press("Escape");
  await expect(page.locator(".nt-pop")).toHaveCount(0);
  await expect(page.getByRole("button", { name: "Search", exact: true })).toBeFocused();
});

test("open alert preserves its reply draft while notifications update", async ({ page }) => {
  const opened = alert("alert", 5);
  await openDesktop(page, { alerts_list: [opened] });
  await page.getByRole("button", { name: /Notifications/ }).click();
  await page.locator('.nt-row[data-id="alert"]').click();
  const input = page.getByRole("textbox", { name: "Reply" });
  await input.fill("Keep this draft");
  await input.evaluate(el => { if (el instanceof HTMLInputElement) { el.setSelectionRange(2, 6); Reflect.set(window, "noticeReply", el); } });
  await page.evaluate(value => window.__navigation.emit("alerts", value), [alert("new", 8), opened]);
  expect(await input.evaluate(el => el === Reflect.get(window, "noticeReply") && document.activeElement === el && el instanceof HTMLInputElement && el.value === "Keep this draft" && el.selectionStart === 2 && el.selectionEnd === 6)).toBe(true);
  await page.keyboard.press("Escape");
  await expect(page.locator('.nt-row[data-id="alert"]')).toBeFocused();
});

test("an empty open pane focuses notifications that arrive later", async ({ page }) => {
  await openDesktop(page, { alerts_list: null });
  const shortcut = test.info().project.name === "macOS" ? "Meta+b" : "Control+b";
  await page.keyboard.press(shortcut);
  await expect(page.locator(".nt-pop")).toBeFocused();
  await page.evaluate(value => window.__navigation.emit("alerts", value), [alert("first", 1)]);
  await expect(page.locator('.nt-row[data-id="first"]')).toBeFocused();
});

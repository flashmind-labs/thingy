import { expect, test } from "@playwright/test";
import { openDesktop } from "./harness.ts";

test("a late issue preview cannot change a reopened report", async ({ page }) => {
  await openDesktop(page);
  await page.evaluate(() => {
    window.__navigation.respond("report_collect", { manifest: { version: 1, sender: "example", mesh: null, app: "desktop", app_version: "0.1", text: "", period: "today", since: 0, made_at: 0, machines: [], files: [{ path: "log.txt", bytes: 5 }] }, files: [{ path: "log.txt", text: "hello" }] });
    window.__navigation.respond("report_send", { reference: "R-example", gh: true });
    window.__navigation.respond("report_issue_text", "Old issue text");
    const invoke = window.__TAURI__.core.invoke;
    let release: () => void = () => {};
    const gate = new Promise<void>(resolve => { release = resolve; });
    Object.defineProperty(window, "releaseReportIssue", { value: () => release(), configurable: true });
    window.__TAURI__.core.invoke = (command, args) => command === "report_issue_text" ? gate.then(() => invoke(command, args)) : invoke(command, args);
    window.__navigation.open("report");
  });
  let sheet = page.getByRole("dialog", { name: "Report a problem" });
  await sheet.getByRole("button", { name: "Collect", exact: true }).click();
  await sheet.getByRole("button", { name: "Send", exact: true }).click();
  sheet = page.getByRole("dialog", { name: "Sent" });
  await expect(sheet.getByText("Writing the issue")).toBeVisible();
  await sheet.getByRole("button", { name: "No", exact: true }).click();
  await page.evaluate(() => window.__navigation.open("report"));
  sheet = page.getByRole("dialog", { name: "Report a problem" });
  await page.evaluate(() => { const release = Reflect.get(window, "releaseReportIssue"); if (typeof release === "function") release(); });
  await expect(sheet.getByRole("textbox", { name: "What happened?" })).toBeVisible();
  await expect(sheet.getByText("Old issue text")).toHaveCount(0);
});

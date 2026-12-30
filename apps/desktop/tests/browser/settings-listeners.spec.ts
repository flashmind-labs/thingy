import { expect, test } from "@playwright/test";
import { openDesktop, openSettings } from "./harness.ts";

test("only connected listeners show a status dot before the first event", async ({ page }) => {
  const listener = {
    id: "one", name: "Updates", source: "Feed", starts_for: "changes", can_watch: false,
    routine_id: "routine", enabled: true, state: "connected", why: null,
    wakes_per_hour: 6, wakes_used: 0, waiting: 0, last_event_at: null,
  };
  await openDesktop(page, {
    settings: { name: "build-box", version: "0.1", autostart: false, notice_voice: "off", send_on_pause: false },
    list_listeners: [listener, { ...listener, id: "two", name: "Alerts", state: "retrying" }],
    list_crons: [],
  });
  const settings = await openSettings(page);
  await settings.getByRole("button", { name: /^Listeners/ }).click();
  await expect(settings.getByText("Connected", { exact: true }).locator(".ddot")).toBeVisible();
  await expect(settings.getByText("Reconnecting")).toBeVisible();
  await expect(settings.getByText("Reconnecting").locator(".ddot")).toHaveCount(0);
});

import { expect, test } from "@playwright/test";
import { openDesktop, pageErrors } from "./harness.ts";

const first = "0b7f6a52-4c1e-4f39-9d55-1f0a7f2c1a01", second = "0b7f6a52-4c1e-4f39-9d55-1f0a7f2c1a02";
const chat = { open_session: [], session_agents: [], session_files: [], session_sources: [] };
const shot = process.env.TOKENS_SCREEN;

test("the header shows what is left of the open chat's context and follows chat switches and turns", async ({ page }) => {
  const errors = pageErrors(page);
  await openDesktop(page, { ...chat, credits: { remaining: 622.3, used: 377.7, total: 1000 }, context_usage: { used: 58_000, window: 200_000, compacts_at: 160_000, auto_compact_off: false } });
  const gauge = page.locator("#context .cx");
  // The new chat has no context yet.
  await expect(gauge).toHaveCount(0);

  await page.evaluate(id => window.__navigation.open({ chat: { session: id } }), first);
  await expect(gauge).toHaveText("102k to compact");
  await expect(gauge).toHaveAttribute("title", "58k used; compacts automatically at 160k (model window 200k)");
  await expect(gauge).toHaveAccessibleName("Context: 102k tokens until it compacts. 58k used; compacts automatically at 160k (model window 200k)");
  // It sits on the left, after the title, far from the centre of the window.
  const [box, title] = await Promise.all([gauge.boundingBox(), page.locator("#title").boundingBox()]);
  const width = page.viewportSize()?.width ?? 0;
  expect(box && title && box.x >= title.x + title.width && box.x + box.width < width / 2).toBe(true);
  expect(await page.evaluate(() => window.__navigation.calls().filter(c => c.command === "context_usage").map(c => c.args.id))).toEqual([first]);
  if (shot) await page.screenshot({ path: shot });

  // A turn that ends in this chat reads it again.
  await page.evaluate(id => { window.__navigation.respond("context_usage", { used: 150_000, window: 200_000, compacts_at: 160_000, auto_compact_off: false }); window.__navigation.emit("sessions-changed", id); }, first);
  await expect(gauge).toHaveText("10k to compact");
  await expect(gauge).toHaveClass(/near/);

  // Another chat, not measured yet, hides it.
  await page.evaluate(id => { window.__navigation.respond("context_usage", { used: null, window: 200_000, compacts_at: 160_000, auto_compact_off: false }); window.__navigation.open({ chat: { session: id } }); }, second);
  await expect(gauge).toHaveCount(0);
  await expect(page.locator("#context")).toBeHidden();

  // A server too old to say, or a failed read, shows nothing either.
  await page.evaluate(id => { window.__navigation.respond("context_usage", { used: 1000, window: 200_000, compacts_at: 160_000, auto_compact_off: false }); window.__navigation.open({ chat: { session: id } }); }, first);
  await expect(gauge).toHaveText("159k to compact");
  await page.evaluate(() => { window.__navigation.respond("context_usage", null); window.__navigation.emit("reconnected", null); });
  await expect(gauge).toHaveCount(0);
  await page.evaluate(() => { window.__navigation.respond("context_usage", { used: 1000, window: 200_000, compacts_at: 160_000, auto_compact_off: false }); window.__navigation.rejectWith("context_usage", "offline"); window.__navigation.emit("reconnected", null); });
  await expect(gauge).toHaveCount(0);
  expect(errors).toEqual([]);
});

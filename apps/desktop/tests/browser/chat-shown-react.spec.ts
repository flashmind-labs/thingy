import { expect, test } from "@playwright/test";
import { openDesktop, pageErrors } from "./harness.ts";

const EMAIL = {
  subject: "Your invoice", from: "Ada <ada@example.com>", to: "me@example.com", cc: "", date: "2026-12-18T08:30:00Z",
  body: { kind: "text", text: "Attached is the invoice for December." },
  attachments: [],
};

const CARD = {
  emails: [
    { email: { app: "gmail", id: "18c1", account: null }, from: "Ada <ada@example.com>", subject: "Your invoice", date: "2026-12-18T08:30:00Z", snippet: "Attached is the invoice for December." },
    { email: { app: "gmail", id: "18c2", account: null }, from: "Bob <bob@example.com>", subject: "Lunch on Friday", date: null, snippet: "" },
  ],
  files: [{ id: "f1", name: "invoice.pdf", mime: "application/pdf", size: 8 }],
};

test("a shown email card from history opens the email in the reader", async ({ page }) => {
  const errors = pageErrors(page);
  const user = { role: "user", text: "Show me the invoice emails", at: 1, images: [], model: "", thinking: "" };
  const show = { kind: "tool", name: "show", label: "Showing", success: true, route: null, shown: "call-show-1", file: null, images: [], products: null, cards: null, chart: null, agent: null, output: "Shown: 2 emails and 1 file.", arguments: null };
  const assistant = { role: "assistant", steps: [show, { kind: "text", html: "<p>Here they are.</p>" }], replies: [], model: "" };
  await openDesktop(page, { open_session: [user, assistant], session_agents: [], session_files: [], session_sources: [], list_apps: [], shown_card: CARD, read_email: EMAIL });
  await page.evaluate(() => window.__navigation.open({ chat: { session: "chat-example" } }));

  const card = page.locator(".dshown");
  await expect(card.locator("button.dopen")).toHaveCount(2);
  await expect(card).toContainText("Lunch on Friday");
  await expect(page.locator(".dfile")).toContainText("invoice.pdf");
  expect(await page.evaluate(() => window.__navigation.calls().filter(call => call.command === "shown_card").map(call => call.args))).toEqual([{ callId: "call-show-1" }]);

  await card.getByRole("button", { name: "Open Your invoice" }).click();
  const reader = page.locator(".dreader");
  await expect(reader).toContainText("Attached is the invoice for December.");
  await expect.poll(() => page.evaluate(() => window.__navigation.calls().filter(call => call.command === "read_email").map(call => call.args))).toEqual([{ email: { app: "gmail", id: "18c1", account: null } }]);

  await page.keyboard.press("Escape");
  await expect(reader).toHaveCount(0);
  expect(errors).toEqual([]);
});

test("a place search from history draws its places on a map", async ({ page }) => {
  const errors = pageErrors(page);
  await page.route("https://tiles.openfreemap.org/**", route => route.fulfill({ json: { version: 8, sources: {}, layers: [] } }));
  const user = { role: "user", text: "Corner shops near me", at: 1, images: [], model: "", thinking: "" };
  const call = { kind: "tool", name: "open_maps", label: null, success: true, route: null, shown: null, file: null, images: [], products: null, cards: null, chart: null, agent: null, output: "", arguments: null };
  const map = { title: "Corner Shop", pins: [
    { label: "Corner Shop", latitude: 41.401, longitude: 2.2, address: "Main Street 5", distance_m: 111 },
    { label: "Corner Shop", latitude: 41.42, longitude: 2.2, address: "Exampletown", distance_m: 2224 },
  ] };
  // A call from before the server looked places up has no map.
  const steps = [{ ...call, map: null }, { ...call, map }, { kind: "text", html: "<p>The nearest is on Main Street.</p>" }];
  await openDesktop(page, { open_session: [user, { role: "assistant", steps, replies: [], model: "" }], session_agents: [], session_files: [], session_sources: [], list_apps: [], open_url: null });
  await page.evaluate(() => window.__navigation.open({ chat: { session: "chat-example" } }));

  const shown = page.locator(".oui-map");
  await expect(shown).toHaveCount(1);
  await expect(shown.locator(".maplibregl-canvas")).toBeVisible();
  await expect(shown.locator(".oui-map-pin")).toHaveCount(2);
  await expect(shown.locator(".oui-map-picked")).toContainText("Main Street 5 · 110 m");

  await shown.getByRole("button", { name: "Corner Shop (Exampletown · 2.2 km)" }).click();
  await expect(shown.locator(".oui-map-picked")).toContainText("Exampletown · 2.2 km");
  await shown.getByRole("button", { name: "Open in Maps" }).click();
  await expect.poll(() => page.evaluate(() => window.__navigation.calls().filter(call => call.command === "open_url").map(call => call.args))).toEqual([{ url: "https://maps.apple.com/?ll=41.420000,2.200000&q=Corner%20Shop" }]);
  expect(errors).toEqual([]);
});

test("a trip from history draws its legs on a map", async ({ page }) => {
  const errors = pageErrors(page);
  await page.route("https://tiles.openfreemap.org/**", route => route.fulfill({ json: { version: 8, sources: {}, layers: [] } }));
  const user = { role: "user", text: "How do I get to the island?", at: 1, images: [], model: "", thinking: "" };
  const none = { carrier: null, number: null, departs: null, arrives: null, arrives_days_later: null };
  const trip = {
    stops: [
      { label: "Tokyo", code: "HND", latitude: 35.55, longitude: 139.78 },
      { label: "Honolulu", code: "HNL", latitude: 21.32, longitude: -157.92 },
      { label: "Apia", code: null, latitude: -13.83, longitude: -171.77 },
      { label: "Tokyo", code: "HND", latitude: 35.55, longitude: 139.78 },
    ],
    legs: [
      { mode: "flight", carrier: "Example Air", number: "EX 12", departs: "22:05", arrives: "06:40", arrives_days_later: 1 },
      { ...none, mode: "ferry" },
      { ...none, mode: "flight", departs: "09:00" },
    ],
  };
  const call = { kind: "tool", name: "show_route", label: null, success: true, route: null, shown: null, file: null, images: [], products: null, cards: null, chart: null, map: null, trip, agent: null, output: "", arguments: null };
  await openDesktop(page, { open_session: [user, { role: "assistant", steps: [call, { kind: "text", html: "<p>Fly to Honolulu.</p>" }], replies: [], model: "" }], session_agents: [], session_files: [], session_sources: [], list_apps: [], open_url: null });
  await page.evaluate(() => window.__navigation.open({ chat: { session: "chat-example" } }));

  const shown = page.locator(".dtrip");
  await expect(shown.locator(".maplibregl-canvas")).toBeVisible();
  await expect(shown.locator(".oui-map-title")).toHaveText("Tokyo to Tokyo");
  await expect(shown.locator(".oui-map-pin")).toHaveCount(3);
  const legs = shown.getByRole("list", { name: "Legs" }).getByRole("listitem");
  await expect(legs).toHaveText(["Tokyo (HND) to Honolulu (HNL)Example Air EX 12 · 22:05 to 06:40 (+1 day)", "Honolulu (HNL) to Apia", "Apia to Tokyo (HND)leaves 09:00"]);
  await expect(legs.nth(0).getByRole("img", { name: "Flight" })).toBeVisible();

  // Over the Pacific, Honolulu is just east of Tokyo, not a world to the west.
  await expect.poll(async () => {
    const [tokyo, honolulu] = await Promise.all(["Tokyo (HND)", "Honolulu (HNL)"].map(name => shown.getByRole("button", { name, exact: true }).boundingBox()));
    return tokyo !== null && honolulu !== null && tokyo.x < honolulu.x;
  }).toBe(true);
  await shown.getByRole("button", { name: "Honolulu (HNL)", exact: true }).click();
  await shown.getByRole("button", { name: "Open in Maps" }).click();
  await expect.poll(() => page.evaluate(() => window.__navigation.calls().filter(call => call.command === "open_url").map(call => call.args))).toEqual([{ url: "https://maps.apple.com/?ll=21.320000,-157.920000&q=Honolulu%20(HNL)" }]);
  expect(errors).toEqual([]);
});

test("a place search with no location asks for it in the chat, then tries again", async ({ page }) => {
  const errors = pageErrors(page);
  const user = { role: "user", text: "Corner shops near me", at: 1, images: [], model: "", thinking: "" };
  const call = { kind: "tool", name: "open_maps", label: null, success: false, route: null, shown: null, file: null, images: [], products: null, cards: null, chart: null, map: null, agent: null, output: "", arguments: null };
  // Two calls that lacked it ask once.
  const steps = [{ ...call, name: "get_location", success: true }, call, { kind: "text", html: "<p>I need your location.</p>" }];
  await openDesktop(page, { open_session: [user, { role: "assistant", steps, replies: [], model: "" }], session_agents: [], session_files: [], session_sources: [], list_apps: [], location_sharing: false });
  await page.evaluate(() => window.__navigation.rejectOnce("set_location_sharing"));
  await page.evaluate(() => window.__navigation.open({ chat: { session: "chat-example" } }));

  const ask = page.getByRole("group", { name: "Location" });
  await expect(ask).toHaveCount(1);
  await ask.getByRole("button", { name: "Allow location" }).click();
  await expect(ask.getByRole("alert")).toBeVisible();

  await ask.getByRole("button", { name: "Allow location" }).click();
  await expect(ask).toHaveCount(0);
  await expect(page.getByText("I allowed location. Try again.")).toBeVisible();
  expect(errors).toEqual([]);
});

test("a computer does not ask for the location", async ({ page }) => {
  const user = { role: "user", text: "Where am I?", at: 1, images: [], model: "", thinking: "" };
  const call = { kind: "tool", name: "get_location", label: null, success: true, route: null, shown: null, file: null, images: [], products: null, cards: null, chart: null, map: null, agent: null, output: "", arguments: null };
  await openDesktop(page, { open_session: [user, { role: "assistant", steps: [call, { kind: "text", html: "<p>I do not know.</p>" }], replies: [], model: "" }], session_agents: [], session_files: [], session_sources: [], list_apps: [], location_sharing: null });
  await page.evaluate(() => window.__navigation.open({ chat: { session: "chat-example" } }));

  await expect(page.getByText("I do not know.")).toBeVisible();
  await expect.poll(() => page.evaluate(() => window.__navigation.calls().some(call => call.command === "location_sharing"))).toBe(true);
  await expect(page.getByRole("button", { name: "Allow location" })).toHaveCount(0);
});

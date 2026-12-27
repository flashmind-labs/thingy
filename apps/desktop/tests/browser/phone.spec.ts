import { expect, test, type Page } from "@playwright/test";
import { openDesktop, PHONES } from "./harness.ts";

// On a phone nothing shows that a browser draws the app. These look at every page and popup,
// so a new one is held to the same.

const now = Date.now();
const linked = { link: "linked", signed_out: false, server: true, live: false, session: null };
const bot = { id: "bot-one", name: "Example bot", description: "Helps", instructions: "", avatar_color: "blue", model: null, thinking: null, tools: null, skills: null, created_at: now, updated_at: now };
const cron = { id: "cron-one", label: "Morning brief", prompt: "Say hello", schedule: "0 8 * * *", description: "Every day at 8", enabled: true, next_run: now + 1e6, last_run: null, one_shot: false };
const reply = '<p>Here is <a href="https://example.com">a link</a> and some code.</p><pre class="dcode"><code>npm test</code></pre><pre><code class="language-svg">&lt;svg viewBox="0 0 120 60"&gt;&lt;rect width="120" height="60" fill="#5e6ad2"/&gt;&lt;/svg&gt;</code></pre>';
const history = [
  { role: "user", text: "First question", at: 1, images: [], model: "", thinking: "" }, { role: "assistant", steps: [{ kind: "text", html: reply }], replies: [], model: "" },
  { role: "user", text: "Second question", at: 2, images: [], model: "", thinking: "" }, { role: "assistant", steps: [{ kind: "text", html: "<p>Another answer.</p>" }], replies: ["Tell me more"], model: "" },
];
const voice = (id: string) => ({ id, name: id, live: false, suggested: true, languages: 60, more_languages: false, released: null, voices: ["george"], blocked: null });
const VOICE_MODELS = {
  can_change: true, input: { model: "vendor/hears", name: "Hears", default_name: "Hears", picked: false, voice: null }, speech: { model: "vendor/speaks", name: "Speaks", default_name: "Speaks", picked: false, voice: "george" },
  input_choices: [voice("vendor/hears")], speech_choices: [voice("vendor/speaks")],
};
const APP = {
  status: linked,
  settings: { name: "build-box", version: "0.1", autostart: false, notice_voice: "off", send_on_pause: false },
  list_sessions: [{ id: "chat-one", title: "Example chat", pinned: true, updated_at: now }, { id: "chat-two", title: "Other chat", pinned: false, updated_at: now - 1000 }, { id: "chat-bot", title: "Bot chat", pinned: false, bot_id: "bot-one", updated_at: now - 2000 }],
  open_session: history, session_agents: [], session_files: [], session_sources: [], list_bots: [bot], list_crons: [cron], list_grants: [], list_devices: { devices: [], server: "answered" },
  list_memories: [{ id: "memory-one", content: "Likes tea", category: "General", source: "user", updated: "2026-01-01", valid_from: null, valid_until: null, quote: null }], list_memory_scopes: [], list_memory_reads: [],
  list_skills: [{ id: "skill-one", name: "weekly-report", description: "Writes the weekly report", body: "Steps", enabled: true, uses: 3, last_used: null, retired_at: null, source: "user" }],
  list_apps: [{ slug: "fastmail", name: "Fastmail", description: "Mail", logo_url: null, connected: true, configured: true, kind: "fastmail" }], list_mcp_servers: [], list_app_accounts: [], app_permissions: { level: "ask", actions: [] },
  center_palette_index: { chats: [{ kind: "chat", id: "chat-one", title: "Example chat", detail: "", updated_at: now, keys: ["example chat"] }], memories: [], routines: [] }, center_find_text: [],
  alerts_list: [{ session_id: "alert", at: 5, title: "Alert", text: "Details", source: "assistant", read: false }],
};

const menuButton = (page: Page) => page.locator(".cc-menu-btn");
async function openApp(page: Page, responses: Record<string, unknown> = {}) {
  await openDesktop(page, { ...APP, ...responses }, "simple");
  await page.evaluate(() => window.__navigation.open({ chat: { session: "chat-one" } }));
  await expect(page.locator(".dreplytext").first()).toBeVisible();
}
/// Shows the sidebar, a drawer that opens from Home: in a chat the same button goes back there.
async function openSide(page: Page) {
  await page.getByRole("button", { name: "Back", exact: true }).tap();
  await expect(menuButton(page)).toHaveAccessibleName("Menu");
  await menuButton(page).tap();
  await expect(page.locator("#side .cc-chat").first()).toBeInViewport();
}
/// Shows Settings: the list of its pages, or the page `section` names.
async function openSettings(page: Page, section: RegExp | null = null) {
  await openSide(page);
  await page.locator("#side").getByRole("button", { name: "Settings", exact: true }).tap();
  const settings = page.getByRole("dialog", { name: "Settings" });
  await expect(settings).toBeVisible();
  if (section === null) return;

  await settings.getByRole("button", { name: section }).first().tap();
  await expect(settings.locator(".dset-mroot")).toHaveCount(0);
}

interface Control { name: string; width: number; height: number; opacity: number }
/// Every control a finger can reach on screen, or in the menu over it, with the size that takes its tap.
const controls = (page: Page) => page.evaluate(() => {
  const found: Control[] = [];
  for (const el of (document.querySelector(".cc-menu") ?? document).querySelectorAll<HTMLElement>("button, [role=menuitem], [role=button], [role=tab], [role=option], a[href], summary")) {
    const box = el.getBoundingClientRect(), x = box.x + box.width / 2, y = box.y + box.height / 2;
    if (!box.width || !box.height || x < 0 || y < 0 || x > innerWidth || y > innerHeight) continue;
    // The rest of a row the screen's end cuts scrolls into view.
    if (box.bottom > innerHeight) continue;
    const at = document.elementFromPoint(x, y);
    if (!at || !el.contains(at) || (at !== el && at.closest("button, a[href], [role=button]") !== el)) continue;

    let opacity = 1;
    for (let up: Element | null = el; up; up = up.parentElement) opacity *= Number(getComputedStyle(up).opacity);
    let left = x, right = x, top = y, bottom = y;
    const mine = (px: number, py: number) => { const hit = document.elementFromPoint(px, py); return !!hit && el.contains(hit); };
    while (left > 0 && mine(left - 1, y)) left--;
    while (right < innerWidth && mine(right + 1, y)) right++;
    while (top > 0 && mine(x, top - 1)) top--;
    while (bottom < innerHeight && mine(x, bottom + 1)) bottom++;
    found.push({ name: `${el.localName}.${el.className} "${(el.getAttribute("aria-label") ?? el.textContent ?? "").trim().slice(0, 30)}"`, width: right - left + 1, height: bottom - top + 1, opacity });
  }
  return found;
});

/// What the screen's right edge cuts off, leaving out what scrolls sideways.
const cutOff = (page: Page) => page.evaluate(() => [...document.querySelectorAll<HTMLElement>("button, input, textarea, select, [role=dialog], [role=listbox], h1, h2")].filter(el => {
  const box = el.getBoundingClientRect();
  if (!box.width || box.left >= innerWidth || box.right <= innerWidth + 1) return false;
  for (let up = el.parentElement; up; up = up.parentElement) if (/auto|scroll/.test(getComputedStyle(up).overflowX) && up.scrollWidth > up.clientWidth) return false;
  return true;
}).map(el => `${el.localName}.${el.className} to ${Math.round(el.getBoundingClientRect().right)}`));

/// Every place to look at: how to get there from the chat.
const PLACES: Record<string, (page: Page) => Promise<unknown>> = {
  "chat": async () => {},
  "tapped reply": page => page.locator(".dreplytext p").last().tap(),
  "sidebar": openSide,
  "chat menu": async page => { await openSide(page); await page.locator("#side .cc-chat .open").first().click({ button: "right" }); await expect(page.locator(".cc-menu")).toBeVisible(); },
  "notifications": page => page.getByRole("button", { name: /Notifications/ }).tap(),
  "search": async page => { await openSide(page); await page.locator("#side").getByRole("button", { name: /^Search/ }).first().tap(); },
  ...Object.fromEntries((["chats", "memories", "routines", "skills", "apps", "profile"] as const).map(view => [view, (page: Page) => page.evaluate(to => window.__navigation.open(to), view)])),
  "settings": page => openSettings(page),
  ...Object.fromEntries(["Usage", "Voice", "Appearance", "Apps"].map(name => [`settings ${name}`, (page: Page) => openSettings(page, new RegExp(`^${name}`))])),
};

for (const [phone, use] of Object.entries(PHONES)) test.describe(`on ${phone}`, () => {
  test.use(use);

  for (const [place, reach] of Object.entries(PLACES)) test(`${place}: nothing is cut off, takes a tap unseen or is too small for one`, async ({ page }) => {
    await openApp(page);
    await reach(page);
    await page.waitForTimeout(400);
    if (process.env.SHOTS) await page.screenshot({ path: `${process.env.SHOTS}/${phone.replace(/ /g, "-")}-${place.replace(/ /g, "-")}.png` });
    const all = await controls(page);
    expect(all.length).toBeGreaterThan(0);
    expect.soft(await cutOff(page)).toEqual([]);
    expect.soft(all.filter(c => c.opacity < .2).map(c => c.name)).toEqual([]);
    expect.soft(all.filter(c => (c.width < 32 || c.height < 32) && !c.name.startsWith("a.")).map(c => `${c.name} ${c.width}x${c.height}`)).toEqual([]);
  });

  /// A popup, how it opens, and what stays under it.
  const POPUPS: Record<string, { open(page: Page): Promise<unknown>; popup: string; under: string }> = {
    "a chat's menu": { open: PLACES["chat menu"], popup: ".cc-menu", under: "#side .cc-chat" },
    "the search": { open: PLACES.search, popup: ".cc-pal", under: "#ask" },
    "the notifications": { open: PLACES.notifications, popup: ".nt-pop", under: ".dreplytext" },
    "Settings": { open: PLACES.settings, popup: ".cc-set", under: "#ask" },
    "a question before deleting": {
      open: async page => { await PLACES["chat menu"](page); await page.locator(".cc-menu").getByText("Delete…").tap(); }, popup: ".am-sheet", under: "#side .cc-chat",
    },
    "a list of choices": {
      open: async page => { await openSettings(page, /^Voice/); await page.locator("#voice-model-input").tap(); }, popup: ".dcombo-panel", under: ".cc-set",
    },
    "a drawing": { open: page => page.locator('.dreplytext iframe[title="SVG drawing"]').contentFrame().getByRole("button", { name: "Expand" }).tap(), popup: "dialog", under: ".dreplytext" },
  };
  for (const [name, { open, popup, under }] of Object.entries(POPUPS)) test(`Back closes ${name} and nothing under it`, async ({ page }) => {
    await openApp(page, { voice_models: VOICE_MODELS });
    await open(page);
    await expect(page.locator(popup)).toBeVisible();
    const chat = await page.locator(".cc-top h2").textContent();

    // The search opens its keyboard, which Back drops before anything closes.
    if (name === "the search") {
      await page.goBack();
      await expect(page.locator(`${popup} input`)).not.toBeFocused();
      await expect(page.locator(popup)).toBeVisible();
    }

    await page.goBack();
    await expect(page.locator(popup)).toHaveCount(0);
    await expect(page.locator(under).first()).toBeVisible();
    expect(await page.locator(".cc-top h2").textContent()).toBe(chat);
  });

  test("Back goes from a page of Settings to the list, then closes it", async ({ page }) => {
    await openApp(page);
    await openSettings(page, /^Appearance/);
    await page.goBack();
    await expect(page.locator(".dset-mroot")).toBeVisible();
    await page.goBack();
    await expect(page.locator(".cc-set")).toHaveCount(0);
    await expect(page.locator("#ask")).toBeVisible();
  });

  test("the header's Back goes from a chat to Home and stays in the app", async ({ page }) => {
    await openApp(page);
    await page.getByRole("button", { name: "Back", exact: true }).tap();
    await expect(menuButton(page)).toHaveAccessibleName("Menu");
    await page.waitForTimeout(300);
    expect(page.url()).toBe("https://app.test/center.html");
    await expect(page.locator("#ask")).toBeVisible();
  });

  test("the usage pill, pin and archive leave their room to the title in a chat", async ({ page }) => {
    await openApp(page, { credits: { remaining: 9, used: 91, total: 100, elevenlabs: { used: 2500, limit: 40000, resets_at: null, tier: "starter" } } });
    const pill = page.locator(".cr-pill"), title = page.locator(".cc-top h2");
    await page.getByRole("button", { name: "Back", exact: true }).tap();
    await expect(pill).toBeVisible();

    await page.evaluate(() => window.__navigation.open({ chat: { session: "chat-one" } }));
    await expect(title).toHaveText("Example chat");
    await expect(pill).toHaveCount(0);
    await expect(page.locator(".cc-top").getByRole("button", { name: /^(Pin to top|Unpin|Archive|Restore)$/ })).toHaveCount(0);
    expect(await title.evaluate(el => el.scrollWidth <= el.clientWidth)).toBe(true);
    if (process.env.SHOTS) await page.screenshot({ path: `${process.env.SHOTS}/${phone.replace(/ /g, "-")}-no-usage.png` });

    await page.getByRole("button", { name: "Back", exact: true }).tap();
    await expect(pill).toBeVisible();
  });

  test("the keyboard opens only for a tap on the prompt, and Back or a closed keyboard leaves it", async ({ page }) => {
    await openApp(page);
    const ask = page.locator("#ask"), title = page.locator(".cc-top h2");
    await expect(ask).not.toBeFocused();

    // Back drops the keyboard and stays in the chat.
    await ask.tap();
    const chat = await title.textContent();
    await page.goBack();
    await expect(ask).not.toBeFocused();
    await expect(title).toHaveText(chat ?? "");

    // Android closed the keyboard itself: the page grows back.
    const size = page.viewportSize()!;
    await ask.tap();
    await page.setViewportSize({ width: size.width, height: size.height - 300 });
    await expect(ask).toBeFocused();
    await page.setViewportSize(size);
    await expect(ask).not.toBeFocused();

    // Another chat from the drawer, while typing.
    await ask.tap();
    await page.evaluate(() => window.__navigation.open({ chat: { session: "chat-two" } }));
    await expect(title).toHaveText("Other chat");
    await expect(ask).not.toBeFocused();
  });

  test("a tap leaves nothing hovered, ringed or selected", async ({ page }) => {
    await openApp(page);
    const bell = page.locator(".nt-bell"), look = () => bell.evaluate(el => { const s = getComputedStyle(el); return [s.backgroundColor, s.color, s.outlineStyle, s.boxShadow]; });
    const before = await look();
    await page.locator("#ask").tap();
    await bell.tap();
    await bell.tap();
    await expect(page.locator(".nt-pop")).toHaveCount(0);
    await expect.poll(look).toEqual(before);

    // No rule in any stylesheet can match a hover.
    expect(await page.evaluate(() => {
      const left: string[] = [];
      const walk = (rules: CSSRuleList) => { for (const rule of rules) { if (rule instanceof CSSStyleRule && rule.selectorText.includes(":hover")) left.push(rule.selectorText); if (rule instanceof CSSGroupingRule) walk(rule.cssRules); } };
      for (const sheet of document.styleSheets) walk(sheet.cssRules);
      return left;
    })).toEqual([]);

    // A keyboard's Tab still rings.
    await page.locator(".cc-top").evaluate(() => document.querySelector<HTMLElement>(".nt-bell")?.focus());
    await page.keyboard.press("Shift+Tab");
    expect(await page.evaluate(() => { const at = document.activeElement; return at ? getComputedStyle(at).outlineStyle : null; })).not.toBe("none");
  });

  for (const view of ["chats", "memories", "routines", "skills", "apps"] as const) test(`${view} opens without the keyboard`, async ({ page }) => {
    await openApp(page);
    await PLACES[view](page);
    await page.waitForTimeout(300);
    expect(await page.evaluate(() => document.activeElement?.localName)).not.toMatch(/input|textarea/);
  });
});

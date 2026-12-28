import { expect, test, type Page } from "@playwright/test";
import { actsOf, browserSays, openDesktop, PHONES } from "./harness.ts";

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
/// Shows the sidebar: Back in a chat opens it, over Home.
async function openSide(page: Page) {
  await page.getByRole("button", { name: "Back", exact: true }).tap();
  await expect(menuButton(page)).toHaveAccessibleName("Menu");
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

  /// The ways back from a chat: the system's gesture, a swipe over the chat and the header's arrow.
  const BACKS: Record<string, (page: Page) => Promise<unknown>> = {
    "the system's Back": page => page.goBack(),
    "a swipe right": page => page.locator("#pane-box").evaluate(el => {
      const send = (type: string, x: number) => el.dispatchEvent(Object.assign(new Event(type, { bubbles: true, cancelable: true }), { touches: type === "touchend" ? [] : [{ clientX: x, clientY: 300 }] }));
      send("touchstart", 60); send("touchmove", 160); send("touchmove", 260); send("touchend", 260);
    }),
    "the header's Back": page => page.getByRole("button", { name: "Back", exact: true }).tap(),
  };
  for (const [name, back] of Object.entries(BACKS)) test(`${name} goes from a chat to the list of chats, then Home, and stays in the app`, async ({ page }) => {
    await openApp(page);
    await back(page);
    await expect(page.locator("#side .cc-chat").first()).toBeInViewport();
    await expect(menuButton(page)).toHaveAccessibleName("Menu");

    await expect.poll(() => page.evaluate(() => (window.history.state as { thingyBack?: boolean } | null)?.thingyBack)).toBe(true);
    await page.goBack();
    await expect(page.locator("#side .cc-chat").first()).not.toBeInViewport();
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

  test("the assistant's browser fills the screen, and takes a finger and the keyboard", async ({ page }) => {
    await openApp(page, { browser_field: "password" });
    const globe = page.getByRole("button", { name: "Thingy's browser" }), panel = page.locator("#side-panel"), keys = panel.getByLabel("Type in the page");
    await globe.tap();
    const { width, height } = page.viewportSize()!;
    await expect.poll(async () => (await panel.boundingBox())?.width).toBe(width);
    await browserSays(page, { kind: "page", url: "https://example.com/login" });

    // The page takes the screen's own width, so it shows its phone layout.
    await expect.poll(async () => (await actsOf(page, "size")).at(-1)?.width).toBe(width);
    /// Answers the last size asked for with a picture of the page, at double size as the server's are.
    const picture = async (seq: number) => {
      const tall = Number((await actsOf(page, "size")).at(-1)!.height);
      const jpeg = await page.evaluate(([w, h]) => {
        const canvas = document.createElement("canvas");
        canvas.width = w * 2; canvas.height = h * 2;
        canvas.getContext("2d")!.fillRect(0, h, w * 2, h);
        return canvas.toDataURL("image/jpeg").split(",")[1];
      }, [width, tall]);
      await browserSays(page, { kind: "frame", seq, jpeg, width, height: tall });
      return tall;
    };
    // The bar over the page comes with the first picture, and leaves the page less room.
    const first = await picture(1);
    await expect.poll(async () => Number((await actsOf(page, "size")).at(-1)!.height)).toBeLessThan(first);
    const tall = await picture(2);
    const shown = panel.getByRole("img", { name: "The page in the assistant's browser" });
    await expect.poll(async () => (await shown.boundingBox())?.width).toBe(width);
    await panel.getByRole("button", { name: "Take over" }).tap();
    await browserSays(page, { kind: "control", user: true });
    await expect(keys).not.toBeFocused();

    // A drag scrolls the page and clicks nothing.
    const box = (await shown.boundingBox())!;
    const touch = await page.context().newCDPSession(page);
    const finger = (type: "touchStart" | "touchMove" | "touchEnd", y: number) => touch.send("Input.dispatchTouchEvent", { type, touchPoints: type === "touchEnd" ? [] : [{ x: 100, y }] });
    await finger("touchStart", box.y + 300);
    for (const by of [40, 80, 120]) await finger("touchMove", box.y + 300 - by);
    await finger("touchEnd", 0);
    await expect.poll(async () => (await actsOf(page, "wheel")).reduce((sum, act) => sum + Number(act.dy), 0)).toBeGreaterThanOrEqual(119);
    expect(await actsOf(page, "pointer_down")).toEqual([]);

    // A tap low on the page clicks there and opens the keyboard for the password it is in.
    const low = tall - 40;
    await shown.tap({ position: { x: 50, y: low } });
    await expect(keys).toBeFocused();
    await expect(keys).toHaveAttribute("type", "password");
    const [down] = await actsOf(page, "pointer_down");
    expect(Math.abs(Number(down.x) - 50) + Math.abs(Number(down.y) - low)).toBeLessThan(4);

    // The keyboard covers the page: it keeps its layout, and what was tapped stays in sight.
    const sizes = (await actsOf(page, "size")).length;
    await page.setViewportSize({ width, height: height - 300 });
    await expect.poll(async () => { const at = (await shown.boundingBox())!; return at.y + low < height - 300 && Math.round(at.width) === width; }).toBe(true);
    if (process.env.SHOTS) await page.screenshot({ path: `${process.env.SHOTS}/${phone.replace(/ /g, "-")}-browser.png` });

    // A phone's keyboard rewrites the word it guesses, and tells no keys.
    await keys.evaluate((el: HTMLInputElement) => {
      const says = (value: string) => { el.value = value; el.dispatchEvent(new InputEvent("input", { bubbles: true, isComposing: true })); };
      const before = el.value;
      for (const word of ["t", "te", "teh", "the "]) says(before + word);
      says(before.slice(1));
    });
    const typed = (await actsOf(page, "text", "key_down")).map(act => act.kind === "text" ? act.text : act.key);
    expect(typed).toEqual(["t", "e", "h", "Backspace", "Backspace", "he ", ...Array(5).fill("Backspace")]);
    expect((await actsOf(page, "size")).length).toBe(sizes);

    // Back drops the keyboard, then the browser, and stays in the chat.
    await page.goBack();
    await expect(keys).not.toBeFocused();
    await page.setViewportSize({ width, height });
    await expect(panel).toBeVisible();
    await page.goBack();
    await expect(panel).toHaveCount(0);
    await expect(page.locator(".cc-top h2")).toHaveText("Example chat");

    // Home has no page to show.
    await page.getByRole("button", { name: "Back", exact: true }).tap();
    await expect(globe).toBeHidden();
  });

  test("the browser opens by itself, but never over a message being written unless to sign in", async ({ page }) => {
    await openApp(page);
    const ask = page.locator("#ask"), panel = page.locator("#side-panel");
    await ask.fill("Download my invoice");
    await page.getByRole("button", { name: "Send", exact: true }).tap();
    await expect.poll(() => page.evaluate(() => window.__navigation.calls().filter(c => c.command === "send_prompt").length)).toBe(1);
    const runs = (event: Record<string, unknown>) => page.evaluate(sent => {
      const channel = window.__navigation.calls().filter(c => c.command === "send_prompt").at(-1)?.args.onEvent;
      if (typeof channel !== "object" || channel === null || !("onmessage" in channel) || typeof channel.onmessage !== "function") throw new Error("no run channel");
      channel.onmessage(sent);
    }, event);
    await runs({ kind: "started", run_id: "run-one", session_id: "chat-one" });
    const step = (call_id: string, name: string) => runs({ kind: "tool_started", call_id, name, description: name, parent: null });

    await ask.fill("And the");
    await step("c1", "browser_open");
    await expect(panel).toHaveCount(0);
    await ask.fill("");
    await step("c2", "browser_click");
    await expect(panel).toContainText("Browser");
    await expect(ask).not.toBeFocused();
    await page.goBack();
    await expect(panel).toHaveCount(0);

    await ask.fill("And the");
    await step("c3", "browser_sign_in");
    await expect(panel).toContainText("Browser");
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

  test("dictation can move to a phone that writes speech itself, once its language is there", async ({ page }) => {
    const languages = (spanish: boolean) => [{ language: "en-US", installed: true }, { language: "es-ES", installed: spanish }];
    const picks = () => page.evaluate(() => window.__navigation.calls().filter(call => call.command === "set_phone_dictation").map(call => call.args.language));
    await openApp(page, { phone_dictation: { language: null, languages: languages(false) }, download_speech_language: false, set_phone_dictation: null });
    await openSettings(page, /Voice/);
    const field = page.locator("#phoneDictation"), row = page.locator(".dtoggle", { has: field });
    const pick = async (name: string) => { await field.tap(); await page.getByRole("option", { name }).tap(); };
    await expect(field).toHaveText("Your server");
    await field.tap();
    await expect(page.getByRole("option")).toHaveText(["Your server", "English (United States)", "Spanish (Spain)"]);
    await field.tap();

    // A language the phone puts off downloading changes nothing yet.
    await pick("Spanish (Spain)");
    await expect(row).toContainText("This phone will download Spanish (Spain) when it can");
    await expect(field).toHaveText("Your server");
    expect(await picks()).toEqual([]);

    // Another pick wins over a download that has not ended.
    await page.evaluate(value => { window.__navigation.respond("download_speech_language", true); window.__navigation.hold("download_speech_language"); window.__navigation.respond("phone_dictation", value); }, { language: "en-US", languages: languages(false) });
    await pick("Spanish (Spain)");
    await expect(row).toContainText("Getting Spanish (Spain) ready on this phone");
    await pick("English (United States)");
    await expect(field).toHaveText("English (United States)");
    await expect(row).toContainText("The sound stays on it.");
    await page.evaluate(() => window.__navigation.release("download_speech_language"));
    expect(await picks()).toEqual(["en-US"]);

    // One that ends is used at once.
    await page.evaluate(value => window.__navigation.respond("phone_dictation", value), { language: "es-ES", languages: languages(true) });
    await pick("Spanish (Spain)");
    await expect(field).toHaveText("Spanish (Spain)");
    expect(await picks()).toEqual(["en-US", "es-ES"]);
  });

  test("a phone that cannot write speech itself has no dictation setting", async ({ page }) => {
    await openApp(page, { phone_dictation: null });
    await openSettings(page, /Voice/);
    await expect(page.getByRole("dialog", { name: "Settings" }).getByText("Voice notes")).toBeVisible();
    await expect(page.locator("#phoneDictation")).toHaveCount(0);
  });

  for (const view of ["chats", "memories", "routines", "skills", "apps"] as const) test(`${view} opens without the keyboard`, async ({ page }) => {
    await openApp(page);
    await PLACES[view](page);
    await page.waitForTimeout(300);
    expect(await page.evaluate(() => document.activeElement?.localName)).not.toMatch(/input|textarea/);
  });
});

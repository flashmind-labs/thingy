import { expect, test, type Locator } from "@playwright/test";
import { openDesktop } from "./harness.ts";

/// Picks a page in the Settings sheet's left pane.
const goTo = (settings: Locator, name: string) => settings.getByRole("navigation", { name: "Settings pages" }).getByRole("button", { name, exact: true }).click();

const responses = { settings: { name: "build-box", version: "0.1", autostart: false, notice_voice: "off", send_on_pause: false }, list_devices: { devices: [], server: "answered" } };
const liveStatus = { link: "linked", signed_out: false, server: true, live: true, session: null };
test("general settings retain focus on refresh", async ({ page }) => {
  await openDesktop(page, responses);
  await page.locator("#side").getByRole("button", { name: "Settings", exact: true }).click();
  const settings = page.getByRole("dialog", { name: "Settings" });
  const launch = settings.getByRole("switch", { name: "Launch at login" });
  await expect(launch).toBeEnabled();
  await launch.focus();
  await launch.evaluate(el => Reflect.set(window, "launchToggle", el));
  const reads = await page.evaluate(() => window.__navigation.calls().filter(call => call.command === "settings").length);
  await page.evaluate(() => window.__navigation.emit("link-state", "linked"));
  await expect.poll(() => page.evaluate(() => window.__navigation.calls().filter(call => call.command === "settings").length)).toBeGreaterThan(reads);
  expect(await launch.evaluate(el => el === Reflect.get(window, "launchToggle") && document.activeElement === el)).toBe(true);
});

test("voice, pause and autostart controls send the expected settings", async ({ page }) => {
  const current = responses.settings;
  await openDesktop(page, { ...responses, status: liveStatus });
  await page.locator("#side").getByRole("button", { name: "Settings", exact: true }).click();
  const settings = page.getByRole("dialog", { name: "Settings" });
  const launch = settings.getByRole("switch", { name: "Launch at login" });
  await page.evaluate(value => window.__navigation.respond("settings", value), { ...current, autostart: true });
  await launch.click();
  await expect.poll(() => page.evaluate(() => window.__navigation.calls().some(call => call.command === "set_autostart" && call.args.enabled === true))).toBe(true);
  await expect(launch).toHaveAttribute("aria-checked", "true");
  await goTo(settings, "Voice");
  await page.evaluate(value => window.__navigation.respond("settings", value), { ...current, autostart: true, notice_voice: "ask" });
  await settings.getByRole("radio", { name: "Ask first" }).click();
  await expect.poll(() => page.evaluate(() => window.__navigation.calls().some(call => call.command === "set_notice_voice" && call.args.choice === "ask"))).toBe(true);
  await expect(settings.getByRole("radio", { name: "Ask first" })).toHaveAttribute("aria-checked", "true");
  await page.evaluate(value => window.__navigation.respond("settings", value), { ...current, autostart: true, notice_voice: "ask", send_on_pause: true });
  await settings.getByRole("radio", { name: "Send when I stop talking" }).click();
  await expect.poll(() => page.evaluate(() => window.__navigation.calls().some(call => call.command === "set_send_on_pause" && call.args.enabled === true))).toBe(true);
  await expect(settings.getByRole("radio", { name: "Send when I stop talking" })).toHaveAttribute("aria-checked", "true");
});

test("the pause before sending is a choice shown only while pauses send", async ({ page }) => {
  const pausing = { ...responses.settings, send_on_pause: true };
  await openDesktop(page, { ...responses, status: liveStatus, settings: pausing });
  await page.locator("#side").getByRole("button", { name: "Settings", exact: true }).click();
  const settings = page.getByRole("dialog", { name: "Settings" });
  await goTo(settings, "Voice");
  // Settings from before the choice existed read as one second.
  await expect(settings.getByRole("radio", { name: "1 s" })).toHaveAttribute("aria-checked", "true");
  await page.evaluate(value => window.__navigation.respond("settings", value), { ...pausing, pause_length: "short" });
  await settings.getByRole("radio", { name: "0.6 s" }).click();
  await expect.poll(() => page.evaluate(() => window.__navigation.calls().some(call => call.command === "set_pause_length" && call.args.length === "short"))).toBe(true);
  await expect(settings.getByRole("radio", { name: "0.6 s" })).toHaveAttribute("aria-checked", "true");

  await page.evaluate(value => window.__navigation.respond("settings", value), { ...pausing, send_on_pause: false });
  await settings.getByRole("radio", { name: "Wait until I say “send”" }).click();
  await expect(settings.getByRole("radio", { name: "0.6 s" })).toHaveCount(0);
});

test("the live engine is picked from what the server offers, and one it lacks says what it needs", async ({ page }) => {
  const engines = [
    { engine: "eleven_labs", name: "ElevenLabs + server model", configured: true, hint: "" },
    { engine: "openai_realtime", name: "OpenAI Realtime", configured: false, hint: "Needs an OpenAI key on the server" },
  ];
  await openDesktop(page, { ...responses, status: liveStatus, live_engines: engines });
  await page.locator("#side").getByRole("button", { name: "Settings", exact: true }).click();
  const settings = page.getByRole("dialog", { name: "Settings" });
  await goTo(settings, "Voice");
  const eleven = settings.getByRole("radio", { name: "ElevenLabs + server model" });
  const openai = settings.getByRole("radio", { name: /OpenAI Realtime/ });
  await expect(eleven).toHaveAttribute("aria-checked", "true");
  await expect(openai).toBeDisabled();
  await expect(openai).toHaveText(/needs an OpenAI key on the server/);

  const ready = [engines[0], { ...engines[1], configured: true, hint: "" }];
  await page.evaluate(value => window.__navigation.respond("live_engines", value), ready);
  await page.evaluate(value => window.__navigation.respond("settings", value), { ...responses.settings, live_engine: "openai_realtime" });
  await page.evaluate(() => window.__navigation.emit("link-state", "linked"));
  await expect(openai).toBeEnabled();
  await expect(openai).toHaveAttribute("aria-checked", "true");
});

test("commands and the screen switch apart, and the screen's options follow the screen", async ({ page }) => {
  const mac = { ...responses.settings, mac: true, mac_access: { commands: true, screen: true }, background: { on: false, bring_forward: true } };
  await openDesktop(page, { ...responses, settings: mac });
  await page.locator("#side").getByRole("button", { name: "Settings", exact: true }).click();
  const settings = page.getByRole("dialog", { name: "Settings" });
  await goTo(settings, "Computer");
  const commands = settings.getByRole("switch", { name: "Run commands and use files" });
  const screen = settings.getByRole("switch", { name: "See and control the screen" });
  const background = settings.getByRole("switch", { name: "Work in the background" });
  await expect(commands).toHaveAttribute("aria-checked", "true");
  await expect(screen).toHaveAttribute("aria-checked", "true");
  await expect(background).toBeVisible();

  await page.evaluate(value => window.__navigation.respond("settings", value), { ...mac, mac_access: { commands: true, screen: false } });
  await screen.click();
  await expect.poll(() => page.evaluate(() => window.__navigation.calls().some(call => call.command === "set_mac_access" && JSON.stringify(call.args.access) === JSON.stringify({ commands: true, screen: false })))).toBe(true);
  await expect(screen).toHaveAttribute("aria-checked", "false");
  await expect(commands).toHaveAttribute("aria-checked", "true");
  await expect(settings.getByText("Thingy cannot see the screen or use the mouse and keyboard")).toBeVisible();
  await expect(background).toHaveCount(0);

  await page.evaluate(value => window.__navigation.respond("settings", value), { ...mac, mac_access: { commands: false, screen: false } });
  await commands.click();
  await expect.poll(() => page.evaluate(() => window.__navigation.calls().some(call => call.command === "set_mac_access" && JSON.stringify(call.args.access) === JSON.stringify({ commands: false, screen: false })))).toBe(true);
  await expect(settings.getByText("Thingy cannot run commands or use files on this Mac")).toBeVisible();
});

test("a computer that is not a Mac has no switch for it", async ({ page }) => {
  await openDesktop(page, { ...responses, settings: { ...responses.settings, mac: false, mac_access: { commands: true, screen: true } } });
  await page.locator("#side").getByRole("button", { name: "Settings", exact: true }).click();
  const settings = page.getByRole("dialog", { name: "Settings" });
  await expect(settings.getByRole("switch", { name: "Launch at login" })).toBeVisible();
  await expect(settings.getByRole("button", { name: "Computer", exact: true })).toHaveCount(0);
  await expect(settings.getByRole("button", { name: "Privacy", exact: true })).toHaveCount(0);
  await expect(settings.getByRole("switch", { name: "Run commands and use files" })).toHaveCount(0);
  await expect(settings.getByRole("switch", { name: "See and control the screen" })).toHaveCount(0);
});

test("the switch to show the assistant on screen sends the choice", async ({ page }) => {
  const shown = { ...responses.settings, show_avatar: true };
  await openDesktop(page, { ...responses, settings: shown });
  await page.locator("#side").getByRole("button", { name: "Settings", exact: true }).click();
  const settings = page.getByRole("dialog", { name: "Settings" });
  const avatar = settings.getByRole("switch", { name: "Show the assistant on screen" });
  await expect(avatar).toHaveAttribute("aria-checked", "true");
  await page.evaluate(value => window.__navigation.respond("settings", value), { ...shown, show_avatar: false });
  await avatar.click();
  await expect.poll(() => page.evaluate(() => window.__navigation.calls().some(call => call.command === "set_show_avatar" && call.args.enabled === false))).toBe(true);
  await expect(avatar).toHaveAttribute("aria-checked", "false");
  await expect(settings.getByText("It only comes up while you talk or a message arrives")).toBeVisible();
});

test("the speaking language is a dropdown of Automatic or the languages picked, saved on the server", async ({ page }) => {
  const choices = [{ code: "eng", name: "English" }, { code: "spa", name: "Spanish" }, { code: "cat", name: "Catalan" }, { code: "nld", name: "Dutch" }, { code: "fra", name: "French" }, { code: "deu", name: "German" }];
  const automatic = { languages: [], automatic: [choices[1], choices[0], choices[3], choices[2]], choices };
  const english = { ...automatic, languages: ["eng"] };
  const sent = () => page.evaluate(() => window.__navigation.calls().filter(call => call.command === "set_speaking_languages").map(call => call.args));
  await openDesktop(page, { ...responses, speaking_languages: automatic, set_speaking_languages: english });
  await page.locator("#side").getByRole("button", { name: "Settings", exact: true }).click();
  const settings = page.getByRole("dialog", { name: "Settings" });
  await goTo(settings, "Voice");
  const field = settings.locator("#speakingLanguage");
  await expect(field).toHaveAccessibleName("Speaking language: Automatic");
  await expect(field).toHaveText("Automatic");
  await expect(settings.getByText("Automatic: Spanish, English, Dutch and Catalan, from what Thingy knows about you")).toBeVisible();

  // Opening lists Automatic first, checked, then the languages.
  await field.click();
  const search = settings.getByRole("combobox", { name: "Search languages" });
  await expect(search).toBeFocused();
  const list = settings.getByRole("listbox", { name: "Speaking language" });
  await expect(list).toHaveAttribute("aria-multiselectable", "true");
  await expect(list.getByRole("option")).toHaveText(["Automatic", "English", "Spanish", "Catalan", "Dutch", "French", "German"]);
  await expect(list.getByRole("option", { selected: true })).toHaveText("Automatic");

  await list.getByRole("option", { name: "English" }).click();
  await expect.poll(sent).toEqual([{ languages: ["eng"] }]);
  await expect(list.getByRole("option", { selected: true })).toHaveText("English");
  await expect(field).toHaveText("English");
  await expect(settings.getByText("Thingy hears only English and replies in it")).toBeVisible();

  // A second language joins the first, picked by search and the keyboard; the list stays open.
  await page.evaluate(value => window.__navigation.respond("set_speaking_languages", value), { ...automatic, languages: ["eng", "spa"] });
  await search.fill("spa");
  await expect(list.getByRole("option")).toHaveText(["Spanish"]);
  await search.press("Enter");
  await expect(field).toHaveText("English, Spanish");
  await expect(settings.getByText("Thingy listens only for English and Spanish, and replies in them")).toBeVisible();
  await search.fill("");
  await expect(list.getByRole("option", { selected: true })).toHaveText(["English", "Spanish"]);
  if (process.env.THINGY_SCREENS) await page.screenshot({ path: `${process.env.THINGY_SCREENS}/voice-language-dropdown.png` });

  // Automatic clears them; Escape closes and leaves focus on the field.
  await page.evaluate(value => window.__navigation.respond("set_speaking_languages", value), automatic);
  await list.getByRole("option", { name: "Automatic" }).click();
  await expect.poll(sent).toEqual([{ languages: ["eng"] }, { languages: ["eng", "spa"] }, { languages: [] }]);
  await expect(list.getByRole("option", { selected: true })).toHaveText("Automatic");
  await search.press("Escape");
  await expect(search).toHaveCount(0);
  await expect(field).toBeFocused();
  await expect(field).toHaveText("Automatic");
  await expect(settings).toBeVisible();

  // The keyboard opens it from the field, and arrows move to a language.
  await page.evaluate(value => window.__navigation.respond("set_speaking_languages", value), { ...automatic, languages: ["spa"] });
  await field.press("ArrowDown");
  await expect(search).toBeFocused();
  await search.press("ArrowDown");
  await search.press("ArrowDown");
  await search.press("Enter");
  await expect(field).toHaveText("Spanish");
});

test("a server without the speaking language setting shows none", async ({ page }) => {
  await openDesktop(page, responses);
  await page.locator("#side").getByRole("button", { name: "Settings", exact: true }).click();
  const settings = page.getByRole("dialog", { name: "Settings" });
  await goTo(settings, "Voice");
  await expect(settings.getByRole("radio", { name: "Off" })).toBeVisible();
  await expect(settings.locator("#speakingLanguage")).toHaveCount(0);
});

test("when live mode is off, Voice hides live-mode controls and keeps voice notes", async ({ page }) => {
  const engines = [
    { engine: "eleven_labs", name: "ElevenLabs + server model", configured: true, hint: "" },
    { engine: "openai_realtime", name: "OpenAI Realtime", configured: true, hint: "" },
  ];
  await openDesktop(page, { ...responses, live_engines: engines });
  await page.locator("#side").getByRole("button", { name: "Settings", exact: true }).click();
  const settings = page.getByRole("dialog", { name: "Settings" });
  await goTo(settings, "Voice");
  await expect(settings.getByRole("radio", { name: "Off" })).toBeVisible();
  await expect(settings.getByRole("radio", { name: "Send when I stop talking" })).toHaveCount(0);
  await expect(settings.getByRole("radio", { name: "ElevenLabs + server model" })).toHaveCount(0);
  await expect(settings.getByRole("switch", { name: "Speak replies" })).toHaveCount(0);
  await expect(settings.getByRole("switch", { name: "Voice sounds" })).toHaveCount(0);
});

test("the privacy shield has its own page with a compact list of blocked apps", async ({ page }) => {
  const shielded = { ...responses.settings, mac: true, mac_access: { commands: true, screen: true }, privacy: { on: true, blocked: ["Signal", "1Password"] } };
  await openDesktop(page, { ...responses, settings: shielded });
  await page.locator("#side").getByRole("button", { name: "Settings", exact: true }).click();
  const settings = page.getByRole("dialog", { name: "Settings" });
  await expect(settings.getByRole("switch", { name: "Privacy shield" })).toHaveCount(0);
  await goTo(settings, "Privacy");
  const blocked = settings.getByRole("list", { name: "Blocked apps" });
  await expect(blocked.getByRole("listitem")).toHaveText(["Signal×", "1Password×"]);

  await page.evaluate(value => window.__navigation.respond("settings", value), { ...shielded, privacy: { on: true, blocked: ["1Password"] } });
  await settings.getByRole("button", { name: "Unblock Signal" }).click();
  await expect.poll(() => page.evaluate(() => window.__navigation.calls().some(call => call.command === "set_privacy" && JSON.stringify(call.args.shield) === JSON.stringify({ on: true, blocked: ["1Password"] })))).toBe(true);
  await expect(blocked.getByRole("listitem")).toHaveText(["1Password×"]);

  await page.evaluate(value => window.__navigation.respond("settings", value), { ...shielded, privacy: { on: true, blocked: ["1Password", "Messages"] } });
  await settings.getByRole("textbox", { name: "Block an app" }).fill("Messages");
  await settings.getByRole("textbox", { name: "Block an app" }).press("Enter");
  await expect.poll(() => page.evaluate(() => window.__navigation.calls().some(call => call.command === "set_privacy" && JSON.stringify(call.args.shield) === JSON.stringify({ on: true, blocked: ["1Password", "Messages"] })))).toBe(true);
  await expect(blocked.getByRole("listitem")).toHaveText(["1Password×", "Messages×"]);
});

test("without the screen the privacy page points to Computer", async ({ page }) => {
  const off = { ...responses.settings, mac: true, mac_access: { commands: true, screen: false }, privacy: { on: true, blocked: [] } };
  await openDesktop(page, { ...responses, settings: off });
  await page.locator("#side").getByRole("button", { name: "Settings", exact: true }).click();
  const settings = page.getByRole("dialog", { name: "Settings" });
  await goTo(settings, "Privacy");
  await expect(settings.getByRole("switch", { name: "Privacy shield" })).toHaveCount(0);
  await settings.locator("#openComputer").click();
  await expect(settings.getByRole("switch", { name: "See and control the screen" })).toBeVisible();
});

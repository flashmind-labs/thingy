import { readFileSync } from "node:fs";
import { expect, test, type Page } from "@playwright/test";
import { openDesktop, pageErrors, PHONES, serveLocally } from "./harness.ts";

const phoneCsp: string = JSON.parse(readFileSync(new URL("../../../mobile/src-tauri/tauri.conf.json", import.meta.url), "utf8")).app.security.csp;

const linked = { link: "linked", signed_out: false, server: true, live: false, session: null };

/// Sends `event` down the channel the last `dictation_start` gave the native side.
async function hear(page: Page, event: Record<string, unknown>) {
  await page.evaluate(sent => {
    const call = window.__navigation.calls().filter(c => c.command === "dictation_start").at(-1);
    const channel = call?.args.onEvent;
    if (typeof channel !== "object" || channel === null || !("onmessage" in channel) || typeof channel.onmessage !== "function") throw new Error("no dictation channel");
    channel.onmessage(sent);
  }, event);
}

const calls = (page: Page, command: string) => page.evaluate(name => window.__navigation.calls().filter(c => c.command === name).length, command);

test("the mic button puts words in the prompt as they are heard, and Escape stops it", async ({ page }) => {
  await openDesktop(page, { status: linked, open_session: [], session_agents: [], session_files: [], session_sources: [] });
  await page.evaluate(() => window.__navigation.open({ chat: { session: "chat-example" } }));
  const ask = page.locator("#ask"), mic = page.getByRole("button", { name: "Dictate" });
  await ask.fill("Note:");
  await mic.click();
  await expect.poll(() => calls(page, "dictation_start")).toBe(1);
  await hear(page, { kind: "listening" });
  const listening = page.getByRole("button", { name: "Stop dictating" });
  await expect(listening).toHaveAttribute("aria-pressed", "true");
  await expect(listening).toHaveAttribute("data-phase", "listening");
  await hear(page, { kind: "level", level: 0.5 });
  await hear(page, { kind: "partial", text: "buy" });
  await expect(ask).toHaveValue("Note: buy");
  await hear(page, { kind: "words", text: "Buy milk." });
  await hear(page, { kind: "partial", text: " and eggs" });
  await expect(ask).toHaveValue("Note: Buy milk. and eggs");

  await ask.press("Escape");
  await expect.poll(() => calls(page, "dictation_stop")).toBe(1);
  await expect(page.locator("#micAsk")).toHaveAttribute("data-phase", "stopping");
  await hear(page, { kind: "words", text: " And eggs." });
  await hear(page, { kind: "done" });
  await expect(mic).toHaveAttribute("data-phase", "idle");
  await expect(ask).toHaveValue("Note: Buy milk. And eggs.");
  // The words stay for the user to edit and send.
  await ask.press("End");
  await ask.pressSequentially(" Thanks");
  await expect(ask).toHaveValue("Note: Buy milk. And eggs. Thanks");
  expect(await calls(page, "send_prompt")).toBe(0);
});

test.describe("on a phone", () => {
  test.use(PHONES["a phone"]);

  /// The sound the page sent to the native side so far, as 16-bit samples.
  const sent = (page: Page) => page.evaluate(() => window.__navigation.calls().filter(call => call.command === "dictation_audio").flatMap(call => {
    const bytes = Uint8Array.from(atob(String(call.args.pcm)), char => char.charCodeAt(0));
    return Array.from(new Int16Array(bytes.buffer));
  }));
  const microphoneOn = (page: Page) => page.evaluate(() => Reflect.get(window, "microphone")?.readyState === "live");

  let pages: Awaited<ReturnType<typeof serveLocally>>;
  test.beforeAll(async () => { pages = await serveLocally(phoneCsp); });
  test.afterAll(() => pages.stop());

  test.beforeEach(async ({ page }) => {
    // A microphone that hears a steady tone, or is refused. No whole number of its waves fits in a chunk, so a lost chunk cuts it.
    await page.addInitScript(() => {
      Object.defineProperty(navigator, "mediaDevices", { value: { async getUserMedia() {
        if (Reflect.get(window, "refuseMicrophone")) throw new DOMException("Denied", "NotAllowedError");
        const context = new AudioContext(), tone = context.createOscillator(), out = context.createMediaStreamDestination();
        tone.frequency.value = 1003;
        tone.connect(out);
        tone.start();
        Object.assign(window, { microphone: out.stream.getTracks()[0] });
        return out.stream;
      } } });
    });
    await openDesktop(page, { status: linked, open_session: [], session_agents: [], session_files: [], session_sources: [] }, "simple", phoneCsp, pages.origin);
    await page.evaluate(() => window.__navigation.open({ chat: { session: "chat-example" } }));
  });

  test("the mic button sends what the phone hears, and lets go of the microphone when it stops", async ({ page }) => {
    const errors = pageErrors(page);
    const ask = page.locator("#ask"), mic = page.getByRole("button", { name: "Dictate" });
    await mic.tap();
    await expect.poll(() => calls(page, "dictation_start")).toBe(1);
    await hear(page, { kind: "listening" });
    await expect.poll(async () => (await sent(page)).length).toBeGreaterThan(8000);

    // The tone crosses zero 2000 times a second at the rate the server takes.
    const samples = (await sent(page)).slice(3200, 8000);
    const crossings = samples.filter((sample, i) => i > 0 && (sample < 0) !== (samples[i - 1]! < 0)).length;
    expect(crossings / (samples.length / 16_000)).toBeGreaterThan(1900);
    expect(crossings / (samples.length / 16_000)).toBeLessThan(2100);
    expect(Math.max(...samples)).toBeGreaterThan(5000);

    await hear(page, { kind: "words", text: "Buy milk." });
    await page.getByRole("button", { name: "Stop dictating" }).tap();
    await expect.poll(() => calls(page, "dictation_stop")).toBe(1);
    expect(await microphoneOn(page)).toBe(false);
    // All the sound goes before the stop, which ends it.
    expect(await page.evaluate(() => window.__navigation.calls().filter(call => call.command.startsWith("dictation_")).at(-1)?.command)).toBe("dictation_stop");
    await hear(page, { kind: "done" });
    await expect(ask).toHaveValue("Buy milk.");

    // One the native side ends lets go of it too.
    await mic.tap();
    await expect.poll(() => calls(page, "dictation_start")).toBe(2);
    expect(await microphoneOn(page)).toBe(true);
    await hear(page, { kind: "failed", message: "Dictation stopped. Your words so far are kept." });
    await expect(mic).toHaveAttribute("data-phase", "idle");
    expect(await microphoneOn(page)).toBe(false);
    expect(errors).toEqual([]);
  });

  test("a page busy drawing loses none of the sound", async ({ page }) => {
    await page.getByRole("button", { name: "Dictate" }).tap();
    await expect.poll(() => calls(page, "dictation_start")).toBe(1);
    await hear(page, { kind: "listening" });
    await expect.poll(async () => (await sent(page)).length).toBeGreaterThan(8000);

    // Longer than a chunk of sound, as a long chat takes to draw on a phone.
    await page.evaluate(async () => {
      for (let i = 0; i < 2; i++) {
        const until = performance.now() + 700;
        while (performance.now() < until);
        await new Promise(resolve => setTimeout(resolve));
      }
    });
    const before = (await sent(page)).length;
    await expect.poll(async () => (await sent(page)).length).toBeGreaterThan(before + 4000);

    // Each sample of a steady tone follows from the two before it, unless sound between them was
    // lost. The tone itself starts unevenly, so its first samples do not count.
    const swing = 2 * Math.cos(2 * Math.PI * 1003 / 16_000);
    const samples = (await sent(page)).slice(8000);
    const cuts = samples.filter((sample, i) => i > 1 && Math.abs(sample - swing * samples[i - 1]! + samples[i - 2]!) > 2000);
    expect(cuts).toEqual([]);
  });

  test("a refused microphone says where to allow it", async ({ page }) => {
    await page.evaluate(() => Object.assign(window, { refuseMicrophone: true }));
    await page.getByRole("button", { name: "Dictate" }).tap();
    await expect(page.getByText("Allow the microphone for Thingy in your phone's settings, then try again.")).toBeVisible();
    expect(await calls(page, "dictation_start")).toBe(0);
  });
});

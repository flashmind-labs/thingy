import { readFileSync } from "node:fs";
import { expect, test, type Page } from "@playwright/test";
import { openDesktop, pageErrors, actsOf, browserSays } from "./harness.ts";

const csp: string = JSON.parse(readFileSync(new URL("../../src-tauri/tauri.conf.json", import.meta.url), "utf8")).app.security.csp;

/// A PDF of two pages, each with a black square, and text in a font it does not carry.
function pdf(): string {
  const text = (words: string) => `BT /F1 24 Tf 40 340 Td (${words}) Tj ET 0 0 0 rg 40 40 80 80 re f`;
  const page = (contents: number) => `<< /Type /Page /Parent 2 0 R /MediaBox [0 0 300 400] /Contents ${contents} 0 R /Resources << /Font << /F1 7 0 R >> >> >>`;
  const stream = (body: string) => `<< /Length ${body.length} >>\nstream\n${body}\nendstream`;
  const objects = ["<< /Type /Catalog /Pages 2 0 R >>", "<< /Type /Pages /Kids [3 0 R 4 0 R] /Count 2 >>", page(5), page(6), stream(text("Page one")), stream(text("Page two")), "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>"];
  let out = "%PDF-1.4\n";
  const offsets = objects.map((body, index) => { const at = out.length; out += `${index + 1} 0 obj\n${body}\nendobj\n`; return at; });
  const xref = out.length;
  out += `xref\n0 ${objects.length + 1}\n0000000000 65535 f \n${offsets.map(at => `${String(at).padStart(10, "0")} 00000 n \n`).join("")}trailer\n<< /Size ${objects.length + 1} /Root 1 0 R >>\nstartxref\n${xref}\n%%EOF`;
  return Buffer.from(out, "latin1").toString("base64");
}

const EMAIL = { subject: "Your invoice", from: "Ada <ada@example.com>", to: "me@example.com", cc: "", date: "2026-12-18T08:30:00Z", body: { kind: "text", text: "Attached is the invoice." }, attachments: [] };
const CARD = {
  emails: [{ email: { app: "gmail", id: "18c1", account: null }, from: "Ada", subject: "Your invoice", date: null, snippet: "" }],
  files: [{ id: "f1", name: "invoice.pdf", mime: "application/pdf", size: 900 }, { id: "f2", name: "letter.docx", mime: "application/msword", size: 900 }],
};
const now = Date.now();

async function openChat(page: Page, file = pdf(), replies: Record<string, unknown> = {}) {
  const show = { kind: "tool", name: "show", label: "Showing", success: true, route: null, shown: "call-1", file: null, images: [], products: null, cards: null, chart: null, agent: null, output: "", arguments: null };
  const history = [{ role: "user", text: "Show me the invoice", at: 1, images: [], model: "", thinking: "" }, { role: "assistant", steps: [show, { kind: "text", html: "<p>Here it is.</p>" }], replies: [], model: "" }];
  await openDesktop(page, {
    list_sessions: [{ id: "chat-one", title: "Invoices", pinned: false, updated_at: now }, { id: "chat-two", title: "Other chat", pinned: false, updated_at: now - 1000 }],
    open_session: history, session_agents: [], session_files: [], session_sources: [], list_apps: [], shown_card: CARD, read_email: EMAIL, file_data: file, open_file: null, open_file_page: null, ...replies,
  }, "simple", csp);
  await page.evaluate(() => window.__navigation.open({ chat: { session: "chat-one" } }));
  await expect(page.locator(".dfile")).toHaveCount(2);
}

const panel = (page: Page) => page.locator("#side-panel");
const pdfCard = (page: Page) => page.locator(".dfile", { hasText: "invoice.pdf" });
const width = (page: Page, selector: string) => page.locator(selector).evaluate(el => el.getBoundingClientRect().width);
/// Whether page `at` of the PDF has the black square and the text drawn.
const drawn = (page: Page, at: number) => page.locator(".cc-pdf canvas").nth(at).evaluate(el => {
  if (!(el instanceof HTMLCanvasElement) || !el.width) return "blank";
  const dark = (x: number, y: number, w: number, h: number) => {
    const pixels = el.getContext("2d")!.getImageData(x * el.width, y * el.height, w * el.width, h * el.height).data;
    let count = 0;
    for (let i = 0; i < pixels.length; i += 4) if (pixels[i + 3] > 200 && pixels[i] < 90) count++;
    return count;
  };
  return dark(.2, .75, .1, .1) > 0 && dark(.1, .08, .5, .1) > 0 ? "drawn" : "missing";
});

test("a PDF opens beside the chat, which stays usable, and closes with the X or Escape", async ({ page }) => {
  await page.setViewportSize({ width: 1280, height: 800 });
  const errors = pageErrors(page);
  await openChat(page);
  const before = await width(page, "#main");

  await pdfCard(page).click();
  await expect(panel(page)).toContainText("invoice.pdf");
  await expect.poll(() => drawn(page, 0)).toBe("drawn");
  await expect.poll(() => drawn(page, 1)).toBe("drawn");
  await expect.poll(async () => Math.round(before - await width(page, "#main") - await width(page, "#side-panel"))).toBe(0);
  if (process.env.SHOTS) await page.screenshot({ path: `${process.env.SHOTS}/pdf-${test.info().project.name}.png` });

  await page.locator("#ask").fill("Is it paid?");
  await expect(panel(page)).toBeVisible();
  await panel(page).getByRole("button", { name: "Close" }).click();
  await expect(panel(page)).toHaveCount(0);
  await expect.poll(() => width(page, "#main")).toBe(before);

  await pdfCard(page).click();
  await expect(panel(page)).toBeVisible();
  await page.keyboard.press("Escape");
  await expect(panel(page)).toHaveCount(0);
  await expect(pdfCard(page)).toBeFocused();
  expect(errors).toEqual([]);
});

test("annotating a PDF region attaches the crop and comment to the composer", async ({ page }) => {
  await page.setViewportSize({ width: 1280, height: 800 });
  const errors = pageErrors(page);
  await openChat(page);

  await pdfCard(page).click();
  await expect.poll(() => drawn(page, 0)).toBe("drawn");

  const annotate = panel(page).getByRole("button", { name: "Annotate" });
  await annotate.click();
  await expect(annotate).toHaveAttribute("aria-pressed", "true");

  // Escape leaves annotate mode without closing the side panel.
  await page.keyboard.press("Escape");
  await expect(annotate).toHaveAttribute("aria-pressed", "false");
  await expect(panel(page)).toBeVisible();

  // Drag a region on page 1 and add it with a comment.
  await annotate.click();
  const pageOne = panel(page).locator(".cc-pdf canvas").first();
  const box = await pageOne.boundingBox();
  expect(box).not.toBeNull();
  await page.mouse.move(box!.x + 20, box!.y + 20);
  await page.mouse.down();
  await page.mouse.move(box!.x + 140, box!.y + 140);
  await page.mouse.up();

  await expect(panel(page).locator(".cc-ann-loc")).toHaveText("invoice.pdf (Page 1)");
  await panel(page).getByLabel("Annotation comment").fill("Check this total");
  await panel(page).getByRole("button", { name: "Add to message" }).click();

  await expect(panel(page).locator(".cc-ann-layer")).toHaveCount(0);
  await expect(page.locator("#thumbs .dthumb img")).toHaveCount(1);
  await expect(page.locator("#ask")).toHaveValue("[invoice.pdf (Page 1)]\nCheck this total");
  expect(errors).toEqual([]);
});

test("another card replaces what the panel shows, and another chat closes it", async ({ page }) => {
  await page.setViewportSize({ width: 1280, height: 800 });
  await openChat(page);
  await pdfCard(page).click();
  await expect(panel(page).locator(".cc-pdf")).toBeVisible();
  await page.getByRole("button", { name: "Open Your invoice" }).click();
  await expect(panel(page)).toContainText("Attached is the invoice.");
  await expect(page.locator(".cc-pdf")).toHaveCount(0);
  if (process.env.SHOTS) await page.screenshot({ path: `${process.env.SHOTS}/email-${test.info().project.name}.png` });

  await page.locator("#side").getByRole("button", { name: "Other chat" }).click();
  await expect(panel(page)).toHaveCount(0);
});

test("a file the panel cannot show opens in its own app", async ({ page }) => {
  await openChat(page);
  await page.locator(".dfile", { hasText: "letter.docx" }).click();
  await expect.poll(() => page.evaluate(() => window.__navigation.calls().filter(call => call.command === "open_file").map(call => call.args.name))).toEqual(["letter.docx"]);
  await expect(panel(page)).toHaveCount(0);
});

test("a file that fails to load says so, and still offers its own app", async ({ page }) => {
  await openChat(page);
  await page.evaluate(() => window.__navigation.rejectWith("file_data", "No longer available"));
  await pdfCard(page).click();
  await expect(panel(page).getByRole("alert")).toHaveText("No longer available");
  await expect(panel(page).getByRole("button", { name: "Open in another app" })).toBeVisible();
});

test("the panel slides for 200 ms, and not at all with Reduce motion", async ({ page }) => {
  await page.setViewportSize({ width: 1280, height: 800 });
  await openChat(page);
  const slide = () => panel(page).evaluate(el => { const style = getComputedStyle(el); return `${style.animationName} ${style.animationDuration}`; });
  await pdfCard(page).click();
  expect(await slide()).toBe("panel-in 0.2s");
  await page.keyboard.press("Escape");
  await expect(panel(page)).toHaveCount(0);

  await page.emulateMedia({ reducedMotion: "reduce" });
  await pdfCard(page).click();
  expect(await slide()).toMatch(/^none/);
});

test("in a narrow window the panel covers the chat", async ({ page }) => {
  await page.setViewportSize({ width: 900, height: 700 });
  await openChat(page);
  const before = await width(page, "#main");
  await pdfCard(page).click();
  await expect.poll(() => width(page, "#side-panel")).toBe(before);
  expect(await width(page, "#main")).toBe(before);

  // The narrowest window has no sidebar beside the chat.
  await page.setViewportSize({ width: 720, height: 700 });
  await expect.poll(async () => (await panel(page).boundingBox())?.x).toBe(0);
  await expect.poll(() => width(page, "#side-panel")).toBe(720);
});

test("the panel fills the window and goes back beside the chat, by its button or Escape", async ({ page }) => {
  await page.setViewportSize({ width: 1280, height: 800 });
  const errors = pageErrors(page);
  await openChat(page);
  await pdfCard(page).click();
  await expect.poll(() => drawn(page, 0)).toBe("drawn");
  await expect.poll(async () => (await panel(page).boundingBox())?.width).toBeCloseTo(1280 * .42, 0);
  const beside = await panel(page).boundingBox(), chat = await width(page, "#main");
  const grow = panel(page).getByRole("button", { name: "Full screen", exact: true }), shrink = panel(page).getByRole("button", { name: "Exit full screen" });

  await grow.click();
  await expect.poll(() => panel(page).boundingBox()).toEqual({ x: 0, y: 0, width: 1280, height: 800 });
  expect(await width(page, "#main")).toBe(chat);
  await expect.poll(() => drawn(page, 0)).toBe("drawn");
  if (process.env.SHOTS) await page.waitForTimeout(400).then(() => page.screenshot({ path: `${process.env.SHOTS}/full-${test.info().project.name}.png` }));
  await shrink.click();
  await expect.poll(() => panel(page).boundingBox()).toEqual(beside);

  await grow.click();
  await expect(shrink).toBeVisible();
  await page.keyboard.press("Escape");
  await expect.poll(() => panel(page).boundingBox()).toEqual(beside);
  await page.keyboard.press("Escape");
  await expect(panel(page)).toHaveCount(0);
  expect(errors).toEqual([]);
});

test.describe("on an unfolded phone", () => {
  // It counts a mouse among its pointers, so it takes the computer's layout.
  test.use({ userAgent: "Mozilla/5.0 (Linux; Android 17; Phone) AppleWebKit/537.36 Chrome/145.0.0.0 Mobile Safari/537.36", viewport: { width: 750, height: 832 } });

  test("a file is a page over the whole screen, which Back closes", async ({ page }) => {
    await openChat(page);
    await pdfCard(page).click();
    await expect.poll(() => panel(page).boundingBox()).toEqual({ x: 0, y: 0, width: 750, height: 832 });
    await expect(panel(page).getByRole("button", { name: "Full screen" })).toHaveCount(0);
    if (process.env.SHOTS) await page.waitForTimeout(400).then(() => page.screenshot({ path: `${process.env.SHOTS}/fold-${test.info().project.name}.png` }));
    await page.goBack();
    await expect(panel(page)).toHaveCount(0);
    await expect(pdfCard(page)).toBeVisible();
  });
});

test.describe("on a phone", () => {
  test.use({ userAgent: "Mozilla/5.0 (Linux; Android 17; Phone) AppleWebKit/537.36 Chrome/145.0.0.0 Mobile Safari/537.36", viewport: { width: 390, height: 780 } });

  /// Moves one finger right by `by`, and says how far the panel had followed before it lifted.
  const swipe = (page: Page, by: number) => page.evaluate(by => {
    const el = document.querySelector("#side-panel .cc-beside-head")!, side = document.getElementById("side-panel")!;
    const send = (type: string, x: number) => {
      const event = new Event(type, { bubbles: true, cancelable: true });
      Object.assign(event, { touches: type === "touchend" ? [] : [{ clientX: x, clientY: 30 }] });
      el.dispatchEvent(event);
    };
    send("touchstart", 60);
    send("touchmove", 60 + by / 2);
    send("touchmove", 60 + by);
    const left = Math.round(side.getBoundingClientRect().left);
    send("touchend", 60 + by);
    return left;
  }, by);

  test("a file fills the screen, with no full screen button, follows a swipe and closes with it or with Back", async ({ page }) => {
    const errors = pageErrors(page);
    await openChat(page);
    await pdfCard(page).click();
    await expect.poll(() => panel(page).boundingBox()).toEqual({ x: 0, y: 0, width: 390, height: 780 });
    await expect(panel(page).getByRole("button", { name: "Back" })).toBeVisible();
    await expect(panel(page).getByRole("button", { name: "Full screen" })).toHaveCount(0);
    await expect.poll(() => drawn(page, 0)).toBe("drawn");
    if (process.env.SHOTS) await page.screenshot({ path: `${process.env.SHOTS}/panel-phone-${test.info().project.name}.png` });

    expect(await swipe(page, 40)).toBe(40);
    // It goes back to its place without sliding in again.
    expect(await panel(page).evaluate(el => el.getAnimations().length)).toBe(0);
    await expect.poll(async () => (await panel(page).boundingBox())?.x).toBe(0);
    expect(await swipe(page, 160)).toBe(160);
    await expect(panel(page)).toHaveCount(0);

    await pdfCard(page).click();
    await expect(panel(page)).toBeVisible();
    await page.goBack();
    await expect(panel(page)).toHaveCount(0);
    await expect(pdfCard(page)).toBeVisible();

    await pdfCard(page).click();
    await panel(page).getByRole("button", { name: "Back" }).click();
    await expect(panel(page)).toHaveCount(0);
    expect(errors).toEqual([]);
  });

  test("two fingers zoom a PDF, and the swipe then moves the page instead", async ({ page }) => {
    await openChat(page);
    await pdfCard(page).click();
    await expect.poll(() => drawn(page, 0)).toBe("drawn");
    const before = await width(page, ".cc-pdf-pages");
    await page.locator(".cc-pdf").evaluate(el => {
      const send = (type: string, touches: { clientX: number; clientY: number }[]) => el.dispatchEvent(Object.assign(new Event(type, { bubbles: true, cancelable: true }), { touches }));
      send("touchstart", [{ clientX: 150, clientY: 300 }, { clientX: 250, clientY: 300 }]);
      send("touchmove", [{ clientX: 100, clientY: 300 }, { clientX: 300, clientY: 300 }]);
      send("touchend", []);
    });
    expect(await width(page, ".cc-pdf-pages")).toBeCloseTo(before * 2, 0);
    expect(await page.locator(".cc-pdf").evaluate(el => el.scrollLeft)).toBeGreaterThan(100);
  });
});

test("the assistant's browser shows live, and takes clicks and keys only once taken over", async ({ page }) => {
  await page.setViewportSize({ width: 1280, height: 800 });
  const errors = pageErrors(page);
  await openChat(page);
  const button = page.getByRole("button", { name: "Thingy's browser" });
  await button.click();
  await expect(button).toHaveAttribute("aria-pressed", "true");
  await expect(panel(page)).toContainText("Opening the browser");
  expect(await page.evaluate(() => window.__navigation.calls().filter(c => c.command === "browser_watch").map(c => c.args.session))).toEqual(["chat-one"]);
  await browserSays(page, { kind: "closed" });
  await expect(panel(page)).toContainText("No page is open");

  // A picture of 80 by 60 of a page of 800 by 600, blue.
  const jpeg = await page.evaluate(() => {
    const canvas = document.createElement("canvas");
    canvas.width = 80; canvas.height = 60;
    const context = canvas.getContext("2d")!;
    context.fillStyle = "#00f"; context.fillRect(0, 0, 80, 60);
    return canvas.toDataURL("image/jpeg").split(",")[1];
  });
  await browserSays(page, { kind: "page", url: "https://example.com/login" });
  await browserSays(page, { kind: "frame", seq: 1, jpeg, width: 800, height: 600 });
  await expect(panel(page)).toContainText("https://example.com/login");
  await expect(panel(page)).toContainText("The assistant has the browser.");
  await expect.poll(() => actsOf(page, "drawn")).toEqual([{ kind: "drawn", seq: 1 }]);
  await expect.poll(async () => (await actsOf(page, "size")).length).toBeGreaterThan(0);
  const shown = panel(page).getByRole("img", { name: "The page in the assistant's browser" });
  expect(await shown.evaluate(el => el instanceof HTMLCanvasElement ? el.getContext("2d")!.getImageData(5, 5, 1, 1).data[2] : 0)).toBeGreaterThan(200);

  await shown.click({ position: { x: 10, y: 10 } });
  expect(await actsOf(page, "pointer_down")).toEqual([]);

  await panel(page).getByRole("button", { name: "Take over" }).click();
  await expect.poll(() => actsOf(page, "take_over")).toHaveLength(1);
  await browserSays(page, { kind: "control", user: true });
  await expect(panel(page)).toContainText("The assistant waits.");
  const box = (await shown.boundingBox())!;
  await shown.click({ position: { x: box.width / 2, y: box.height / 2 } });
  const [down] = await actsOf(page, "pointer_down");
  expect(down).toMatchObject({ right: false, clicks: 1 });
  expect(Math.abs(Number(down.x) - 400)).toBeLessThan(12);
  expect(Math.abs(Number(down.y) - 300)).toBeLessThan(12);

  // A box that blocks the page does not show in its pictures, so the panel asks.
  await browserSays(page, { kind: "dialog", message: "Delete this order?" });
  const asks = panel(page).getByRole("alertdialog");
  await expect(asks).toContainText("Delete this order?");
  if (process.env.SHOTS) await page.screenshot({ path: `${process.env.SHOTS}/browser-asks-${test.info().project.name}.png` });
  await asks.getByRole("button", { name: "OK" }).click();
  await expect.poll(() => actsOf(page, "answer_dialog")).toEqual([{ kind: "answer_dialog", accept: true }]);
  await browserSays(page, { kind: "dialog", message: null });
  await expect(asks).toHaveCount(0);
  await shown.click({ position: { x: 10, y: 10 } });

  // Escape and Return go to the page, not to the panel or the chat.
  await page.keyboard.type("hi");
  await page.keyboard.press("Enter");
  await page.keyboard.press("Escape");
  expect((await actsOf(page, "text")).map(act => act.text).join("")).toBe("hi");
  expect((await actsOf(page, "key_down")).map(act => act.key)).toEqual(["Enter", "Escape"]);
  await page.evaluate(() => {
    const data = new DataTransfer();
    data.setData("text/plain", "pässword\n");
    document.activeElement?.dispatchEvent(new ClipboardEvent("paste", { clipboardData: data, bubbles: true, cancelable: true }));
  });
  await expect.poll(async () => (await actsOf(page, "text")).at(-1)?.text).toBe("pässword");
  if (process.env.SHOTS) await page.screenshot({ path: `${process.env.SHOTS}/browser-${test.info().project.name}.png` });

  await panel(page).getByRole("button", { name: "Done" }).click();
  await expect.poll(() => actsOf(page, "hand_back")).toHaveLength(1);

  // The page reloads and closes from the bar, and one that hung opens again.
  const used = () => page.evaluate(() => window.__navigation.calls().filter(c => c.command === "browser_page").map(c => [c.args.session, c.args.act]));
  await panel(page).getByRole("button", { name: "Reload" }).click();
  await panel(page).getByRole("button", { name: "End page" }).click();
  await browserSays(page, { kind: "stuck" });
  await expect(panel(page)).toContainText("The page stopped responding");
  await panel(page).getByRole("button", { name: "Reopen" }).click();
  await expect.poll(used).toEqual([["chat-one", "reload"], ["chat-one", "close"], ["chat-one", "reopen"]]);
  await browserSays(page, { kind: "failed", message: "The connection to the browser was lost." });
  await panel(page).getByRole("button", { name: "Try again" }).click();
  await expect(panel(page)).toContainText("Opening the browser");
  await panel(page).getByRole("button", { name: "Close" }).click();
  await expect(panel(page)).toHaveCount(0);
  await expect.poll(() => page.evaluate(() => window.__navigation.calls().filter(c => c.command === "browser_unwatch").length)).toBeGreaterThan(0);
  expect(errors).toEqual([]);
});

test("the window grows to uncover the panel and shrinks back over it, while the chat holds still", async ({ page }) => {
  // The window's own part is played here: it answers with the width it goes to, then gets there in steps.
  await openChat(page, pdf(), { center_make_room: 1960, center_give_back_room: 1280 });
  const asked = () => page.evaluate(() => window.__navigation.calls().filter(c => c.command === "center_make_room" || c.command === "center_give_back_room").map(c => ({ command: c.command, width: c.args.width ?? null })));
  const button = page.getByRole("button", { name: "Thingy's browser" }), layout = page.locator(".cwin");
  const chatAt = () => page.locator("#main").evaluate(el => { const box = el.getBoundingClientRect(); return [box.x, box.width].map(Math.round); });
  await page.setViewportSize({ width: 1280, height: 800 });
  const still = await chatAt();

  await button.click();
  await expect.poll(asked).toEqual([{ command: "center_make_room", width: 1960 }]);
  for (const width of [1280, 1500, 1800, 1960]) {
    await page.setViewportSize({ width, height: 800 });
    expect(await chatAt()).toEqual(still);
    const box = (await panel(page).boundingBox())!;
    expect(Math.round(box.x)).toBe(1280);
    expect(Math.round(box.width)).toBe(680);
  }
  await expect(layout).not.toHaveAttribute("data-room");
  expect(await chatAt()).toEqual(still);

  // Another thing in the open panel asks for no more room.
  await pdfCard(page).click();
  await expect(panel(page)).toContainText("invoice.pdf");
  await panel(page).getByRole("button", { name: "Close" }).click();
  await expect.poll(async () => (await asked()).slice(1)).toEqual([{ command: "center_give_back_room", width: null }]);
  for (const width of [1800, 1500, 1280]) {
    await page.setViewportSize({ width, height: 800 });
    expect(await chatAt()).toEqual(still);
  }
  await expect(panel(page)).toHaveCount(0);
  await expect(layout).not.toHaveAttribute("data-room");
  expect(await chatAt()).toEqual(still);
});

test("the browser opens by itself on the assistant's first step there, and again to sign in", async ({ page }) => {
  await page.setViewportSize({ width: 1280, height: 800 });
  await openChat(page);
  await page.locator("#ask").fill("Download my invoice");
  await page.locator("#ask").press("Enter");
  const runs = (event: Record<string, unknown>) => page.evaluate(sent => {
    const call = window.__navigation.calls().filter(c => c.command === "send_prompt").at(-1);
    const channel = call?.args.onEvent;
    if (typeof channel !== "object" || channel === null || !("onmessage" in channel) || typeof channel.onmessage !== "function") throw new Error("no run channel");
    channel.onmessage(sent);
  }, event);
  await expect.poll(() => page.evaluate(() => window.__navigation.calls().filter(c => c.command === "send_prompt").length)).toBe(1);
  await runs({ kind: "started", run_id: "run-one", session_id: "chat-one" });
  const step = (call_id: string, name: string, description: string) => runs({ kind: "tool_started", call_id, name, description, parent: null });

  await step("c1", "browser_open", "Opening example.com in the browser");
  await expect(panel(page)).toContainText("Browser");
  await expect(page.locator("#ask")).toBeFocused();
  await panel(page).getByRole("button", { name: "Close" }).click();
  await expect(panel(page)).toHaveCount(0);

  await step("c2", "browser_click", "Clicking in the browser");
  await expect(page.locator(".cc-main")).toContainText("Used 2 tools");
  await expect(panel(page)).toHaveCount(0);
  await step("c3", "browser_sign_in", "Asking you to sign in to Example");
  await expect(panel(page)).toContainText("Browser");

  // Done in the panel ends the call, and its card goes with it, so the next message is a message.
  await runs({ kind: "choice", query_id: "q1", question: "Sign in to Example in the browser beside the chat.", options: [{ label: "I signed in", description: "" }, { label: "Not now", description: "" }], multi_select: false });
  await expect(page.locator("#main").getByRole("button", { name: "I signed in" })).toBeVisible();
  await runs({ kind: "tool_result", call_id: "c3", name: "browser_sign_in", success: true, parent: null, agent: null, file: null, images: [], products: null, cards: null, chart: null, map: null, code_agent: null, choice: null, output: "" });
  await expect(page.locator("#main").getByRole("button", { name: "I signed in" })).toHaveCount(0);
  await page.locator("#ask").fill("Thanks");
  await page.locator("#ask").press("Enter");
  await expect.poll(() => page.evaluate(() => window.__navigation.calls().filter(c => c.command === "answer_choice").length)).toBe(0);
  await expect.poll(() => page.evaluate(() => window.__navigation.calls().some(c => c.command.startsWith("steer_run")))).toBe(true);
});

test("a page the assistant makes opens by itself, and its card opens it again", async ({ page }) => {
  await page.setViewportSize({ width: 1280, height: 800 });
  const html = "<!doctype html><style>h1 { color: rgb(1, 2, 3); font-size: 40px }</style><h1 style='margin: 0'>Trip plan</h1>";
  await openChat(page, Buffer.from(html).toString("base64"));
  await page.locator("#ask").fill("Plan my trip");
  await page.locator("#ask").press("Enter");
  await expect.poll(() => page.evaluate(() => window.__navigation.calls().filter(c => c.command === "send_prompt").length)).toBe(1);
  const runs = (event: Record<string, unknown>) => page.evaluate(sent => {
    const channel = window.__navigation.calls().filter(c => c.command === "send_prompt").at(-1)?.args.onEvent;
    if (typeof channel !== "object" || channel === null || !("onmessage" in channel) || typeof channel.onmessage !== "function") throw new Error("no run channel");
    channel.onmessage(sent);
  }, event);
  const result = (call_id: string, name: string, file: object) => runs({ kind: "tool_result", call_id, name, success: true, parent: null, agent: null, file, images: [], products: null, cards: null, chart: null, map: null, code_agent: null, choice: null, output: "" });
  await runs({ kind: "started", run_id: "run-one", session_id: "chat-one" });

  // An HTML file that is only sent, such as an email attachment, waits for a click.
  await result("c1", "send_file", { id: "h1", name: "sent.html", mime: "text/html", size: 20, opens: false });
  await expect(page.locator(".dfile", { hasText: "sent.html" })).toBeVisible();
  await expect(panel(page)).toHaveCount(0);

  await result("c2", "send_file", { id: "h2", name: "Trip plan.html", mime: "text/html", size: 20, opens: true });
  await expect(panel(page)).toContainText("Trip plan");
  const heading = panel(page).locator("iframe").contentFrame().getByRole("heading", { name: "Trip plan" });
  await expect(heading).toHaveCSS("color", "rgb(1, 2, 3)");
  await expect(heading).toHaveCSS("margin-top", "0px");
  if (process.env.SHOTS) await page.screenshot({ path: `${process.env.SHOTS}/page-${test.info().project.name}.png` });
  await expect(page.locator("#ask")).toBeFocused();

  await panel(page).getByRole("button", { name: "Close" }).click();
  await expect(panel(page)).toHaveCount(0);
  await page.locator(".dfile", { hasText: "Trip plan.html" }).click();
  await expect(panel(page).locator("iframe")).toBeVisible();
});

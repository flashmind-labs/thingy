import { readFileSync } from "node:fs";
import { expect, test, type Page } from "@playwright/test";
import { openDesktop, pageErrors } from "./harness.ts";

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

async function openChat(page: Page) {
  const show = { kind: "tool", name: "show", label: "Showing", success: true, route: null, shown: "call-1", file: null, images: [], products: null, cards: null, chart: null, agent: null, output: "", arguments: null };
  const history = [{ role: "user", text: "Show me the invoice", at: 1, images: [], model: "", thinking: "" }, { role: "assistant", steps: [show, { kind: "text", html: "<p>Here it is.</p>" }], replies: [], model: "" }];
  await openDesktop(page, {
    status: { link: "linked", signed_out: false, server: true, live: false, session: null },
    list_sessions: [{ id: "chat-one", title: "Invoices", pinned: false, updated_at: now }, { id: "chat-two", title: "Other chat", pinned: false, updated_at: now - 1000 }],
    open_session: history, session_agents: [], session_files: [], session_sources: [], list_apps: [], shown_card: CARD, read_email: EMAIL, file_data: pdf(), open_file: null,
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

  test("a panel that fills the screen has no full screen button", async ({ page }) => {
    await openChat(page);
    await pdfCard(page).click();
    await expect(panel(page).getByRole("button", { name: "Back" })).toBeVisible();
    await expect(panel(page).getByRole("button", { name: "Full screen" })).toHaveCount(0);
  });

  test("a file fills the screen, follows a swipe and closes with it or with Back", async ({ page }) => {
    const errors = pageErrors(page);
    await openChat(page);
    await pdfCard(page).click();
    await expect.poll(() => panel(page).boundingBox()).toEqual({ x: 0, y: 0, width: 390, height: 780 });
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

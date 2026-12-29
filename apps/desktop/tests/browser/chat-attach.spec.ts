import { expect, test, type Page } from "@playwright/test";
import { openDesktop, pageErrors, PHONES } from "./harness.ts";

const responses = {
  session_agents: [], session_files: [], session_sources: [], send_prompt: { at: 2 },
  status: { link: "linked", signed_out: false, server: true, live: false, session: null }, list_sessions: [{ id: "chat-one", title: "Example chat", pinned: false, updated_at: Date.now() }],
  open_session: [{ role: "user", text: "Hello", at: 1, images: [], model: "", thinking: "" }, { role: "assistant", steps: [{ kind: "text", html: "<p>Hi.</p>" }], replies: [], model: "" }],
};
const PNG = Buffer.from("iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNk+M9QDwADhgGAWjR9awAAAABJRU5ErkJggg==", "base64");

async function openChat(page: Page) {
  await openDesktop(page, responses, "simple");
  await page.evaluate(() => window.__navigation.open({ chat: { session: "chat-one" } }));
  await expect(page.locator(".dreplytext").first()).toBeVisible();
}
const plus = (page: Page) => page.getByRole("button", { name: "Attach" });
const choose = async (page: Page, item: string) => { await plus(page).click(); await page.getByRole("menuitem", { name: item }).click(); };
const sent = (page: Page) => page.evaluate(() => window.__navigation.calls().filter(call => call.command === "send_prompt").map(call => call.args));

/// Draws a line across the paper, from `from` to `to` as parts of its size.
async function line(page: Page, from: [number, number] = [.2, .3], to: [number, number] = [.8, .6]) {
  const box = await page.locator(".dw-paper").boundingBox();
  if (!box) throw new Error("No paper");
  await page.mouse.move(box.x + box.width * from[0], box.y + box.height * from[1]);
  await page.mouse.down();
  await page.mouse.move(box.x + box.width * to[0], box.y + box.height * to[1], { steps: 12 });
  await page.mouse.up();
}

/// How many dark pixels a picture has, and its size.
const look = (page: Page, url: string) => page.evaluate(async source => {
  const image = new Image();
  image.src = source;
  await image.decode();
  const canvas = document.createElement("canvas");
  canvas.width = image.width; canvas.height = image.height;
  const cx = canvas.getContext("2d");
  if (!cx) throw new Error("No canvas");
  // On a busy computer WebKit can read a canvas back empty. A picture sent is a
  // JPEG, which has no clear pixels, so a clear one means to read it again.
  let data = new Uint8ClampedArray(4);
  for (let tries = 0; tries < 100 && data[3] === 0; tries++) {
    if (tries) await new Promise(resolve => setTimeout(resolve, 50));
    cx.drawImage(image, 0, 0);
    data = cx.getImageData(0, 0, canvas.width, canvas.height).data;
  }
  if (data[3] === 0) throw new Error("The picture never drew");
  let dark = 0;
  for (let at = 0; at < data.length; at += 4) if (data[at] < 128) dark++;
  return { width: image.width, height: image.height, dark, corner: data[0] };
}, url);

test("the + picks files and pictures on a computer", async ({ page }) => {
  const errors = pageErrors(page);
  await openChat(page);
  await expect(page.locator(".dinput .davatar")).toHaveCount(0);
  await plus(page).click();
  await expect(page.getByRole("menuitem")).toHaveText(["Files…", "Draw"]);
  // Above the button, and the button closes it again.
  if (process.env.SHOTS) await page.screenshot({ path: `${process.env.SHOTS}/menu.png` });
  const menu = await page.locator(".cc-menu").boundingBox(), button = await plus(page).boundingBox();
  expect(menu && button && menu.y + menu.height <= button.y).toBe(true);
  await plus(page).click();
  await expect(page.locator(".cc-menu")).toHaveCount(0);

  const chooser = page.waitForEvent("filechooser");
  await choose(page, "Files…");
  expect((await chooser).isMultiple()).toBe(true);
  await (await chooser).setFiles([{ name: "notes.txt", mimeType: "text/plain", buffer: Buffer.from("Hello") }, { name: "dot.png", mimeType: "image/png", buffer: PNG }]);
  await expect(page.locator(".dachip .nm")).toHaveText("notes.txt");
  await expect(page.locator(".dthumb")).toHaveCount(1);

  await page.locator("#ask").fill("Look at these");
  await page.locator("#sendAsk").click();
  await expect.poll(async () => (await sent(page)).length).toBe(1);
  expect((await sent(page))[0]).toMatchObject({ message: "Look at these", files: [{ name: "notes.txt", mime: "text/plain", data: Buffer.from("Hello").toString("base64") }], images: [expect.stringMatching(/^data:image\/jpeg;base64,/)] });
  expect(errors).toEqual([]);
});

test("a picture sent alone adds no words", async ({ page }) => {
  const errors = pageErrors(page);
  await openChat(page);
  const chooser = page.waitForEvent("filechooser");
  await choose(page, "Files…");
  await (await chooser).setFiles({ name: "dot.png", mimeType: "image/png", buffer: PNG });
  await expect(page.locator(".dthumb")).toHaveCount(1);
  await page.locator("#sendAsk").click();

  await expect.poll(async () => (await sent(page)).length).toBe(1);
  expect((await sent(page))[0]).toMatchObject({ message: "", images: [expect.stringMatching(/^data:image\/jpeg;base64,/)] });
  const turn = page.locator("#body .turn").last();
  await expect(turn.locator(".dpics img")).toHaveCount(1);
  await expect(turn.locator(".dmessage-time")).toHaveCount(1);
  await expect(turn.locator(".dcoderen.user")).toHaveCount(0);
  expect(errors).toEqual([]);
});

test("a drawing is sent at once, with what is typed", async ({ page }) => {
  const errors = pageErrors(page);
  await openChat(page);
  await page.locator("#ask").fill("What is this?");
  await choose(page, "Draw");
  const sheet = page.getByRole("dialog", { name: "Draw" });
  await expect(sheet.getByRole("button", { name: "Send" })).toBeDisabled();
  await line(page);
  if (process.env.SHOTS) await page.screenshot({ path: `${process.env.SHOTS}/draw.png` });
  await sheet.getByRole("button", { name: "Send" }).click();
  await expect(sheet).toHaveCount(0);
  await expect.poll(async () => (await sent(page)).length).toBe(1);

  const [{ message, images }] = await sent(page);
  expect(message).toBe("What is this?");
  const seen = await look(page, (images as string[])[0]);
  expect(Math.max(seen.width, seen.height)).toBeLessThanOrEqual(2048);
  expect(seen.dark).toBeGreaterThan(500);
  expect(seen.corner).toBeGreaterThan(250);
  await expect(page.locator(".dthumb")).toHaveCount(0);

  // A sent drawing is gone from the page.
  await choose(page, "Draw");
  await expect(page.locator(".dw-hint")).toBeVisible();
  expect(errors).toEqual([]);
});

test("a drawing waits in the message, and a closed page keeps it", async ({ page }) => {
  await openChat(page);
  await choose(page, "Draw");
  await line(page);
  await page.keyboard.press("Escape");
  await expect(page.locator(".dw-sheet")).toHaveCount(0);

  await choose(page, "Draw");
  await expect(page.locator(".dw-hint")).toHaveCount(0);
  await page.getByRole("button", { name: "Undo" }).click();
  await expect(page.locator(".dw-hint")).toBeVisible();
  await page.getByRole("button", { name: "Redo" }).click();
  await page.getByRole("button", { name: "Add to message" }).click();
  await expect(page.locator(".dthumb")).toHaveCount(1);
  expect(await sent(page)).toEqual([]);
});

test("the eraser removes ink", async ({ page }) => {
  await openChat(page);
  const picture = async () => { await page.getByRole("button", { name: "Add to message" }).click(); return look(page, await page.locator(".dthumb img").last().getAttribute("src") ?? ""); };
  await choose(page, "Draw");
  await line(page, [.2, .5], [.8, .5]);
  const whole = await picture();
  await choose(page, "Draw");
  await line(page, [.2, .5], [.8, .5]);
  await page.getByRole("button", { name: "Eraser" }).click();
  await line(page, [.5, .5], [.8, .5]);
  const part = await picture();
  expect(part.dark).toBeGreaterThan(0);
  expect(part.dark).toBeLessThan(whole.dark * .7);
});

for (const [phone, use] of Object.entries(PHONES)) test.describe(`on ${phone}`, () => {
  test.use(use);

  test("photos, files and a drawing that fills the screen", async ({ page }) => {
    await openChat(page);
    await plus(page).tap();
    await expect(page.getByRole("menuitem")).toHaveText(["Photos", "Files", "Draw"]);
    const chooser = page.waitForEvent("filechooser");
    await page.getByRole("menuitem", { name: "Photos" }).tap();
    // Without access to the pictures, the system's picker still has them.
    await expect(page.locator(".ph-note")).toBeVisible();
    await page.getByRole("button", { name: "Albums" }).tap();
    const picked = (await chooser).element();
    expect([await picked.getAttribute("accept"), await picked.getAttribute("capture")]).toEqual(["image/*", null]);
    await (await chooser).setFiles({ name: "dot.png", mimeType: "image/png", buffer: PNG });
    await expect(page.locator(".dthumb")).toHaveCount(1);

    await plus(page).tap();
    await expect(page.getByRole("menuitem")).toHaveCount(3);
    if (process.env.SHOTS) await page.screenshot({ path: `${process.env.SHOTS}/menu-${phone.replace(/ /g, "-")}.png` });
    await page.getByRole("menuitem", { name: "Draw" }).tap();
    const sheet = page.locator(".dw-sheet"), box = await sheet.boundingBox();
    expect(box).toMatchObject({ x: 0, y: 0, width: use.viewport.width, height: use.viewport.height });
    for (const button of await sheet.getByRole("button").all()) {
      const at = await button.boundingBox();
      expect(at && at.x >= 0 && at.x + at.width <= use.viewport.width && at.width >= 32 && at.height >= 32).toBe(true);
    }
    await line(page);
    if (process.env.SHOTS) await page.screenshot({ path: `${process.env.SHOTS}/draw-${phone.replace(/ /g, "-")}.png` });

    // Folding the phone keeps the whole drawing on the paper.
    await page.setViewportSize({ width: 360, height: 700 });
    await expect(sheet).toHaveCSS("width", "360px");
    await page.goBack();
    await expect(sheet).toHaveCount(0);
    await expect(page.locator(".dreplytext").first()).toBeVisible();
  });
});

test.describe("on an iPhone", () => {
  test.use({ ...PHONES["a phone"], userAgent: "Mozilla/5.0 (iPhone; CPU iPhone OS 27_2 like Mac OS X) AppleWebKit/605.1.15 Mobile/15E148" });

  test("the menu has the camera, as Photos there is the system's picker", async ({ page }) => {
    await openChat(page);
    await plus(page).tap();
    await expect(page.getByRole("menuitem")).toHaveText(["Camera", "Photos", "Files", "Draw"]);
    const camera = page.waitForEvent("filechooser");
    await page.getByRole("menuitem", { name: "Camera" }).tap();
    // A phone opens its camera only for a picture input that has `capture`.
    const taken = (await camera).element();
    expect([await taken.getAttribute("accept"), await taken.getAttribute("capture")]).toEqual(["image/*", "environment"]);
    await (await camera).setFiles({ name: "taken.png", mimeType: "image/png", buffer: PNG });
    await expect(page.locator(".dthumb")).toHaveCount(1);
  });
});

for (const [phone, use] of Object.entries(PHONES)) test.describe(`the phone's pictures on ${phone}`, () => {
  test.use(use);
  test.skip(({ browserName }) => browserName === "webkit", "Only the Android app has the grid, and its web view is Chromium");

  test("a live camera comes first, and a tap opens a tile over the screen", async ({ page }) => {
    const errors = pageErrors(page);
    // Cameras that see a black picture with a white middle. As on a Samsung phone, the web
    // view names them once one has opened, and opens the wide one unless told which.
    await page.addInitScript(() => {
      let named = false;
      const cameras = [["front", "camera2 1, facing front"], ["wide", "camera2 2, facing back"], ["main", "camera2 0, facing back"]];
      const enumerateDevices = async () => cameras.map(([deviceId, label]) => ({ kind: "videoinput", deviceId: named ? deviceId : "", label: named ? label : "" }));
      Object.defineProperty(navigator, "mediaDevices", { value: { enumerateDevices, async getUserMedia({ video }: { video: { deviceId?: { exact: string } } }) {
        named = true;
        const opened = video.deviceId?.exact ?? "wide";
        const canvas = document.createElement("canvas"), cx = canvas.getContext("2d");
        canvas.width = 640; canvas.height = 480;
        const paint = () => { if (cx) { cx.fillStyle = "#000"; cx.fillRect(0, 0, 640, 480); cx.fillStyle = "#fff"; cx.fillRect(160, 120, 320, 240); } requestAnimationFrame(paint); };
        paint();
        const stream = canvas.captureStream();
        const track = stream.getVideoTracks()[0];
        track.getSettings = () => ({ deviceId: opened });
        Object.assign(window, { cameraTrack: track });
        return stream;
      } } });
    });
    const picture = `data:image/png;base64,${PNG.toString("base64")}`;
    const photos = (from: number, count: number) => Array.from({ length: count }, (_, i) => ({ id: from - i, added: from - i }));
    await openDesktop(page, { ...responses, phone_photos: { access: "allowed", photos: photos(100, 60), more: true }, phone_photo: picture }, "simple");
    await page.evaluate(() => window.__navigation.open({ chat: { session: "chat-one" } }));
    await expect(page.locator(".dreplytext").first()).toBeVisible();

    await plus(page).tap();
    await page.getByRole("menuitem", { name: "Photos" }).tap();
    const sheet = page.getByRole("dialog", { name: "Photos" }), tiles = sheet.locator(".ph-tile");
    await expect(tiles).toHaveCount(61);
    await expect(tiles.first()).toHaveAttribute("aria-label", "Take a photo");
    await expect(tiles.first()).toBeEnabled();
    // The main camera, as the wide one shows 0.6× where the page says 1×.
    expect(await page.evaluate(() => (window as unknown as { cameraTrack: MediaStreamTrack }).cameraTrack.getSettings().deviceId)).toBe("main");
    if (process.env.SHOTS) await page.screenshot({ path: `${process.env.SHOTS}/grid-${phone.replace(/ /g, "-")}.png` });

    // The end of the grid asks for older pictures than the last.
    await page.evaluate(value => window.__navigation.respond("phone_photos", value), { access: "allowed", photos: photos(40, 5), more: false });
    await sheet.locator(".ph-grid").evaluate(el => el.scrollTo(0, el.scrollHeight));
    await expect(tiles).toHaveCount(66);
    const asked = await page.evaluate(() => window.__navigation.calls().filter(call => call.command === "phone_photos").map(call => call.args.after));
    expect(asked).toEqual([null, { id: 41, added: 41 }]);
    await sheet.locator(".ph-grid").evaluate(el => el.scrollTo(0, 0));

    // A picture opens closer; Back returns to the grid, then to the chat.
    await sheet.getByRole("button", { name: "Open picture" }).first().tap();
    const full = page.locator(".ph-full");
    await expect(full.getByRole("img", { name: "Picture" })).toHaveAttribute("src", picture);
    await full.getByRole("button", { name: "Select picture" }).tap();
    await page.goBack();
    await expect(full).toHaveCount(0);
    await expect(sheet).toBeVisible();
    await sheet.getByRole("button", { name: "Select picture" }).nth(1).tap();
    await sheet.getByRole("button", { name: "Add 2 pictures" }).tap();
    await expect(sheet).toHaveCount(0);
    await expect(page.locator(".dthumb")).toHaveCount(2);

    // Twice as close, the white middle fills the photo.
    await plus(page).tap();
    await page.getByRole("menuitem", { name: "Photos" }).tap();
    await sheet.getByRole("button", { name: "Take a photo" }).tap();
    await full.getByRole("button", { name: "Zoom" }).tap();
    await expect(full.getByRole("button", { name: "Zoom" })).toHaveText("2.0×");
    await expect.poll(() => full.locator("video").evaluate(video => video instanceof HTMLVideoElement && video.readyState >= 2 && video.videoWidth)).toBe(640);
    if (process.env.SHOTS) await page.screenshot({ path: `${process.env.SHOTS}/camera-${phone.replace(/ /g, "-")}.png` });
    await full.getByRole("button", { name: "Take photo" }).tap();
    await expect(page.locator(".dthumb")).toHaveCount(3);
    const taken = await look(page, await page.locator(".dthumb img").last().getAttribute("src") ?? "");
    expect(taken).toMatchObject({ width: 320, height: 240 });
    expect(taken.dark).toBeLessThan(320 * 240 * .02);
    await expect(page.locator(".ph-full, .ph-sheet")).toHaveCount(0);
    // The camera is off once the sheet is closed.
    expect(await page.evaluate(() => (window as unknown as { cameraTrack: MediaStreamTrack }).cameraTrack.readyState)).toBe("ended");
    expect(errors).toEqual([]);
  });
});

/// Where the ink on a paper's canvas is, as parts of the paper's size.
const ink = (page: Page, which: "made" | "current") => page.locator(".dw-paper canvas").nth(which === "made" ? 0 : 1).evaluate(canvas => {
  if (!(canvas instanceof HTMLCanvasElement)) throw new Error("No canvas");
  const data = canvas.getContext("2d")?.getImageData(0, 0, canvas.width, canvas.height).data ?? [];
  let right = 0, bottom = 0;
  for (let at = 3; at < data.length; at += 4) if (data[at] > 128) { const pixel = (at - 3) / 4; right = Math.max(right, pixel % canvas.width); bottom = Math.max(bottom, Math.floor(pixel / canvas.width)); }
  return { right: right / canvas.width, bottom: bottom / canvas.height };
});

test("undoing a clear on a smaller paper shows the whole drawing", async ({ page }) => {
  await openChat(page);
  await choose(page, "Draw");
  await line(page, [.9, .1], [.1, .9]);
  await page.getByRole("button", { name: "Clear" }).click();
  await page.setViewportSize({ width: 500, height: 900 });
  await expect.poll(async () => (await page.locator(".dw-paper").boundingBox())?.width).toBeLessThan(500);
  await page.getByRole("button", { name: "Undo" }).click();
  await expect(page.locator(".dw-hint")).toHaveCount(0);
  // Shrunk to fit its width, its lower end moves up too.
  expect((await ink(page, "made")).bottom).toBeLessThan(.55);
});

test("a stroke stays under the pen on a screen of another density", async ({ page }) => {
  await openChat(page);
  await choose(page, "Draw");
  await expect(page.locator(".dw-hint")).toBeVisible();
  await page.evaluate(() => Object.defineProperty(window, "devicePixelRatio", { value: devicePixelRatio * 2, configurable: true }));
  const box = await page.locator(".dw-paper").boundingBox();
  if (!box) throw new Error("No paper");
  await page.mouse.move(box.x + box.width * .1, box.y + box.height * .1);
  await page.mouse.down();
  await page.mouse.move(box.x + box.width * .4, box.y + box.height * .4, { steps: 8 });
  const { right, bottom } = await ink(page, "current");
  expect(right).toBeCloseTo(.4, 1);
  expect(bottom).toBeCloseTo(.4, 1);
  await page.mouse.up();
});

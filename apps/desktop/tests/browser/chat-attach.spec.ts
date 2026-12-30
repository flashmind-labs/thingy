import { expect, test, type Page } from "@playwright/test";
import { openDesktop, pageErrors, PHONE } from "./harness.ts";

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

test("the + picks files and pictures on a computer", { tag: "@webkit" }, async ({ page }) => {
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

  // High-res PNG <= 4096 stays lossless full size; > 4096 bounds to 4096; > 2 MiB noisy PNG falls back safely to JPEG.
  const pasteCanvas = (width: number, height: number, noisy: boolean, name: string) =>
    page.evaluate(async ({ width, height, noisy, name }) => {
      const canvas = document.createElement("canvas");
      canvas.width = width;
      canvas.height = height;
      const cx = canvas.getContext("2d")!;
      if (noisy) {
        const img = cx.createImageData(width, height);
        let seed = 0x12345678;
        for (let i = 0; i < img.data.length; i += 4) {
          seed = (seed * 1664525 + 1013904223) >>> 0;
          img.data[i] = seed & 0xff;
          img.data[i + 1] = (seed >>> 8) & 0xff;
          img.data[i + 2] = (seed >>> 16) & 0xff;
          img.data[i + 3] = 255;
        }
        cx.putImageData(img, 0, 0);
      } else {
        cx.fillStyle = "#2b6cb0";
        cx.fillRect(0, 0, width, height);
      }
      const blob = await new Promise<Blob>(done => canvas.toBlob(b => done(b!), "image/png"));
      const dt = new DataTransfer();
      dt.items.add(new File([blob], name, { type: "image/png" }));
      document.dispatchEvent(new ClipboardEvent("paste", { clipboardData: dt, bubbles: true, cancelable: true }));
    }, { width, height, noisy, name });
  await pasteCanvas(3000, 2000, false, "hires.png");
  await expect(page.locator(".dthumb")).toHaveCount(2);
  await pasteCanvas(5000, 2500, false, "oversize.png");
  await expect(page.locator(".dthumb")).toHaveCount(3);
  await pasteCanvas(1100, 1100, true, "noisy.png");
  await expect(page.locator(".dthumb")).toHaveCount(4);

  await page.locator("#ask").fill("Look at these");
  await page.locator("#sendAsk").click();
  await expect.poll(async () => (await sent(page)).length).toBe(1);
  const firstSent = (await sent(page))[0] as { message: string; files: unknown[]; images: string[] };
  expect(firstSent).toMatchObject({
    message: "Look at these",
    files: [{ name: "notes.txt", mime: "text/plain", data: Buffer.from("Hello").toString("base64") }],
    images: [
      expect.stringMatching(/^data:image\/png;base64,/),
      expect.stringMatching(/^data:image\/png;base64,/),
      expect.stringMatching(/^data:image\/png;base64,/),
      expect.stringMatching(/^data:image\/jpeg;base64,/),
    ],
  });
  for (const uri of firstSent.images) expect(uri.length).toBeLessThanOrEqual(2 * 1024 * 1024);
  const decodedSizes = await page.evaluate(async (uris: string[]) => Promise.all(uris.map(async uri => {
    const img = new Image();
    img.src = uri;
    await img.decode();
    return [img.naturalWidth, img.naturalHeight];
  })), firstSent.images);
  expect(decodedSizes).toEqual([[1, 1], [3000, 2000], [4096, 2048], [1100, 1100]]);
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

test.describe("on a phone", () => {
  test.use(PHONE);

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
    if (process.env.SHOTS) await page.screenshot({ path: `${process.env.SHOTS}/menu-a-phone.png` });
    await page.getByRole("menuitem", { name: "Draw" }).tap();
    const sheet = page.locator(".dw-sheet"), box = await sheet.boundingBox();
    expect(box).toMatchObject({ x: 0, y: 0, width: PHONE.viewport.width, height: PHONE.viewport.height });
    for (const button of await sheet.getByRole("button").all()) {
      const at = await button.boundingBox();
      expect(at && at.x >= 0 && at.x + at.width <= PHONE.viewport.width && at.width >= 32 && at.height >= 32).toBe(true);
    }
    await line(page);
    if (process.env.SHOTS) await page.screenshot({ path: `${process.env.SHOTS}/draw-a-phone.png` });

    // Folding the phone keeps the whole drawing on the paper.
    await page.setViewportSize({ width: 360, height: 700 });
    await expect(sheet).toHaveCSS("width", "360px");
    await page.goBack();
    await expect(sheet).toHaveCount(0);
    await expect(page.locator(".dreplytext").first()).toBeVisible();

    // Tapping the pencil on an attached photo opens the full-screen editor and sends in place.
    await page.locator("#ask").fill("Make this warmer");
    await page.getByRole("button", { name: "Edit image 1" }).tap();
    const side = page.locator("#side-panel");
    await expect(side).toBeVisible();
    await expect(side.locator(".cc-iedit-input")).toHaveValue("Make this warmer");
    const canvas = side.getByLabel("Highlight canvas");
    await expect(canvas).toBeVisible();
    await canvas.tap();
    await side.getByLabel("Red box modification").fill("Brighten the center");
    await side.getByRole("button", { name: "Apply edit" }).tap();

    await expect(side).toHaveCount(0);
    await expect.poll(async () => (await sent(page)).length).toBe(1);
    const mobilePayload = (await sent(page))[0];
    expect(mobilePayload).toMatchObject({
      images: [expect.stringMatching(/^data:image\/png;base64,/), expect.stringMatching(/^data:image\/jpeg;base64,/)],
    });
    expect(String(mobilePayload.message)).toContain("Make this warmer");
    expect(String(mobilePayload.message)).toContain("Brighten the center");
    expect(String(mobilePayload.message)).toContain("edit_boxes");
  });
});

test("edit an unsent image with the composer and the image provider picker", async ({ page }) => {
  const errors = pageErrors(page);
  await openChat(page);
  const chooser = page.waitForEvent("filechooser");
  await choose(page, "Files…");
  await (await chooser).setFiles({ name: "dot.png", mimeType: "image/png", buffer: PNG });
  const ask = page.locator("#ask");
  await ask.fill("Make this blue");
  const pencil = page.getByRole("button", { name: "Edit image 1" });
  await pencil.click();
  await expect(page.getByLabel("Highlight canvas")).toBeVisible();
  await pencil.click();
  await expect(ask).toHaveValue("Make this blue");
  await page.evaluate(() => localStorage.setItem("thingy.imageEdits.recent", JSON.stringify(["venice:qwen-image-3-5-edit"])));
  await pencil.click();
  await expect(ask).toHaveAttribute("placeholder", "Describe your changes…");
  await expect(page.locator("#modelAsk")).toContainText("Qwen-Image-3.5");
  await expect(page.locator("#modelAsk")).not.toContainText("(Venice)");
  for (const selector of [".cc-iedit-tools", ".cc-iedit-hint"]) {
    await expect(page.locator(selector)).toHaveCSS("background-color", /^rgb\(/);
  }
  await expect(page.locator("#side-panel .cc-iedit-input")).toHaveCount(0);
  await page.locator("#modelAsk").click();
  const picker = page.getByRole("dialog", { name: "Image editing model" });
  await expect(picker.getByRole("radiogroup")).toHaveCount(0);
  await picker.getByRole("button", { name: "OpenRouter" }).click();
  await expect(picker.getByRole("option", { name: /\(OpenRouter\)/ })).toHaveCount(0);
  await expect(picker.getByRole("option").first()).toHaveText("Qwen-Image-3");
  await picker.getByRole("combobox").fill("Qwen-Image-3");
  await picker.getByRole("combobox").press("Enter");
  await expect(page.locator("#modelAsk")).toContainText("Qwen-Image-3");
  await expect(page.locator("#modelAsk")).not.toContainText("(OpenRouter)");
  await expect(page.locator(".cc-iedit-bar")).toContainText("Base 1 × 1 px · Lossless up to 4096 × 4096 px (2 MB) · Up to 16 locked boxes.");
  await page.getByLabel("Output resolution").selectOption("2K");
  await expect(page.getByLabel("Edit cropped area only")).toHaveCount(0);
  await page.getByLabel("Highlight canvas").click();
  await page.getByLabel("Edit cropped area only").check();
  await expect(page.locator(".cc-iedit-bar")).toContainText("Only the crop goes to the image editor.");
  await expect(page.locator(".cc-iedit-bar")).toContainText("Output stays 1 × 1 px.");
  await expect(page.locator(".cc-iedit-bar")).toContainText("1/16 boxes.");

  // Exceeding 16 marked boxes shows a clear limit and refuses hidden truncation.
  await page.getByRole("button", { name: "Brush highlight" }).click();
  for (let i = 0; i < 16; i++) {
    await page.getByLabel("Highlight canvas").click();
  }
  await expect(page.locator(".cc-iedit-err")).toContainText("Lock unmarked pixels supports up to 16 marked boxes (17 marked).");
  await ask.press("Enter");
  expect(await sent(page)).toEqual([]);
  await page.getByRole("button", { name: "Clear marks" }).click();
  await page.getByRole("button", { name: "Point or drag a colored region box" }).click();
  await page.getByLabel("Highlight canvas").click();
  await expect(page.locator(".cc-iedit-err")).toHaveCount(0);

  await page.getByLabel("Red box modification").focus();
  await expect(page.getByLabel("Red box modification")).toBeFocused();
  await page.keyboard.press("Meta+z");
  await expect(page.getByLabel("Red box modification")).toHaveCount(0);
  await page.keyboard.press("Meta+Shift+z");
  await page.getByLabel("Red box modification").fill("Lighten this spot");
  await ask.press("Enter");
  await expect.poll(async () => (await sent(page)).length).toBe(1);
  expect((await sent(page))[0]).toMatchObject({
    message: expect.stringContaining("openrouter:qwen/qwen-image-3"),
    images: [expect.stringMatching(/^data:image\/png;base64,/), expect.stringMatching(/^data:image\/jpeg;base64,/)],
  });
  const message = String((await sent(page))[0].message);
  expect(message).toContain("Make this blue");
  expect(message).toContain("Lighten this spot");
  expect(message).toContain("edit_boxes");
  expect(message).toContain("`crop_edit`: true");
  expect(message).toContain('`size`: "2K"');
  expect(message).not.toContain("Red box [");
  const bubble = page.locator(".dcoderen.user .said").last();
  await expect(bubble).toContainText("Lighten this spot");
  await expect(bubble).not.toContainText("Use image 1");
  await expect(bubble).not.toContainText("edit_boxes");
  await expect(bubble).not.toContainText("crop_edit");
  await expect(bubble).not.toContainText("2K");
  await expect(bubble).not.toContainText("image_gen");
  await expect(page.locator(".dpicwrap")).toHaveCount(1);
  expect(errors).toEqual([]);
});

test("iterative image editing shows only the first image card in chat and sends multi-region edits from the side panel", async ({ page }) => {
  const errors = pageErrors(page);
  const svg320 = `<svg xmlns="http://www.w3.org/2000/svg" width="320" height="200"><rect width="320" height="200" fill="#4f7754"/></svg>`;
  const dataPng = `data:image/svg+xml;base64,${Buffer.from(svg320).toString("base64")}`;
  const history = [
    {
      role: "user",
      text: "Retouch this cabin photo with a sunset sky",
      at: 1,
      images: [{ id: "pic-orig", mime: "image/png", width: 64, height: 64 }],
      mentions: [],
      model: "",
      thinking: "",
    },
    {
      role: "assistant",
      steps: [
        {
          kind: "tool",
          name: "image_gen",
          label: "Making a picture",
          success: true,
          route: null,
          shown: null,
          file: null,
          images: [{
            file: {
              id: "pic-v1",
              name: "cabin-sunset.png",
              mime: "image/png",
              size: 512,
            },
            caption: "",
            generated: {
              prompt: "Warm sunset sky",
              model: "fal:alibaba/qwen-image-3.5/edit",
              locked_pixels: false,
              sources: [{ file_id: "pic-orig" }],
            },
          }],
          products: null,
          cards: null,
          chart: null,
          agent: null,
          output: "",
          arguments: null,
        },
        { kind: "text", html: "<p>Added a warm sunset sky.</p>" },
      ],
      replies: [],
      model: "",
    },
    {
      role: "user",
      text: "Edit @cabin-sunset.png\n- Red box [580, 390, 720, 610]: Warm golden light inside the windows\nUse image 1 (the clean @picture file_id) as the base image and image 2 to locate the colored boxes and highlights.",
      html: "<p>Edit @cabin-sunset.png</p><ul><li>Red box [580, 390, 720, 610]: Warm golden light inside the windows<br>Use image 1 (the @picture file_id) as the base image and image 2 to locate the colored boxes and highlights. Lock unmarked pixels by passing <code>edit_boxes</code>.</li></ul>",
      at: 2,
      images: [{ id: "pic-guide-1", mime: "image/jpeg", width: 64, height: 64 }],
      mentions: [{ kind: "picture", id: "pic-v1", name: "cabin-sunset.png" }],
      model: "",
      thinking: "",
    },
    {
      role: "assistant",
      steps: [
        {
          kind: "tool",
          name: "image_gen",
          label: "Making a picture",
          success: true,
          route: null,
          shown: null,
          file: null,
          images: [{
            file: {
              id: "pic-v2",
              name: "cabin-windows.png",
              mime: "image/png",
              size: 512,
            },
            caption: "",
            generated: {
              prompt: "Lit cabin windows",
              cost_usd: "0.024",
              model: "fal:alibaba/qwen-image-3.5/edit",
              locked_pixels: true,
              sources: [{ file_id: "pic-v1" }, { attached: 1 }],
            },
          }],
          products: null,
          cards: null,
          chart: null,
          agent: null,
          output: "",
          arguments: null,
        },
      ],
      replies: [],
      model: "",
    },
  ];

  await openDesktop(page, {
    ...responses,
    open_session: history,
    picture: dataPng,
    provider_auth: {
      can_change: true,
      needs_setup: false,
      chatgpt_connected: false,
      chatgpt_email: null,
      chatgpt_plan: null,
      chatgpt_usage_url: "",
      openrouter_connected: true,
      openrouter_source: "oauth",
      embeddings_enabled: false,
      openrouter_chat: true,
      can_connect_chatgpt: true,
    },
    server_keys: {
      can_change: true,
      keys: [
        { service: "fal", configured: true, source: "saved", last4: "1234" },
        { service: "open_ai", configured: true, source: "saved", last4: "5678" },
      ],
    },
  }, "simple");
  await page.evaluate(() => window.__navigation.open({ chat: { session: "chat-one" } }));

  const note = page.locator(".dcoderen.user .said").last();
  await expect(note).toContainText("Red box: Warm golden light inside the windows");
  await expect(note).not.toContainText("Use image 1");

  // Only the first user picture card shows in chat (guide image and duplicate v1/v2 cards do not).
  await expect(page.locator(".dpicwrap")).toHaveCount(1);
  await expect(page.locator(".drpic")).toHaveCount(0);
  await expect(page.locator(".dpicwrap .iter-badge")).toHaveText("3 versions");
  await expect(page.locator(".diter-update")).toHaveCount(2);
  await expect(page.locator(".diter-update").nth(1)).toContainText("v2");
  await expect(page.locator(".diter-update").nth(1)).toContainText("Locked pixels");

  // Clicking Edit on the first image opens the side panel on the newest version (v2).
  await page.locator(".dpicwrap .edit-cta").click();
  const side = page.locator("#side-panel");
  await expect(side).toBeVisible();
  await expect(side.locator(".cc-iters")).toContainText("v2");
  await expect(side.getByRole("tab")).toHaveCount(3);
  await expect(side.getByRole("tab").last()).toContainText("$0.024");
  await expect(side.locator(".cc-iters-info")).toContainText("$0.024");

  // Check model-dependent resolution options, dimensions, >16 box limit, and crop edit on saved pictures.
  await expect(side.locator(".cc-iedit-bar")).toContainText("Base 320 × 200 px · Lossless up to 4096 × 4096 px (2 MB) · Up to 16 locked boxes.");
  await side.getByLabel("Image editing model").selectOption("fal:alibaba/qwen-image-3.5/edit");
  await expect(side.getByLabel("Output resolution")).toBeDisabled();
  await side.getByLabel("Image editing model").selectOption("openai:gpt-image-2.6-flare");
  await expect(side.getByLabel("Output resolution").locator("option")).toHaveText(["Auto", "1024 × 1024"]);
  await side.getByLabel("Image editing model").selectOption("openrouter:qwen/qwen-image-3");
  await side.getByLabel("Output resolution").selectOption("4K");

  const canvas = side.getByLabel("Highlight canvas");
  await expect(canvas).toBeVisible();
  const box1 = await canvas.boundingBox();
  if (!box1) throw new Error("No highlight canvas");
  await page.mouse.click(box1.x + box1.width * 0.3, box1.y + box1.height * 0.4);
  await side.getByLabel("Red box modification").fill("Add warm lantern glow");

  const box2 = await canvas.boundingBox();
  if (!box2) throw new Error("No highlight canvas after first region");
  await page.mouse.click(box2.x + box2.width * 0.75, box2.y + box2.height * 0.65);
  await side.getByLabel("Blue box modification").fill("Add pine tree");

  await expect(side.getByLabel("Lock unmarked pixels")).toBeChecked();
  await side.getByLabel("Edit cropped area only").check();
  await expect(side.locator(".cc-iedit-bar")).toContainText("Only the crop goes to the image editor. Output stays 320 × 200 px. 2/16 boxes.");
  await side.getByRole("button", { name: "Apply edit" }).click();

  await expect.poll(async () => (await sent(page)).length).toBe(1);
  const payload = (await sent(page))[0];
  expect(payload).toMatchObject({
    mentions: [{ kind: "picture", id: "pic-v2", name: "cabin-windows.png" }],
    images: [expect.stringMatching(/^data:image\/jpeg;base64,/)],
  });
  expect(String(payload.message)).toContain("openrouter:qwen/qwen-image-3");
  expect(String(payload.message)).toContain('`size`: "4K"');
  expect(String(payload.message)).toContain("`crop_edit`: true");
  expect(String(payload.message)).toContain("Add warm lantern glow");
  expect(String(payload.message)).toContain("Add pine tree");
  expect(String(payload.message)).toContain("edit_boxes");
  expect(String(payload.message)).not.toContain("Red box [");
  const lastBubble = page.locator(".dcoderen.user .said").last();
  await expect(lastBubble).toContainText("Add warm lantern glow");
  await expect(lastBubble).not.toContainText("crop_edit");
  await expect(lastBubble).not.toContainText("4K");
  expect(errors).toEqual([]);
});




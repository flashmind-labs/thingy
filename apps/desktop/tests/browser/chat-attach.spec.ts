import { readFile } from "node:fs/promises";
import { crc32, deflateSync } from "node:zlib";
import { expect, test, type Page } from "@playwright/test";
import { readZipArchive } from "../../src/chat/zip.ts";
import { openDesktop, pageErrors, PHONE } from "./harness.ts";

const responses = {
  session_agents: [], session_files: [], session_sources: [], send_prompt: { at: 2 },
  edit_image: {
    session_id: "chat-one",
    file: { id: "pic-edited", name: "edited.png", mime: "image/png", size: 512 },
    model: "openrouter:qwen/qwen-image-3",
    cost_usd: "0.03",
    failure: null,
  },
  status: { link: "linked", signed_out: false, server: true, live: false, session: null }, list_sessions: [{ id: "chat-one", title: "Example chat", pinned: false, updated_at: Date.now() }],
  open_session: [{ role: "user", text: "Hello", at: 1, images: [], model: "", thinking: "" }, { role: "assistant", steps: [{ kind: "text", html: "<p>Hi.</p>" }], replies: [], model: "" }],
};
const PNG = Buffer.from("iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNk+M9QDwADhgGAWjR9awAAAABJRU5ErkJggg==", "base64");
const WEBP = Buffer.from("UklGRiIAAABXRUJQVlA4IBYAAAAwAQCdASoBAAEADsD+JaQAA3AAAAAA", "base64");
const JPEG_2X2 = Buffer.from(
  "/9j/4AAQSkZJRgABAQAAAQABAAD/2wBDAAMCAgMCAgMDAwMEAwMEBQgFBQQEBQoHBwYIDAoMDAsKCwsNDhIQDQ4RDgsLEBYQERMUFRUVDA8XGBYUGBIUFRT/2wBDAQMEBAUEBQkFBQkUDQsNFBQUFBQUFBQUFBQUFBQUFBQUFBQUFBQUFBQUFBQUFBQUFBQUFBQUFBQUFBQUFBQUFBT/wAARCAACAAIDASIAAhEBAxEB/8QAHwAAAQUBAQEBAQEAAAAAAAAAAAECAwQFBgcICQoL/8QAtRAAAgEDAwIEAwUFBAQAAAF9AQIDAAQRBRIhMUEGE1FhByJxFDKBkaEII0KxwRVS0fAkM2JyggkKFhcYGRolJicoKSo0NTY3ODk6Q0RFRkdISUpTVFVWV1hZWmNkZWZnaGlqc3R1dnd4eXqDhIWGh4iJipKTlJWWl5iZmqKjpKWmp6ipqrKztLW2t7i5usLDxMXGx8jJytLT1NXW19jZ2uHi4+Tl5ufo6erx8vP09fb3+Pn6/8QAHwEAAwEBAQEBAQEBAQAAAAAAAAECAwQFBgcICQoL/8QAtREAAgECBAQDBAcFBAQAAQJ3AAECAxEEBSExBhJBUQdhcRMiMoEIFEKRobHBCSMzUvAVYnLRChYkNOEl8RcYGRomJygpKjU2Nzg5OkNERUZHSElKU1RVVldYWVpjZGVmZ2hpanN0dXZ3eHl6goOEhYaHiImKkpOUlZaXmJmaoqOkpaanqKmqsrO0tba3uLm6wsPExcbHyMnK0tPU1dbX2Nna4uPk5ebn6Onq8vP09fb3+Pn6/9oADAMBAAIRAxEAPwDyyiiiv30/Ej//2Q==",
  "base64",
);

/// Builds a valid JFIF JPEG containing exact `COM` comment segments after `APP0`.
function makeJpegWithComments(tag: string, commentBytes = 0): Buffer {
  const app0End = 20;
  const parts: Buffer[] = [JPEG_2X2.subarray(0, app0End)];
  const tagBytes = Buffer.from(tag, "utf8");
  const tagHeader = Buffer.alloc(4);
  tagHeader[0] = 0xff;
  tagHeader[1] = 0xfe;
  tagHeader.writeUInt16BE(tagBytes.length + 2, 2);
  parts.push(tagHeader, tagBytes);

  let remaining = commentBytes;
  const maxChunk = 65_500;
  const fullChunk = Buffer.alloc(4 + maxChunk, 0x61);
  fullChunk[0] = 0xff;
  fullChunk[1] = 0xfe;
  fullChunk.writeUInt16BE(maxChunk + 2, 2);

  while (remaining > 0) {
    if (remaining >= maxChunk) {
      parts.push(fullChunk);
      remaining -= maxChunk;
    } else {
      const tail = Buffer.alloc(4 + remaining, 0x62);
      tail[0] = 0xff;
      tail[1] = 0xfe;
      tail.writeUInt16BE(remaining + 2, 2);
      parts.push(tail);
      remaining = 0;
    }
  }

  parts.push(JPEG_2X2.subarray(app0End));
  return Buffer.concat(parts);
}

function pngChunk(type: string, data: Buffer): Buffer {
  const typeBuf = Buffer.from(type, "ascii");
  const lenBuf = Buffer.alloc(4);
  lenBuf.writeUInt32BE(data.length, 0);
  const crcBuf = Buffer.alloc(4);
  crcBuf.writeUInt32BE(crc32(data, crc32(typeBuf)) >>> 0, 0);
  return Buffer.concat([lenBuf, typeBuf, data, crcBuf]);
}

/// Builds an 8-bit indexed PNG with optional highlighted patch and `tEXt` metadata chunk.
function makeIndexedPng(
  width: number,
  height: number,
  options?: {
    comment?: string;
    patch?: { x0: number; y0: number; x1: number; y1: number };
  },
): Buffer {
  const signature = Buffer.from([137, 80, 78, 71, 13, 10, 26, 10]);
  const ihdr = Buffer.alloc(13);
  ihdr.writeUInt32BE(width, 0);
  ihdr.writeUInt32BE(height, 4);
  ihdr[8] = 8; // bit depth
  ihdr[9] = 3; // indexed-color
  const palette = Buffer.from([
    0x1e, 0x3a, 0x5f, // index 0: dark navy
    0x20, 0xc9, 0x97, // index 1: bright teal
  ]);

  const stride = 1 + width;
  const raw = Buffer.alloc(height * stride, 0);
  if (options?.patch) {
    const { x0, y0, x1, y1 } = options.patch;
    for (let y = Math.max(0, y0); y < Math.min(height, y1); y++) {
      raw.fill(1, y * stride + 1 + Math.max(0, x0), y * stride + 1 + Math.min(width, x1));
    }
  }

  const chunks: Buffer[] = [
    signature,
    pngChunk("IHDR", ihdr),
    pngChunk("PLTE", palette),
  ];
  if (options?.comment) {
    chunks.push(pngChunk("tEXt", Buffer.from(`Comment\0${options.comment}`, "latin1")));
  }
  chunks.push(
    pngChunk("IDAT", deflateSync(raw, { level: 1 })),
    pngChunk("IEND", Buffer.alloc(0)),
  );
  return Buffer.concat(chunks);
}

async function openChat(page: Page) {
  await openDesktop(page, responses, "simple");
  await page.evaluate(() => window.__navigation.open({ chat: { session: "chat-one" } }));
  await expect(page.locator(".dreplytext").first()).toBeVisible();
}
const plus = (page: Page) => page.getByRole("button", { name: "Attach" });
const choose = async (page: Page, item: string) => { await plus(page).click(); await page.getByRole("menuitem", { name: item }).click(); };
const sent = (page: Page) => page.evaluate(() => window.__navigation.calls().filter(call => call.command === "send_prompt").map(call => call.args));
const edits = (page: Page) => page.evaluate(() => window.__navigation.calls().filter(call => call.command === "edit_image").map(call => call.args));

/// Draws a line across the paper, from `from` to `to` as parts of its size.
async function line(page: Page, from: [number, number] = [.2, .3], to: [number, number] = [.8, .6]) {
  const box = await page.locator(".dw-paper").boundingBox();
  if (!box) throw new Error("No paper");
  await page.mouse.move(box.x + box.width * from[0], box.y + box.height * from[1]);
  await page.mouse.down();
  await page.mouse.move(box.x + box.width * to[0], box.y + box.height * to[1], { steps: 12 });
  await page.mouse.up();
}

test("the + picks files and preserves original JPEG, PNG and WebP bytes", { tag: "@webkit" }, async ({ page }) => {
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

  // > 2 MiB original JPEG (with custom COM marker), lossless WebP, and 3000x2000 PNG with tEXt metadata stay byte-identical.
  const largeJpeg = makeJpegWithComments("KEEP-ORIGINAL-JPEG", 2_200_000);
  const hiresPng = makeIndexedPng(3000, 2000, { comment: "keep-exact-3000x2000" });

  const chooser = page.waitForEvent("filechooser");
  await choose(page, "Files…");
  expect((await chooser).isMultiple()).toBe(true);
  await (await chooser).setFiles([
    { name: "notes.txt", mimeType: "text/plain", buffer: Buffer.from("Hello") },
    { name: "dot.png", mimeType: "image/png", buffer: PNG },
    { name: "camera.jpg", mimeType: "image/jpeg", buffer: largeJpeg },
    { name: "sticker.webp", mimeType: "image/webp", buffer: WEBP },
    { name: "hires.png", mimeType: "image/png", buffer: hiresPng },
  ]);
  await expect(page.locator(".dachip .nm")).toHaveText("notes.txt");
  await expect(page.locator(".dthumb")).toHaveCount(4);

  await page.locator("#ask").fill("Look at these");
  await page.locator("#sendAsk").click();
  await expect.poll(async () => (await sent(page)).length).toBe(1);
  const firstSent = (await sent(page))[0] as { message: string; files: unknown[]; images: string[] };
  expect(firstSent.message).toBe("Look at these");
  expect(firstSent.files).toEqual([{ name: "notes.txt", mime: "text/plain", data: Buffer.from("Hello").toString("base64") }]);
  expect(firstSent.images).toEqual([
    `data:image/png;base64,${PNG.toString("base64")}`,
    `data:image/jpeg;base64,${largeJpeg.toString("base64")}`,
    `data:image/webp;base64,${WEBP.toString("base64")}`,
    `data:image/png;base64,${hiresPng.toString("base64")}`,
  ]);
  expect(firstSent.images[1].length).toBeGreaterThan(2 * 1024 * 1024);
  expect(errors).toEqual([]);
});

test("rejects oversized picture dimensions and 16 MiB single or total limits without degrading", async ({ page }) => {
  const errors = pageErrors(page);
  await openChat(page);

  const pickOne = async (name: string, mimeType: string, buffer: Buffer) => {
    const chooser = page.waitForEvent("filechooser");
    await choose(page, "Files…");
    await (await chooser).setFiles({ name, mimeType, buffer });
  };

  const pasteBytes = (name: string, mimeType: string, base64Head: string, padByteCount: number, base64Tail = "") =>
    page.evaluate(({ name, mimeType, base64Head, padByteCount, base64Tail }) => {
      const decode = (b64: string) => Uint8Array.from(atob(b64), c => c.charCodeAt(0));
      const head = decode(base64Head);
      const tail = base64Tail ? decode(base64Tail) : new Uint8Array(0);
      const parts: BlobPart[] = [head];
      if (padByteCount > 0) parts.push(new Uint8Array(padByteCount).fill(0x61));
      if (tail.length > 0) parts.push(tail);
      const dt = new DataTransfer();
      dt.items.add(new File(parts, name, { type: mimeType }));
      document.dispatchEvent(new ClipboardEvent("paste", { clipboardData: dt, bubbles: true, cancelable: true }));
    }, { name, mimeType, base64Head, padByteCount, base64Tail });

  // Side > 8192 px is rejected clearly instead of downscaling.
  await pickOne("wide.png", "image/png", makeIndexedPng(8193, 16));
  await expect(page.locator(".derr")).toContainText("wide.png is 8193 × 16 px (max 8192 px per side). Resize it first.");
  await expect(page.locator(".dthumb")).toHaveCount(0);
  await expect(page.locator(".dachip")).toHaveCount(0);

  // Pixels > 32 Mi (with both sides <= 8192) is rejected clearly.
  await pickOne("dense.png", "image/png", makeIndexedPng(6000, 5600));
  await expect(page.locator(".derr")).toContainText("dense.png is 6000 × 5600 px (max 32 MP). Resize it first.");
  await expect(page.locator(".dthumb")).toHaveCount(0);

  // Single photo > 16 MiB encoded data URI (~12.6 MiB raw) is rejected clearly before decoding.
  await pasteBytes("giant.jpg", "image/jpeg", JPEG_2X2.toString("base64"), 12_700_000);
  await expect(page.locator(".derr")).toContainText("giant.jpg exceeds the 16 MiB encoded picture limit (~12 MB file). Resize or compress it first.");
  await expect(page.locator(".dthumb")).toHaveCount(0);

  // Combined photos > 16 MiB encoded data URI: first (~9.3 MiB URI) attaches, second is rejected without losing the first.
  const smallPng = makeIndexedPng(200, 200);
  const iendOffset = smallPng.length - 12;
  const pngBeforeIend = smallPng.subarray(0, iendOffset);
  const pngIend = smallPng.subarray(iendOffset);
  const makeRawCommentChunkHead = (payloadLen: number) => {
    const key = Buffer.from("Comment\0", "latin1");
    const header = Buffer.alloc(8 + key.length);
    header.writeUInt32BE(key.length + payloadLen, 0);
    header.write("tEXt", 4, "ascii");
    key.copy(header, 8);
    return Buffer.concat([pngBeforeIend, header]).toString("base64");
  };
  const makeRawCommentChunkTail = (payloadLen: number) => {
    const typeAndKey = Buffer.from("tEXtComment\0", "latin1");
    const payload = Buffer.alloc(payloadLen, 0x61);
    const crcBuf = Buffer.alloc(4);
    crcBuf.writeUInt32BE(crc32(payload, crc32(typeAndKey)) >>> 0, 0);
    return Buffer.concat([crcBuf, pngIend]).toString("base64");
  };

  await pasteBytes("first.png", "image/png", makeRawCommentChunkHead(7_000_000), 7_000_000, makeRawCommentChunkTail(7_000_000));
  await expect(page.locator(".dthumb")).toHaveCount(1);

  await pasteBytes("second.png", "image/png", makeRawCommentChunkHead(7_000_000), 7_000_000, makeRawCommentChunkTail(7_000_000));
  await expect(page.locator(".derr")).toContainText("Attached pictures exceed the 16 MiB encoded message limit. Send current pictures first or remove one.");
  await expect(page.locator(".dthumb")).toHaveCount(1);

  // Near-16 MiB attachment leaves no room for a marked guide: editor refuses clearly instead of sending >16 MiB.
  await page.getByRole("button", { name: "Remove image 1" }).click();
  await expect(page.locator(".dthumb")).toHaveCount(0);
  const padLen = 12_582_500 - smallPng.length - 20;
  await pasteBytes("near-cap.png", "image/png", makeRawCommentChunkHead(padLen), padLen, makeRawCommentChunkTail(padLen));
  await expect(page.locator(".dthumb")).toHaveCount(1);
  await page.getByRole("button", { name: "Edit image 1" }).click();
  await page.getByLabel("Highlight canvas").click();
  const redInput = page.getByLabel("Red box modification");
  await redInput.fill("Try over-budget guide");
  await redInput.press("Enter");
  await expect(page.locator(".cc-iedit-err")).toContainText("Attached pictures exceed the 16 MiB encoded message limit.");
  expect(await sent(page)).toEqual([]);
  expect(await edits(page)).toEqual([]);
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

    // Tapping the pencil on an attached photo opens the full-screen editor and carries pre-typed text into the first marked box.
    await page.locator("#ask").fill("Make this warmer");
    await page.getByRole("button", { name: "Edit image 1" }).tap();
    const side = page.locator("#side-panel");
    await expect(side).toBeVisible();
    await expect(side.locator(".cc-iedit-input")).toHaveValue("Make this warmer");
    const canvas = side.getByLabel("Highlight canvas");
    await expect(canvas).toBeVisible();
    await canvas.tap();
    await expect(side.locator(".cc-iedit-input")).toHaveCount(0);
    await expect(side.getByLabel("Red box modification")).toHaveValue("Make this warmer");
    await side.getByLabel("Red box modification").fill("Brighten the center");
    await side.getByRole("button", { name: "Apply edit" }).tap();

    await expect(side).toHaveCount(0);
    await expect.poll(async () => (await edits(page)).length).toBe(1);
    expect(await sent(page)).toEqual([]);
    const mobilePayload = (await edits(page))[0] as {
      baseImage: string;
      guideImage: string;
      userMessage: string;
      prompt: string;
      editBoxes: unknown[];
    };
    expect(mobilePayload.baseImage).toBe(`data:image/png;base64,${PNG.toString("base64")}`);
    expect(mobilePayload.guideImage).toMatch(/^data:image\/jpeg;base64,/);
    expect(mobilePayload.guideImage.length).toBeLessThanOrEqual(2 * 1024 * 1024);
    expect(String(mobilePayload.userMessage)).toContain("Brighten the center");
    expect(String(mobilePayload.prompt)).toContain("Brighten the center");
    expect(mobilePayload.editBoxes).toHaveLength(1);
  });
});

test("self-contained image editor keeps New chat layout steady and supports model picker, scope pills, resize, eraser and zoom", async ({ page }) => {
  const errors = pageErrors(page);
  await openDesktop(page, {
    ...responses,
    owner_model_choices: {
      models: [],
      decision_models: [],
      media_prices: [{ id: "openrouter:qwen/qwen-image-3", usd: 0.03, unit: "image" }],
    },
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
      grok_connected: null,
      grok_email: null,
    },
    server_keys: {
      can_change: true,
      keys: [
        { service: "fal", configured: true, source: "saved", last4: "1234" },
        { service: "venice", configured: true, source: "saved", last4: "2222" },
      ],
    },
  }, "simple");

  // Start in a fresh New chat so `.dwelcome` is visible and the composer stays centered instead of jumping to the top.
  await expect(page.locator(".dwelcome > h1")).toBeVisible();
  const ask = page.locator("#ask");

  const samplePng = makeIndexedPng(240, 180, { patch: { x0: 80, y0: 60, x1: 160, y1: 120 } });
  const samplePngUri = `data:image/png;base64,${samplePng.toString("base64")}`;
  await page.evaluate(({ samplePngUri }) => {
    const baseInvoke = window.__TAURI__.core.invoke;
    let createdTurns: unknown[] | null = null;
    let nextTurnAt = 2;
    window.__TAURI__.core.invoke = async <T>(called: string, args?: Record<string, unknown>) => {
      if (called === "picture") return samplePngUri as T;
      if (called === "edit_image") {
        const res = await baseInvoke<T>(called, args);
        const userMessage = String(args?.userMessage ?? "");
        createdTurns = [
          {
            role: "user",
            text: userMessage,
            html: `<p>${userMessage}</p>`,
            at: nextTurnAt++,
            images: [{ id: "pic-orig", mime: "image/png", width: 240, height: 180 }],
            mentions: [],
            model: String(args?.model ?? ""),
            thinking: "",
          },
          {
            role: "assistant",
            steps: [{
              kind: "tool",
              name: "image_gen",
              label: "Making a picture…",
              success: true,
              route: null,
              shown: null,
              file: null,
              images: [{
                file: { id: "pic-edited", name: "edited.png", mime: "image/png", size: 512 },
                caption: "",
                generated: {
                  prompt: String(args?.prompt ?? ""),
                  cost_usd: "0.03",
                  model: String(args?.model ?? ""),
                  locked_pixels: true,
                  sources: [{ attached: 1 }],
                },
              }],
              products: null,
              cards: null,
              chart: null,
              agent: null,
              output: "",
              arguments: null,
            }],
            replies: [],
            model: String(args?.model ?? ""),
          },
        ];
        return res;
      }
      if (called === "open_session" && createdTurns) {
        return createdTurns as T;
      }
      return baseInvoke<T>(called, args);
    };
  }, { samplePngUri });
  const samplePngB64 = samplePng.toString("base64");
  await page.evaluate(() => localStorage.setItem("thingy.imageEdits.recent", JSON.stringify(["venice:qwen-image-3-5-edit"])));

  // Dragging a non-image file shows the single file drop overlay; dragging an image shows Attach (top) and Edit directly (bottom).
  const dragFileOverBar = (type: "dragover" | "dragleave" | "drop", name: string, mimeType: string, yRatio: number, base64?: string) =>
    page.evaluate(({ type, name, mimeType, yRatio, base64 }) => {
      const host = document.getElementById("bar")!;
      const rect = host.getBoundingClientRect();
      const dt = new DataTransfer();
      const bytes = base64 ? Uint8Array.from(atob(base64), c => c.charCodeAt(0)) : new Uint8Array([0x68, 0x69]);
      dt.items.add(new File([bytes], name, { type: mimeType }));
      host.dispatchEvent(new DragEvent(type, {
        bubbles: true,
        cancelable: true,
        dataTransfer: dt,
        clientX: rect.left + rect.width * 0.5,
        clientY: rect.top + rect.height * yRatio,
      }));
    }, { type, name, mimeType, yRatio, base64 });

  await dragFileOverBar("dragover", "notes.txt", "text/plain", 0.3);
  await expect(page.locator("#ddrop")).toBeVisible();
  await expect(page.locator("#ddrop.ddrop-split")).toHaveCount(0);
  await dragFileOverBar("dragleave", "notes.txt", "text/plain", 0.3);
  await expect(page.locator("#ddrop")).toHaveCount(0);

  await dragFileOverBar("dragover", "sample.png", "image/png", 0.25, samplePngB64);
  await expect(page.locator('#ddrop [data-drop-zone="attach"]')).toHaveAttribute("data-active", "true");
  await expect(page.locator('#ddrop [data-drop-zone="edit"]')).not.toHaveAttribute("data-active", "true");
  await dragFileOverBar("dragover", "sample.png", "image/png", 0.75, samplePngB64);
  await expect(page.locator('#ddrop [data-drop-zone="edit"]')).toHaveAttribute("data-active", "true");
  await expect(page.locator('#ddrop [data-drop-zone="attach"]')).not.toHaveAttribute("data-active", "true");

  // Dropping on the top square attaches to chat without opening the image editor.
  await dragFileOverBar("drop", "sample.png", "image/png", 0.25, samplePngB64);
  await expect(page.locator("#ddrop")).toHaveCount(0);
  await expect(page.locator(".dthumb")).toHaveCount(1);
  await expect(page.locator("#side-panel")).toHaveCount(0);
  const askAfterAttach = await ask.boundingBox();
  if (!askAfterAttach) throw new Error("Missing #ask after attachment");

  // Dropping on the bottom square attaches and opens the main-pane Image Studio directly (without opening #side-panel).
  await page.getByRole("button", { name: "Remove image 1" }).click();
  await expect(page.locator(".dthumb")).toHaveCount(0);
  await dragFileOverBar("drop", "sample.png", "image/png", 0.75, samplePngB64);
  await expect(page.locator(".dthumb")).toHaveCount(1);
  await expect(page.locator("#side-panel")).toHaveCount(0);

  const studio = page.locator("#image-studio");
  await expect(studio.getByLabel("Highlight canvas")).toBeVisible();

  // Minimizing folds Image Studio into #image-studio-mini and reveals New chat steady in place without hijacking #ask.
  await studio.locator('[data-studio="minimize"]').click();
  await expect(studio).toBeHidden();
  await expect(page.locator("#image-studio-mini")).toBeVisible();
  await expect(page.getByRole("button", { name: "Edit image 1" })).toHaveAttribute("aria-pressed", "true");
  await expect(page.locator(".dwelcome > h1")).toBeVisible();
  await expect(ask).not.toHaveAttribute("placeholder", "Describe your changes…");
  const askDuring = await ask.boundingBox();
  expect(askDuring !== null && askDuring.y > 220 && Math.abs(askDuring.y - askAfterAttach.y) < 60).toBe(true);
  await page.locator('#image-studio-mini [data-studio="expand"]').click();
  await expect(studio).toBeVisible();
  await expect(page.locator("#image-studio-mini")).toHaveCount(0);

  for (const selector of [".cc-iedit-tools", ".cc-iedit-hint"]) {
    await expect(studio.locator(selector)).toHaveCSS("background-color", /^rgb\(/);
  }

  // Editor's own searchable ModelPicker pill shows recent model, pricing, Auto option, and custom IDs.
  const editModelPill = studio.locator("#imageEditModel");
  await expect(editModelPill).toContainText("Qwen-Image-3.5");
  await editModelPill.click();
  const picker = page.getByRole("dialog", { name: "Image editing model" });
  await expect(picker.getByRole("radiogroup")).toHaveCount(0);
  await picker.getByRole("button", { name: "OpenRouter" }).click();
  await expect(picker.getByRole("option", { name: /Qwen-Image-3\b/ }).first()).toContainText("$0.03");
  await picker.getByRole("combobox").fill("Qwen-Image-3");
  await picker.getByRole("combobox").press("Enter");
  await expect(editModelPill).toContainText("Qwen-Image-3");

  // Unmarked scope starts on Whole; Lock rest and Crop require a mark; hover tips explain each option.
  const scopeGroup = studio.getByRole("group", { name: "Edit area" });
  await expect(scopeGroup.getByRole("button", { name: "Whole" })).toHaveAttribute("aria-pressed", "true");
  await expect(scopeGroup.getByRole("button", { name: "Lock rest" })).toBeDisabled();
  await expect(scopeGroup.getByRole("button", { name: "Crop" })).toBeDisabled();
  await expect(studio.locator(".cc-iedit-help")).toContainText("Lock rest keeps outside pixels untouched");

  const sizeGroup = studio.getByRole("group", { name: "Output resolution" });
  await sizeGroup.getByRole("button", { name: "2K" }).click();
  await expect(sizeGroup.getByRole("button", { name: "2K" })).toHaveAttribute("aria-pressed", "true");

  // Cmd+scroll zooms around cursor and shows the floating zoom reset pill; clicking it resets to 100%.
  const canvas = studio.getByLabel("Highlight canvas");
  const baseCanvasBox = await canvas.boundingBox();
  if (!baseCanvasBox) throw new Error("Missing highlight canvas");
  await page.mouse.move(baseCanvasBox.x + baseCanvasBox.width * 0.5, baseCanvasBox.y + baseCanvasBox.height * 0.5);
  await canvas.dispatchEvent("wheel", {
    deltaY: -120,
    ctrlKey: true,
    clientX: baseCanvasBox.x + baseCanvasBox.width * 0.5,
    clientY: baseCanvasBox.y + baseCanvasBox.height * 0.5,
    bubbles: true,
    cancelable: true,
  });
  const zoomBtn = studio.locator(".cc-iedit-zoom");
  await expect(zoomBtn).toBeVisible();
  await zoomBtn.click();
  await expect(zoomBtn).toHaveCount(0);

  // Brush + Eraser trims painted marks cleanly.
  await studio.getByRole("button", { name: "Brush highlight" }).click();
  await page.mouse.move(baseCanvasBox.x + baseCanvasBox.width * 0.25, baseCanvasBox.y + baseCanvasBox.height * 0.5);
  await page.mouse.down();
  await page.mouse.move(baseCanvasBox.x + baseCanvasBox.width * 0.75, baseCanvasBox.y + baseCanvasBox.height * 0.5, { steps: 8 });
  await page.mouse.up();
  await expect(studio.getByLabel("Amber highlight modification")).toBeVisible();
  await studio.getByRole("button", { name: "Erase marks" }).click();
  const eraseCanvasBox = await canvas.boundingBox();
  if (!eraseCanvasBox) throw new Error("Missing canvas for eraser");
  await page.mouse.move(eraseCanvasBox.x + eraseCanvasBox.width * 0.15, eraseCanvasBox.y + eraseCanvasBox.height * 0.5);
  await page.mouse.down();
  await page.mouse.move(eraseCanvasBox.x + eraseCanvasBox.width * 0.85, eraseCanvasBox.y + eraseCanvasBox.height * 0.5, { steps: 12 });
  await page.mouse.up();
  await expect(studio.getByLabel("Amber highlight modification")).toHaveCount(0);

  // Exceeding 16 marked boxes shows a clear limit and blocks Apply.
  await studio.getByRole("button", { name: "Brush highlight" }).click();
  for (let i = 0; i < 17; i++) {
    await page.mouse.click(baseCanvasBox.x + baseCanvasBox.width * (0.1 + (i % 8) * 0.1), baseCanvasBox.y + baseCanvasBox.height * (i < 8 ? 0.3 : 0.7));
  }
  await expect(studio.locator(".cc-iedit-err")).toContainText("Lock unmarked pixels supports up to 16 marked boxes (17 marked).");
  await expect(studio.getByRole("button", { name: "Apply edit" })).toBeDisabled();
  await studio.getByRole("button", { name: "Clear marks" }).click();

  // Drawing a box auto-switches Edit area to Lock rest, hides the general input, and supports 8-way resize + undo + color cycling.
  await studio.getByRole("button", { name: "Point or drag a colored region box" }).click();
  await page.mouse.click(baseCanvasBox.x + baseCanvasBox.width * 0.5, baseCanvasBox.y + baseCanvasBox.height * 0.5);
  await expect(scopeGroup.getByRole("button", { name: "Lock rest" })).toHaveAttribute("aria-pressed", "true");
  await expect(studio.locator(".cc-iedit-input")).toHaveCount(0);
  await expect(studio.locator(".cc-iedit-rh")).toHaveCount(8);

  const regionEl = studio.locator(".cc-iedit-region").first();
  const beforeResize = await regionEl.boundingBox();
  const nwHandle = studio.locator(".cc-iedit-rh-nw").first();
  const nwBox = await nwHandle.boundingBox();
  if (!beforeResize || !nwBox) throw new Error("Missing region or nw handle");
  await page.mouse.move(nwBox.x + nwBox.width / 2, nwBox.y + nwBox.height / 2);
  await page.mouse.down();
  await page.mouse.move(nwBox.x - 24, nwBox.y - 20, { steps: 4 });
  await page.mouse.up();
  const afterResize = await regionEl.boundingBox();
  expect(afterResize && afterResize.width > beforeResize.width + 12).toBe(true);

  // Meta+Z undoes the 8-way resize before undoing the box itself.
  await studio.getByLabel("Red box modification").focus();
  await page.keyboard.press("Meta+z");
  const undoneResize = await regionEl.boundingBox();
  expect(undoneResize && Math.abs(undoneResize.width - beforeResize.width) < 3).toBe(true);

  // Color chip cycles Red -> Blue, and Enter inside the box input submits directly.
  await studio.getByRole("button", { name: "Change red box color" }).last().click();
  const blueInput = studio.getByLabel("Blue box modification");
  await expect(blueInput).toBeVisible();
  await scopeGroup.getByRole("button", { name: "Crop" }).click();
  await blueInput.fill("Lighten this spot");
  await blueInput.press("Enter");

  await expect.poll(async () => (await edits(page)).length).toBe(1);
  expect(await sent(page)).toEqual([]);
  const editCall = (await edits(page))[0];
  expect(editCall).toMatchObject({
    baseFileId: null,
    baseImage: samplePngUri,
    guideImage: expect.stringMatching(/^data:image\/jpeg;base64,/),
    model: "openrouter:qwen/qwen-image-3",
    size: "2K",
    cropEdit: true,
    userMessage: "- Blue box: Lighten this spot",
  });
  expect(editCall.editBoxes).toHaveLength(1);
  expect(String(editCall.prompt)).toContain("Lighten this spot");

  // Freeform Lasso tool draws a closed polygon loop, supports drag-to-move + Cmd+Z undo + color cycle,
  // and passes `editPolygons` (with `editBoxes: []`) in `Lock rest` mode.
  await studio.getByRole("button", { name: "Draw a freeform colored lasso" }).click();
  const lassoCanvasBox = await canvas.boundingBox();
  if (!lassoCanvasBox) throw new Error("Missing canvas for lasso");
  await page.mouse.move(lassoCanvasBox.x + lassoCanvasBox.width * 0.5, lassoCanvasBox.y + lassoCanvasBox.height * 0.2);
  await page.mouse.down();
  await page.mouse.move(lassoCanvasBox.x + lassoCanvasBox.width * 0.8, lassoCanvasBox.y + lassoCanvasBox.height * 0.5, { steps: 4 });
  await page.mouse.move(lassoCanvasBox.x + lassoCanvasBox.width * 0.5, lassoCanvasBox.y + lassoCanvasBox.height * 0.8, { steps: 4 });
  await page.mouse.move(lassoCanvasBox.x + lassoCanvasBox.width * 0.2, lassoCanvasBox.y + lassoCanvasBox.height * 0.5, { steps: 4 });
  await page.mouse.up();

  const lassoEl = studio.locator(".cc-iedit-region.lasso").first();
  await expect(lassoEl).toBeVisible();
  await expect(studio.locator(".cc-iedit-rh")).toHaveCount(0);
  const redLassoInput = studio.getByPlaceholder("What should change in the red lasso?");
  await expect(redLassoInput).toBeVisible();

  const beforeMove = await lassoEl.boundingBox();
  if (!beforeMove) throw new Error("Missing lasso bounding box");
  await page.mouse.move(beforeMove.x + beforeMove.width * 0.5, beforeMove.y + beforeMove.height * 0.5);
  await page.mouse.down();
  await page.mouse.move(beforeMove.x + beforeMove.width * 0.5 + 24, beforeMove.y + beforeMove.height * 0.5 + 16, { steps: 4 });
  await page.mouse.up();
  const afterMove = await lassoEl.boundingBox();
  expect(afterMove !== null && afterMove.x > beforeMove.x + 12).toBe(true);

  await redLassoInput.focus();
  await page.keyboard.press("Meta+z");
  const undoneMove = await lassoEl.boundingBox();
  expect(undoneMove !== null && Math.abs(undoneMove.x - beforeMove.x) < 3).toBe(true);

  await studio.getByRole("button", { name: "Change red lasso color" }).last().click();
  const blueLassoInput = studio.getByPlaceholder("What should change in the blue lasso?");
  await expect(blueLassoInput).toBeVisible();
  await scopeGroup.getByRole("button", { name: "Lock rest" }).click();
  await blueLassoInput.fill("Turn the diamond emerald");
  await blueLassoInput.press("Enter");

  await expect.poll(async () => (await edits(page)).length).toBe(2);
  const lassoCall = (await edits(page))[1] as {
    baseFileId: string | null;
    guideImage: string | null;
    cropEdit: boolean;
    editBoxes: unknown[];
    editPolygons: { points: { x: number; y: number }[] }[];
    userMessage: string;
    prompt: string;
  };
  expect(lassoCall.baseFileId).toBe("pic-edited");
  expect(lassoCall.guideImage).toMatch(/^data:image\/jpeg;base64,/);
  expect(lassoCall.cropEdit).toBe(false);
  expect(lassoCall.editBoxes).toEqual([]);
  expect(lassoCall.editPolygons).toHaveLength(1);
  expect(lassoCall.editPolygons[0].points.length).toBeGreaterThanOrEqual(4);
  expect(lassoCall.userMessage).toContain("- Blue lasso: Turn the diamond emerald");
  expect(lassoCall.prompt).toContain("Inside the blue lasso in image 2");

  // Image Studio stays open after the generation completes; pressing Escape closes it cleanly.
  await expect(studio).toBeVisible();
  await page.keyboard.press("Escape");
  await expect(studio).toHaveCount(0);

  const bubble = page.locator(".dcoderen.user .said").last();
  await expect(bubble).toContainText("Turn the diamond emerald");
  await expect(bubble).not.toContainText("Blue lasso");
  await expect(bubble).not.toContainText("Use image 1");
  await expect(bubble).not.toContainText("edit_boxes");
  await expect(page.locator(".dpicwrap")).toHaveCount(1);
  await expect(page.locator(".drpic")).toHaveCount(1);
  expect(errors).toEqual([]);
});

test("draft and saved 4006x5333 crop edits preserve the original bytes and align preview, boxes and guide", { tag: "@webkit" }, async ({ page }) => {
  const errors = pageErrors(page);
  // Portrait 4006x5333 photo (>2 MiB data URI) with a teal target patch centered at normalized (0.60, 0.70).
  const photo4006 = makeIndexedPng(4006, 5333, {
    comment: `real-4006x5333-${"x".repeat(1_800_000)}`,
    patch: { x0: 2300, y0: 3630, x1: 2510, y1: 3840 },
  });
  const expectedOriginalUri = `data:image/png;base64,${photo4006.toString("base64")}`;
  expect(expectedOriginalUri.length).toBeGreaterThan(2 * 1024 * 1024);

  await openDesktop(page, {
    ...responses,
    picture: expectedOriginalUri,
    open_session: [
      {
        role: "user",
        text: "Saved portrait",
        at: 1,
        images: [{ id: "pic-4006", mime: "image/png", width: 4006, height: 5333 }],
        mentions: [],
        model: "",
        thinking: "",
      },
      { role: "assistant", steps: [{ kind: "text", html: "<p>Ready.</p>" }], replies: [], model: "" },
    ],
  }, "simple");
  await page.evaluate(() => window.__navigation.open({ chat: { session: "chat-one" } }));
  await expect(page.locator(".dreplytext").first()).toBeVisible();

  // 1) Draft crop workflow on an unsent 4006x5333 upload.
  const chooser = page.waitForEvent("filechooser");
  await choose(page, "Files…");
  await (await chooser).setFiles({ name: "portrait.png", mimeType: "image/png", buffer: photo4006 });
  await page.getByRole("button", { name: "Edit image 1" }).click();

  const studio = page.locator("#image-studio");
  await expect(studio.locator(".cc-iedit-help")).toContainText("4006 × 5333 px");
  await expect(studio.locator(".cc-iedit-bar")).not.toContainText("4096");
  await expect(studio.locator(".cc-iedit-bar")).not.toContainText("2 MB");

  const canvas = studio.getByLabel("Highlight canvas");
  await expect(canvas).toBeVisible();
  const canvasBox = await canvas.boundingBox();
  if (!canvasBox) throw new Error("Missing highlight canvas box");
  // Overlay canvas must match the contained 4006:5333 portrait aspect ratio, not the wider letterboxed stage.
  expect(Math.abs(canvasBox.width / canvasBox.height - 4006 / 5333)).toBeLessThan(0.01);

  await page.mouse.click(canvasBox.x + canvasBox.width * 0.6, canvasBox.y + canvasBox.height * 0.7);
  const draftRed = studio.getByLabel("Red box modification");
  await draftRed.fill("Clean up the teal patch");
  await studio.getByRole("group", { name: "Edit area" }).getByRole("button", { name: "Crop" }).click();
  await expect(studio.locator(".cc-iedit-count")).toHaveText("1/16");

  await draftRed.press("Enter");
  await expect.poll(async () => (await edits(page)).length).toBe(1);
  expect(await sent(page)).toEqual([]);
  const draftSent = (await edits(page))[0] as {
    baseFileId: string | null;
    baseImage: string;
    guideImage: string;
    cropEdit: boolean;
    editBoxes: { ymin: number; xmin: number; ymax: number; xmax: number }[];
  };
  expect(draftSent.baseFileId).toBeNull();
  expect(draftSent.baseImage).toBe(expectedOriginalUri);
  expect(draftSent.guideImage).toMatch(/^data:image\/jpeg;base64,/);
  expect(draftSent.guideImage.length).toBeLessThanOrEqual(2 * 1024 * 1024);
  expect(draftSent.cropEdit).toBe(true);
  expect(draftSent.editBoxes).toHaveLength(1);
  const [editBox] = draftSent.editBoxes;
  expect(Math.abs((editBox.xmin + editBox.xmax) / 2 - 600)).toBeLessThanOrEqual(6);
  expect(Math.abs((editBox.ymin + editBox.ymax) / 2 - 700)).toBeLessThanOrEqual(6);

  // Verify guide dimensions align to 4006x5333 (1538x2048) and the painted red border lands on editBox's left edge.
  const guideCheck = await page.evaluate(async ({ guideUri, editBox }) => {
    const img = new Image();
    img.src = guideUri;
    await img.decode();
    const c = document.createElement("canvas");
    c.width = img.naturalWidth;
    c.height = img.naturalHeight;
    const cx = c.getContext("2d")!;
    cx.drawImage(img, 0, 0);
    const borderX = Math.round((editBox.xmin / 1000) * c.width);
    const midY = Math.round(((editBox.ymin + editBox.ymax) / 2000) * c.height);
    const borderPx = cx.getImageData(borderX, midY, 1, 1).data;
    const outsidePx = cx.getImageData(Math.round(0.1 * c.width), Math.round(0.1 * c.height), 1, 1).data;
    return {
      width: c.width,
      height: c.height,
      borderRedDominance: borderPx[0] - borderPx[2],
      outsideNavyBlueDominance: outsidePx[2] - outsidePx[0],
    };
  }, { guideUri: draftSent.guideImage, editBox });
  expect(guideCheck.width).toBe(1538);
  expect(guideCheck.height).toBe(2048);
  expect(guideCheck.borderRedDominance).toBeGreaterThan(100);
  expect(guideCheck.outsideNavyBlueDominance).toBeGreaterThan(40);

  // 2) Saved 4006x5333 picture crop workflow from chat card (Escape closes the persistent draft Studio first).
  await expect(studio).toBeVisible();
  await page.keyboard.press("Escape");
  await expect(studio).toHaveCount(0);
  await page.locator(".dpicwrap .edit-cta").first().click();
  await expect(studio).toBeVisible();
  await expect(studio.locator(".cc-iedit-help")).toContainText("4006 × 5333 px");
  const savedCanvas = studio.getByLabel("Highlight canvas");
  const savedBox = await savedCanvas.boundingBox();
  if (!savedBox) throw new Error("Missing saved highlight canvas box");
  expect(Math.abs(savedBox.width / savedBox.height - 4006 / 5333)).toBeLessThan(0.01);

  await page.mouse.click(savedBox.x + savedBox.width * 0.6, savedBox.y + savedBox.height * 0.7);
  await studio.getByLabel("Red box modification").fill("Polish the saved patch");
  await studio.getByRole("group", { name: "Edit area" }).getByRole("button", { name: "Crop" }).click();
  await expect(studio.locator(".cc-iedit-count")).toHaveText("1/16");
  await studio.getByRole("button", { name: "Apply edit" }).click();

  await expect.poll(async () => (await edits(page)).length).toBe(2);
  expect(await sent(page)).toEqual([]);
  const savedSent = (await edits(page))[1] as {
    baseFileId: string;
    baseImage: string | null;
    guideImage: string;
    cropEdit: boolean;
    mentions: unknown[];
  };
  expect(savedSent.baseFileId).toBe("pic-4006");
  expect(savedSent.baseImage).toBeNull();
  expect(savedSent.mentions).toEqual([{ kind: "picture", id: "pic-4006", name: "picture-1" }]);
  expect(savedSent.guideImage).toMatch(/^data:image\/jpeg;base64,/);
  expect(savedSent.guideImage.length).toBeLessThanOrEqual(2 * 1024 * 1024);
  expect(savedSent.cropEdit).toBe(true);
  expect(errors).toEqual([]);
});

test("iterative image editing displays every generated picture card with hold-to-compare and compact edit bubbles", async ({ page }) => {
  const errors = pageErrors(page);
  const svgOrig = `<svg xmlns="http://www.w3.org/2000/svg" width="320" height="200"><rect width="320" height="200" fill="#2b3d4f"/></svg>`;
  const svgV1 = `<svg xmlns="http://www.w3.org/2000/svg" width="320" height="200"><rect width="320" height="200" fill="#4f7754"/></svg>`;
  const svgV2 = `<svg xmlns="http://www.w3.org/2000/svg" width="320" height="200"><rect width="320" height="200" fill="#8b5e3c"/></svg>`;
  const uriOrig = `data:image/svg+xml;base64,${Buffer.from(svgOrig).toString("base64")}`;
  const uriV1 = `data:image/svg+xml;base64,${Buffer.from(svgV1).toString("base64")}`;
  const uriV2 = `data:image/svg+xml;base64,${Buffer.from(svgV2).toString("base64")}`;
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
              prompt: "Use image 1 as the clean base.\n- Inside the red box in image 2 [580, 390, 720, 610]: Lit cabin windows",
              cost_usd: "0.024",
              input_tokens: 1290,
              output_tokens: 1320,
              total_tokens: 2610,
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
    picture: uriOrig,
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
      grok_connected: null,
      grok_email: null,
    },
    server_keys: {
      can_change: true,
      keys: [
        { service: "fal", configured: true, source: "saved", last4: "1234" },
        { service: "google", configured: true, source: "saved", last4: "9999" },
        { service: "open_ai", configured: true, source: "saved", last4: "5678" },
      ],
    },
  }, "simple");
  const svgV3 = `<svg xmlns="http://www.w3.org/2000/svg" width="320" height="200"><rect width="320" height="200" fill="#c97b36"/></svg>`;
  const uriV3 = `data:image/svg+xml;base64,${Buffer.from(svgV3).toString("base64")}`;
  await page.evaluate(({ uriOrig, uriV1, uriV2, uriV3 }) => {
    const baseInvoke = window.__TAURI__.core.invoke;
    let currentHistory = structuredClone(
      (window.__navigation.calls().find(() => false), null) as unknown,
    );
    void currentHistory;
    let extraTurns: unknown[] = [];
    window.__TAURI__.core.invoke = async <T>(called: string, args?: Record<string, unknown>) => {
      if (called === "picture") {
        const id = args?.id;
        return (id === "pic-orig" ? uriOrig : id === "pic-v1" ? uriV1 : id === "pic-v3" ? uriV3 : uriV2) as T;
      }
      if (called === "open_session") {
        const base = await baseInvoke<unknown[]>(called, args);
        return [...base, ...extraTurns] as T;
      }
      if (called === "edit_image") {
        await baseInvoke(called, args);
        if (args?.model === "google:gemini-nano-banana-3") {
          return {
            session_id: "chat-one",
            file: null,
            model: "google:gemini-nano-banana-3",
            cost_usd: null,
            failure: {
              service: "Google AI",
              model: "google:gemini-nano-banana-3",
              refusal: true,
              message: "gemini-nano-banana-3 on Google AI refused this edit (Google returned no image).",
            },
          } as T;
        }
        const userMessage = String(args?.userMessage ?? "");
        extraTurns = [
          {
            role: "user",
            text: userMessage,
            html: `<p>${userMessage}</p>`,
            at: 3,
            images: [],
            mentions: Array.isArray(args?.mentions) ? args.mentions : [],
            model: String(args?.model ?? ""),
            thinking: "",
          },
          {
            role: "assistant",
            steps: [{
              kind: "tool",
              name: "image_gen",
              label: "Making a picture…",
              success: true,
              route: null,
              shown: null,
              file: null,
              images: [{
                file: { id: "pic-v3", name: "cabin-lantern.png", mime: "image/png", size: 512 },
                caption: "",
                generated: {
                  prompt: String(args?.prompt ?? ""),
                  cost_usd: "0.030",
                  model: String(args?.model ?? ""),
                  locked_pixels: true,
                  crop_edit: Boolean(args?.cropEdit),
                  edit_boxes: Array.isArray(args?.editBoxes) ? args?.editBoxes : [],
                  sources: [{ file_id: String(args?.baseFileId ?? "pic-v2") }],
                },
              }],
              products: null,
              cards: null,
              chart: null,
              agent: null,
              output: "",
              arguments: null,
            }],
            replies: [],
            model: String(args?.model ?? ""),
          },
        ];
        return {
          session_id: "chat-one",
          file: { id: "pic-v3", name: "cabin-lantern.png", mime: "image/png", size: 512 },
          model: String(args?.model ?? "openrouter:qwen/qwen-image-3"),
          cost_usd: "0.030",
          failure: null,
        } as T;
      }
      return baseInvoke<T>(called, args);
    };
    window.__navigation.open({ chat: { session: "chat-one" } });
  }, { uriOrig, uriV1, uriV2, uriV3 });

  // User edit bubble shows compact source thumbnail chip (v1) + colored edit line without @cabin-sunset.png or Red box: boilerplate.
  const note = page.locator(".dcoderen.user .said").last();
  await expect(note.locator(".dedit-source-badge")).toHaveText("v1");
  await expect(note).toContainText("Warm golden light inside the windows");
  await expect(note).not.toContainText("Edit @");
  await expect(note).not.toContainText("Red box");
  await expect(note).not.toContainText("Use image 1");

  // Every generated edit reply renders its actual picture card (no picture-less .diter-update banner), while guide image stays hidden.
  await expect(page.locator(".dpicwrap")).toHaveCount(1);
  await expect(page.locator(".dpicwrap .iter-badge")).toHaveText("3");
  await expect(page.locator(".diter-update")).toHaveCount(0);
  await expect(page.locator(".drpic")).toHaveCount(2);
  await expect(page.locator(".drpic").nth(0).locator(".iter-badge")).toHaveText("v1");
  const v2Card = page.locator(".drpic").nth(1);
  await expect(v2Card.locator(".drpic-usage")).toHaveText("2.6k tok · $0.024");
  const v2Compare = v2Card.locator(".iter-badge");
  await expect(v2Compare).toHaveText("v2");
  await expect(v2Card.locator("img")).toHaveAttribute("src", uriV2);

  // Holding the compare badge on v2 previews v1 in place, and releasing restores v2.
  const cmpBox = await v2Compare.boundingBox();
  if (!cmpBox) throw new Error("Missing v2 compare badge");
  await page.mouse.move(cmpBox.x + cmpBox.width / 2, cmpBox.y + cmpBox.height / 2);
  await page.mouse.down();
  await expect(v2Compare).toHaveText("v1");
  await expect(v2Card.locator("img")).toHaveAttribute("src", uriV1);
  await page.mouse.up();
  await expect(v2Card.locator("img")).toHaveAttribute("src", uriV2);

  // Clicking Edit on the first image opens the main-pane Image Studio on the newest version (v2).
  await page.locator(".dpicwrap .edit-cta").click();
  await expect(page.locator("#side-panel")).toHaveCount(0);
  const studio = page.locator("#image-studio");
  await expect(studio).toBeVisible();
  await expect(studio.locator(".cc-iters")).toContainText("v2");
  await expect(studio.locator(".cc-iters-prompt")).toContainText("Lit cabin windows");
  await expect(studio.locator(".cc-iters-prompt")).not.toContainText("Use image 1");
  await expect(studio.getByRole("tab")).toHaveCount(3);
  await expect(studio.getByRole("tab").last()).toContainText("$0.024");
  await expect(studio.locator(".cc-iters-usage")).toHaveText("2,610 tok · $0.024");
  await expect(studio.locator(".cc-iedit-help")).toContainText("320 × 200 px");

  // Check model-dependent resolution pills via ModelPicker (fal disables fixed sizes, OpenAI shows 1024, OpenRouter enables 4K).
  const pickModelInEditor = async (serviceName: string, modelLabel: string) => {
    await studio.locator("#imageEditModel").click();
    const dlg = page.getByRole("dialog", { name: "Image editing model" });
    await dlg.getByRole("button", { name: serviceName, exact: true }).click();
    await dlg.getByRole("option", { name: new RegExp(modelLabel) }).first().click();
  };

  const sizeGroup = studio.getByRole("group", { name: "Output resolution" });
  await pickModelInEditor("fal", "Qwen-Image-3.5");
  await expect(sizeGroup.getByRole("button", { name: "1K" })).toBeDisabled();
  await pickModelInEditor("OpenAI", "GPT-Image 2.6");
  await expect(sizeGroup.locator("button")).toHaveText(["Auto", "1024"]);
  await pickModelInEditor("Google AI", "Nano Banana 3");
  await sizeGroup.getByRole("button", { name: "4K" }).click();

  const canvas = studio.getByLabel("Highlight canvas");
  await expect(canvas).toBeVisible();
  const box1 = await canvas.boundingBox();
  if (!box1) throw new Error("No highlight canvas");
  await page.mouse.click(box1.x + box1.width * 0.3, box1.y + box1.height * 0.4);
  await studio.getByLabel("Red box modification").fill("Add warm lantern glow");

  const box2 = await canvas.boundingBox();
  if (!box2) throw new Error("No highlight canvas after first region");
  await page.mouse.click(box2.x + box2.width * 0.75, box2.y + box2.height * 0.65);
  await studio.getByLabel("Blue box modification").fill("Add pine tree");

  const scopeGroup = studio.getByRole("group", { name: "Edit area" });
  await expect(scopeGroup.getByRole("button", { name: "Lock rest" })).toHaveAttribute("aria-pressed", "true");
  await scopeGroup.getByRole("button", { name: "Crop" }).click();
  await expect(studio.locator(".cc-iedit-count")).toHaveText("2/16");
  await studio.getByRole("button", { name: "Apply edit" }).click();

  // Model refusal keeps Image Studio open with boxes, inputs, and 1-click fallback retry buttons, saving 0 chat turns.
  await expect(studio).toBeVisible();
  await expect(studio.locator(".cc-iedit-err")).toContainText("gemini-nano-banana-3 on Google AI refused this edit (Google returned no image).");
  await expect(studio.locator(".cc-iedit-count")).toHaveText("2/16");
  await expect(studio.getByLabel("Red box modification")).toHaveValue("Add warm lantern glow");
  await expect(studio.getByLabel("Blue box modification")).toHaveValue("Add pine tree");
  expect(await sent(page)).toEqual([]);
  await expect(page.locator(".drpic")).toHaveCount(2);

  // Clicking a fallback model retries directly with the same boxes, crop scope, and 4K resolution,
  // clearing the refusal alert and advancing Image Studio live to v3 (4 of 4).
  await studio.getByRole("button", { name: "Try Qwen-Image-3 (OpenRouter)", exact: true }).click();
  await expect(studio.locator(".cc-iedit-err")).toHaveCount(0);
  await expect(studio.locator(".cc-iters")).toContainText("v3");
  await expect(studio.getByRole("tab")).toHaveCount(4);

  // Clicking Reuse marks and prompt reloads v3's 2 region boxes, wording, and Crop scope back onto its parent picture (v2).
  await studio.getByRole("button", { name: "Reuse marks and prompt" }).click();
  await expect(studio.getByRole("tab", { name: /^v2\b/ })).toHaveAttribute("aria-selected", "true");
  await expect(studio.locator(".cc-iedit-region")).toHaveCount(2);
  await expect(studio.locator(".cc-iedit-count")).toHaveText("2/16");
  await expect(studio.getByLabel("Red box modification")).toHaveValue("Add warm lantern glow");
  await expect(studio.getByLabel("Blue box modification")).toHaveValue("Add pine tree");
  await expect(scopeGroup.getByRole("button", { name: "Crop" })).toHaveAttribute("aria-pressed", "true");

  // Minimize back to conversation to inspect the updated chat cards and compact user edit bubble.
  await studio.locator('[data-studio="minimize"]').click();
  await expect(studio).toBeHidden();
  await expect(page.locator("#image-studio-mini")).toBeVisible();

  await expect.poll(async () => (await edits(page)).length).toBe(2);
  expect(await sent(page)).toEqual([]);
  const [refusedCall, succeededCall] = await edits(page);
  expect(refusedCall.model).toBe("google:gemini-nano-banana-3");
  expect(succeededCall).toMatchObject({
    baseFileId: "pic-v2",
    baseImage: null,
    guideImage: expect.stringMatching(/^data:image\/jpeg;base64,/),
    model: "openrouter:qwen/qwen-image-3",
    size: "4K",
    cropEdit: true,
    mentions: [{ kind: "picture", id: "pic-v2", name: "cabin-windows.png" }],
  });
  expect(succeededCall.editBoxes).toHaveLength(2);
  expect(String(succeededCall.prompt)).toContain("Add warm lantern glow");
  expect(String(succeededCall.prompt)).toContain("Add pine tree");

  await expect(page.locator(".drpic")).toHaveCount(3);
  await expect(page.locator(".drpic").nth(2).locator(".iter-badge")).toHaveText("v3");
  const lastBubble = page.locator(".dcoderen.user .said").last();
  await expect(lastBubble.locator(".dedit-source-badge")).toHaveText("v2");
  await expect(lastBubble).toContainText("Add warm lantern glow");
  await expect(lastBubble).toContainText("Add pine tree");
  await expect(lastBubble).not.toContainText("Red box");
  await expect(lastBubble).not.toContainText("crop_edit");
  await expect(lastBubble).not.toContainText("4K");
  expect(errors).toEqual([]);
});

test("generated image card expands into Image Studio with in-progress spotlight, background minimize and server cancel", async ({ page }) => {
  const errors = pageErrors(page);
  const svgGen1 = `<svg xmlns="http://www.w3.org/2000/svg" width="320" height="200"><rect width="320" height="200" fill="#1f4e79"/></svg>`;
  const svgGen2 = `<svg xmlns="http://www.w3.org/2000/svg" width="320" height="200"><rect width="320" height="200" fill="#2e6b4e"/></svg>`;
  const uriGen1 = `data:image/svg+xml;base64,${Buffer.from(svgGen1).toString("base64")}`;
  const uriGen2 = `data:image/svg+xml;base64,${Buffer.from(svgGen2).toString("base64")}`;

  const generatedHistory = [
    {
      role: "user",
      text: "Generate an alpine lake at dusk",
      at: 1,
      images: [],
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
            file: { id: "gen-v1", name: "alpine-lake.jpg", mime: "image/jpeg", size: 6048 },
            caption: "",
            generated: {
              prompt: "Alpine lake at dusk",
              cost_usd: "0.039",
              input_tokens: 668,
              output_tokens: 1290,
              total_tokens: 1958,
              model: "google:gemini-nano-banana-3",
              locked_pixels: false,
              sources: [],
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
    open_session: generatedHistory,
    picture: uriGen1,
    server_keys: {
      can_change: true,
      keys: [{ service: "google", configured: true, source: "saved", last4: "9999" }],
    },
  }, "simple");

  await page.evaluate(({ uriGen1, uriGen2 }) => {
    const baseInvoke = window.__TAURI__.core.invoke;
    let extraTurns: unknown[] = [];
    let editSeq = 2;
    let releaseEdit: ((cancelled: boolean) => void) | null = null;
    (window as unknown as { __releaseImageEdit?: (cancelled: boolean) => void; __cancelledRuns?: string[] }).__cancelledRuns = [];
    (window as unknown as { __releaseImageEdit?: (cancelled: boolean) => void }).__releaseImageEdit = (cancelled: boolean) => {
      releaseEdit?.(cancelled);
      releaseEdit = null;
    };

    window.__TAURI__.core.invoke = async <T>(called: string, args?: Record<string, unknown>) => {
      if (called === "picture") {
        return (String(args?.id ?? "") === "gen-v1" ? uriGen1 : uriGen2) as T;
      }
      if (called === "open_session") {
        const base = await baseInvoke<unknown[]>(called, args);
        return [...base, ...extraTurns] as T;
      }
      if (called === "active_run") {
        return { id: "run-edit-83" } as T;
      }
      if (called === "cancel_run") {
        (window as unknown as { __cancelledRuns: string[] }).__cancelledRuns.push(String(args?.runId ?? ""));
        releaseEdit?.(true);
        releaseEdit = null;
        return null as T;
      }
      if (called === "edit_image") {
        await baseInvoke(called, args);
        const cancelled = await new Promise<boolean>(resolve => { releaseEdit = resolve; });
        if (cancelled) throw new Error("cancelled");
        const nextId = `gen-v${editSeq++}`;
        const sourceId = String(args?.baseFileId ?? "gen-v1");
        const userMessage = String(args?.userMessage ?? "");
        extraTurns = [
          ...extraTurns,
          {
            role: "user",
            text: userMessage,
            html: `<p>${userMessage}</p>`,
            at: editSeq,
            images: [],
            mentions: Array.isArray(args?.mentions) ? args.mentions : [],
            model: String(args?.model ?? ""),
            thinking: "",
          },
          {
            role: "assistant",
            steps: [{
              kind: "tool",
              name: "image_gen",
              label: "Making a picture…",
              success: true,
              route: null,
              shown: null,
              file: null,
              images: [{
                file: { id: nextId, name: "alpine-sailboat.jpg", mime: "image/jpeg", size: 6120 },
                caption: "",
                generated: {
                  prompt: String(args?.prompt ?? ""),
                  cost_usd: "0.042",
                  input_tokens: 1110,
                  output_tokens: 1290,
                  total_tokens: 2400,
                  model: "google:gemini-nano-banana-3",
                  locked_pixels: Array.isArray(args?.editBoxes) && args.editBoxes.length > 0,
                  crop_edit: args?.cropEdit === true,
                  edit_boxes: Array.isArray(args?.editBoxes) ? args.editBoxes : [],
                  sources: [{ file_id: sourceId }],
                },
              }],
              products: null,
              cards: null,
              chart: null,
              agent: null,
              output: "",
              arguments: null,
            }],
            replies: [],
            model: "",
          },
        ];
        return {
          session_id: "chat-one",
          file: { id: nextId, name: "alpine-sailboat.jpg", mime: "image/jpeg", size: 6120 },
          model: "google:gemini-nano-banana-3",
          cost_usd: "0.042",
          input_tokens: 1110,
          output_tokens: 1290,
          total_tokens: 2400,
          failure: null,
        } as T;
      }
      return baseInvoke<T>(called, args);
    };
    window.__navigation.open({ chat: { session: "chat-one" } });
  }, { uriGen1, uriGen2 });

  // Generated v1 image card shows compact tokens + cost badge and an Edit button.
  const genCard = page.locator(".drpic").first();
  await expect(genCard.locator(".drpic-usage")).toHaveText("2k tok · $0.039");
  await genCard.locator(".edit-cta").click();

  const studio = page.locator("#image-studio");
  await expect(studio).toBeVisible();
  await expect(studio.locator(".cc-iters-usage")).toHaveText("1,958 tok · $0.039");
  await expect(studio.locator(".cc-iters-prompt")).toContainText("Alpine lake at dusk");

  // Mark a box on the generated v1 picture and start an edit.
  const canvas = studio.getByLabel("Highlight canvas");
  await expect(canvas).toBeVisible();
  const cbox = await canvas.boundingBox();
  if (!cbox) throw new Error("Missing canvas box");
  await page.mouse.click(cbox.x + cbox.width * 0.5, cbox.y + cbox.height * 0.55);
  await studio.getByLabel("Red box modification").fill("Add a wooden sailboat");
  await studio.getByRole("button", { name: "Apply edit" }).click();

  // In-flight spotlight veil, region synthesis shimmer, floating status pill + timer, bar hairline, and pending v2 tile appear.
  await expect(studio.locator(".cc-iedit-veil")).toBeVisible();
  await expect(studio.locator(".cc-iedit-lock-pill")).toHaveText("Outside pixels locked");
  await expect(studio.locator(".cc-iedit-region.generating .cc-iedit-synth")).toBeVisible();
  await expect(studio.locator(".cc-iedit-flight")).toContainText("Generating v2");
  await expect(studio.locator(".cc-iedit-hairline")).toBeVisible();
  await expect(studio.locator(".cc-iter-tile.pending")).toContainText("v2 ·");

  // Minimize while generating keeps the edit running in the background above the conversation.
  await studio.locator('[data-studio="minimize"]').click();
  await expect(studio).toBeHidden();
  const mini = page.locator("#image-studio-mini.running");
  await expect(mini).toContainText("Generating v2…");
  await expect(page.locator(".drpic").first()).toBeVisible();
  await mini.locator('[data-studio="expand"]').click();
  await expect(studio).toBeVisible();

  // Cancelling aborts the server run via active_run -> cancel_run and restores the marked box and typed prompt intact.
  await studio.locator(".cc-iedit-cancel").click();
  await expect(studio.locator(".cc-iedit-flight")).toHaveCount(0);
  await expect(studio.getByLabel("Red box modification")).toHaveValue("Add a wooden sailboat");
  await expect.poll(() => page.evaluate(() => (window as unknown as { __cancelledRuns: string[] }).__cancelledRuns)).toEqual(["run-edit-83"]);

  // Re-applying and letting the server finish reveals v2 live in Image Studio with updated tokens and cost.
  await studio.getByRole("button", { name: "Apply edit" }).click();
  await expect(studio.locator(".cc-iedit-flight")).toContainText("Generating v2");
  await page.evaluate(() => (window as unknown as { __releaseImageEdit: (c: boolean) => void }).__releaseImageEdit(false));

  await expect(studio.locator(".cc-iters-usage")).toHaveText("2,400 tok · $0.042");
  await expect(studio.getByRole("tab")).toHaveCount(2);
  await expect(studio.locator(".cc-iters-cmp")).toHaveAttribute("aria-label", "Compare with v1");

  // Typing `\` in the prompt field inserts text normally without triggering hold-to-peek.
  const promptInput = studio.getByLabel("Describe image modification");
  await promptInput.focus();
  await page.keyboard.type("\\");
  await expect(promptInput).toHaveValue("\\");
  await expect(studio.locator(".cc-wipe-peek")).toHaveCount(0);
  await promptInput.fill("");
  await promptInput.evaluate((el: HTMLElement) => el.blur());

  // Holding `\` outside inputs peeks at full Before (v1), and releasing restores v2.
  await page.keyboard.down("\\");
  await expect(studio.locator(".cc-wipe-peek .cc-wipe-pill.before")).toHaveText("Before · v1");
  await expect(studio.locator(".cc-wipe-peek img")).toHaveAttribute("src", uriGen1);
  await page.keyboard.up("\\");
  await expect(studio.locator(".cc-wipe-peek")).toHaveCount(0);

  // Header wipe toggle syncs with IterationsStrip, renders Before/After layers + pills, supports drag + keyboard + synced 200%+ zoom.
  const wipeToggle = studio.locator('[data-studio="wipe-toggle"]');
  await wipeToggle.click();
  await expect(wipeToggle).toHaveAttribute("aria-pressed", "true");
  await expect(studio.locator(".cc-iters-cmp")).toHaveAttribute("aria-pressed", "true");
  await expect(studio.locator(".cc-studio-stage.wipe")).toBeVisible();
  await expect(studio.locator(".cc-wipe-pill.before")).toHaveText("Before · v1");
  await expect(studio.locator(".cc-wipe-pill.after")).toHaveText("After · v2");

  const wipeSlider = studio.getByRole("slider");
  await expect(wipeSlider).toHaveAttribute("aria-valuenow", "50");
  const wipeStageBox = await studio.locator(".cc-wipe-stage").boundingBox();
  const sliderBox = await wipeSlider.boundingBox();
  if (!wipeStageBox || !sliderBox) throw new Error("Missing wipe stage or slider box");

  await page.mouse.move(sliderBox.x + sliderBox.width / 2, sliderBox.y + sliderBox.height / 2);
  await page.mouse.down();
  await page.mouse.move(wipeStageBox.x + wipeStageBox.width * 0.25, sliderBox.y + sliderBox.height / 2);
  await page.mouse.up();
  await expect(wipeSlider).toHaveAttribute("aria-valuenow", "25");

  await page.keyboard.press("ArrowRight");
  await expect(wipeSlider).toHaveAttribute("aria-valuenow", "30");
  await expect(studio.getByRole("tab", { name: /^v2\b/ })).toHaveAttribute("aria-selected", "true");

  // Cmd+scroll zooms both Before and After layers in lockstep to 200%+.
  await studio.locator(".cc-wipe-stage").dispatchEvent("wheel", {
    deltaY: -180,
    metaKey: true,
    clientX: wipeStageBox.x + wipeStageBox.width * 0.5,
    clientY: wipeStageBox.y + wipeStageBox.height * 0.5,
  });
  await expect(studio.locator(".cc-iedit-zoom")).toContainText("225%");
  const transforms = await studio.locator(".cc-wipe-layer img").evaluateAll(
    imgs => imgs.map(img => (img as HTMLElement).style.transform),
  );
  expect(transforms).toHaveLength(2);
  expect(transforms[0].length).toBeGreaterThan(0);
  expect(transforms[0]).toBe(transforms[1]);

  // Return from wipe compare and reset zoom before exercising 1-click quick actions.
  await studio.locator(".cc-iedit-zoom").click();
  await wipeToggle.click();
  await expect(wipeToggle).toHaveAttribute("aria-pressed", "false");

  // 1-click quick actions: whole-image chips ("Remove BG", "Enhance") run with zero typing and hide while applying.
  const quickGroup = studio.getByRole("group", { name: "Quick actions" });
  await expect(quickGroup.locator(".cc-iedit-qchip")).toHaveText(["Remove BG", "Enhance"]);
  await quickGroup.getByRole("button", { name: "Remove BG" }).click();
  await expect(studio.locator(".cc-iedit-qactions")).toHaveCount(0);
  await expect(studio.locator(".cc-iedit-whole-shimmer")).toBeVisible();
  await page.evaluate(() => (window as unknown as { __releaseImageEdit: (c: boolean) => void }).__releaseImageEdit(false));
  await expect(studio.getByRole("tab")).toHaveCount(3);

  await quickGroup.getByRole("button", { name: "Enhance" }).click();
  await expect(studio.locator(".cc-iedit-qactions")).toHaveCount(0);
  await page.evaluate(() => (window as unknown as { __releaseImageEdit: (c: boolean) => void }).__releaseImageEdit(false));
  await expect(studio.getByRole("tab")).toHaveCount(4);

  // Marking a box switches quick actions to "Remove" (Lock rest) and "Fix detail" (Crop), running in 1 click without typing.
  const qbox1 = await studio.getByLabel("Highlight canvas").boundingBox();
  if (!qbox1) throw new Error("Missing canvas box for Remove quick action");
  await page.mouse.click(qbox1.x + qbox1.width * 0.4, qbox1.y + qbox1.height * 0.5);
  await expect(quickGroup.locator(".cc-iedit-qchip")).toHaveText(["Remove", "Fix detail"]);
  await quickGroup.getByRole("button", { name: "Remove" }).click();
  await expect(studio.locator(".cc-iedit-qactions")).toHaveCount(0);
  await expect(studio.locator(".cc-iedit-lock-pill")).toHaveText("Outside pixels locked");
  await page.evaluate(() => (window as unknown as { __releaseImageEdit: (c: boolean) => void }).__releaseImageEdit(false));
  await expect(studio.getByRole("tab")).toHaveCount(5);

  const qbox2 = await studio.getByLabel("Highlight canvas").boundingBox();
  if (!qbox2) throw new Error("Missing canvas box for Fix detail quick action");
  await page.mouse.click(qbox2.x + qbox2.width * 0.6, qbox2.y + qbox2.height * 0.45);
  await quickGroup.getByRole("button", { name: "Fix detail" }).click();
  await expect(studio.locator(".cc-iedit-qactions")).toHaveCount(0);
  await expect(studio.locator(".cc-iedit-lock-pill")).toHaveText("Crop detail · outside locked");
  await page.evaluate(() => (window as unknown as { __releaseImageEdit: (c: boolean) => void }).__releaseImageEdit(false));
  await expect(studio.getByRole("tab")).toHaveCount(6);

  const recordedEdits = await edits(page);
  const [removeBgCall, enhanceCall, removeMarkedCall, fixDetailCall] = recordedEdits.slice(-4);
  expect(removeBgCall).toMatchObject({
    guideImage: null,
    editBoxes: [],
    cropEdit: false,
  });
  expect(String(removeBgCall.userMessage)).toContain("Remove background");
  expect(String(removeBgCall.prompt)).toContain(
    "isolate the main foreground subject and replace the background with a clean solid neutral studio backdrop while keeping exact subject edges, hair, and lighting",
  );

  expect(enhanceCall).toMatchObject({
    guideImage: null,
    editBoxes: [],
    cropEdit: false,
  });
  expect(String(enhanceCall.userMessage)).toContain("Enhance image detail");
  expect(String(enhanceCall.prompt)).toContain(
    "increase clarity, fine surface texture, natural lighting balance, and crisp high-resolution detail while keeping the exact composition, colors, and subjects unchanged",
  );

  expect(removeMarkedCall).toMatchObject({
    guideImage: expect.stringMatching(/^data:image\/jpeg;base64,/),
    cropEdit: false,
  });
  expect(removeMarkedCall.editBoxes).toHaveLength(1);
  expect(String(removeMarkedCall.userMessage)).toContain("Remove marked object");
  expect(String(removeMarkedCall.prompt)).toContain(
    "remove the marked object completely and reconstruct the background to match surrounding textures, perspective, and lighting",
  );

  expect(fixDetailCall).toMatchObject({
    guideImage: expect.stringMatching(/^data:image\/jpeg;base64,/),
    cropEdit: true,
  });
  expect(fixDetailCall.editBoxes).toHaveLength(1);
  expect(String(fixDetailCall.userMessage)).toContain("Fix detail in marked area");
  expect(String(fixDetailCall.prompt)).toContain(
    "sharpen and restore crisp natural details, clean edges, and realistic surface texture inside this area",
  );

  expect(errors).toEqual([]);
});

test("inline chat overlay opens on click, Esc closes, right-click opens side panel, draft edits stay open, and 2-image drop runs side by side", async ({ page }) => {
  const errors = pageErrors(page);
  const imgA = makeIndexedPng(800, 600, { patch: { x0: 100, y0: 100, x1: 260, y1: 260 } });
  const imgB = makeIndexedPng(600, 800, { patch: { x0: 200, y0: 300, x1: 380, y1: 520 } });
  const imgAB64 = imgA.toString("base64");
  const imgBB64 = imgB.toString("base64");
  const imgAUri = `data:image/png;base64,${imgAB64}`;
  const imgBUri = `data:image/png;base64,${imgBB64}`;

  await openDesktop(page, {
    ...responses,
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
    },
    owner_model_choices: {
      models: [],
      decision_models: [],
      media_prices: [
        { id: "openrouter:google/gemini-nano-banana-3", usd: 30, unit: "million_tokens" },
        { id: "openrouter:sourceful/riverflow-v2.7-pro", usd: 0.13, unit: "image" },
      ],
      media_models: [
        {
          id: "openrouter:google/gemini-nano-banana-3",
          label: "Nano Banana 3",
          service: "OpenRouter",
          kind: "image",
          created: 1_796_000_000,
          from_text: true,
          from_image_id: "openrouter:google/gemini-nano-banana-3",
          max_images: 14,
          uses_first_frame: false,
        },
        {
          id: "openrouter:sourceful/riverflow-v2.7-pro",
          label: "Riverflow V2.7 Pro",
          service: "OpenRouter",
          kind: "image",
          created: 1_798_000_000,
          from_text: true,
          from_image_id: "openrouter:sourceful/riverflow-v2.7-pro",
          max_images: 10,
          uses_first_frame: false,
          resolutions: ["1K", "2K", "4K"],
          crop_tiers: [1024, 2048, 4096],
        },
        {
          id: "openrouter:recraft/square-compact",
          label: "Square Compact",
          service: "OpenRouter",
          kind: "image",
          created: 1_794_000_000,
          from_text: false,
          from_image_id: "openrouter:recraft/square-compact",
          max_images: 1,
          uses_first_frame: false,
          max_input_pixels: 65_536,
          min_input_edge: 128,
          resolutions: ["1K", "2K"],
          aspect_ratios: ["1:1"],
          crop_tiers: [100],
        },
      ],
    },
    list_sessions: [{ id: "chat-sbs", title: "Photos", pinned: false, updated_at: 10 }],
    open_session: [
      {
        role: "user",
        text: "Here is my photo",
        at: 1,
        images: [{ id: "orig-photo", mime: "image/png", width: 800, height: 600 }],
        model: "",
        thinking: "",
      },
      {
        role: "assistant",
        at: 2,
        steps: [{
          kind: "tool",
          name: "image_gen",
          label: "Made an image",
          success: true,
          route: null,
          shown: null,
          file: null,
          images: [{
            file: { id: "gen-photo-v1", name: "sunset-v1.png", mime: "image/png", size: 4200 },
            caption: "Warm sunset",
            generated: {
              prompt: "Edit image 1: Warm sunset",
              model: "google:gemini-nano-banana-3",
              locked_pixels: false,
              cost_usd: "0.039",
              total_tokens: 1900,
              sources: [{ file_id: "orig-photo" }],
            },
          }],
          products: null,
          cards: null,
          chart: null,
          agent: null,
          output: "",
          arguments: null,
        }],
        replies: [],
        model: "google:gemini-nano-banana-3",
      },
    ],
  }, "full");

  await page.evaluate(({ imgAUri, imgBUri }) => {
    const baseInvoke = window.__TAURI__.core.invoke;
    let draftTurns: unknown[] | null = null;
    window.__TAURI__.core.invoke = async <T = unknown>(called: string, args?: Record<string, unknown>): Promise<T> => {
      if (called === "picture") {
        const id = String(args?.id ?? "");
        return (id === "gen-photo-v1" || id === "draft-v1" ? imgBUri : imgAUri) as T;
      }
      if (called === "edit_image") {
        await baseInvoke(called, args);
        const sessionId = String(args?.session ?? "chat-draft");
        const extraModels = Array.isArray(args?.extraModels)
          ? args.extraModels.map(item => String(item))
          : [];
        const chosenModel = String(args?.model ?? "google:gemini-nano-banana-3");
        if (extraModels.length > 0 && draftTurns) {
          const allModels = [chosenModel, ...extraModels];
          const files = allModels.map((_, idx) => ({
            id: `draft-multi-${idx + 1}`,
            name: `multi-${idx + 1}.png`,
            mime: "image/png",
            size: 5300 + idx * 100,
          }));
          draftTurns = [
            ...draftTurns,
            {
              role: "user",
              text: String(args?.userMessage ?? ""),
              at: 14,
              images: [],
              model: "",
              thinking: "",
            },
            {
              role: "assistant",
              at: 15,
              steps: allModels.map((m, idx) => ({
                kind: "tool",
                name: "image_gen",
                label: "Made an image",
                success: true,
                route: null,
                shown: null,
                file: null,
                images: [{
                  file: files[idx],
                  caption: "",
                  generated: {
                    prompt: String(args?.prompt ?? ""),
                    model: m,
                    locked_pixels: true,
                    cost_usd: (0.02 + idx * 0.03).toFixed(2),
                    sources: [{ file_id: String(args?.baseFileId ?? "draft-v2") }],
                  },
                }],
                products: null,
                cards: null,
                chart: null,
                agent: null,
                output: "",
                arguments: null,
              })),
              replies: [],
              model: chosenModel,
            },
          ];
          return {
            session_id: sessionId,
            file: files[0],
            extra_files: files.slice(1),
            model: chosenModel,
            cost_usd: "0.02",
            failure: null,
          } as T;
        }
        const isRetry = args?.baseFileId === "draft-orig";
        const newId = isRetry ? "draft-v2" : "draft-v1";
        if (isRetry && draftTurns) {
          draftTurns = [
            ...draftTurns,
            {
              role: "user",
              text: String(args?.userMessage ?? ""),
              at: 12,
              images: [],
              model: "",
              thinking: "",
            },
            {
              role: "assistant",
              at: 13,
              steps: [{
                kind: "tool",
                name: "image_gen",
                label: "Made an image",
                success: true,
                route: null,
                shown: null,
                file: null,
                images: [{
                  file: { id: "draft-v2", name: "merged-retry.png", mime: "image/png", size: 5200 },
                  caption: "",
                  generated: {
                    prompt: String(args?.prompt ?? ""),
                    model: chosenModel,
                    locked_pixels: false,
                    cost_usd: "0.13",
                    sources: [{ file_id: "draft-orig" }],
                  },
                }],
                products: null,
                cards: null,
                chart: null,
                agent: null,
                output: "",
                arguments: null,
              }],
              replies: [],
              model: chosenModel,
            },
          ];
        } else {
          draftTurns = [
            {
              role: "user",
              text: String(args?.userMessage ?? ""),
              at: 10,
              images: [
                ...(args?.baseImage ? [{ id: "draft-orig", mime: "image/png", width: 800, height: 600 }] : []),
                ...(args?.referenceImage ? [{ id: "draft-ref", mime: "image/png", width: 600, height: 800 }] : []),
              ],
              model: "",
              thinking: "",
            },
            {
              role: "assistant",
              at: 11,
              steps: [{
                kind: "tool",
                name: "image_gen",
                label: "Made an image",
                success: true,
                route: null,
                shown: null,
                file: null,
                images: [{
                  file: { id: "draft-v1", name: "merged-sbs.png", mime: "image/png", size: 5100 },
                  caption: "",
                  generated: {
                    prompt: String(args?.prompt ?? ""),
                    model: chosenModel,
                    locked_pixels: false,
                    cost_usd: "0.041",
                    total_tokens: 2150,
                    sources: [{ file_id: args?.baseFileId ?? "draft-orig" }],
                  },
                }],
                products: null,
                cards: null,
                chart: null,
                agent: null,
                output: "",
                arguments: null,
              }],
              replies: [],
              model: chosenModel,
            },
          ];
        }
        return {
          session_id: sessionId,
          file: { id: newId, name: isRetry ? "merged-retry.png" : "merged-sbs.png", mime: "image/png", size: 5100 },
          model: chosenModel,
          cost_usd: isRetry ? "0.13" : "0.041",
          total_tokens: isRetry ? null : 2150,
          failure: null,
        } as T;
      }
      if (called === "open_session" && args?.id !== "chat-sbs" && draftTurns) {
        return draftTurns as T;
      }
      return baseInvoke<T>(called, args);
    };
    window.__navigation.open({ chat: { session: "chat-sbs" } });
  }, { imgAUri, imgBUri });

  const studio = page.locator("#image-studio");
  const sidePanel = page.locator("#side-panel");

  // 1) Clicking a chat picture opens the inline Image Studio overlay (not #side-panel), and Escape closes it immediately.
  await page.locator(".drpic .pic").first().click();
  await expect(studio).toBeVisible();
  await expect(sidePanel).toHaveCount(0);
  await expect(studio.getByRole("tab")).toHaveCount(2);

  // Even when a box mark exists on stage, Escape in inline Image Studio closes the overlay directly.
  const canvas = studio.getByLabel("Highlight canvas");
  const cbox = await canvas.boundingBox();
  if (!cbox) throw new Error("Missing canvas box");
  await page.mouse.click(cbox.x + cbox.width * 0.5, cbox.y + cbox.height * 0.5);
  await expect(studio.locator(".cc-iedit-region")).toHaveCount(1);
  await page.keyboard.press("Escape");
  await expect(studio).toHaveCount(0);

  // 2) Right-clicking a chat picture offers "Open in side panel" and opens #side-panel instead of #image-studio.
  await page.locator(".drpic").first().click({ button: "right" });
  const openInSide = page.getByRole("menuitem", { name: "Open in side panel" });
  await expect(openInSide).toBeVisible();
  await openInSide.click();
  await expect(sidePanel).toBeVisible();
  await expect(sidePanel.locator(".cc-beside-pictures")).toBeVisible();
  await expect(studio).toHaveCount(0);
  await sidePanel.getByRole("button", { name: "Close" }).click();
  await expect(sidePanel).toHaveCount(0);

  // 3) Dropping 2 images onto "Edit directly" in a new chat opens both side by side in Image Studio,
  // supports swapping left/right and independent Cmd+scroll zoom, and stays open on v1 after editing.
  await page.evaluate(() => window.__navigation.open({ chat: { session: null } }));
  await expect(page.locator(".dwelcome > h1")).toBeVisible();

  await page.evaluate(({ imgAB64, imgBB64 }) => {
    const host = document.getElementById("bar")!;
    const rect = host.getBoundingClientRect();
    const dt = new DataTransfer();
    const toBytes = (b64: string) => Uint8Array.from(atob(b64), c => c.charCodeAt(0));
    dt.items.add(new File([toBytes(imgAB64)], "left-subject.png", { type: "image/png" }));
    dt.items.add(new File([toBytes(imgBB64)], "right-style.png", { type: "image/png" }));
    host.dispatchEvent(new DragEvent("drop", {
      bubbles: true,
      cancelable: true,
      dataTransfer: dt,
      clientX: rect.left + rect.width * 0.5,
      clientY: rect.top + rect.height * 0.78,
    }));
  }, { imgAB64, imgBB64 });

  await expect(studio).toBeVisible();
  await expect(studio.locator(".cc-studio-stage.sbs")).toBeVisible();
  await expect(studio.locator('[data-studio-pane="primary"]')).toBeVisible();
  await expect(studio.locator('[data-studio-pane="secondary"]')).toContainText("right-style.png");
  await expect(studio.locator(".cc-studio-head .cc-studio-title b")).toHaveText("left-subject.png");

  // Swapping exchanges primary and secondary images.
  await studio.locator('[data-studio="swap-sbs"]').click();
  await expect(studio.locator(".cc-studio-head .cc-studio-title b")).toHaveText("right-style.png");
  await expect(studio.locator('[data-studio-pane="secondary"]')).toContainText("left-subject.png");
  await studio.locator('[data-studio="swap-sbs"]').click();
  await expect(studio.locator(".cc-studio-head .cc-studio-title b")).toHaveText("left-subject.png");

  // Live media_models populate Image Studio's picker newest release first, and token-billed models show "$30/M".
  await studio.locator("#imageEditModel").click();
  const pickerRows = page.getByRole("dialog", { name: "Image editing model" }).getByRole("option");
  await expect(pickerRows.nth(0)).toContainText("Auto");
  await expect(pickerRows.nth(1)).toContainText("Riverflow V2.7 Pro");
  await expect(pickerRows.nth(1)).toContainText("$0.13");
  await expect(pickerRows.nth(2)).toContainText("Nano Banana 3");
  await expect(pickerRows.nth(2)).toContainText("$30/M");
  await page.keyboard.press("Escape");

  // Synced Cmd+scroll zoom and pan locks both side-by-side panes to the same zoom and focus by default.
  await page.evaluate(() => {
    const rightPane = document.querySelector<HTMLElement>('[data-studio-pane="secondary"]')!;
    const box = rightPane.getBoundingClientRect();
    rightPane.dispatchEvent(new WheelEvent("wheel", {
      bubbles: true,
      cancelable: true,
      metaKey: true,
      deltaY: -160,
      clientX: box.left + box.width * 0.35,
      clientY: box.top + box.height * 0.4,
    }));
  });
  await expect(studio.locator('[data-studio-pane="secondary"] .cc-iedit-zoom')).toBeVisible();
  await expect(studio.locator('[data-studio-pane="primary"] .cc-iedit-zoom')).toBeVisible();
  const syncedPct = await studio.locator('[data-studio-pane="secondary"] .cc-iedit-zoom span').textContent();
  await expect(studio.locator('[data-studio-pane="primary"] .cc-iedit-zoom span')).toHaveText(syncedPct ?? "");

  // Resetting zoom on one pane resets both panes when synced; unlinking allows independent zoom.
  await studio.locator('[data-studio-pane="secondary"] .cc-iedit-zoom').click();
  await expect(studio.locator('[data-studio-pane="secondary"] .cc-iedit-zoom')).toHaveCount(0);
  await expect(studio.locator('[data-studio-pane="primary"] .cc-iedit-zoom')).toHaveCount(0);

  await studio.locator('[data-studio="sync-zoom"]').click();
  await expect(studio.locator('[data-studio="sync-zoom"]')).toHaveAttribute("aria-pressed", "false");
  await page.evaluate(() => {
    const rightPane = document.querySelector<HTMLElement>('[data-studio-pane="secondary"]')!;
    const box = rightPane.getBoundingClientRect();
    rightPane.dispatchEvent(new WheelEvent("wheel", {
      bubbles: true,
      cancelable: true,
      metaKey: true,
      deltaY: -120,
      clientX: box.left + box.width * 0.5,
      clientY: box.top + box.height * 0.5,
    }));
  });
  await expect(studio.locator('[data-studio-pane="secondary"] .cc-iedit-zoom')).toBeVisible();
  await expect(studio.locator('[data-studio-pane="primary"] .cc-iedit-zoom')).toHaveCount(0);

  // Submitting an edit with a side-by-side reference sends referenceImage and keeps Image Studio open on v1!
  await studio.locator(".cc-iedit-input").fill("Apply the color palette from image 2");
  await studio.locator(".cc-iedit-input").press("Enter");

  await expect.poll(async () => (await edits(page)).length).toBe(1);
  const sbsEdit = (await edits(page))[0] as {
    baseImage: string;
    referenceImage: string;
    prompt: string;
  };
  expect(sbsEdit.baseImage).toBe(imgAUri);
  expect(sbsEdit.referenceImage).toBe(imgBUri);
  expect(sbsEdit.prompt).toContain("side-by-side reference image");

  // Studio remains open after generation completes, showing Original + v1 tabs and keeping the side-by-side pane!
  await expect(studio).toBeVisible();
  await expect(studio.locator(".cc-studio-stage.sbs")).toBeVisible();
  await expect(studio.getByRole("tab")).toHaveCount(2);
  await expect(studio.getByRole("tab", { name: /^v1\b/ })).toHaveAttribute("aria-selected", "true");

  // Right-clicking v1 offers "Retry with another model…", opens the searchable model picker, and retries v1 against Original!
  await studio.getByRole("tab", { name: /^v1\b/ }).click({ button: "right" });
  const retryMenuItem = page.getByRole("menuitem", { name: "Retry with another model…" });
  await expect(retryMenuItem).toBeVisible();
  await retryMenuItem.click();
  const retryDialog = page.getByRole("dialog", { name: "Retry v1 with model" });
  await expect(retryDialog).toBeVisible();
  await retryDialog.getByRole("option", { name: /Riverflow V2\.7 Pro/ }).click();

  await expect.poll(async () => (await edits(page)).length).toBe(2);
  const retryEdit = (await edits(page))[1] as {
    baseFileId: string | null;
    model: string | null;
    prompt: string;
  };
  expect(retryEdit.baseFileId).toBe("draft-orig");
  expect(retryEdit.model).toBe("openrouter:sourceful/riverflow-v2.7-pro");
  expect(retryEdit.prompt).toContain("Apply the color palette from image 2");
  await expect(studio.getByRole("tab")).toHaveCount(3);
  await expect(studio.getByRole("tab", { name: /^v2\b/ })).toHaveAttribute("aria-selected", "true");

  // Branched v2 (retried from Original instead of v1) shows "from Original" on its tile and in .cc-iters-prompt, while linear v1 has no branch badge.
  await expect(studio.locator(".cc-iter-tile").nth(1).locator(".cc-iter-parent")).toHaveCount(0);
  await expect(studio.locator(".cc-iter-tile").nth(2).locator(".cc-iter-parent")).toHaveText("from Original");
  await expect(studio.locator(".cc-iters-prompt .cc-iter-parent")).toHaveText("from Original");

  // Starring v2 and hiding v1 persist to localStorage, protect Original, and restore via the "1 hidden · Show" pill.
  await expect(studio.getByRole("button", { name: "Hide Original" })).toHaveCount(0);
  const starV2 = studio.getByRole("button", { name: "Star v2" });
  await starV2.click();
  await expect(studio.getByRole("button", { name: "Unstar v2" })).toHaveAttribute("aria-pressed", "true");
  expect(await page.evaluate(() => localStorage.getItem("thingy.imageEdits.starred"))).toBe('["file:draft-v2"]');

  await studio.getByRole("tab", { name: /^v1\b/ }).click({ button: "right" });
  await page.getByRole("menuitem", { name: "Hide version" }).click();
  await expect(studio.getByRole("tab")).toHaveCount(2);
  expect(await page.evaluate(() => localStorage.getItem("thingy.imageEdits.hidden"))).toBe('["file:draft-v1"]');
  const unhideBtn = studio.locator(".cc-iter-unhide");
  await expect(unhideBtn).toHaveText("1 hidden · Show");
  await unhideBtn.click();
  await expect(studio.getByRole("tab")).toHaveCount(3);
  await expect(unhideBtn).toHaveCount(0);

  // Per-model live input frame, dynamic resolution pills, and Crop box clamping:
  await studio.locator("#imageEditModel").click();
  await page.getByRole("dialog", { name: "Image editing model" }).getByRole("option", { name: /Square Compact/ }).click();
  const sbsSizeGroup = studio.getByRole("group", { name: "Output resolution" });
  await expect(sbsSizeGroup.getByRole("button", { name: "1K" })).toBeEnabled();
  await expect(sbsSizeGroup.getByRole("button", { name: "2K" })).toBeEnabled();
  await expect(sbsSizeGroup.getByRole("button", { name: "4K" })).toBeDisabled();

  const modelFrame = studio.locator(".cc-iedit-mframe");
  await expect(modelFrame).toBeVisible();
  await expect(modelFrame).toHaveAttribute("data-frame-kind", "padded");
  await expect(modelFrame).toContainText("256 × 256 input · 1:1 · 1 ref");

  // Dragging a large 75% x 75% box in Lock rest and switching to Crop clamps the box to Square Compact's 100 px crop limit!
  const editCanvas = studio.getByLabel("Highlight canvas");
  const editBox = await editCanvas.boundingBox();
  if (!editBox) throw new Error("Missing highlight canvas for crop limit test");
  await page.mouse.move(editBox.x + editBox.width * 0.1, editBox.y + editBox.height * 0.1);
  await page.mouse.down();
  await page.mouse.move(editBox.x + editBox.width * 0.85, editBox.y + editBox.height * 0.85, { steps: 4 });
  await page.mouse.up();
  const regionLoc = studio.locator(".cc-iedit-region").first();
  await expect(regionLoc).toBeVisible();
  const beforeClamp = await regionLoc.boundingBox();
  await studio.getByRole("group", { name: "Edit area" }).getByRole("button", { name: "Crop" }).click();
  await expect(modelFrame).toHaveAttribute("data-frame-kind", "crop");
  await expect(modelFrame).toContainText("100 × 100 crop · max 100");
  const afterClamp = await regionLoc.boundingBox();
  expect(beforeClamp !== null && afterClamp !== null && afterClamp.width < beforeClamp.width * 0.6).toBe(true);

  // Parallel Multi-Model Compare: toggle Compare mode + Shift+click up to 3 models, run concurrently,
  // inspect synced Cmd+scroll zoom across the 3-up stage grid, and pick "Use this" to resume single-stage editing.
  await studio.locator("#imageEditModel").click();
  const multiPicker = page.getByRole("dialog", { name: "Image editing model" });
  await multiPicker.locator('[data-picker="compare-toggle"]').click();
  await expect(multiPicker.locator('[data-picker="compare-toggle"]')).toHaveAttribute("aria-pressed", "true");
  await multiPicker.getByRole("option", { name: /Riverflow V2\.7 Pro/ }).click();
  await expect(studio.locator("#imageEditModel")).toContainText("Square Compact + 1");
  await multiPicker.getByRole("option", { name: /Nano Banana 3/ }).click({ modifiers: ["Shift"] });
  await expect(studio.locator("#imageEditModel")).toContainText("Square Compact + 2");
  await expect(multiPicker.getByRole("option", { selected: true })).toHaveCount(3);
  await page.keyboard.press("Escape");

  const redNote = studio.getByLabel("Red box modification");
  await redNote.fill("Sharpen details");
  await redNote.press("Enter");

  await expect.poll(async () => (await edits(page)).length).toBe(3);
  const multiEditCall = (await edits(page))[2] as {
    model: string | null;
    extraModels: string[];
  };
  expect(multiEditCall.model).toBe("openrouter:recraft/square-compact");
  expect(multiEditCall.extraModels).toEqual([
    "openrouter:sourceful/riverflow-v2.7-pro",
    "openrouter:google/gemini-nano-banana-3",
  ]);

  await expect(studio.locator('.cc-studio-stage.multi .cc-multi-grid[data-columns="3"]')).toBeVisible();
  const multiCards = studio.locator(".cc-multi-card");
  await expect(multiCards).toHaveCount(3);
  await expect(multiCards.nth(0)).toContainText("Square Compact");
  await expect(multiCards.nth(1)).toContainText("Riverflow V2.7 Pro");
  await expect(multiCards.nth(2)).toContainText("Nano Banana 3");

  // Synced Cmd+scroll zoom on card 1 zooms all 3 comparison cards together via `.multi` in `pinch-zoom.ts`.
  await page.evaluate(() => {
    const firstCard = document.querySelector<HTMLElement>(".cc-multi-card")!;
    const box = firstCard.getBoundingClientRect();
    firstCard.dispatchEvent(new WheelEvent("wheel", {
      bubbles: true,
      cancelable: true,
      metaKey: true,
      deltaY: -140,
      clientX: box.left + box.width * 0.5,
      clientY: box.top + box.height * 0.5,
    }));
  });
  await expect.poll(async () => page.evaluate(() =>
    [...document.querySelectorAll<HTMLElement>(".cc-multi-card")].map(el => Number(el.dataset.zoomPct || "100")),
  )).toEqual([expect.any(Number), expect.any(Number), expect.any(Number)]);
  const cardZooms = await page.evaluate(() =>
    [...document.querySelectorAll<HTMLElement>(".cc-multi-card")].map(el => Number(el.dataset.zoomPct || "100")),
  );
  expect(cardZooms[0]).toBeGreaterThan(100);
  expect(cardZooms[1]).toBe(cardZooms[0]);
  expect(cardZooms[2]).toBe(cardZooms[0]);

  // 1-click "Use this" selects that version as the active single-stage picture, and the sibling toggle reopens the 3-up grid.
  await multiCards.nth(1).getByRole("button", { name: "Use this" }).click();
  await expect(studio.locator(".cc-studio-stage.multi")).toHaveCount(0);
  await expect(studio.getByRole("tab", { name: /^v4\b/ })).toHaveAttribute("aria-selected", "true");
  await studio.locator('[data-studio="multi-toggle"]').click();
  await expect(studio.locator('.cc-studio-stage.multi .cc-multi-grid[data-columns="3"]')).toBeVisible();

  expect(errors).toEqual([]);
});

test("agent-edited multi-photo turn renders as a mosaic album, shows each photo's Original -> v1 lineage and edit square, steps 1 by 1, adjusts on Original, and downloads a valid ZIP", async ({ page }) => {
  const errors = pageErrors(page);
  const orig1 = makeIndexedPng(240, 180, { comment: "orig-wrist-1" });
  const edit1 = makeIndexedPng(240, 180, { comment: "edit-wrist-1", patch: { x0: 48, y0: 36, x1: 120, y1: 108 } });
  const orig2 = makeIndexedPng(240, 180, { comment: "orig-wrist-2" });
  const edit2 = makeIndexedPng(240, 180, { comment: "edit-wrist-2", patch: { x0: 140, y0: 70, x1: 210, y1: 140 } });
  const orig3 = makeIndexedPng(240, 180, { comment: "orig-wrist-3" });
  const edit3 = makeIndexedPng(240, 180, { comment: "edit-wrist-3", patch: { x0: 30, y0: 90, x1: 110, y1: 160 } });

  const toUri = (buf: Buffer) => `data:image/png;base64,${buf.toString("base64")}`;
  const picMap: Record<string, string> = {
    "picture:orig-1": toUri(orig1),
    "picture:edit-1": toUri(edit1),
    "picture:orig-2": toUri(orig2),
    "picture:edit-2": toUri(edit2),
    "picture:orig-3": toUri(orig3),
    "picture:edit-3": toUri(edit3),
  };

  const makeAgentEditStep = (
    idx: number,
    origId: string,
    origName: string,
    editId: string,
    editName: string,
    prompt: string,
    box: { ymin: number; xmin: number; ymax: number; xmax: number },
  ) => ({
    kind: "tool",
    name: "image_edit",
    label: "Edited an image",
    success: true,
    route: null,
    shown: null,
    file: null,
    images: [{
      file: { id: editId, name: editName, mime: "image/png", size: 4200 + idx * 100 },
      caption: "",
      generated: {
        prompt,
        model: "venice:muse-image-2-edit",
        cost_usd: "0.02",
        locked_pixels: true,
        crop_edit: true,
        size: "1K",
        edit_boxes: [box],
        sources: [{ file_id: origId }],
        source_files: [{ id: origId, name: origName, mime: "image/png", size: 4000 + idx * 100 }],
      },
    }],
    products: null,
    cards: null,
    chart: null,
    agent: null,
    output: "",
    arguments: null,
  });

  await openDesktop(page, {
    ...responses,
    ...picMap,
    list_sessions: [{ id: "chat-album", title: "Wrist photos", pinned: false, updated_at: Date.now() }],
    open_session: [
      {
        role: "user",
        text: "Read the 3 wrist photos from ~/Pictures/wrists and remove the tattoo on each one",
        html: "<p>Read the 3 wrist photos from ~/Pictures/wrists and remove the tattoo on each one</p>",
        at: 10,
        images: [],
        mentions: [],
        model: "",
        thinking: "",
      },
      {
        role: "assistant",
        at: 11,
        steps: [
          makeAgentEditStep(1, "orig-1", "IMG_0041.png", "edit-1", "wrist-1-clean.png", "Remove tattoo on left wrist", { ymin: 200, xmin: 200, ymax: 600, xmax: 500 }),
          makeAgentEditStep(2, "orig-2", "IMG_0042.png", "edit-2", "wrist-2-clean.png", "Remove tattoo near watch band", { ymin: 390, xmin: 580, ymax: 780, xmax: 875 }),
          makeAgentEditStep(3, "orig-3", "IMG_0043.png", "edit-3", "wrist-3-clean.png", "Remove tattoo on inner wrist", { ymin: 500, xmin: 125, ymax: 890, xmax: 460 }),
          { kind: "text", html: "<p>Cleaned all three wrist photos.</p>" },
        ],
        replies: [],
        model: "openai/gpt-6.3-astra",
      },
    ],
  }, "simple");

  await page.evaluate(() => window.__navigation.open({ chat: { session: "chat-album" } }));

  // 1) Renders as a grouped Telegram-style 3-photo album mosaic in chat with "3 photos" and "Download ZIP".
  const album = page.locator(".cc-album");
  await expect(album).toBeVisible();
  await expect(album).toHaveAttribute("data-album-count", "3");
  await expect(album.locator(".cc-album-grid")).toHaveAttribute("data-layout", "3");
  await expect(album.locator(".cc-album-tile")).toHaveCount(3);
  await expect(album.locator(".cc-album-bar")).toContainText("3 photos");
  await expect(album.locator('[data-album="download-zip"]')).toContainText("Download ZIP");

  // Hold-to-compare badge on tile 1 previews the unattached read_file Original in place!
  const tile1 = album.locator(".cc-album-tile").nth(0);
  const tile1Compare = tile1.locator(".iter-badge");
  await expect(tile1Compare).toHaveText("v1");
  await expect(tile1.locator("img")).toHaveAttribute("src", picMap["picture:edit-1"]);
  const cmpBox = await tile1Compare.boundingBox();
  if (!cmpBox) throw new Error("Missing tile 1 compare badge");
  await page.mouse.move(cmpBox.x + cmpBox.width / 2, cmpBox.y + cmpBox.height / 2);
  await page.mouse.down();
  await expect(tile1Compare).toHaveText("Original");
  await expect(tile1.locator("img")).toHaveAttribute("src", picMap["picture:orig-1"]);
  await page.mouse.up();
  await expect(tile1.locator("img")).toHaveAttribute("src", picMap["picture:edit-1"]);

  // 2) Clicking photo 1 opens Image Studio in Album Mode with Original + v1 and displays photo 1's exact edit square.
  await tile1.locator(".pic").click();
  const studio = page.locator("#image-studio");
  await expect(studio).toBeVisible();
  const albumBar = studio.locator('[data-studio="album-bar"]');
  await expect(albumBar).toBeVisible();
  await expect(albumBar).toContainText("Photo 1 of 3");
  await expect(studio.locator('[data-studio="album-prev"]')).toBeDisabled();
  await expect(studio.locator('[data-studio="album-next"]')).toBeEnabled();
  await expect(studio.getByRole("tab")).toHaveCount(2);
  await expect(studio.getByRole("tab").nth(0)).toContainText("Original");
  await expect(studio.getByRole("tab").nth(1)).toContainText("v1");
  await expect(studio.getByRole("tab").nth(1)).toHaveAttribute("aria-selected", "true");

  const usedBox = studio.locator('[data-studio="used-box"]');
  await expect(usedBox).toHaveCount(1);
  await expect(usedBox).toHaveAttribute("data-box", "200,200,600,500");
  await expect(studio.locator(".cc-used-pill")).toContainText("Crop area");
  await expect(studio.locator('[data-studio="adjust-used-box"]')).toBeVisible();

  // Header toggle hides and re-shows the edit square overlay cleanly.
  const usedToggle = studio.locator('[data-studio="used-regions-toggle"]');
  await expect(usedToggle).toHaveAttribute("aria-pressed", "true");
  await usedToggle.click();
  await expect(usedToggle).toHaveAttribute("aria-pressed", "false");
  await expect(usedBox).toHaveCount(0);
  await usedToggle.click();
  await expect(usedBox).toHaveCount(1);

  // Stepping 1-by-1 to photo 2 updates stage, Original -> v1 strip, and shows photo 2's edit square;
  // clicking Adjust loads photo 2's exact square onto Original ready to iterate!
  await studio.locator('[data-studio="album-next"]').click();
  await expect(albumBar).toContainText("Photo 2 of 3");
  await expect(studio.locator(".cc-studio-head .cc-studio-title b")).toHaveText("wrist-2-clean.png");
  await expect(usedBox).toHaveAttribute("data-box", "390,580,780,875");

  await studio.locator('[data-studio="adjust-used-box"]').click();
  await expect(studio.getByRole("tab", { name: /^Original\b/ })).toHaveAttribute("aria-selected", "true");
  await expect(studio.locator(".cc-studio-head .cc-studio-title b")).toHaveText("IMG_0042.png");
  await expect(studio.locator(".cc-iedit-region")).toHaveCount(1);
  await expect(studio.getByLabel("Red box modification")).toHaveValue("Remove tattoo near watch band");
  await expect(studio.getByRole("group", { name: "Edit area" }).getByRole("button", { name: "Crop" })).toHaveAttribute("aria-pressed", "true");

  // 3) Clicking Download ZIP triggers a valid PKZIP download containing all 3 edited images!
  const downloadPromise = page.waitForEvent("download");
  await studio.locator('[data-studio="album-zip"]').click();
  const download = await downloadPromise;
  expect(download.suggestedFilename()).toBe("photos.zip");
  const downloadedPath = await download.path();
  expect(downloadedPath).toBeTruthy();
  const zipBuffer = await readFile(downloadedPath!);
  const extracted = readZipArchive(new Uint8Array(zipBuffer));
  expect(extracted.map(entry => entry.name)).toEqual([
    "wrist-1-clean.png",
    "wrist-2-clean.png",
    "wrist-3-clean.png",
  ]);
  expect(Buffer.from(extracted[0].data).equals(edit1)).toBe(true);
  expect(Buffer.from(extracted[1].data).equals(edit2)).toBe(true);
  expect(Buffer.from(extracted[2].data).equals(edit3)).toBe(true);
  expect(errors).toEqual([]);
});

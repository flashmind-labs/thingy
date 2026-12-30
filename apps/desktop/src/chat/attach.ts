import { chatAsk } from "./chat-shell.tsx";
import { fitSize } from "./annotate-state.ts";
import { drawQueue, focusAsk } from "./chat.ts";
import { bar, S } from "../bar/core.ts";
import { refreshHints } from "../bar/hints.ts";
import { createElement } from "react";
import { createDocumentScope } from "../ui/document-root.tsx";
import { ICON } from "../ui/icons.tsx";
import { fits, joinQueued, type Attachment, type MessageLimits, type QueuedPrompt } from "./queue-state.ts";

// ---------- Attached images and files ----------

/// A file a prompt carried: one just sent, or one the server keeps
/// (`FileRef`), which has an id to open it by.
export interface AskFile {
  name: string;
  mime: string;
  size: number;
  id?: string;
}

const ORIGINAL_PHOTO_TYPES = new Set(["image/jpeg", "image/png", "image/webp"]);

// Pictures and files picked, drawn, pasted or dropped into the prompt, sent with the next
// message. Supported photos keep their original bytes; other files go as they are, up to MAX_UPLOAD in all.
export const attached: { pics: string[]; files: Attachment[]; error: string; timer?: ReturnType<typeof setTimeout> } = { pics: [], files: [], error: "" };
export const MAX_IMAGES = 8;
export const MAX_UPLOAD = 5 * 1024 * 1024;
/// The longest side of a guide, camera frame, drawing, or fallback picture, in pixels.
export const PIC_SIDE = 2048;
/// Longest side accepted for an original JPEG, PNG, or WebP picture, in pixels.
export const MAX_PIC_SIDE = 8192;
/// Most pixels (`width * height`) accepted for an original JPEG, PNG, or WebP picture (32 Mi).
export const MAX_PIC_PIXELS = 32 * 1024 * 1024;
/// Most data URI characters for a visual edit guide or canvas-rendered picture (2 MiB).
export const MAX_PIC_CHARS = 2 * 1024 * 1024;
/// Most data URI characters accepted across all pictures in one message (16 MiB).
export const MAX_TOTAL_PIC_CHARS = 16 * 1024 * 1024;
export const MESSAGE_LIMITS: MessageLimits = {
  attachments: MAX_IMAGES,
  picChars: MAX_TOTAL_PIC_CHARS,
  bytes: MAX_UPLOAD,
};

export const TOTAL_PICS_LIMIT_ERROR =
  "Attached pictures exceed the 16 MiB encoded message limit. Send current pictures first or remove one.";

export const attachedCount = () => attached.pics.length + attached.files.length;
export const picsChars = (pics: readonly string[]) => pics.reduce((sum, pic) => sum + pic.length, 0);

function singlePicSizeError(name: string): string {
  return `${name} exceeds the 16 MiB encoded picture limit (~12 MB file). Resize or compress it first.`;
}

/// The strip of attached pictures and files above the prompt, or the error
/// from the last paste, with the placeholder and hints to match.
export function drawAttached() {
  if (!chatAsk.current) return;
  drawQueue();
  refreshHints();
}

/// Removes the `i`th attachment, counting pictures first.
export function unattach(i: number) {
  if (i < attached.pics.length) attached.pics.splice(i, 1);
  else attached.files.splice(i - attached.pics.length, 1);
  attached.error = "";
  drawAttached();
}

/// Puts a queued prompt's pictures and files back before the attached ones.
/// False when one message cannot carry them all: nothing changes then.
export function reattach(prompt: QueuedPrompt) {
  const all = joinQueued([prompt, { text: "", pics: attached.pics, files: attached.files }]);

  if (!fits(all, MESSAGE_LIMITS)) {
    attachError(
      picsChars(all.pics) > MAX_TOTAL_PIC_CHARS
        ? TOTAL_PICS_LIMIT_ERROR
        : "Too many attachments to edit this with the ones here",
    );
    return false;
  }

  attached.pics = [...all.pics];
  attached.files = [...all.files];
  return true;
}

export function attachError(text: string) {
  attached.error = text;
  drawAttached();
  clearTimeout(attached.timer);
  attached.timer = setTimeout(() => { attached.error = ""; drawAttached(); }, 4000);
}

function pushPicture(url: string, label = "That picture"): boolean {
  if (attachedCount() >= MAX_IMAGES) {
    attachError(`Up to ${MAX_IMAGES} attachments in one message`);
    return false;
  }

  if (url.length > MAX_TOTAL_PIC_CHARS) {
    attachError(singlePicSizeError(label));
    return false;
  }

  if (picsChars(attached.pics) + url.length > MAX_TOTAL_PIC_CHARS) {
    attachError(TOTAL_PICS_LIMIT_ERROR);
    return false;
  }

  attached.pics.push(url);
  return true;
}

/// Adds a picture that is ready to send as a data URI; false when message limits refuse it.
export function attachPicture(url: string): boolean {
  if (!pushPicture(url)) return false;
  drawAttached();
  return true;
}

/// Adds files from the picker, a paste or a drop: JPEG, PNG and WebP photos keep their original
/// bytes within server limits; other decodable images shrink to `PIC_SIDE`; other files, or
/// photos the browser cannot decode (such as HEIC), go as files.
export async function attach(files: Iterable<File>) {
  const all = [...files];
  if (!all.length) return false;

  for (const f of all) {
    if (attachedCount() >= MAX_IMAGES) { attachError(`Up to ${MAX_IMAGES} attachments in one message`); break; }
    const mime = f.type.split(";")[0].trim().toLowerCase();
    const photoMime = mime === "image/jpg" ? "image/jpeg" : (ORIGINAL_PHOTO_TYPES.has(mime) ? mime : null);

    if (photoMime) {
      const label = f.name || "That picture";
      const estimatedChars = `data:${photoMime};base64,`.length + Math.ceil(f.size / 3) * 4;
      if (estimatedChars > MAX_TOTAL_PIC_CHARS) {
        attachError(singlePicSizeError(label));
        continue;
      }

      if (picsChars(attached.pics) + estimatedChars > MAX_TOTAL_PIC_CHARS) {
        attachError(TOTAL_PICS_LIMIT_ERROR);
        continue;
      }

      let width = 0;
      let height = 0;
      try {
        const img = await createImageBitmap(f);
        width = img.width;
        height = img.height;
        img.close();
      } catch {
        attachError(`${label} could not be read`);
        continue;
      }

      if (width < 1 || height < 1) {
        attachError(`${label} could not be read`);
        continue;
      }

      if (width > MAX_PIC_SIDE || height > MAX_PIC_SIDE) {
        attachError(`${label} is ${width} × ${height} px (max ${MAX_PIC_SIDE} px per side). Resize it first.`);
        continue;
      }

      if (width * height > MAX_PIC_PIXELS) {
        attachError(`${label} is ${width} × ${height} px (max 32 MP). Resize it first.`);
        continue;
      }

      try {
        const source = f.type === photoMime ? f : new Blob([f], { type: photoMime });
        pushPicture(await blobDataUrl(source), label);
      } catch {
        attachError(`${label} could not be read`);
      }

      continue;
    }

    if (mime.startsWith("image/")) {
      let shrunk: string | null = null;
      try { shrunk = await shrinkPic(f); } catch { /* sent as a file, such as a HEIC */ }

      if (shrunk !== null) {
        pushPicture(shrunk, f.name || "That picture");
        continue;
      }
    }

    const used = attached.files.reduce((n, x) => n + x.size, 0);
    if (used + f.size > MAX_UPLOAD) { attachError(`Files up to ${MAX_UPLOAD >> 20} MB in one message`); continue; }

    try { attached.files.push({ name: f.name || "file", mime: f.type, size: f.size, data: await fileBase64(f) }); }
    catch { attachError(`${f.name || "That file"} could not be read`); }
  }

  drawAttached();
  return true;
}

function blobDataUrl(file: Blob): Promise<string> {
  return new Promise<string>((done, fail) => {
    const reader = new FileReader();
    reader.onload = () => done(String(reader.result));
    reader.onerror = () => fail(reader.error);
    reader.readAsDataURL(file);
  });
}

/// `file`'s bytes in base64. A folder fails to read.
export async function fileBase64(file: Blob) {
  return (await blobDataUrl(file)).split(",")[1] ?? "";
}

/// `canvas` as a JPEG data URI within `MAX_PIC_CHARS`, lowering quality or scaling from `canvas` when needed.
export function canvasJpeg(canvas: HTMLCanvasElement, quality: number) {
  let url = canvas.toDataURL("image/jpeg", quality);
  for (let step = 1; url.length > MAX_PIC_CHARS && step <= 4; step++) {
    const lower = Math.max(0.2, Number((quality - step * 0.2).toFixed(2)));
    url = canvas.toDataURL("image/jpeg", lower);
    if (lower <= 0.2) break;
  }

  if (url.length <= MAX_PIC_CHARS) return url;

  const longest = Math.max(canvas.width, canvas.height);
  for (let factor = 0.75; url.length > MAX_PIC_CHARS && longest * factor >= 64; factor *= 0.75) {
    const out = fitSize(canvas.width, canvas.height, Math.max(64, Math.round(longest * factor)));
    const next = document.createElement("canvas");
    next.width = out.width;
    next.height = out.height;
    const cx = next.getContext("2d");
    if (!cx) break;
    cx.fillStyle = "#fff";
    cx.fillRect(0, 0, next.width, next.height);
    cx.drawImage(canvas, 0, 0, next.width, next.height);
    url = next.toDataURL("image/jpeg", 0.5);
  }

  return url;
}

/// Draws `source` within `PIC_SIDE` as an opaque JPEG data URI bounded to `MAX_PIC_CHARS`.
export function shrinkSource(source: CanvasImageSource, width: number, height: number, quality = .8): string {
  const out = fitSize(width, height, PIC_SIDE);
  const canvas = document.createElement("canvas");
  canvas.width = out.width;
  canvas.height = out.height;
  const cx = canvas.getContext("2d")!;
  // JPEG has no transparency; clear parts become white, not black.
  cx.fillStyle = "#fff";
  cx.fillRect(0, 0, out.width, out.height);
  cx.drawImage(source, 0, 0, out.width, out.height);
  return canvasJpeg(canvas, quality);
}

/// Shrinks non-photo browser-decodable images (such as SVG or BMP) within `PIC_SIDE` and `MAX_PIC_CHARS`.
export async function shrinkPic(file: Blob) {
  const img = await createImageBitmap(file);
  try {
    return shrinkSource(img, img.width, img.height);
  } finally {
    img.close();
  }
}

document.addEventListener("paste", e => {
  if (S.view !== "chat" || !chatAsk.current) return;
  const files = [...(e.clipboardData?.items ?? [])].filter(i => i.kind === "file").map(i => i.getAsFile()).filter((f): f is File => !!f);
  if (!files.length) return;
  e.preventDefault();
  void attach(files);
});

// Dropping images and files on the chat attaches them too.
const dropOverlay = createDocumentScope<"drop">();

const hideDropOverlay = () => { overlaid = false; dropOverlay.remove(["drop"]); };
let overlaid = false;
bar.addEventListener("dragover", e => {
  if (S.view !== "chat" || !e.dataTransfer?.types.includes("Files")) return;
  e.preventDefault();
  if (overlaid) return;
  overlaid = true;
  dropOverlay.set([{ slot: "drop", host: bar, content: createElement("div", { className: "ddrop", id: "ddrop" }, createElement("span", { style: { display: "contents" }, dangerouslySetInnerHTML: { __html: ICON.image } }), "Drop images or files to ask about them") }]);
});
bar.addEventListener("dragleave", e => {
  const into = e.relatedTarget instanceof Element ? e.relatedTarget : null;
  if (!into || !bar.contains(into)) hideDropOverlay();
});
bar.addEventListener("drop", e => {
  hideDropOverlay();
  if (S.view !== "chat" || !e.dataTransfer?.files.length) return;
  e.preventDefault();
  attach(e.dataTransfer.files).then(() => focusAsk());
});

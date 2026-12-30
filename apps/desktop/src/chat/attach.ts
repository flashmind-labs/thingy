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

// Pictures and files picked, drawn, pasted or dropped into the prompt, sent with the next
// message. Pictures are sized for the server; other
// files go as they are, up to MAX_UPLOAD in all.
export const attached: { pics: string[]; files: Attachment[]; error: string; timer?: ReturnType<typeof setTimeout> } = { pics: [], files: [], error: "" };
export const MAX_IMAGES = 8;
export const MAX_UPLOAD = 5 * 1024 * 1024;
/// The longest side of a JPEG fallback picture sent to the assistant, in pixels.
export const PIC_SIDE = 2048;
/// Longest side kept lossless as PNG when the data URI fits `MAX_PIC_CHARS`.
export const MAX_LOSSLESS_SIDE = 4096;
/// The longest data URI the server takes for one picture.
export const MAX_PIC_CHARS = 2 * 1024 * 1024;
const PNG_PREFIX_CHARS = "data:image/png;base64,".length;
export const MESSAGE_LIMITS: MessageLimits = { attachments: MAX_IMAGES, bytes: MAX_UPLOAD };

export const attachedCount = () => attached.pics.length + attached.files.length;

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
    attachError("Too many attachments to edit this with the ones here");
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

/// Adds a picture that is ready to send as a data URI.
export function attachPicture(url: string) {
  attached.pics.push(url);
  drawAttached();
}

/// Adds files from the picker, a paste or a drop: pictures shrunk, up to `MAX_IMAGES`;
/// other files, or pictures that cannot be drawn, as they are. The server converts HEIC photos.
export async function attach(files: Iterable<File>) {
  const all = [...files];
  if (!all.length) return false;

  for (const f of all) {
    if (attachedCount() >= MAX_IMAGES) { attachError(`Up to ${MAX_IMAGES} attachments in one message`); break; }

    if (f.type.startsWith("image/")) {
      try { attached.pics.push(await shrinkPic(f)); continue; } catch { /* sent as a file, such as a HEIC */ }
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

/// Encodes `canvas` asynchronously as a lossless PNG data URI when it fits `maxChars`.
export async function canvasPng(canvas: HTMLCanvasElement, maxChars = MAX_PIC_CHARS): Promise<string | null> {
  const blob = await new Promise<Blob | null>(done => {
    try { canvas.toBlob(done, "image/png"); } catch { done(null); }
  });
  if (!blob || PNG_PREFIX_CHARS + Math.ceil(blob.size / 3) * 4 > maxChars) return null;
  const url = await blobDataUrl(blob);
  return url.length <= maxChars ? url : null;
}

/// `canvas` as a JPEG data URI, at lower quality or smaller dimensions when too large for the server.
export function canvasJpeg(canvas: HTMLCanvasElement, quality: number) {
  let url = canvas.toDataURL("image/jpeg", quality);
  for (let step = 1; url.length > MAX_PIC_CHARS && step <= 4; step++) {
    const lower = Math.max(0.2, Number((quality - step * 0.2).toFixed(2)));
    url = canvas.toDataURL("image/jpeg", lower);
    if (lower <= 0.2) break;
  }

  if (url.length <= MAX_PIC_CHARS) return url;

  let current = canvas;
  while (url.length > MAX_PIC_CHARS && Math.max(current.width, current.height) > 64) {
    const next = document.createElement("canvas");
    next.width = Math.max(1, Math.round(current.width * 0.75));
    next.height = Math.max(1, Math.round(current.height * 0.75));
    const cx = next.getContext("2d");
    if (!cx) break;
    cx.fillStyle = "#fff";
    cx.fillRect(0, 0, next.width, next.height);
    cx.drawImage(current, 0, 0, next.width, next.height);
    current = next;
    url = current.toDataURL("image/jpeg", 0.5);
  }

  return url;
}

/// Encodes `source` as lossless PNG up to `MAX_LOSSLESS_SIDE` when within `MAX_PIC_CHARS`,
/// falling back to an opaque JPEG bounded to `PIC_SIDE`.
export async function encodePictureSource(
  source: CanvasImageSource,
  width: number,
  height: number,
): Promise<string> {
  const lossless = fitSize(width, height, MAX_LOSSLESS_SIDE);
  const canvas = document.createElement("canvas");
  canvas.width = lossless.width;
  canvas.height = lossless.height;
  const cx = canvas.getContext("2d")!;
  cx.drawImage(source, 0, 0, lossless.width, lossless.height);

  const png = await canvasPng(canvas);
  if (png) return png;

  const fallback = fitSize(width, height, PIC_SIDE);
  if (fallback.width !== canvas.width || fallback.height !== canvas.height) {
    canvas.width = fallback.width;
    canvas.height = fallback.height;
    cx.fillStyle = "#fff";
    cx.fillRect(0, 0, fallback.width, fallback.height);
    cx.drawImage(source, 0, 0, fallback.width, fallback.height);
  } else {
    // Flatten transparency only for the JPEG fallback.
    cx.globalCompositeOperation = "destination-over";
    cx.fillStyle = "#fff";
    cx.fillRect(0, 0, canvas.width, canvas.height);
  }

  return canvasJpeg(canvas, .8);
}

/// Keep decoded pixels lossless when possible (up to 4096 × 4096 within 2 MiB), without forwarding file metadata.
export async function shrinkPic(file: Blob) {
  const img = await createImageBitmap(file);
  try {
    return await encodePictureSource(img, img.width, img.height);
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

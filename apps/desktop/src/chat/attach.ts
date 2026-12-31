import { chatAsk } from "./chat-shell.tsx";
import { fitSize } from "./annotate-state.ts";
import { drawQueue, focusAsk } from "./chat.ts";
import { bar, PANE, S } from "../bar/core.ts";
import { refreshHints } from "../bar/hints.ts";
import { createElement } from "react";
import { createDocumentScope } from "../ui/document-root.tsx";
import { Icon } from "../ui/icons.tsx";
import { MOBILE } from "../ui/platform.ts";
import { openImageStudio } from "./image-edits-state.ts";
import { closePanel, openPanel, panelKind } from "./panel.ts";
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

/// Removes the first attached picture matching `url`, if still attached.
export function unattachPictureUrl(url: string | null): boolean {
  if (!url) return false;
  const idx = attached.pics.indexOf(url);
  if (idx < 0) return false;
  unattach(idx);
  return true;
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

export interface DecodedImageFile {
  readonly url: string;
  readonly name: string;
}

async function decodeDroppedImageFile(
  f: File,
  usedChars: number,
): Promise<{ kind: "picture"; image: DecodedImageFile } | { kind: "not-image" } | { kind: "rejected"; error: string }> {
  const mime = f.type.split(";")[0].trim().toLowerCase();
  const photoMime = mime === "image/jpg" ? "image/jpeg" : (ORIGINAL_PHOTO_TYPES.has(mime) ? mime : null);
  const label = f.name || "That picture";

  if (photoMime) {
    const estimatedChars = `data:${photoMime};base64,`.length + Math.ceil(f.size / 3) * 4;
    if (estimatedChars > MAX_TOTAL_PIC_CHARS) {
      return { kind: "rejected", error: singlePicSizeError(label) };
    }
    if (usedChars + estimatedChars > MAX_TOTAL_PIC_CHARS) {
      return { kind: "rejected", error: TOTAL_PICS_LIMIT_ERROR };
    }

    let width = 0;
    let height = 0;
    try {
      const img = await createImageBitmap(f);
      width = img.width;
      height = img.height;
      img.close();
    } catch {
      return { kind: "rejected", error: `${label} could not be read` };
    }

    if (width < 1 || height < 1) {
      return { kind: "rejected", error: `${label} could not be read` };
    }
    if (width > MAX_PIC_SIDE || height > MAX_PIC_SIDE) {
      return { kind: "rejected", error: `${label} is ${width} × ${height} px (max ${MAX_PIC_SIDE} px per side). Resize it first.` };
    }
    if (width * height > MAX_PIC_PIXELS) {
      return { kind: "rejected", error: `${label} is ${width} × ${height} px (max 32 MP). Resize it first.` };
    }

    try {
      const source = f.type === photoMime ? f : new Blob([f], { type: photoMime });
      const url = await blobDataUrl(source);
      if (url.length > MAX_TOTAL_PIC_CHARS) {
        return { kind: "rejected", error: singlePicSizeError(label) };
      }
      if (usedChars + url.length > MAX_TOTAL_PIC_CHARS) {
        return { kind: "rejected", error: TOTAL_PICS_LIMIT_ERROR };
      }
      return { kind: "picture", image: { url, name: f.name || "Image" } };
    } catch {
      return { kind: "rejected", error: `${label} could not be read` };
    }
  }

  if (mime.startsWith("image/")) {
    try {
      const shrunk = await shrinkPic(f);
      if (usedChars + shrunk.length > MAX_TOTAL_PIC_CHARS) {
        return { kind: "rejected", error: TOTAL_PICS_LIMIT_ERROR };
      }
      return { kind: "picture", image: { url: shrunk, name: f.name || "Image" } };
    } catch {
      return { kind: "not-image" };
    }
  }

  return { kind: "not-image" };
}

/// Reads up to `limit` dropped or picked image files for Image Studio without mutating `attached.pics`.
export async function readStudioImageFiles(
  files: Iterable<File>,
  limit = 2,
): Promise<{ images: DecodedImageFile[]; error: string | null }> {
  const images: DecodedImageFile[] = [];
  let usedChars = 0;
  let error: string | null = null;

  for (const file of files) {
    if (images.length >= limit) break;
    const outcome = await decodeDroppedImageFile(file, usedChars);
    if (outcome.kind === "picture") {
      images.push(outcome.image);
      usedChars += outcome.image.url.length;
    } else if (outcome.kind === "rejected") {
      error = outcome.error;
    }
  }

  if (images.length === 0 && error === null) {
    error = "Drop a PNG, JPEG, or WebP picture.";
  }
  return { images, error };
}

/// Adds files from the picker, a paste or a drop: JPEG, PNG and WebP photos keep their original
/// bytes within server limits; other decodable images shrink to `PIC_SIDE`; other files, or
/// photos the browser cannot decode (such as HEIC), go as files.
export async function attach(files: Iterable<File>) {
  const all = [...files];
  if (!all.length) return false;

  for (const f of all) {
    if (attachedCount() >= MAX_IMAGES) { attachError(`Up to ${MAX_IMAGES} attachments in one message`); break; }
    const decoded = await decodeDroppedImageFile(f, picsChars(attached.pics));
    if (decoded.kind === "picture") {
      pushPicture(decoded.image.url, f.name || "That picture");
      continue;
    }
    if (decoded.kind === "rejected") {
      attachError(decoded.error);
      continue;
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

// Dropping images and files on the chat attaches them, or opens the image editor directly when dropped on the bottom square.
type ImageDropZone = "attach" | "edit";
type DropOverlayState =
  | { kind: "files" }
  | { kind: "image-split"; active: ImageDropZone };

const dropOverlay = createDocumentScope<"drop">();
let overlayState: DropOverlayState | null = null;

function draggedFileTypes(dt: DataTransfer): string[] {
  if (!dt.items) return [];

  const types: string[] = [];
  for (const item of dt.items) {
    if (item.kind === "file") types.push(item.type.split(";")[0].trim().toLowerCase());
  }

  return types;
}

function dropOverlayKind(dt: DataTransfer): "files" | "image-split" {
  if (!PANE || MOBILE) return "files";

  const types = draggedFileTypes(dt);
  if (types.length > 0 && types.every(type => type !== "" && !type.startsWith("image/"))) {
    return "files";
  }

  return "image-split";
}

function pickImageDropZone(clientY: number): ImageDropZone {
  const box = bar.getBoundingClientRect();
  return clientY < box.top + box.height / 2 ? "attach" : "edit";
}

function sameDropOverlay(a: DropOverlayState | null, b: DropOverlayState): boolean {
  if (!a || a.kind !== b.kind) return false;
  if (a.kind === "files" || b.kind === "files") return true;
  return a.active === b.active;
}

function renderDropOverlay(state: DropOverlayState) {
  if (state.kind === "files") {
    return createElement(
      "div",
      { className: "ddrop", id: "ddrop" },
      createElement(Icon, { name: "image", size: 18 }),
      "Drop images or files to ask about them",
    );
  }

  const zone = (key: ImageDropZone, icon: "image" | "editFrame", title: string, desc: string) => {
    const active = state.active === key;
    return createElement(
      "div",
      {
        className: active ? "ddrop-zone active" : "ddrop-zone",
        "data-drop-zone": key,
        "data-active": active ? "true" : undefined,
      },
      createElement("span", { className: "ddrop-icon" }, createElement(Icon, { name: icon, size: 22 })),
      createElement("span", { className: "ddrop-title" }, title),
      createElement("span", { className: "ddrop-desc" }, desc),
    );
  };

  return createElement(
    "div",
    { className: "ddrop ddrop-split", id: "ddrop" },
    zone("attach", "image", "Attach to chat", "Add to your message to ask questions or send with other files"),
    zone("edit", "editFrame", "Edit directly", "Open Image Studio to mark regions, crop, or drop 2 images side by side"),
  );
}

function hideDropOverlay() {
  if (!overlayState) return;
  overlayState = null;
  dropOverlay.remove(["drop"]);
}

bar.addEventListener("dragover", e => {
  const dt = e.dataTransfer;
  if (S.view !== "chat" || !dt?.types.includes("Files")) return;

  e.preventDefault();
  dt.dropEffect = "copy";
  const next: DropOverlayState = dropOverlayKind(dt) === "image-split"
    ? { kind: "image-split", active: pickImageDropZone(e.clientY) }
    : { kind: "files" };
  if (sameDropOverlay(overlayState, next)) return;

  overlayState = next;
  dropOverlay.set([{ slot: "drop", host: bar, content: renderDropOverlay(next) }]);
});

bar.addEventListener("dragleave", e => {
  const into = e.relatedTarget instanceof Element ? e.relatedTarget : null;
  if (!into || !bar.contains(into)) hideDropOverlay();
});

document.addEventListener("dragend", hideDropOverlay);
window.addEventListener("blur", hideDropOverlay);

bar.addEventListener("drop", e => {
  const dt = e.dataTransfer;
  const editDirectly = dt ? dropOverlayKind(dt) === "image-split" && pickImageDropZone(e.clientY) === "edit" : false;
  hideDropOverlay();
  if (S.view !== "chat" || !dt?.files.length) return;

  e.preventDefault();
  const droppedNames = [...dt.files].map(f => f.name || "Attached image");
  const beforePics = attached.pics.length;
  void attach(dt.files).then(() => {
    if (editDirectly && attached.pics.length > beforePics) {
      const index = beforePics;
      const url = attached.pics[index];
      const secondUrl = attached.pics[index + 1] ?? null;
      if (url) {
        const companion = secondUrl
          ? {
              picture: { url: secondUrl, saves: true, name: droppedNames[1] || "Second image" },
              attachedUrl: secondUrl,
            }
          : null;
        if (openImageStudio({
          pictures: [{ url, saves: true, name: droppedNames[0] || "Attached image" }],
          at: 0,
          attachedAt: index,
          attachedUrl: url,
          companion,
          chatSession: S.session,
        })) {
          if (panelKind.getState().kind === "pictures") closePanel();
          return;
        }
        if (openPanel({ kind: "pictures", pictures: [{ url, name: droppedNames[0] || "Attached image" }], at: 0, editing: true, attachedAt: index, attachedUrl: url })) {
          return;
        }
      }
    }

    focusAsk();
  });
});

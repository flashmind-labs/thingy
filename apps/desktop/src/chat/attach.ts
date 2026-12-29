import { chatAsk } from "./chat-shell.tsx";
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
// message. Each picture is shrunk and sent as JPEG, as the phone does; other
// files go as they are, up to MAX_UPLOAD in all.
export const attached: { pics: string[]; files: Attachment[]; error: string; timer?: ReturnType<typeof setTimeout> } = { pics: [], files: [], error: "" };
export const MAX_IMAGES = 8;
export const MAX_UPLOAD = 5 * 1024 * 1024;
/// The longest side of a picture sent to the assistant, in pixels.
export const PIC_SIDE = 2048;
/// The longest data URI the server takes for one picture.
const MAX_PIC_CHARS = 2 * 1024 * 1024;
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

/// Adds a picture that is ready to send, as a JPEG data URI.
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

/// `file`'s bytes in base64. A folder fails to read.
export function fileBase64(file: Blob) {
  return new Promise<string>((done, fail) => {
    const reader = new FileReader();
    reader.onload = () => done(String(reader.result).split(",")[1] ?? "");
    reader.onerror = () => fail(reader.error);
    reader.readAsDataURL(file);
  });
}

/// `canvas` as a JPEG data URI, at lower quality when it is too large for the server.
export function canvasJpeg(canvas: HTMLCanvasElement, quality: number) {
  let url = canvas.toDataURL("image/jpeg", quality);
  for (let lower = quality - .2; url.length > MAX_PIC_CHARS && lower > .2; lower -= .2) url = canvas.toDataURL("image/jpeg", lower);
  return url;
}

/// `file` as a JPEG data URI no longer than `PIC_SIDE` on its longest side.
export async function shrinkPic(file: Blob) {
  const img = await createImageBitmap(file);
  const scale = Math.min(1, PIC_SIDE / Math.max(img.width, img.height, 1));
  const canvas = document.createElement("canvas");
  canvas.width = Math.max(1, Math.round(img.width * scale));
  canvas.height = Math.max(1, Math.round(img.height * scale));
  const cx = canvas.getContext("2d")!;
  // JPEG has no transparency; a screenshot's clear parts become white, not black.
  cx.fillStyle = "#fff";
  cx.fillRect(0, 0, canvas.width, canvas.height);
  cx.drawImage(img, 0, 0, canvas.width, canvas.height);
  img.close();
  return canvasJpeg(canvas, .8);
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

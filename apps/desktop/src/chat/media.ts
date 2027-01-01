import { createElement } from "react";
import { createDocumentScope } from "../ui/document-root.tsx";
import { Viewer, ViewerNotice } from "./viewer-view.tsx";
import { IMAGE_TYPES } from "./compose-text.ts";
import { focusAsk, toWindow } from "./chat.ts";
import { $, bar, PANE, S } from "../bar/core.ts";
import { openImageStudio } from "./image-edits-state.ts";
import { closePanel, openPanel, openPanelElement, panelKind, showCode } from "./panel.ts";
import { HELD_FILE, heldPreviewOf, previewOf } from "./panel-state.ts";
import { isHeldFile } from "../share/held-files.ts";
import { invoke } from "../ui/tauri.ts";
import { pushLayer } from "../ui/escape.ts";
import { buildZipArchive, dataUrlToBytes, ensurePictureExtension, normalizeZipArchiveName, type ZipInputEntry } from "./zip.ts";
import { writeClipboard } from "../ui/parts.ts";

export { fileKind, fileSize } from "./file-label.ts";

// ---------- Files ----------

/// A file Thingy sent in the chat (`SentFile`), or one a prompt carried that
/// the server keeps (`FileRef`).
export interface SentFile {
  id: string;
  name: string;
  mime: string;
  size: number;
  opens?: boolean;
}

/// A picture Thingy sent with `send_image` or `image_gen` (`SentImage`): an
/// https image on the web, or one kept with the chat.
export type SentImage = ({ url: string; file?: undefined } | { file: SentFile; url?: undefined }) & {
  caption: string;
  generated?: unknown;
};

/// A picture someone sent, kept on the server (`ImageRef`).
export interface ImageRef {
  id: string;
  mime: string;
  width: number;
  height: number;
}

/// A picture a message carried: one just attached, as a data URL, or one
/// the server keeps.
export type PicRef = { url: string } | ImageRef;

/// A kept picture the viewer can save and copy. An agent's has no size.
export type PicFile = Omit<SentFile, "size"> & { size?: number };

/// A picture the viewer shows.
export type ViewerPic = ({ url: string; file?: undefined; saves?: boolean } | { file: PicFile; url?: undefined; saves?: undefined }) & { caption?: string; name?: string };

/// A `show_products` card (`ProductCard`), its fields checked by Rust.
export interface ProductCard {
  title: string;
  url: string;
  store: string;
  image: string | null;
  price: string | null;
  was: string | null;
  /// Rating, review count and note, as `4.6 ★ (1,204) · Quietest`.
  meta: string | null;
  label: string;
}

/// What a `show_products` or `show_cards` row shows: typed product cards, or
/// recommendation cards Rust escapes into sanitized markup. The bar's click
/// handler opens and copies their links.
export type SentCards = { kind: "products"; cards: ProductCard[] } | { kind: "html"; html: string };

/// The picture type of `file`, by its MIME type or else its name, or null.
export function picMime(file: SentFile) {
  if (Object.values(IMAGE_TYPES).includes(file.mime)) return file.mime;
  const ext = file.name.slice(file.name.lastIndexOf(".") + 1).toLowerCase();
  return file.mime === "application/octet-stream" || !file.mime ? IMAGE_TYPES[ext] ?? null : null;
}

// ---------- Pictures ----------

/// What Rust says for a file or picture the server no longer has.
export const GONE = "No longer available";
export const GONE_PIC = "Picture no longer available";

const MAX_FULL_PICTURES = 24;
const MAX_PICTURE_THUMBS = 512;

/// Pictures people sent, by id: a data URL once fetched, `null` once the
/// server said it no longer has it, a promise while it loads.
export const pictures = new Map<string, string | null | Promise<string | null>>();

/// Compact thumbnails of kept pictures, by id: a data URL once fetched,
/// `null` once the server said it no longer has it, a promise while it loads.
export const pictureThumbs = new Map<string, string | null | Promise<string | null>>();

function storeBoundedPicture(
  cache: Map<string, string | null | Promise<string | null>>,
  maxResolved: number,
  id: string,
  url: string,
): void {
  cache.delete(id);
  cache.set(id, url);

  let resolvedCount = 0;
  for (const value of cache.values()) {
    if (typeof value === "string") resolvedCount++;
  }

  if (resolvedCount <= maxResolved) return;

  for (const [key, value] of cache) {
    if (typeof value !== "string") continue;
    cache.delete(key);
    resolvedCount--;
    if (resolvedCount <= maxResolved) break;
  }
}

function isUnsupportedThumbCommand(error: unknown): boolean {
  const msg = String(error);
  return msg.includes("picture_thumb") && (
    msg.includes("not supported") ||
    msg.includes("not found") ||
    msg.includes("unknown")
  );
}

export function loadPic(id: string, mime: string): Promise<string | null> {
  let got = pictures.get(id);

  if (typeof got === "string") {
    pictures.delete(id);
    pictures.set(id, got);
    return Promise.resolve(got);
  }

  if (got === undefined) {
    got = invoke<string | null>("picture", { id, mime }).then(url => {
      if (typeof url === "string") storeBoundedPicture(pictures, MAX_FULL_PICTURES, id, url);
      else pictures.set(id, null);
      return url;
    }, e => {
      // Only a picture the server dropped stays gone; anything else tries again next time.
      if (String(e) === GONE) pictures.set(id, null);
      else pictures.delete(id);
      return null;
    });
    pictures.set(id, got);
  }

  return Promise.resolve(got);
}

export function isPicGone(id: string): boolean {
  return pictureThumbs.get(id) === null || pictures.get(id) === null;
}

export function loadPicThumb(id: string, mime: string): Promise<string | null> {
  let got = pictureThumbs.get(id);

  if (typeof got === "string") {
    pictureThumbs.delete(id);
    pictureThumbs.set(id, got);
    return Promise.resolve(got);
  }

  if (got === undefined) {
    if (pictures.get(id) === null) {
      pictureThumbs.set(id, null);
      return Promise.resolve(null);
    }

    const fallbackToFull = () => loadPic(id, mime).then(full => {
      if (typeof full === "string" && full.length > 0) {
        storeBoundedPicture(pictureThumbs, MAX_PICTURE_THUMBS, id, full);
      } else if (full === null && pictures.get(id) === null) {
        pictureThumbs.set(id, null);
      } else {
        pictureThumbs.delete(id);
      }
      return full;
    });

    got = invoke<string | null>("picture_thumb", { id, mime }).then(url => {
      if (typeof url === "string" && url.length > 0) {
        storeBoundedPicture(pictureThumbs, MAX_PICTURE_THUMBS, id, url);
        return url;
      }
      return fallbackToFull();
    }, e => {
      if (String(e) === GONE) {
        pictureThumbs.set(id, null);
        return null;
      }
      if (isUnsupportedThumbCommand(e) || pictures.get(id) !== undefined) {
        return fallbackToFull();
      }
      pictureThumbs.delete(id);
      return fallbackToFull();
    });
    pictureThumbs.set(id, got);
  }

  return Promise.resolve(got);
}

export interface ViewerOpenOptions {
  editing?: boolean;
  rootKey?: string | null;
}

/// The pictures the viewer goes through, and the one it shows.
export const V: { pics: ViewerPic[]; at: number; editing: boolean; rootKey: string | null } = { pics: [], at: 0, editing: false, rootKey: null };
let viewerFocus: HTMLElement | null = null;
/// The viewer and its notes, drawn at the end of the element they cover.
const overlays = createDocumentScope<"viewer" | "notice">();
let viewerOpen = false;
let leaveViewer: (() => void) | null = null;

function disposeViewer() {
  viewerOpen = false;
  leaveViewer?.();
  leaveViewer = null;
  overlays.remove(["viewer"]);
}

/// Opens `pics` at picture `at`: in the window's side panel, or over the bar where there is none.
export function openViewer(pics: ViewerPic[], at: number, options: ViewerOpenOptions = {}) {
  const editing = options.editing === true, rootKey = options.rootKey ?? null;
  if (openPanel({ kind: "pictures", pictures: pics, at, editing, rootKey })) return;
  viewerFocus = document.activeElement instanceof HTMLElement && document.activeElement !== document.body ? document.activeElement : null;
  disposeViewer();
  Object.assign(V, { pics, at, editing, rootKey });
  $("#keys")?.remove();
  drawViewer();
  leaveViewer = pushLayer(() => closeViewer());
}

export function closeViewer() {
  disposeViewer();
  if (viewerFocus?.isConnected) viewerFocus.focus(); else focusAsk();
  viewerFocus = null;
}

type ViewerAct = "prev" | "next" | "close" | "save" | "copy" | "open";

/// The open picture over the whole bar, with arrows when there are more.
export function drawViewer() {
  viewerOpen = true;
  overlays.set([{ slot: "viewer", host: bar, content: createElement(Viewer, { pictures: V.pics, at: V.at, initialEditing: V.editing, rootKey: V.rootKey }) }]);
}

export function viewerAct(a: ViewerAct) {
  const p = V.pics[V.at];

  if (a === "prev" || a === "next") {
    const at = V.at + (a === "next" ? 1 : -1);
    if (at >= 0 && at < V.pics.length) { V.at = at; drawViewer(); }
  } else if (a === "close") closeViewer();
  else if (a === "save" && p.file) savePic(p.file);
  else if (a === "save" && p.saves) saveUrl(p.url, p.name || "image");
  else if (a === "copy" && p.file) copyPic(p.file);
  else if (a === "copy" && p.saves) copyUrl(p.url);
  else if (a === "open" && p.url) invoke("open_url", { url: p.url }).catch(() => {});
}

export function viewerKeys(e: KeyboardEvent, cmd: boolean) {
  const key = e.key.toLowerCase();
  const act = e.key === "Escape" ? "close" : e.key === "ArrowLeft" ? "prev" : e.key === "ArrowRight" ? "next"
    : cmd && key === "s" ? "save" : cmd && key === "c" ? "copy" : null;

  if (act) { e.preventDefault(); viewerAct(act); }
  else if (cmd && key === "q") invoke("quit");
}

/// Opens `file` inline in Image Studio (for own pictures on desktop) or in this window's side panel.
export function openPanelFile(file: SentFile, held: boolean): boolean {
  const picture = picMime(file);
  if (picture !== null) {
    if (!held && openImageStudio({ pictures: [{ file: { ...file, mime: picture } }], at: 0, chatSession: S.session })) {
      if (panelKind.getState().kind === "pictures") closePanel();
      return true;
    }
    return openPanel({ kind: "pictures", pictures: [{ file: { ...file, mime: picture } }], at: 0 });
  }
  if (held) return openPanel({ kind: "file", file, preview: heldPreviewOf(file), quiet: false, held: true });
  const preview = previewOf(file);
  return preview !== null && openPanel({ kind: "file", file, preview, quiet: false, held: false });
}

/// Opens a file from the chat: in the window's side panel when that can show it, else in the main
/// window's side panel when a page or held file is clicked in the quick bar, else in its own app.
/// A `held` file never goes to another app or to the system, whatever it is: they could load what it names.
export async function openFile(file: SentFile, held: boolean): Promise<void> {
  if (openPanelFile(file, held)) return;
  const toMainPanel = () => !PANE && S.link === "linked" && S.session !== null
    ? toWindow({ chat: { session: S.session, panel: { id: file.id, name: file.name, mime: file.mime, size: file.size, opens: file.opens === true, held } } })
    : null;

  if (held) {
    const preview = heldPreviewOf(file);
    const handoff = preview !== null ? toMainPanel() : null;
    if (handoff) { await handoff; return; }
    throw new Error(preview === null ? HELD_FILE : "Open this chat in the window to see it.");
  }

  if (previewOf(file) === "page") {
    const handoff = toMainPanel();
    if (handoff) { await handoff; return; }
  }

  await invoke("open_file", { id: file.id, name: file.name, mime: file.mime || null });
}

/// Opens a fenced code block in the window's side panel, or hands off from the quick bar to the main window's side panel.
export function openCodeInPanel(code: { id: string; title: string; language: string; source: string }, quiet = false): void {
  if (showCode(code, quiet)) return;
  if (!quiet && !PANE && S.link === "linked" && S.session !== null) {
    void toWindow({ chat: { session: S.session, code } });
  }
}

/// Copies code or text to the clipboard and announces it.
export function copyCodeText(text: string) {
  writeClipboard(text).then(() => notice("Copied to clipboard"), () => notice("Could not copy", { bad: true }));
}

/// Saves a code or text snippet to Downloads and shows a Reveal button.
export async function saveCodeText(name: string, text: string) {
  try {
    const path = await invoke<string>("save_text", { name, text });
    notice(`Saved ${path.split("/").pop() ?? name} to Downloads`, { path });
  } catch (e) {
    notice(`Could not save it. ${e}`, { bad: true });
  }
}

/// Says that file `id` went to Downloads as `path`. A held one has no button that shows it in
/// Finder, which draws a file it shows.
function saidSaved(id: string, name: string, path: string) {
  if (isHeldFile(id)) notice(`Saved ${name} to Downloads. It came with another person's text.`);
  else notice(`Saved ${name} to Downloads`, { path });
}

/// Saves a picture Thingy sent to Downloads and says where it went.
export async function savePic(file: PicFile) {
  try {
    const path = await invoke<string>("save_file", { id: file.id, name: file.name, mime: file.mime ?? null });
    saidSaved(file.id, file.name, path);
  } catch (e) {
    notice(String(e) === GONE ? GONE_PIC : `Could not save it. ${e}`, { bad: true });
  }
}

/// Saves a file Thingy sent to Downloads and says where it went, with a
/// button that shows it in Finder.
export async function saveSentFile(file: SentFile) {
  try {
    const path = await invoke<string>("save_file", { id: file.id, name: file.name, mime: file.mime ?? null });
    saidSaved(file.id, path.split("/").pop() ?? file.name, path);
  } catch (e) {
    notice(String(e) === GONE ? GONE : `Could not save it. ${e}`, { bad: true });
  }
}

/// Saves a picture held as a data URL to Downloads and says where it went.
export async function saveUrl(url: string, name: string) {
  try {
    const path = await invoke<string>("save_picture", { name, url });
    notice(`Saved ${path.split("/").pop()} to Downloads`, { path });
  } catch (e) {
    notice(`Could not save it. ${e}`, { bad: true });
  }
}

async function resolveViewerPicBytes(pic: ViewerPic, index: number): Promise<ZipInputEntry | null> {
  if (pic.file) {
    const mime = pic.file.mime || "image/png";
    const entryName = ensurePictureExtension(pic.file.name || `photo-${index + 1}`, mime);
    const loadedUrl = await loadPic(pic.file.id, mime);
    if (loadedUrl) {
      const decoded = dataUrlToBytes(loadedUrl);
      if (decoded) return { name: entryName, data: decoded.bytes };
    }
    const b64 = await invoke<string | null>("file_data", {
      id: pic.file.id,
      name: pic.file.name,
      mime: pic.file.mime || null,
    }).catch(() => null);
    if (typeof b64 === "string" && b64.length > 0) {
      const bin = atob(b64);
      const bytes = new Uint8Array(bin.length);
      for (let i = 0; i < bin.length; i++) bytes[i] = bin.charCodeAt(i);
      return { name: entryName, data: bytes };
    }
    return null;
  }

  const parsedData = dataUrlToBytes(pic.url);
  if (parsedData) {
    return {
      name: ensurePictureExtension(pic.name || `photo-${index + 1}`, parsedData.mime),
      data: parsedData.bytes,
    };
  }

  const response = await fetch(pic.url);
  if (!response.ok) return null;
  const contentType = response.headers.get("content-type")?.split(";")[0]?.trim() || "image/png";
  const bytes = new Uint8Array(await response.arrayBuffer());
  return {
    name: ensurePictureExtension(pic.name || `photo-${index + 1}`, contentType),
    data: bytes,
  };
}

/// Packages multiple pictures into a `.zip` archive in Downloads (via native Tauri or browser Blob fallback).
export async function savePicturesZip(
  pics: readonly ViewerPic[],
  archiveNameRaw = "photos.zip",
): Promise<boolean> {
  if (pics.length === 0) return false;
  const archiveName = normalizeZipArchiveName(archiveNameRaw);
  const files = pics.map((pic, index) => (
    pic.file
      ? { id: pic.file.id, name: pic.file.name || `photo-${index + 1}`, mime: pic.file.mime || null, url: null }
      : { id: null, name: pic.name || `photo-${index + 1}`, mime: null, url: pic.url }
  ));

  try {
    const savedPath = await invoke<string | null>("save_files_zip", { name: archiveName, files });
    if (typeof savedPath === "string" && savedPath.length > 0) {
      const fileLabel = savedPath.split("/").pop() ?? archiveName;
      notice(`Saved ${fileLabel} to Downloads`, savedPath.includes("/") ? { path: savedPath } : {});
      return true;
    }

    const resolved = await Promise.all(pics.map((pic, idx) => resolveViewerPicBytes(pic, idx)));
    const entries = resolved.filter((entry): entry is ZipInputEntry => entry !== null);
    if (entries.length === 0) {
      notice(GONE_PIC, { bad: true });
      return false;
    }
    const zipBytes = buildZipArchive(entries);
    if (typeof document !== "undefined") {
      const blob = new Blob([zipBytes], { type: "application/zip" });
      const href = URL.createObjectURL(blob);
      const link = document.createElement("a");
      link.href = href;
      link.download = archiveName;
      link.click();
      setTimeout(() => URL.revokeObjectURL(href), 1000);
    }
    notice(`Saved ${archiveName} to Downloads`);
    return true;
  } catch (e) {
    notice(String(e) === GONE ? GONE_PIC : `Could not save ZIP. ${e}`, { bad: true });
    return false;
  }
}

/// Copies a picture as PNG, the type every app pastes.
export async function copyPic(file: PicFile) {
  const url = await loadPic(file.id, file.mime);
  if (!url) return notice(GONE_PIC, { bad: true });
  return copyUrl(url);
}

/// Copies the picture at `url` as PNG.
export async function copyUrl(url: string) {
  const png = (async () => {
    const img = new Image();
    img.src = url;
    await img.decode();
    const canvas = document.createElement("canvas");
    canvas.width = img.naturalWidth;
    canvas.height = img.naturalHeight;
    canvas.getContext("2d")!.drawImage(img, 0, 0);
    return new Promise<Blob>(done => canvas.toBlob(done as BlobCallback, "image/png"));
  })();

  try {
    // Handing over the promise keeps the click's permission to write.
    await navigator.clipboard.write([new ClipboardItem({ "image/png": png })]);
    notice("Copied the picture");
  } catch {
    notice("Could not copy the picture", { bad: true });
  }
}

let noticeTimer: ReturnType<typeof setTimeout> | undefined;
/// A short note at the bottom of the bar, or over the open viewer; one that names a saved file
/// can show it in Finder.
export function notice(text: string, { path, bad }: { path?: string; bad?: boolean } = {}) {
  clearTimeout(noticeTimer);
  overlays.remove(["notice"]);
  const studio = document.querySelector<HTMLElement>("#image-studio:not([hidden])");
  overlays.set([{ slot: "notice", host: viewerOpen ? bar : studio ?? openPanelElement() ?? bar, content: createElement(ViewerNotice, { text, path: path ?? null, bad: !!bad }) }]);
  noticeTimer = setTimeout(() => overlays.remove(["notice"]), 5000);
}

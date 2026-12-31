// The side panel's model: what it shows, and which files it can show.
import type { EmailRef } from "./reader-state.ts";
import type { SentFile, ViewerPic } from "./media.ts";

/// How the panel shows a file.
export type FilePreview = "pdf" | "text" | "markdown" | "page" | "sheet" | "model";

/// What the panel shows.
export type PanelContent =
  /// `quiet` leaves the focus where it is, for one that opens by itself.
  /// `held`: it can hold text of a chat another person shared, so it reaches no other address.
  /// `preview` is null for a held file that the panel cannot draw.
  | { kind: "file"; file: SentFile; preview: FilePreview; quiet: boolean; held: false }
  | { kind: "file"; file: SentFile; preview: FilePreview | null; quiet: boolean; held: true }
  | { kind: "pictures"; pictures: ViewerPic[]; at: number; editing?: boolean; attachedAt?: number; attachedUrl?: string; rootKey?: string | null }
  | { kind: "email"; email: EmailRef; title: string }
  /// A fenced code block opened in the side panel.
  | { kind: "code"; id: string; title: string; language: string; source: string; quiet: boolean }
  /// The server's browser, live.
  | { kind: "browser"; quiet: boolean };

/// The panel's narrowest, and what a picked width leaves the chat.
export const PANEL_MIN = 380;
const CHAT_MIN = 360;

/// The widest a picked panel gets in a window `width` wide beside a sidebar `side` wide.
export const panelMax = (width: number, side: number) => Math.max(PANEL_MIN, width - side - CHAT_MIN);

/// The panel's width, as `--panel-w` in `window.css`. `picked` is what the user
/// dragged it to, null while it follows the window.
export function panelWidth(width: number, side: number, picked: number | null): number {
  const wanted = picked ?? Math.min(680, width * .42), max = picked === null ? 680 : panelMax(width, side);
  return Math.round(Math.min(max, Math.max(PANEL_MIN, wanted)));
}

/// A text file above this opens in its own app, which scrolls it better than a page does.
const MAX_TEXT_BYTES = 2 * 1024 * 1024;

const TEXT_MIMES = new Set(["application/json", "application/xml", "application/yaml", "application/toml", "application/x-ndjson", "application/sql"]);
const TEXT_EXTENSIONS = new Set(["txt", "md", "markdown", "csv", "tsv", "json", "jsonl", "xml", "yaml", "yml", "toml", "ini", "log", "sql", "ics", "vcf", "srt", "vtt", "rs", "ts", "tsx", "js", "jsx", "py", "sh", "css", "go", "java", "kt", "swift", "c", "h", "cpp", "rb"]);

/// Files the panel draws, by extension.
const DRAWN: Record<string, FilePreview> = {
  pdf: "pdf", html: "page", htm: "page", md: "markdown", markdown: "markdown",
  xlsx: "sheet", xlsm: "sheet", xlsb: "sheet", xls: "sheet", ods: "sheet", csv: "sheet", tsv: "sheet",
  glb: "model", gltf: "model", obj: "model", stl: "model",
};
const EXTENSIONS: Record<string, string> = {
  "application/pdf": "pdf", "text/html": "html", "text/markdown": "md", "text/csv": "csv", "text/tab-separated-values": "tsv",
  "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet": "xlsx", "application/vnd.ms-excel.sheet.macroenabled.12": "xlsm",
  "application/vnd.ms-excel.sheet.binary.macroenabled.12": "xlsb", "application/vnd.ms-excel": "xls", "application/vnd.oasis.opendocument.spreadsheet": "ods",
  "model/gltf-binary": "glb", "model/gltf+json": "gltf", "model/obj": "obj", "model/stl": "stl",
};
/// Types that say little of what a file is, so its name decides.
const VAGUE = new Set(["", "application/octet-stream", "text/plain", "application/zip", "application/json", "application/vnd.ms-excel"]);
const SOUNDS = new Set(["mp3", "m4a", "aac", "wav", "flac", "ogg", "oga", "opus"]);
const VIDEOS = new Set(["mp4", "m4v", "webm", "mov"]);

const mimeOf = (file: Pick<SentFile, "mime">) => file.mime.split(";")[0].trim().toLowerCase();
const named = (name: string) => /\.([^.]+)$/.exec(name)?.[1].toLowerCase() ?? "";

/// The extension `file` goes by: its name's when its type is vague, else its type's.
export function extensionOf(file: Pick<SentFile, "name" | "mime">): string {
  const mime = mimeOf(file), extension = named(file.name);
  return VAGUE.has(mime) && extension ? extension : EXTENSIONS[mime] ?? extension;
}

/// Whether the chat plays `file` in place, and as what.
export function playableAs(file: Pick<SentFile, "name" | "mime">): "audio" | "video" | null {
  const mime = mimeOf(file), extension = named(file.name);
  if (mime.startsWith("audio/")) return "audio";
  if (mime.startsWith("video/")) return "video";
  return !untyped(mime) ? null : SOUNDS.has(extension) ? "audio" : VIDEOS.has(extension) ? "video" : null;
}

/// How the panel shows `file`, or null for one its own app opens, such as a Word document.
export function previewOf(file: Pick<SentFile, "name" | "mime" | "size">): FilePreview | null {
  const mime = mimeOf(file), extension = named(file.name);
  const typed = mime in EXTENSIONS || VAGUE.has(mime);
  const drawn = typed ? DRAWN[extensionOf(file)] : undefined;
  if (drawn) return drawn === "markdown" && file.size > MAX_TEXT_BYTES ? null : drawn;

  const text = mime.startsWith("text/") || TEXT_MIMES.has(mime) || (untyped(mime) && TEXT_EXTENSIONS.has(extension));
  return text && file.size <= MAX_TEXT_BYTES ? "text" : null;
}

/// Whether `file` is an interactive page Thingy built, rather than an attached or emailed HTML file.
export function isInteractivePage(file: Pick<SentFile, "name" | "mime" | "size" | "opens">, held: boolean): boolean {
  return !held && file.opens === true && previewOf(file) === "page";
}

/// The clean display title of an HTML page, stripped of its `.html` or `.htm` extension.
export function pageTitle(name: string): string {
  const clean = name.replace(/\.(html?)$/i, "").trim();
  return clean || name;
}

/// Files a browser would open, by extension.
const WEB_EXTENSIONS = new Set(["html", "htm", "xhtml", "xht", "shtml", "mhtml", "mht", "svg", "svgz"]);

/// How the panel shows `file` when it is held: any page that a browser would run and Markdown of
/// any size too, as it opens in no other app. Null when the panel cannot draw it.
export function heldPreviewOf(file: Pick<SentFile, "name" | "mime" | "size">): FilePreview | null {
  const mime = mimeOf(file), extension = named(file.name);
  if (/^(text\/html|application\/xhtml\+xml|image\/svg\+xml|multipart\/related|message\/rfc822)$/.test(mime) || WEB_EXTENSIONS.has(extension)) return "page";
  return DRAWN[extensionOf(file)] === "markdown" ? "markdown" : previewOf(file);
}

/// What the panel says when it fails to draw a held file.
export const CANNOT_SHOW = "Could not show this file. You can save it to Downloads.";
/// Why a held file does not open, and what is left to do with it.
export const HELD_FILE = "This file came with another person's text, so Thingy does not open it in another app. You can save it to Downloads.";

const untyped = (mime: string) => mime === "" || mime === "application/octet-stream";

/// What makes `content` the same thing opened again.
export function panelIdentity(content: PanelContent): string {
  switch (content.kind) {
    case "file": return `file:${content.file.id}${content.held ? ":held" : ""}`;
    case "pictures": return content.attachedUrl ? `attached:${content.attachedUrl}` : content.attachedAt !== undefined ? `attached:${content.attachedAt}:${content.pictures[content.at]?.url ?? ""}` : content.rootKey ? `pictures:group:${content.rootKey}` : `pictures:${content.pictures.map(picture => picture.file ? picture.file.id : picture.url).join(" ")}`;
    case "browser": return "browser";
    case "code": return `code:${content.id}`;
    case "email": return `email:${content.email.app}:${content.email.id}:${content.email.account ?? ""}`;
  }
}

/// How far, in pixels or as a part of the panel's width, a swipe right must go to close it.
const SWIPE_CLOSE_PX = 88;
const SWIPE_CLOSE_PART = 0.22;

/// Whether a swipe that moved the panel `distance` closes it.
export const swipeCloses = (distance: number, width: number) => distance >= Math.min(SWIPE_CLOSE_PX, width * SWIPE_CLOSE_PART);

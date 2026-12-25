// The side panel's model: what it shows, and which files it can show.
import type { EmailRef } from "./reader-state.ts";
import type { SentFile, ViewerPic } from "./media.ts";

/// How the panel shows a file.
export type FilePreview = "pdf" | "text";

/// What the panel shows.
export type PanelContent =
  | { kind: "file"; file: SentFile; preview: FilePreview }
  | { kind: "pictures"; pictures: ViewerPic[]; at: number }
  | { kind: "email"; email: EmailRef; title: string };

/// A text file above this opens in its own app, which scrolls it better than a page does.
const MAX_TEXT_BYTES = 2 * 1024 * 1024;

const TEXT_MIMES = new Set(["application/json", "application/xml", "application/yaml", "application/toml", "application/x-ndjson", "application/sql"]);
const TEXT_EXTENSIONS = new Set(["txt", "md", "markdown", "csv", "tsv", "json", "jsonl", "xml", "yaml", "yml", "toml", "ini", "log", "sql", "ics", "vcf", "srt", "vtt", "rs", "ts", "tsx", "js", "jsx", "py", "sh", "css", "go", "java", "kt", "swift", "c", "h", "cpp", "rb"]);

/// How the panel shows `file`, or null for one its own app opens, such as a
/// Word document. A web page counts there too: as text it would be its source.
export function previewOf(file: Pick<SentFile, "name" | "mime" | "size">): FilePreview | null {
  const mime = file.mime.split(";")[0].trim().toLowerCase(), extension = /\.([^.]+)$/.exec(file.name)?.[1].toLowerCase() ?? "";
  if (mime === "application/pdf" || (extension === "pdf" && untyped(mime))) return "pdf";
  if (mime === "text/html" || extension === "html" || extension === "htm") return null;

  const text = mime.startsWith("text/") || TEXT_MIMES.has(mime) || (untyped(mime) && TEXT_EXTENSIONS.has(extension));
  return text && file.size <= MAX_TEXT_BYTES ? "text" : null;
}

const untyped = (mime: string) => mime === "" || mime === "application/octet-stream";

/// What makes `content` the same thing opened again.
export function panelIdentity(content: PanelContent): string {
  switch (content.kind) {
    case "file": return `file:${content.file.id}`;
    case "pictures": return `pictures:${content.pictures.map(picture => picture.file ? picture.file.id : picture.url).join(" ")}`;
    case "email": return `email:${content.email.app}:${content.email.id}:${content.email.account ?? ""}`;
  }
}

/// How far, in pixels or as a part of the panel's width, a swipe right must go to close it.
const SWIPE_CLOSE_PX = 88;
const SWIPE_CLOSE_PART = 0.22;

/// Whether a swipe that moved the panel `distance` closes it.
export const swipeCloses = (distance: number, width: number) => distance >= Math.min(SWIPE_CLOSE_PX, width * SWIPE_CLOSE_PART);

// The email reader's model: which email an approval card's item is, what
// `read_email` answers, and how an HTML email shows.

/// A mailbox an email is in (`MailApp`).
export type MailApp = "gmail" | "outlook" | "fastmail" | "unknown";

/// One email an approval card names (`EmailRef`).
export interface EmailRef {
  app: MailApp;
  id: string;
  account: string | null;
}

/// A file an email carries, by name (`EmailAttachment`). `id` is the
/// mailbox's own, which a download takes; null from servers before it.
export interface EmailAttachment {
  name: string;
  mime: string | null;
  size: number | null;
  id: string | null;
}

/// The largest file the server sends from an email (`MAX_EMAIL_ATTACHMENT`).
export const MAX_ATTACHMENT_BYTES = 6 * 1024 * 1024;

/// Where saving one of an email's files to Downloads is.
export type FileSave =
  | { kind: "idle" }
  | { kind: "saving" }
  | { kind: "saved"; path: string }
  | { kind: "failed"; message: string };

/// Why `file` cannot be saved before asking the server, or null when it may be.
export function saveRefusal(file: EmailAttachment): string | null {
  if (file.id === null) return "This server cannot download files from emails yet.";
  if (file.size !== null && file.size > MAX_ATTACHMENT_BYTES) return `This file is larger than ${MAX_ATTACHMENT_BYTES >> 20} MB, more than Thingy downloads from an email.`;
  return null;
}

/// What the reader says when saving a file failed: the server's own reason
/// when it gave one, else a general one.
export function saveFailure(error: unknown): string {
  const said = (error instanceof Error ? error.message : String(error ?? "")).trim();
  if (/unknown op/i.test(said)) return "This server cannot download files from emails yet.";
  const reason = /^(?:bad request|conflict): (.+)$/i.exec(said)?.[1]?.trim();
  if (reason && reason !== "not a file Thingy can download") return reason.endsWith(".") ? reason : `${reason}.`;
  return "Could not save this file. Try again in a minute.";
}

/// An email's body as Rust cleaned it (`EmailViewBody`): text, or HTML
/// without its remote pictures and with them.
export type EmailBody =
  | { kind: "text"; text: string }
  | { kind: "html"; blocked: string; shown: string; remote_images: boolean };

/// One email for the reader (`EmailView`).
export interface EmailView {
  subject: string;
  from: string;
  to: string;
  cc: string;
  date: string | null;
  body: EmailBody;
  attachments: EmailAttachment[];
}

/// What the reader shows while it reads, once read, or when it could not.
export type ReaderState =
  | { kind: "loading" }
  | { kind: "ready"; email: EmailView; images: boolean }
  | { kind: "failed"; message: string };

/// The look the reader gives an email that sets none: the sender's HTML sits
/// on white paper in both themes, as most HTML mail is written for it.
/// `:host` drops what the app's page would pass down, so only this and the
/// email's own CSS style it; both stay inside the email's shadow root.
export const EMAIL_STYLE = `:host{all:initial;display:block;color-scheme:light;background:#fff;color:#1d1d1f;font:14px/1.5 -apple-system,BlinkMacSystemFont,"Helvetica Neue",sans-serif;overflow-wrap:anywhere;-webkit-user-select:text;user-select:text;cursor:auto}
.mail{padding:16px}
img{max-width:100%;height:auto}
a{color:#0a5fd0}
table{max-width:100%}
blockquote{margin:0 0 0 8px;padding-left:10px;border-left:2px solid #d0d0d6;color:#55555c}`;

/// Elements that never belong in the reader. The core's cleaner already
/// drops them; this keeps one that slips through from changing the page.
const DROPPED = "script, style, base, meta, link, title, iframe, frame, object, embed, form, template, noscript";

/// An email's clean HTML as the reader shows it: its nodes, the CSS of its
/// `style` blocks, and each element's own `style`. The app's page has a
/// nonce in its policy, which refuses inline CSS, so the reader hands both
/// kinds of CSS to the CSSOM instead of the parser.
export interface EmailContent {
  nodes: Node[];
  css: string;
  inline: { element: HTMLElement; css: string }[];
}

/// Parses `html` in an inert document, where nothing loads or runs, and
/// takes its CSS out of the markup.
export function emailContent(html: string): EmailContent {
  const doc = new DOMParser().parseFromString(html, "text/html");
  const css = [...doc.querySelectorAll("style")].map(style => style.textContent ?? "").join("\n");
  for (const element of doc.querySelectorAll(DROPPED)) element.remove();

  const inline: EmailContent["inline"] = [];
  for (const element of doc.body.querySelectorAll("*")) {
    for (const name of element.getAttributeNames()) {
      if (name.toLowerCase().startsWith("on")) element.removeAttribute(name);
    }

    const style = element.getAttribute("style");
    if (style === null) continue;
    element.removeAttribute("style");
    if (element instanceof HTMLElement) inline.push({ element, css: style });
  }

  return { nodes: [...doc.body.childNodes], css, inline };
}

/// The HTML an email's body shows now, `null` for a text email.
export function shownHtml(body: EmailBody, images: boolean): string | null {
  if (body.kind === "text") return null;
  return images ? body.shown : body.blocked;
}

/// Whether the reader offers to show the email's remote pictures.
export function offersImages(state: ReaderState): boolean {
  return state.kind === "ready" && state.email.body.kind === "html" && state.email.body.remote_images && !state.images;
}

/// The address a click on a link in an email opens, or `null` for anything
/// but a web link, such as `mailto:` or a link to a place in the email.
export function openableLink(href: string | null): string | null {
  if (!href) return null;

  try {
    const url = new URL(href);
    return url.protocol === "https:" || url.protocol === "http:" ? url.href : null;
  } catch {
    return null;
  }
}

/// An email's date as the header shows it, in the user's own time zone.
export function readerDate(iso: string | null, locale?: string): string {
  if (!iso) return "";
  const date = new Date(iso);
  if (Number.isNaN(date.getTime())) return "";
  return date.toLocaleString(locale, { dateStyle: "medium", timeStyle: "short" });
}

/// What `read_email` failed with, as the reader says it.
export function readFailure(error: unknown): string {
  const said = String(error ?? "").trim();
  if (/unknown op/i.test(said)) return "This server cannot open emails yet.";
  return "Could not read this email. It may have been moved or deleted.";
}

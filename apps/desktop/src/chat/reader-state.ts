// The email reader's model: which email an approval card's item is, what
// `read_email` answers, and the frame an HTML email shows in.

/// A mailbox an email is in (`MailApp`).
export type MailApp = "gmail" | "outlook" | "fastmail" | "unknown";

/// One email an approval card names (`EmailRef`).
export interface EmailRef {
  app: MailApp;
  id: string;
  account: string | null;
}

/// A file an email carries, by name (`EmailAttachment`).
export interface EmailAttachment {
  name: string;
  mime: string | null;
  size: number | null;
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

/// The frame's sandbox: same origin, so the reader can catch link clicks in
/// it, and nothing else. No scripts run, no form submits, nothing opens a
/// window or moves the app's own page.
export const FRAME_SANDBOX = "allow-same-origin";

/// The frame's own policy, on top of the app's: inline styles, pictures
/// inside the email, and remote pictures only once the user asks.
export function frameCsp(images: boolean): string {
  const img = images ? "img-src data: https: http:" : "img-src data:";
  return `default-src 'none'; style-src 'unsafe-inline'; ${img}; font-src data:; form-action 'none'; base-uri 'none'`;
}

/// The look the frame gives an email that sets none: the sender's HTML sits
/// on white paper in both themes, as most HTML mail is written for it.
const FRAME_STYLE = `:root{color-scheme:light}
html,body{margin:0;background:#fff;color:#1d1d1f}
body{padding:16px;font:14px/1.5 -apple-system,BlinkMacSystemFont,"Helvetica Neue",sans-serif;overflow-wrap:anywhere}
img{max-width:100%;height:auto}
a{color:#0a5fd0}
table{max-width:100%}
blockquote{margin:0 0 0 8px;padding-left:10px;border-left:2px solid #d0d0d6;color:#55555c}`;

/// The whole document an HTML email shows in. `body` is already clean;
/// this only adds the policy and the base look ahead of it.
export function frameDocument(body: string, images: boolean): string {
  return `<!doctype html><html><head><meta charset="utf-8">`
    + `<meta http-equiv="Content-Security-Policy" content="${frameCsp(images)}">`
    + `<meta name="referrer" content="no-referrer">`
    + `<style>${FRAME_STYLE}</style></head><body>${body}</body></html>`;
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

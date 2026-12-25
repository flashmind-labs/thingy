// Sanitized Markdown rendering for browser mode (matching desktop's prompt_markup,
// document_html, and streamed assistant HTML segments).
import DOMPurify from "dompurify";
import { Marked } from "marked";

const marked = new Marked({
  gfm: true,
  breaks: true,
});

export function renderMarkdownHtml(text: string): string {
  if (!text) return "";
  const rendered = marked.parse(text, { async: false });
  return DOMPurify.sanitize(typeof rendered === "string" ? rendered : "", {
    USE_PROFILES: { html: true },
  });
}

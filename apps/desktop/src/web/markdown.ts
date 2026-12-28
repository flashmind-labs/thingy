// Sanitized Markdown rendering for browser mode (matching desktop's prompt_markup,
// document_html, and streamed assistant HTML segments).
import DOMPurify, { type UponSanitizeAttributeHook } from "dompurify";
import { Marked } from "marked";

const marked = new Marked({
  gfm: true,
  breaks: true,
});

/// How a block's class says how far it is (`openui-streaming`). The desktop's
/// renderer writes these names; as a fence's word they are not a language.
const BLOCK_STATE = /-(pending|streaming|source)$/i;

/// Keeps a class only on a real fence. The page draws cards and diagrams by
/// class, so the renderer writes `mark`, new for each render, at the start of
/// each fence's language, as `Mark` does in the desktop's `markdown.rs`. The
/// mark must open the value: quotes the message left open can put a real
/// fence's markup later in a value of its own.
function markedOnly(mark: string): UponSanitizeAttributeHook {
  const fence = `language-${mark}`;

  return (_element, attribute) => {
    const { attrName, attrValue } = attribute;

    if (attrName !== "class") {
      // Some browsers write `<` in an attribute as it is, and the page looks for tags in this HTML.
      if (attrValue.includes(mark) || attrValue.includes("<")) attribute.keepAttr = false;
      return;
    }

    // The info string's entities are decoded by now, so its first word is the language.
    const word = attrValue.startsWith(fence) ? attrValue.slice(fence.length).trim().split(/\s/)[0] ?? "" : "";
    if (word && !BLOCK_STATE.test(word)) attribute.attrValue = `language-${word}`;
    else attribute.keepAttr = false;
  };
}

export function renderMarkdownHtml(text: string): string {
  if (!text) return "";

  // `randomUUID` is missing on a page served over plain HTTP.
  const mark = crypto.getRandomValues(new Uint32Array(4)).join("-");
  const rendered = marked.parse(text, {
    async: false,
    walkTokens: token => { if (token.type === "code" && token.lang) token.lang = mark + token.lang; },
  });
  const hook = markedOnly(mark);
  DOMPurify.addHook("uponSanitizeAttribute", hook);

  try {
    const clean = DOMPurify.sanitize(rendered, {
      USE_PROFILES: { html: true },
      ALLOW_DATA_ATTR: false,
      ALLOW_ARIA_ATTR: false,
      FORBID_ATTR: ["id", "role"],
    });

    // Markup a message left open can turn a fence's markup into text.
    return clean.replaceAll(mark, "");
  } finally {
    DOMPurify.removeHook("uponSanitizeAttribute", hook);
  }
}
